//! Hardware H.264/HEVC encoding of one tile with VideoToolbox, tuned for
//! latency: real-time, no B-frames, low-latency rate control.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::Arc;

use common::proto::{Codec, Message};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMSampleAttachmentKey_NotSync, kCMTimeInvalid, kCMVideoCodecType_H264, kCMVideoCodecType_HEVC,
    CMFormatDescription, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
    CMVideoFormatDescriptionGetHEVCParameterSetAtIndex,
};
use objc2_core_video::CVImageBuffer;
use objc2_video_toolbox::*;

use super::cf;

/// Per-tile state shared with the VideoToolbox output callback.
struct Ctx {
    tile: u8,
    codec: Codec,
    tx: SyncSender<Message>,
    seq: AtomicU32,
    /// Ask the encoder for an IDR on the next frame.
    force_key: Arc<AtomicBool>,
    /// A frame was dropped: discard everything until the next IDR.
    need_key: AtomicBool,
}

pub struct Encoder {
    session: CFRetained<VTCompressionSession>,
    ctx: *mut Ctx,
    force_key: Arc<AtomicBool>,
}

// VTCompressionSession is thread-safe; ctx is only freed in Drop after
// the session has been invalidated.
unsafe impl Send for Encoder {}
unsafe impl Sync for Encoder {}

fn num_i32(v: i32) -> CFRetained<CFNumber> {
    CFNumber::new_i32(v)
}

unsafe fn set(
    session: &VTCompressionSession,
    key: &CFString,
    value: &CFType,
) -> Result<(), String> {
    let st = VTSessionSetProperty(session, key, Some(value));
    if st != 0 {
        return Err(format!("VTSessionSetProperty({key}) failed: {st}"));
    }
    Ok(())
}

impl Encoder {
    pub fn new(
        tile: u8,
        codec: Codec,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u64,
        tx: SyncSender<Message>,
    ) -> Result<Encoder, String> {
        let force_key = Arc::new(AtomicBool::new(true));
        let ctx = Box::into_raw(Box::new(Ctx {
            tile,
            codec,
            tx,
            seq: AtomicU32::new(0),
            force_key: force_key.clone(),
            need_key: AtomicBool::new(false),
        }));
        let codec_type = match codec {
            Codec::H264 => kCMVideoCodecType_H264,
            Codec::Hevc => kCMVideoCodecType_HEVC,
        };
        unsafe {
            let low_latency = CFDictionary::<CFString, CFType>::from_slices(
                &[kVTVideoEncoderSpecification_EnableLowLatencyRateControl],
                &[CFBoolean::new(true).as_ref()],
            );
            let mut out: *mut VTCompressionSession = ptr::null_mut();
            let mut st = -1;
            // Low-latency rate control first; fall back to the regular encoder.
            for spec in [Some(low_latency.as_opaque()), None] {
                st = VTCompressionSession::create(
                    None,
                    width as i32,
                    height as i32,
                    codec_type,
                    spec,
                    None,
                    None,
                    Some(output_callback),
                    ctx as *mut c_void,
                    NonNull::from(&mut out),
                );
                if st == 0 && !out.is_null() {
                    break;
                }
            }
            if st != 0 || out.is_null() {
                drop(Box::from_raw(ctx));
                return Err(format!("VTCompressionSessionCreate failed: {st}"));
            }
            let session = CFRetained::from_raw(NonNull::new_unchecked(out));
            let profile = match codec {
                Codec::H264 => kVTProfileLevel_H264_High_AutoLevel,
                Codec::Hevc => kVTProfileLevel_HEVC_Main_AutoLevel,
            };
            let s: &VTCompressionSession = &session;
            set(s, kVTCompressionPropertyKey_RealTime, CFBoolean::new(true))?;
            set(
                s,
                kVTCompressionPropertyKey_AllowFrameReordering,
                CFBoolean::new(false),
            )?;
            set(s, kVTCompressionPropertyKey_ProfileLevel, profile)?;
            set(
                s,
                kVTCompressionPropertyKey_AverageBitRate,
                &CFNumber::new_i64(bitrate_bps as i64),
            )?;
            set(
                s,
                kVTCompressionPropertyKey_ExpectedFrameRate,
                &num_i32(fps as i32),
            )?;
            // Periodic IDR so a lost frame never freezes the picture for long.
            set(
                s,
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                &num_i32((fps * 4) as i32),
            )?;
            let _ = session.prepare_to_encode_frames();
            Ok(Encoder {
                session,
                ctx,
                force_key,
            })
        }
    }

    pub fn request_keyframe(&self) {
        self.force_key.store(true, Ordering::Relaxed);
    }

    /// Encodes one captured frame; output arrives in `output_callback`.
    pub fn encode(&self, image: &CVImageBuffer, pts: CMTime) {
        unsafe {
            let force = self.force_key.swap(false, Ordering::Relaxed);
            let props = force.then(|| {
                CFDictionary::<CFString, CFType>::from_slices(
                    &[kVTEncodeFrameOptionKey_ForceKeyFrame],
                    &[CFBoolean::new(true).as_ref()],
                )
            });
            let st = self.session.encode_frame(
                image,
                pts,
                kCMTimeInvalid, // duration unknown
                props.as_deref().map(|d| d.as_opaque()),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if st != 0 {
                eprintln!("encode_frame failed: {st}");
                self.force_key.store(true, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            self.session.invalidate();
            drop(Box::from_raw(self.ctx));
        }
    }
}

unsafe fn is_keyframe(sb: &CMSampleBuffer) -> bool {
    let Some(arr) = sb.sample_attachments_array(false) else {
        return true;
    };
    let arr_ptr = &*arr as *const _ as *const c_void;
    let key = kCMSampleAttachmentKey_NotSync as *const CFString as *const c_void;
    let v = cf::first_attachment_value(arr_ptr, key);
    // NotSync absent (or false) => sync sample.
    v.is_null() || v == CFBoolean::new(false) as *const CFBoolean as *const c_void
}

unsafe fn parameter_sets(desc: &CMFormatDescription, codec: Codec) -> Vec<Vec<u8>> {
    let get = |i: usize, p: *mut *const u8, n: *mut usize, c: *mut usize| match codec {
        Codec::H264 => {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(desc, i, p, n, c, ptr::null_mut())
        }
        Codec::Hevc => {
            CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(desc, i, p, n, c, ptr::null_mut())
        }
    };
    let mut count = 0usize;
    if get(0, ptr::null_mut(), ptr::null_mut(), &mut count) != 0 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| {
            let mut p: *const u8 = ptr::null();
            let mut n = 0usize;
            (get(i, &mut p, &mut n, ptr::null_mut()) == 0 && !p.is_null())
                .then(|| std::slice::from_raw_parts(p, n).to_vec())
        })
        .collect()
}

unsafe extern "C-unwind" fn output_callback(
    refcon: *mut c_void,
    _source_frame: *mut c_void,
    status: i32,
    _flags: VTEncodeInfoFlags,
    sb: *mut CMSampleBuffer,
) {
    let ctx = &*(refcon as *const Ctx);
    if status != 0 || sb.is_null() {
        ctx.force_key.store(true, Ordering::Relaxed);
        return;
    }
    let sb = &*sb;
    let key = is_keyframe(sb);
    if ctx.need_key.load(Ordering::Relaxed) && !key {
        return; // waiting for an IDR after a drop
    }
    let Some(block) = sb.data_buffer() else {
        return;
    };
    let len = block.data_length();
    let mut data = vec![0u8; len];
    if block.copy_data_bytes(
        0,
        len,
        NonNull::new_unchecked(data.as_mut_ptr() as *mut c_void),
    ) != 0
    {
        return;
    }
    let pts = sb.presentation_time_stamp();
    let pts_us = if pts.timescale > 0 {
        (pts.value as i128 * 1_000_000 / pts.timescale as i128) as u64
    } else {
        0
    };
    let frame = Message::Frame {
        tile: ctx.tile,
        seq: ctx.seq.fetch_add(1, Ordering::Relaxed),
        pts_us,
        keyframe: key,
        data,
    };
    if key {
        // IDRs (and their parameter sets) are never dropped.
        if let Some(desc) = sb.format_description() {
            let sets = parameter_sets(&desc, ctx.codec);
            let _ = ctx.tx.send(Message::ParamSets {
                tile: ctx.tile,
                codec: ctx.codec,
                sets,
            });
        }
        ctx.need_key.store(false, Ordering::Relaxed);
        let _ = ctx.tx.send(frame);
    } else if let Err(TrySendError::Full(_)) = ctx.tx.try_send(frame) {
        // Network is behind: skip until the next IDR instead of adding latency.
        ctx.need_key.store(true, Ordering::Relaxed);
        ctx.force_key.store(true, Ordering::Relaxed);
    }
}

//! Turns received parameter sets and AVCC/HVCC frames into CMSampleBuffers
//! that AVSampleBufferDisplayLayer decodes (hardware where available) and shows.

use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};

use common::proto::Codec;
use objc2_core_foundation::{CFBoolean, CFRetained};
use objc2_core_media::*;

use super::sys;

pub fn format_description(
    codec: Codec,
    sets: &[Vec<u8>],
) -> Option<CFRetained<CMFormatDescription>> {
    if sets.is_empty() || sets.iter().any(|s| s.is_empty()) {
        return None;
    }
    let ptrs: Vec<NonNull<u8>> = sets
        .iter()
        .map(|s| NonNull::new(s.as_ptr() as *mut u8).unwrap())
        .collect();
    let sizes: Vec<usize> = sets.iter().map(|s| s.len()).collect();
    let mut out: *const CMFormatDescription = ptr::null();
    let st = unsafe {
        match codec {
            Codec::H264 => CMVideoFormatDescriptionCreateFromH264ParameterSets(
                None,
                sets.len(),
                NonNull::new_unchecked(ptrs.as_ptr() as *mut NonNull<u8>),
                NonNull::new_unchecked(sizes.as_ptr() as *mut usize),
                4 as c_int,
                NonNull::from(&mut out),
            ),
            Codec::Hevc => CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                sets.len(),
                NonNull::new_unchecked(ptrs.as_ptr() as *mut NonNull<u8>),
                NonNull::new_unchecked(sizes.as_ptr() as *mut usize),
                4 as c_int,
                None,
                NonNull::from(&mut out),
            ),
        }
    };
    if st != 0 || out.is_null() {
        eprintln!("format description failed: {st}");
        return None;
    }
    Some(unsafe { CFRetained::from_raw(NonNull::new_unchecked(out as *mut CMFormatDescription)) })
}

/// Wraps one encoded frame in a sample buffer marked "display immediately".
pub fn sample_buffer(
    desc: &CMFormatDescription,
    data: &[u8],
) -> Option<CFRetained<CMSampleBuffer>> {
    unsafe {
        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        let st = CMBlockBuffer::create_with_memory_block(
            None,
            ptr::null_mut(),
            data.len(),
            None,
            ptr::null(),
            0,
            data.len(),
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        if st != 0 || block.is_null() {
            return None;
        }
        let block = CFRetained::from_raw(NonNull::new_unchecked(block));
        if CMBlockBuffer::replace_data_bytes(
            NonNull::new_unchecked(data.as_ptr() as *mut c_void),
            &block,
            0,
            data.len(),
        ) != 0
        {
            return None;
        }
        let mut sb: *mut CMSampleBuffer = ptr::null_mut();
        let size = data.len();
        let st = CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(desc),
            1,
            0,
            ptr::null(),
            1,
            &size,
            NonNull::from(&mut sb),
        );
        if st != 0 || sb.is_null() {
            return None;
        }
        let sb = CFRetained::from_raw(NonNull::new_unchecked(sb));
        if let Some(arr) = sb.sample_attachments_array(true) {
            sys::set_first_attachment(
                &*arr as *const _ as *const c_void,
                kCMSampleAttachmentKey_DisplayImmediately as *const _ as *const c_void,
                CFBoolean::new(true) as *const CFBoolean as *const c_void,
            );
        }
        Some(sb)
    }
}

//! ScreenCaptureKit capture of one tile (a `sourceRect`) of the virtual display.
//! Each tile has its own SCStream feeding its own encoder.

use std::ffi::c_void;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::*;

use common::proto::Rect;

use super::cf;
use super::encoder::Encoder;

/// `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange` ('420v'): what the
/// hardware encoder consumes without conversion.
const PIXEL_FORMAT_420V: u32 = 0x3432_3076;

pub struct OutputIvars {
    encoder: Arc<Encoder>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "IDisplayStreamOutput"]
    #[ivars = OutputIvars]
    struct StreamOutput;

    unsafe impl NSObjectProtocol for StreamOutput {}

    unsafe impl SCStreamOutput for StreamOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(
            &self,
            _stream: &SCStream,
            sample: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            unsafe { self.handle(sample) }
        }
    }
);

impl StreamOutput {
    fn new(encoder: Arc<Encoder>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OutputIvars { encoder });
        unsafe { msg_send![super(this), init] }
    }

    unsafe fn handle(&self, sample: &CMSampleBuffer) {
        // Only "complete" frames carry new pixels; idle/blank ones are skipped.
        let Some(arr) = sample.sample_attachments_array(false) else {
            return;
        };
        let status_key = SCStreamFrameInfoStatus as *const _ as *const c_void;
        let status = cf::number_i64(cf::first_attachment_value(
            &*arr as *const _ as *const c_void,
            status_key,
        ));
        if status != Some(SCFrameStatus::Complete.0 as i64) {
            return;
        }
        let Some(image) = sample.image_buffer() else {
            return;
        };
        self.ivars()
            .encoder
            .encode(&image, sample.presentation_time_stamp());
    }
}

pub struct TileCapture {
    stream: Retained<SCStream>,
    _output: Retained<StreamOutput>,
}

unsafe impl Send for TileCapture {}

impl Drop for TileCapture {
    fn drop(&mut self) {
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

/// Waits until ScreenCaptureKit lists `display_id` (a fresh virtual display
/// takes a moment to appear).
pub fn find_display(display_id: u32, timeout: Duration) -> Result<Retained<SCDisplay>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let (tx, rx) = mpsc::channel::<Result<Retained<SCShareableContent>, String>>();
        let block = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
            let r = match unsafe { Retained::retain(content) } {
                Some(c) => Ok(c),
                None => Err(unsafe { err.as_ref() }
                    .map(|e| e.localizedDescription().to_string())
                    .unwrap_or_else(|| "no shareable content".into())),
            };
            let _ = tx.send(r);
        });
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
        let content = rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "ScreenCaptureKit did not answer".to_string())?
            .map_err(|e| format!("{e}. Allow Screen Recording for this app in System Settings > Privacy & Security."))?;
        let displays = unsafe { content.displays() };
        for d in displays.iter() {
            if unsafe { d.displayID() } == display_id {
                return Ok(d);
            }
        }
        if Instant::now() > deadline {
            return Err(format!(
                "virtual display {display_id} not visible to ScreenCaptureKit"
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Starts capturing `tile` (in pixels) of `display`, whose HiDPI scale is `scale`.
pub fn start_tile(
    display: &SCDisplay,
    tile: Rect,
    scale: u32,
    fps: u32,
    encoder: Arc<Encoder>,
) -> Result<TileCapture, String> {
    unsafe {
        let filter = SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            display,
            &NSArray::new(),
        );
        let s = scale.max(1) as f64;
        let config = SCStreamConfiguration::new();
        config.setWidth(tile.w as usize);
        config.setHeight(tile.h as usize);
        // sourceRect is in points, the output size in pixels.
        config.setSourceRect(CGRect {
            origin: CGPoint {
                x: tile.x as f64 / s,
                y: tile.y as f64 / s,
            },
            size: CGSize {
                width: tile.w as f64 / s,
                height: tile.h as f64 / s,
            },
        });
        config.setMinimumFrameInterval(CMTime::new(1, fps as i32));
        config.setPixelFormat(PIXEL_FORMAT_420V);
        config.setShowsCursor(true);
        config.setQueueDepth(4);

        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            &filter,
            &config,
            None,
        );
        let output = StreamOutput::new(encoder);
        let queue = dispatch2::DispatchQueue::new("idisplay.capture", None);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*output),
                SCStreamOutputType::Screen,
                Some(&queue),
            )
            .map_err(|e| format!("addStreamOutput: {}", e.localizedDescription()))?;

        let (tx, rx) = mpsc::channel::<Option<String>>();
        let done = RcBlock::new(move |err: *mut NSError| {
            let _ = tx.send(err.as_ref().map(|e| e.localizedDescription().to_string()));
        });
        stream.startCaptureWithCompletionHandler(Some(&done));
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(None) => Ok(TileCapture {
                stream,
                _output: output,
            }),
            Ok(Some(e)) => Err(format!("startCapture: {e}")),
            Err(_) => Err("startCapture timed out".into()),
        }
    }
}

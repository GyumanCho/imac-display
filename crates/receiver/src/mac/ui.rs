//! Full-screen borderless window with one AVSampleBufferDisplayLayer per tile.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use common::proto::StreamConfig;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationPresentationOptions,
    NSBackingStoreType, NSColor, NSCursor, NSFont, NSScreen, NSTextAlignment, NSTextField,
    NSWindow, NSWindowStyleMask,
};
use objc2_av_foundation::{
    AVLayerVideoGravityResize, AVQueuedSampleBufferRenderingStatus, AVSampleBufferDisplayLayer,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::CALayer;

define_class!(
    // Borderless windows refuse key status by default; we need key events.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "IDisplayKeyWindow"]
    struct KeyWindow;

    impl KeyWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            true
        }
    }
);

struct SendLayer(Retained<AVSampleBufferDisplayLayer>);
// AVSampleBufferDisplayLayer's enqueue/flush/status may be called from any thread.
unsafe impl Send for SendLayer {}

static LAYERS: Mutex<Vec<SendLayer>> = Mutex::new(Vec::new());
static STREAMING: AtomicBool = AtomicBool::new(false);

struct UiState {
    window: Retained<KeyWindow>,
    label: Retained<NSTextField>,
    root: Retained<CALayer>,
}

thread_local! {
    static UI: RefCell<Option<UiState>> = const { RefCell::new(None) };
}

pub struct App {
    app: Retained<NSApplication>,
    /// Panel size in pixels and backing scale.
    pub panel: (u32, u32, u32),
}

impl App {
    pub fn start() -> App {
        let mtm = MainThreadMarker::new().expect("must run on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

        let screen = NSScreen::mainScreen(mtm).expect("no screen");
        let frame = screen.frame();
        let scale = screen.backingScaleFactor();
        let panel = (
            (frame.size.width * scale).round() as u32,
            (frame.size.height * scale).round() as u32,
            scale.round().max(1.0) as u32,
        );

        let window: Retained<KeyWindow> = unsafe {
            msg_send![
                KeyWindow::alloc(mtm),
                initWithContentRect: frame,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setBackgroundColor(Some(&NSColor::blackColor()));
        window.setAcceptsMouseMovedEvents(true);
        window.setFrame_display(frame, true);

        let view = window.contentView().expect("content view");
        view.setWantsLayer(true);
        let root = view.layer().expect("layer-backed view");
        root.setGeometryFlipped(true);

        let label = NSTextField::wrappingLabelWithString(&NSString::from_str("Starting…"), mtm);
        label.setTextColor(Some(&NSColor::whiteColor()));
        label.setFont(Some(&NSFont::systemFontOfSize(26.0)));
        label.setAlignment(NSTextAlignment::Center);
        let w = frame.size.width * 0.8;
        label.setFrame(NSRect::new(
            NSPoint::new(
                (frame.size.width - w) / 2.0,
                frame.size.height / 2.0 - 150.0,
            ),
            NSSize::new(w, 300.0),
        ));
        view.addSubview(&label);

        app.setPresentationOptions(
            NSApplicationPresentationOptions::HideDock
                | NSApplicationPresentationOptions::HideMenuBar,
        );
        window.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);

        UI.with(|u| {
            *u.borrow_mut() = Some(UiState {
                window,
                label,
                root,
            })
        });
        super::input::install();
        App { app, panel }
    }

    pub fn run(self) {
        self.app.run();
    }
}

fn on_main(f: impl FnOnce(&UiState) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        UI.with(|u| {
            if let Some(s) = u.borrow().as_ref() {
                f(s)
            }
        })
    });
}

pub fn set_status(text: String) {
    on_main(move |s| {
        s.label.setStringValue(&NSString::from_str(&text));
        s.label.setHidden(false);
    });
}

pub fn show_waiting(port: u16) {
    let addrs = super::sys::local_addresses();
    let list = if addrs.is_empty() {
        "(no network)".to_string()
    } else {
        addrs.join("\n")
    };
    set_status(format!(
        "iMac extended display ({})\n\nOn the MacBook run:\nidisplay-sender <address>\n\n{list}\nport {port}\n\nQuit: ⌃⌥⌘Q",
        super::sys::hw_model()
    ));
}

pub fn is_streaming() -> bool {
    STREAMING.load(Ordering::Relaxed)
}

/// Creates one display layer per tile. Blocks until the layers exist.
pub fn start_stream(cfg: StreamConfig) {
    let make = move || {
        UI.with(|u| {
            let u = u.borrow();
            let Some(s) = u.as_ref() else { return };
            let mut layers = LAYERS.lock().unwrap();
            for l in layers.drain(..) {
                l.0.removeFromSuperlayer();
            }
            let b = s.root.bounds();
            for t in &cfg.tiles {
                let layer = unsafe { AVSampleBufferDisplayLayer::new() };
                if let Some(g) = unsafe { AVLayerVideoGravityResize } {
                    unsafe { layer.setVideoGravity(g) };
                }
                let sx = b.size.width / cfg.width as f64;
                let sy = b.size.height / cfg.height as f64;
                layer.setFrame(CGRect {
                    origin: CGPoint {
                        x: t.x as f64 * sx,
                        y: t.y as f64 * sy,
                    },
                    size: CGSize {
                        width: t.w as f64 * sx,
                        height: t.h as f64 * sy,
                    },
                });
                s.root.addSublayer(&layer);
                layers.push(SendLayer(layer));
            }
            s.label.setHidden(true);
            if !STREAMING.swap(true, Ordering::Relaxed) {
                NSCursor::hide();
            }
            s.window.makeKeyAndOrderFront(None);
        })
    };
    DispatchQueue::main().exec_sync(make);
}

pub fn stop_stream() {
    on_main(|_| {
        for l in LAYERS.lock().unwrap().drain(..) {
            l.0.removeFromSuperlayer();
        }
        if STREAMING.swap(false, Ordering::Relaxed) {
            NSCursor::unhide();
        }
    });
}

/// Queues a frame for tile `t`. Returns false when the decoder failed and
/// needs a new keyframe.
#[allow(deprecated)]
pub fn enqueue(t: usize, sb: &CMSampleBuffer) -> bool {
    let layers = LAYERS.lock().unwrap();
    let Some(l) = layers.get(t) else { return true };
    unsafe {
        if l.0.status() == AVQueuedSampleBufferRenderingStatus::Failed
            || l.0.requiresFlushToResumeDecoding()
        {
            l.0.flush();
            return false;
        }
        l.0.enqueueSampleBuffer(sb);
    }
    true
}

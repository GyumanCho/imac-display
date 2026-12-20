//! Captures this iMac's keyboard/mouse in the receiver window and forwards
//! them to the MacBook.

use std::ptr::NonNull;

use block2::RcBlock;
use common::proto::{InputEvent, Message};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventType};

/// Control+Option+Command+Q quits the receiver (never forwarded).
fn is_quit(e: &NSEvent) -> bool {
    let need = NSEventModifierFlags::Control
        | NSEventModifierFlags::Option
        | NSEventModifierFlags::Command;
    e.r#type() == NSEventType::KeyDown && e.modifierFlags().contains(need) && e.keyCode() == 12
}

fn normalized(e: &NSEvent) -> (f32, f32) {
    let mtm = MainThreadMarker::new().expect("events arrive on the main thread");
    let p = e.locationInWindow();
    let Some(w) = e.window(mtm) else {
        return (0.0, 0.0);
    };
    let f = w.contentLayoutRect();
    let x = (p.x / f.size.width) as f32;
    let y = 1.0 - (p.y / f.size.height) as f32;
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}

fn translate(e: &NSEvent) -> Option<InputEvent> {
    use NSEventType as T;
    let ty = e.r#type();
    Some(match ty {
        T::MouseMoved | T::LeftMouseDragged | T::RightMouseDragged | T::OtherMouseDragged => {
            let (x, y) = normalized(e);
            InputEvent::MouseMove {
                x,
                y,
                buttons: NSEvent::pressedMouseButtons() as u8,
            }
        }
        T::LeftMouseDown
        | T::LeftMouseUp
        | T::RightMouseDown
        | T::RightMouseUp
        | T::OtherMouseDown
        | T::OtherMouseUp => {
            let (x, y) = normalized(e);
            let down = matches!(ty, T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown);
            let button = match ty {
                T::LeftMouseDown | T::LeftMouseUp => 0,
                T::RightMouseDown | T::RightMouseUp => 1,
                _ => e.buttonNumber().clamp(2, 255) as u8,
            };
            InputEvent::MouseButton {
                x,
                y,
                button,
                down,
                clicks: e.clickCount().clamp(1, 255) as u8,
            }
        }
        T::ScrollWheel => {
            let precise = e.hasPreciseScrollingDeltas();
            let k = if precise { 1.0 } else { 10.0 };
            InputEvent::Scroll {
                dx: (e.scrollingDeltaX() * k) as f32,
                dy: (e.scrollingDeltaY() * k) as f32,
                precise,
            }
        }
        T::KeyDown | T::KeyUp => InputEvent::Key {
            keycode: e.keyCode(),
            down: ty == T::KeyDown,
            flags: e.modifierFlags().bits() as u64,
        },
        T::FlagsChanged => InputEvent::Flags {
            flags: e.modifierFlags().bits() as u64,
        },
        _ => return None,
    })
}

/// Installs the local event monitor. Forwarded events are swallowed so the
/// receiver itself never reacts (no beeps, no shortcuts).
pub fn install() {
    let mask = NSEventMask::MouseMoved
        | NSEventMask::LeftMouseDown
        | NSEventMask::LeftMouseUp
        | NSEventMask::RightMouseDown
        | NSEventMask::RightMouseUp
        | NSEventMask::OtherMouseDown
        | NSEventMask::OtherMouseUp
        | NSEventMask::LeftMouseDragged
        | NSEventMask::RightMouseDragged
        | NSEventMask::OtherMouseDragged
        | NSEventMask::ScrollWheel
        | NSEventMask::KeyDown
        | NSEventMask::KeyUp
        | NSEventMask::FlagsChanged;
    let block = RcBlock::new(|e: NonNull<NSEvent>| -> *mut NSEvent {
        let ev = unsafe { e.as_ref() };
        if is_quit(ev) {
            std::process::exit(0);
        }
        if !super::ui::is_streaming() {
            return e.as_ptr();
        }
        if let Some(ie) = translate(ev) {
            super::send(&Message::Input(ie));
        }
        std::ptr::null_mut()
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    std::mem::forget(monitor); // lives for the whole app
}

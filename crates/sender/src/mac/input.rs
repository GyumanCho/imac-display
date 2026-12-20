//! Replays the iMac's keyboard and mouse on the MacBook with CGEvent.
//! Needs Accessibility permission (System Settings > Privacy & Security).

use common::proto::InputEvent;
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType,
    CGMouseButton, CGScrollEventUnit,
};

pub struct Injector {
    display_id: u32,
    last: CGPoint,
}

fn post(e: Option<objc2_core_foundation::CFRetained<CGEvent>>) {
    if let Some(e) = e {
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&e));
    }
}

impl Injector {
    pub fn new(display_id: u32) -> Self {
        Injector {
            display_id,
            last: CGPoint { x: 0.0, y: 0.0 },
        }
    }

    /// Normalized receiver coordinates -> global display coordinates (points).
    fn point(&mut self, x: f32, y: f32) -> CGPoint {
        let b = CGDisplayBounds(self.display_id);
        let p = CGPoint {
            x: b.origin.x + (x.clamp(0.0, 1.0) as f64) * (b.size.width - 1.0),
            y: b.origin.y + (y.clamp(0.0, 1.0) as f64) * (b.size.height - 1.0),
        };
        self.last = p;
        p
    }

    pub fn inject(&mut self, ev: InputEvent) {
        match ev {
            InputEvent::MouseMove { x, y, buttons } => {
                let p = self.point(x, y);
                let (ty, btn) = if buttons & 1 != 0 {
                    (CGEventType::LeftMouseDragged, CGMouseButton::Left)
                } else if buttons & 2 != 0 {
                    (CGEventType::RightMouseDragged, CGMouseButton::Right)
                } else if buttons & 4 != 0 {
                    (CGEventType::OtherMouseDragged, CGMouseButton::Center)
                } else {
                    (CGEventType::MouseMoved, CGMouseButton::Left)
                };
                post(CGEvent::new_mouse_event(None, ty, p, btn));
            }
            InputEvent::MouseButton {
                x,
                y,
                button,
                down,
                clicks,
            } => {
                let p = self.point(x, y);
                let (ty, btn) = match (button, down) {
                    (0, true) => (CGEventType::LeftMouseDown, CGMouseButton::Left),
                    (0, false) => (CGEventType::LeftMouseUp, CGMouseButton::Left),
                    (1, true) => (CGEventType::RightMouseDown, CGMouseButton::Right),
                    (1, false) => (CGEventType::RightMouseUp, CGMouseButton::Right),
                    (_, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center),
                    (_, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center),
                };
                let e = CGEvent::new_mouse_event(None, ty, p, btn);
                CGEvent::set_integer_value_field(
                    e.as_deref(),
                    CGEventField::MouseEventClickState,
                    clicks.max(1) as i64,
                );
                post(e);
            }
            InputEvent::Scroll { dx, dy, precise } => {
                let e = CGEvent::new_scroll_wheel_event2(
                    None,
                    CGScrollEventUnit::Pixel,
                    2,
                    dy as i32,
                    dx as i32,
                    0,
                );
                if precise {
                    CGEvent::set_integer_value_field(
                        e.as_deref(),
                        CGEventField::ScrollWheelEventIsContinuous,
                        1,
                    );
                }
                CGEvent::set_location(e.as_deref(), self.last);
                post(e);
            }
            InputEvent::Key {
                keycode,
                down,
                flags,
            } => {
                let e = CGEvent::new_keyboard_event(None, keycode, down);
                CGEvent::set_flags(e.as_deref(), CGEventFlags(flags));
                post(e);
            }
            InputEvent::Flags { flags } => {
                let e = CGEvent::new(None);
                CGEvent::set_type(e.as_deref(), CGEventType::FlagsChanged);
                CGEvent::set_flags(e.as_deref(), CGEventFlags(flags));
                post(e);
            }
        }
    }
}

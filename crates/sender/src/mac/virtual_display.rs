//! Virtual (extended) display through CoreGraphics' private `CGVirtualDisplay`
//! classes (macOS 11+, the same API Sidecar/AirPlay-to-Mac use). Personal use
//! only: these classes are not public API.

use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_foundation::{NSArray, NSString};

pub struct VirtualDisplay {
    // Keeping this object alive keeps the display attached.
    _display: Retained<AnyObject>,
    pub id: u32,
}

// The object is only touched from the thread that created it and on drop;
// CoreGraphics itself is thread-safe for this class.
unsafe impl Send for VirtualDisplay {}

fn class(name: &str) -> Result<&'static AnyClass, String> {
    AnyClass::get(&std::ffi::CString::new(name).unwrap())
        .ok_or_else(|| format!("{name} not found (needs macOS 11 or later)"))
}

/// Creates a display of `width x height` pixels. With `scale == 2` the
/// display runs as HiDPI ("Retina") at `width/2 x height/2` points.
pub fn create(
    name: &str,
    width: u32,
    height: u32,
    scale: u32,
    fps: u32,
    diag_inch: f64,
) -> Result<VirtualDisplay, String> {
    let desc_cls = class("CGVirtualDisplayDescriptor")?;
    let disp_cls = class("CGVirtualDisplay")?;
    let set_cls = class("CGVirtualDisplaySettings")?;
    let mode_cls = class("CGVirtualDisplayMode")?;

    // Physical size from the diagonal, so macOS picks sensible UI scaling.
    let diag_mm = diag_inch * 25.4;
    let aspect = width as f64 / height as f64;
    let h_mm = diag_mm / (1.0 + aspect * aspect).sqrt();
    let size_mm = CGSize {
        width: h_mm * aspect,
        height: h_mm,
    };

    unsafe {
        let desc: Retained<AnyObject> = msg_send![desc_cls, new];
        let queue = dispatch2::DispatchQueue::new("idisplay.virtual-display", None);
        let queue_ptr = &*queue as *const dispatch2::DispatchQueue as *const AnyObject;
        let _: () = msg_send![&*desc, setQueue: queue_ptr];
        std::mem::forget(queue); // the display keeps using it for its whole life
        let ns_name = NSString::from_str(name);
        let _: () = msg_send![&*desc, setName: &*ns_name];
        let _: () = msg_send![&*desc, setMaxPixelsWide: width];
        let _: () = msg_send![&*desc, setMaxPixelsHigh: height];
        let _: () = msg_send![&*desc, setSizeInMillimeters: size_mm];
        let _: () = msg_send![&*desc, setVendorID: 0x1234u32];
        let _: () = msg_send![&*desc, setProductID: 0x5A01u32 + width];
        let _: () = msg_send![&*desc, setSerialNum: 0x0001u32];
        // sRGB-ish primaries
        let _: () = msg_send![&*desc, setWhitePoint: CGPoint { x: 0.3125, y: 0.3291 }];
        let _: () = msg_send![&*desc, setRedPrimary: CGPoint { x: 0.6797, y: 0.3203 }];
        let _: () = msg_send![&*desc, setGreenPrimary: CGPoint { x: 0.2559, y: 0.6983 }];
        let _: () = msg_send![&*desc, setBluePrimary: CGPoint { x: 0.1494, y: 0.0557 }];

        let alloc: Allocated<AnyObject> = msg_send![disp_cls, alloc];
        let display: Option<Retained<AnyObject>> = msg_send![alloc, initWithDescriptor: &*desc];
        let display = display.ok_or("CGVirtualDisplay initWithDescriptor failed")?;

        let scale = scale.max(1);
        let alloc: Allocated<AnyObject> = msg_send![mode_cls, alloc];
        let mode: Retained<AnyObject> = msg_send![
            alloc,
            initWithWidth: (width / scale) as usize,
            height: (height / scale) as usize,
            refreshRate: fps as f64
        ];
        let settings: Retained<AnyObject> = msg_send![set_cls, new];
        let _: () = msg_send![&*settings, setHiDPI: (scale > 1) as u32];
        let modes = NSArray::from_retained_slice(&[mode]);
        let _: () = msg_send![&*settings, setModes: &*modes];
        let ok: Bool = msg_send![&*display, applySettings: &*settings];
        if !ok.as_bool() {
            return Err("CGVirtualDisplay applySettings failed".into());
        }
        let id: u32 = msg_send![&*display, displayID];
        if id == 0 {
            return Err("virtual display has no display ID".into());
        }
        Ok(VirtualDisplay {
            _display: display,
            id,
        })
    }
}

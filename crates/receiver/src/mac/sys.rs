//! Small system helpers: model id, local addresses, display-sleep assertion,
//! and raw CoreFoundation calls for sample attachments.

use std::ffi::{c_void, CStr};

pub fn hw_model() -> String {
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    let r = unsafe {
        libc::sysctlbyname(
            c"hw.model".as_ptr(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 {
        return "unknown".into();
    }
    CStr::from_bytes_until_nul(&buf)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// IPv4 addresses of active interfaces except loopback, e.g. `bridge0 169.254.12.3`.
pub fn local_addresses() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut ifa: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifa) != 0 {
            return out;
        }
        let mut p = ifa;
        while !p.is_null() {
            let a = &*p;
            if !a.ifa_addr.is_null() && (*a.ifa_addr).sa_family as i32 == libc::AF_INET {
                let sin = &*(a.ifa_addr as *const libc::sockaddr_in);
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                if !ip.is_loopback() {
                    let name = CStr::from_ptr(a.ifa_name).to_string_lossy();
                    out.push(format!("{ip}  ({name})"));
                }
            }
            p = a.ifa_next;
        }
        libc::freeifaddrs(ifa);
    }
    out
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: *const c_void,
        level: u32,
        name: *const c_void,
        id: *mut u32,
    ) -> i32;
}

/// Keeps the iMac's panel awake while the app runs.
pub fn prevent_display_sleep() {
    use objc2_core_foundation::CFString;
    let ty = CFString::from_static_str("PreventUserIdleDisplaySleep");
    let name = CFString::from_static_str("iMac extended display");
    let mut id = 0u32;
    unsafe {
        IOPMAssertionCreateWithName(
            &*ty as *const CFString as *const c_void,
            255,
            &*name as *const CFString as *const c_void,
            &mut id,
        );
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFDictionarySetValue(dict: *const c_void, key: *const c_void, value: *const c_void);
}

/// Sets `key = value` in the first (mutable) attachment dictionary.
pub unsafe fn set_first_attachment(array: *const c_void, key: *const c_void, value: *const c_void) {
    if !array.is_null() && CFArrayGetCount(array) > 0 {
        let dict = CFArrayGetValueAtIndex(array, 0);
        if !dict.is_null() {
            CFDictionarySetValue(dict, key, value);
        }
    }
}

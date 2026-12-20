//! A few raw CoreFoundation calls used on attachment dictionaries,
//! where the typed bindings would only add casts.

use std::ffi::c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFArrayGetCount(array: *const c_void) -> isize;
    pub fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    pub fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    pub fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
}

pub const K_CF_NUMBER_SINT64_TYPE: isize = 4;

/// Value of `key` in the first attachment dictionary of a sample buffer's
/// attachment array, or null.
pub unsafe fn first_attachment_value(array: *const c_void, key: *const c_void) -> *const c_void {
    if array.is_null() || CFArrayGetCount(array) < 1 {
        return std::ptr::null();
    }
    let dict = CFArrayGetValueAtIndex(array, 0);
    if dict.is_null() {
        return std::ptr::null();
    }
    CFDictionaryGetValue(dict, key)
}

pub unsafe fn number_i64(num: *const c_void) -> Option<i64> {
    if num.is_null() {
        return None;
    }
    let mut v: i64 = 0;
    (CFNumberGetValue(
        num,
        K_CF_NUMBER_SINT64_TYPE,
        &mut v as *mut i64 as *mut c_void,
    ) != 0)
        .then_some(v)
}

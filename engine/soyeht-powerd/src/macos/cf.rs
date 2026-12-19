//! The little of CoreFoundation the helper needs: owned objects and strings.

use std::ffi::{CString, c_char, c_void};

pub type Object = *const c_void;

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub static kCFBooleanTrue: Object;
    pub static kCFBooleanFalse: Object;
    pub fn CFRelease(object: Object);
    pub fn CFGetTypeID(object: Object) -> usize;
    pub fn CFBooleanGetTypeID() -> usize;
    pub fn CFNumberGetTypeID() -> usize;
    pub fn CFBooleanGetValue(boolean: Object) -> u8;
    pub fn CFNumberGetValue(number: Object, kind: isize, value: *mut c_void) -> u8;
    pub fn CFDictionaryGetValue(dictionary: Object, key: Object) -> Object;
    pub fn CFStringCreateWithCString(
        allocator: Object,
        text: *const c_char,
        encoding: u32,
    ) -> Object;
    pub fn CFStringGetCString(
        string: Object,
        buffer: *mut c_char,
        size: isize,
        encoding: u32,
    ) -> u8;
}

/// An object this code created (a `Create` or `Copy` call), released when it goes out of scope.
pub struct Owned(pub Object);

impl Owned {
    /// Takes a result of a `Create` or `Copy` function; a null result is `None`.
    pub fn new(object: Object) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    pub fn string(text: &str) -> Option<Self> {
        // ignored: text with a NUL byte is no name of anything; the caller gets none
        let text = CString::new(text).ok()?;
        // SAFETY: `text` is a NUL-terminated C string that lives through the call, the allocator
        // is the default one (null) and the encoding is a constant of CoreFoundation.
        Self::new(unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) })
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the object came from a `Create` or `Copy` function, which this owns once.
        unsafe { CFRelease(self.0) };
    }
}

/// The text of a CoreFoundation string, when it is UTF-8 and fits.
pub fn text_of(string: Object) -> Option<String> {
    let mut buffer = [0 as c_char; 256];
    // SAFETY: `string` is a live string, and the buffer is as long as the size says.
    let ok = unsafe { CFStringGetCString(string, buffer.as_mut_ptr(), 256, UTF8) };
    if ok == 0 {
        return None;
    }
    // SAFETY: on success the buffer holds a NUL-terminated string.
    let text = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) };
    // ignored: a string that is not UTF-8 is not a team identifier; the caller gets none
    text.to_str().ok().map(str::to_owned)
}

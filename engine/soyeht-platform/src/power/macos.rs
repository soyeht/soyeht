//! An IOKit power assertion of the type `PreventUserIdleSystemSleep`: the system does not idle
//! sleep, the display may still dim and turn off. The header of IOKit says the system may still
//! sleep "for lid close, Apple menu, low battery, or other sleep reasons", and nothing here asks
//! for more: a power assertion that holds a laptop awake with its lid closed is not offered
//! without administrator rights.
//!
//! The assertion ends with the process, whatever ends it.

use super::Error;
use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
};

type CfString = *const c_void;

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;
/// `kIOPMAssertionLevelOn`.
const LEVEL_ON: u32 = 255;
/// `kIOPMAssertPreventUserIdleSystemSleep`.
const ASSERTION_TYPE: &str = "PreventUserIdleSystemSleep";
/// What the assertion is called when the reason cannot be a C string.
const FALLBACK_NAME: &str = "Soyeht keeps this computer awake for agents";

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> CfString;
    fn CFRelease(object: *const c_void);
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CfString,
        level: u32,
        name: CfString,
        assertion_id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> *const c_void;
    fn IOPSCopyPowerSourcesList(info: *const c_void) -> *const c_void;
    fn IOPSGetPowerSourceDescription(info: *const c_void, source: *const c_void) -> *const c_void;
}

/// `kCFNumberSInt32Type`.
const SINT32: isize = 3;

/// A CoreFoundation string that is released when it goes out of scope.
struct Text(CfString);

impl Text {
    fn new(text: &str) -> Option<Self> {
        // ignored: text with no NUL left is always a C string, so only an impossible error is lost
        let text = CString::new(text.replace('\0', "")).ok()?;
        // SAFETY: `text` is a NUL-terminated C string that lives through the call, the allocator
        // is the default one (null) and the encoding is a constant of CoreFoundation.
        let string = unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) };
        (!string.is_null()).then_some(Self(string))
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        // SAFETY: the string was created by `CFStringCreateWithCString`, which this owns once.
        unsafe { CFRelease(self.0) };
    }
}

#[derive(Debug)]
pub(super) struct Hold {
    id: u32,
}

pub(super) fn acquire(reason: &str, _home: &Path) -> Result<(Hold, bool), Error> {
    let kind = Text::new(ASSERTION_TYPE).ok_or(Error::Io)?;
    let name = Text::new(reason)
        .or_else(|| Text::new(FALLBACK_NAME))
        .ok_or(Error::Io)?;
    let mut id = 0u32;
    // SAFETY: both strings are live CoreFoundation strings for the call and `id` is a place for
    // one `u32`, which the call fills in on success.
    let status = unsafe { IOPMAssertionCreateWithName(kind.0, LEVEL_ON, name.0, &raw mut id) };
    if status == 0 {
        Ok((Hold { id }, false))
    } else {
        Err(Error::Refused)
    }
}

/// An object that was created, not borrowed, and is released when it goes out of scope.
struct Owned(*const c_void);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the object came from a `Copy` function of IOKit, which this owns once.
        unsafe { CFRelease(self.0) };
    }
}

/// A number of a power source's description, such as `Current Capacity`.
fn number(description: *const c_void, key: &str) -> Option<i32> {
    let key = Text::new(key)?;
    // SAFETY: `description` is a live dictionary and `key` a live string.
    let value = unsafe { CFDictionaryGetValue(description, key.0) };
    if value.is_null() {
        return None;
    }
    let mut out = 0i32;
    // SAFETY: `value` is a `CFNumber` of the dictionary and `out` holds the 32 bits asked for.
    let ok = unsafe { CFNumberGetValue(value, SINT32, (&raw mut out).cast()) };
    (ok != 0).then_some(out)
}

/// Whether the description's `key` is the string `expected`.
fn says(description: *const c_void, key: &str, expected: &str) -> bool {
    let (Some(key), Some(expected)) = (Text::new(key), Text::new(expected)) else {
        return false;
    };
    // SAFETY: as in `number`; the value is compared and not kept.
    let value = unsafe { CFDictionaryGetValue(description, key.0) };
    // SAFETY: both are live CoreFoundation objects, or the value is null, which is checked.
    !value.is_null() && unsafe { CFEqual(value, expected.0) } != 0
}

/// The charge as a percent of `max`, from the capacity numbers of a description.
pub(super) fn percent_of(current: i32, max: i32) -> Option<u8> {
    (max > 0 && current >= 0).then(|| {
        u8::try_from((i64::from(current) * 100 + i64::from(max) / 2) / i64::from(max))
            .map_or(100, |p| p.min(100))
    })
}

pub(super) fn recover(_home: &Path) {}

/// What the internal battery says about itself, or none on a computer without one.
fn internal_battery() -> Option<super::Source> {
    // SAFETY: the call takes nothing and returns a new object, or null.
    let info = unsafe { IOPSCopyPowerSourcesInfo() };
    if info.is_null() {
        return None;
    }
    let info = Owned(info);
    // SAFETY: `info` is the blob just made.
    let list = unsafe { IOPSCopyPowerSourcesList(info.0) };
    if list.is_null() {
        return None;
    }
    let list = Owned(list);
    // SAFETY: `list` is a live array.
    let count = unsafe { CFArrayGetCount(list.0) };
    for index in 0..count {
        // SAFETY: `index` is below the count of the array, and the element lives as long as it.
        let item = unsafe { CFArrayGetValueAtIndex(list.0, index) };
        // SAFETY: `item` belongs to the blob; the description it returns is borrowed from it.
        let description = unsafe { IOPSGetPowerSourceDescription(info.0, item) };
        if description.is_null() || !says(description, "Type", "InternalBattery") {
            continue;
        }
        return Some(super::Source {
            on_battery: says(description, "Power Source State", "Battery Power"),
            percent: number(description, "Current Capacity")
                .zip(number(description, "Max Capacity"))
                .and_then(|(current, max)| percent_of(current, max)),
        });
    }
    None
}

pub(super) fn source() -> super::Source {
    internal_battery().unwrap_or(super::Source::MAINS)
}

/// Whether this computer has an internal battery, which is what a lid means here.
pub(super) fn is_laptop() -> bool {
    internal_battery().is_some()
}

impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: `id` names an assertion this process created and releases once.
        let status = unsafe { IOPMAssertionRelease(self.id) };
        if status != 0 {
            crate::log::event(
                "platform.power_release_failed",
                &[("status", &status.to_string())],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::keep_awake;
    use std::process::Command;

    fn assertions() -> String {
        let output = Command::new("pmset")
            .args(["-g", "assertions"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn the_system_lists_the_assertion_while_it_is_held_and_not_after() {
        let reason = format!("Soyeht platform test {}", std::process::id());
        let hold = keep_awake(&reason, std::path::Path::new(".")).unwrap();
        assert_eq!(hold.lid(), super::super::Lid::Uncovered);
        let held = assertions();
        let ours = held.lines().find(|line| line.contains(&reason)).unwrap();
        assert!(ours.contains("PreventUserIdleSystemSleep"), "{ours}");
        drop(hold);
        assert!(!assertions().contains(&reason));
    }

    #[test]
    fn the_charge_is_a_rounded_percent_of_the_maximum() {
        assert_eq!(super::percent_of(50, 100), Some(50));
        assert_eq!(super::percent_of(4000, 6000), Some(67));
        assert_eq!(super::percent_of(7000, 6000), Some(100));
        assert_eq!(super::percent_of(1, 0), None);
    }

    #[test]
    fn the_power_source_is_read() {
        // Whatever this computer is, the reading is one the policy can use.
        let source = super::super::source();
        assert!(source.percent.is_none_or(|percent| percent <= 100));
        assert!(!source.on_battery || source.percent.is_some());
    }

    #[test]
    fn a_reason_with_a_nul_still_makes_an_assertion() {
        assert!(keep_awake("a\0b", std::path::Path::new(".")).is_ok());
    }
}

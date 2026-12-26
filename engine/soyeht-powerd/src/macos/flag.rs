//! The sleep-disabled flag, and the two readings the helper acts on besides the battery.
//!
//! The flag is the setting `pmset disablesleep` writes: the key `SleepDisabled` of the system power
//! settings, set with `IOPMSetSystemPowerSetting`, which the system allows only to root.

use super::cf::{
    CFBooleanGetTypeID, CFBooleanGetValue, CFDictionaryGetValue, CFGetTypeID, CFNumberGetTypeID,
    CFNumberGetValue, Object, Owned, kCFBooleanFalse, kCFBooleanTrue,
};
use crate::controller::Flag;
use std::{
    ffi::{c_char, c_void},
    io,
    sync::OnceLock,
};

/// `kIOPMSleepDisabledKey`.
const SLEEP_DISABLED: &str = "SleepDisabled";
/// `kCFNumberSInt32Type`.
const SINT32: isize = 3;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMSetSystemPowerSetting(key: Object, value: Object) -> i32;
    fn IOPMCopySystemPowerSettings() -> Object;
}

unsafe extern "C" {
    fn notify_register_check(name: *const c_char, token: *mut i32) -> u32;
    fn notify_get_state(token: i32, state: *mut u64) -> u32;
}

pub struct SystemFlag;

impl Flag for SystemFlag {
    fn is_on(&mut self) -> io::Result<bool> {
        // SAFETY: the call takes nothing and returns a new dictionary, or null.
        let settings = Owned::new(unsafe { IOPMCopySystemPowerSettings() })
            .ok_or_else(|| io::Error::other("no power settings"))?;
        let key = Owned::string(SLEEP_DISABLED).ok_or_else(|| io::Error::other("key"))?;
        // SAFETY: both are live objects; the value is borrowed from the dictionary.
        let value = unsafe { CFDictionaryGetValue(settings.0, key.0) };
        if value.is_null() {
            // The key is absent while the flag was never turned on.
            return Ok(false);
        }
        // SAFETY: `value` is a live CoreFoundation object.
        if unsafe { CFGetTypeID(value) == CFBooleanGetTypeID() } {
            // SAFETY: it is a `CFBoolean`.
            return Ok(unsafe { CFBooleanGetValue(value) } != 0);
        }
        // SAFETY: `value` is a live CoreFoundation object.
        if unsafe { CFGetTypeID(value) != CFNumberGetTypeID() } {
            return Err(io::Error::other(
                "the flag is neither a boolean nor a number",
            ));
        }
        let mut number = 0i32;
        // SAFETY: `value` was checked to be a `CFNumber` and `number` holds the 32 bits asked for.
        let ok = unsafe { CFNumberGetValue(value, SINT32, (&raw mut number).cast::<c_void>()) };
        if ok == 0 {
            return Err(io::Error::other("the flag is not a number"));
        }
        Ok(number != 0)
    }

    fn set(&mut self, on: bool) -> io::Result<()> {
        let key = Owned::string(SLEEP_DISABLED).ok_or_else(|| io::Error::other("key"))?;
        // SAFETY: the booleans are constants of CoreFoundation and the key is a live string.
        let status = unsafe {
            IOPMSetSystemPowerSetting(key.0, if on { kCFBooleanTrue } else { kCFBooleanFalse })
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::other("the system refused the flag"))
        }
    }
}

/// `kOSThermalPressureLevelHeavy`: the system's own "serious", which is `NSProcessInfo`'s
/// serious thermal state.
const THERMAL_SERIOUS: u64 = 2;

/// The registration for the thermal level, made once: every registration is a token of the
/// process, and the heat is read every few seconds.
fn thermal_token() -> Option<i32> {
    static TOKEN: OnceLock<Option<i32>> = OnceLock::new();
    *TOKEN.get_or_init(|| {
        let mut token = 0i32;
        // SAFETY: the name is a NUL-terminated string and `token` is a place for one integer.
        let status = unsafe {
            notify_register_check(
                c"com.apple.system.thermalpressurelevel".as_ptr(),
                &raw mut token,
            )
        };
        (status == 0).then_some(token)
    })
}

/// Whether the system reports serious heat or worse. A system that does not say is not hot.
pub fn thermal_serious() -> bool {
    let Some(token) = thermal_token() else {
        return false;
    };
    let mut level = 0u64;
    // SAFETY: `token` was registered and `level` is a place for one 64-bit value.
    let status = unsafe { notify_get_state(token, &raw mut level) };
    status == 0 && level >= THERMAL_SERIOUS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_and_the_heat_can_be_read_without_root() {
        // Whatever this computer's state is, reading it works and never changes it.
        assert!(SystemFlag.is_on().is_ok());
        let _ = thermal_serious();
    }
}

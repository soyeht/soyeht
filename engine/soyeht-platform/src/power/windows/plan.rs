//! The power plan through `powrprof`: the lid action of the plan in use, for mains power and for
//! the battery. Changing the plan in use is a thing an ordinary user may do: it needs no
//! elevation.

use super::super::lid::{self, Guid, Plan, Reading, Side};
use std::ptr;
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LocalFree},
        System::Power::{
            PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex,
            PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex,
        },
        System::Registry::HKEY,
    },
    core::GUID,
};

/// `GUID_BUTTONS_SUBGROUP`: the power buttons and the lid.
const BUTTONS: GUID = GUID {
    data1: 0x4f97_1e89,
    data2: 0xeebd,
    data3: 0x4455,
    data4: [0xa8, 0xde, 0x9e, 0x59, 0x04, 0x0e, 0x73, 0x47],
};
/// `GUID_LIDCLOSE_ACTION`.
const LID_ACTION: GUID = GUID {
    data1: 0x5ca8_3367,
    data2: 0x6e45,
    data3: 0x459f,
    data4: [0xa2, 0x7b, 0x47, 0x6b, 0x1d, 0x01, 0xc9, 0x36],
};

/// The current user's root key of the power settings: a null key.
const ROOT: HKEY = ptr::null_mut();

fn guid((first, second, third, rest): Guid) -> GUID {
    GUID {
        data1: first,
        data2: second,
        data3: third,
        data4: rest,
    }
}

/// The plan of this computer, as the system has it.
pub(in super::super) struct System;

impl Plan for System {
    fn active(&mut self) -> Option<String> {
        let mut found: *mut GUID = ptr::null_mut();
        // SAFETY: `found` is a place for the pointer the call allocates; a null root key means the
        // current user's.
        let status = unsafe { PowerGetActiveScheme(ROOT, &raw mut found) };
        if status != ERROR_SUCCESS || found.is_null() {
            return None;
        }
        // SAFETY: the call filled `found` with a GUID it allocated with `LocalAlloc`.
        let parts = unsafe {
            (
                (*found).data1,
                (*found).data2,
                (*found).data3,
                (*found).data4,
            )
        };
        // SAFETY: `found` is the allocation the call made, freed once.
        unsafe { LocalFree(found.cast()) };
        Some(lid::format_guid(parts))
    }

    fn read(&mut self, scheme: &str, side: Side) -> Reading {
        let Some(scheme) = lid::parse_guid(scheme).map(guid) else {
            return Reading::NotFound;
        };
        let mut value = 0u32;
        // SAFETY: the GUIDs are live for the call and `value` is a place for one `u32`.
        let status = unsafe {
            match side {
                Side::Ac => {
                    PowerReadACValueIndex(ROOT, &scheme, &BUTTONS, &LID_ACTION, &raw mut value)
                }
                Side::Dc => {
                    PowerReadDCValueIndex(ROOT, &scheme, &BUTTONS, &LID_ACTION, &raw mut value)
                }
            }
        };
        match status {
            ERROR_SUCCESS => Reading::Value(value),
            ERROR_FILE_NOT_FOUND => Reading::NotFound,
            _ => Reading::Failed,
        }
    }

    fn write(&mut self, scheme: &str, side: Side, value: u32) -> bool {
        let Some(scheme) = lid::parse_guid(scheme).map(guid) else {
            return false;
        };
        // SAFETY: the GUIDs are live for the call.
        let status = unsafe {
            match side {
                Side::Ac => PowerWriteACValueIndex(ROOT, &scheme, &BUTTONS, &LID_ACTION, value),
                Side::Dc => PowerWriteDCValueIndex(ROOT, &scheme, &BUTTONS, &LID_ACTION, value),
            }
        };
        status == ERROR_SUCCESS
    }

    fn apply(&mut self, scheme: &str) {
        let Some(scheme) = lid::parse_guid(scheme).map(guid) else {
            return;
        };
        // SAFETY: the GUID is live for the call.
        let status = unsafe { PowerSetActiveScheme(ROOT, &scheme) };
        if status != ERROR_SUCCESS {
            crate::log::event(
                "platform.power_lid_apply_failed",
                &[("status", &status.to_string())],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan that is not there reads as not found, which is what lets a record of a deleted plan
    /// be settled.
    #[test]
    fn a_plan_that_does_not_exist_reads_as_not_found() {
        let gone = "{00000000-1111-2222-3333-444444444444}";
        assert_eq!(System.read(gone, Side::Ac), Reading::NotFound);
        assert_eq!(System.read(gone, Side::Dc), Reading::NotFound);
        assert_eq!(System.read("not a guid", Side::Ac), Reading::NotFound);
    }
}

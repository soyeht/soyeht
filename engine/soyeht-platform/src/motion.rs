//! Whether the person asked the system for less motion.

/// `Some(true)` when Windows' "Animation effects" setting is off, `Some(false)` when it is on, and
/// `None` when it cannot be read.
#[cfg(windows)]
pub fn reduced() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animations: i32 = 1;
    // SAFETY: this action writes one BOOL at the pointer it is given, which outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::addr_of_mut!(animations).cast(),
            0,
        )
    };
    (read != 0).then_some(animations == 0)
}

/// Other systems have no such setting a call of the system answers: always `None`. Linux keeps it
/// in the desktop portal, which the window asks itself.
#[cfg(not(windows))]
pub fn reduced() -> Option<bool> {
    None
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn a_system_with_no_such_call_answers_nothing() {
        assert_eq!(super::reduced(), None);
    }
}

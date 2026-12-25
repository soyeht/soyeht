//! The code signature of the peer, through the Security framework (ADR 0193, "Who may ask").
//!
//! The peer is named by its audit token, never by a process id, so a process that took a recycled
//! id is not mistaken for the engine. The requirement is built from the helper's own team (the
//! app signs the helper and the engine with one identity) and the engine's identifier.

use super::cf::{CFDictionaryGetValue, Object, Owned};
use std::ffi::c_void;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributeAudit: Object;
    static kSecCodeInfoTeamIdentifier: Object;
    fn SecCodeCopySelf(flags: u32, code: *mut Object) -> i32;
    fn SecCodeCopyStaticCode(code: Object, flags: u32, static_code: *mut Object) -> i32;
    fn SecCodeCopySigningInformation(code: Object, flags: u32, information: *mut Object) -> i32;
    fn SecCodeCopyGuestWithAttributes(
        host: Object,
        attributes: Object,
        flags: u32,
        guest: *mut Object,
    ) -> i32;
    fn SecRequirementCreateWithString(text: Object, flags: u32, requirement: *mut Object) -> i32;
    fn SecCodeCheckValidity(code: Object, flags: u32, requirement: Object) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: Object,
        keys: *const Object,
        values: *const Object,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Object;
    fn CFDataCreate(allocator: Object, bytes: *const u8, length: isize) -> Object;
}

/// `kSecCSSigningInformation`.
const SIGNING_INFORMATION: u32 = 1 << 1;

/// The Team ID this program was signed with, or none when it is unsigned or ad-hoc signed.
pub fn own_team() -> Option<String> {
    let mut code: Object = std::ptr::null();
    // SAFETY: `code` is a place for one reference, filled in on success.
    if unsafe { SecCodeCopySelf(0, &raw mut code) } != 0 {
        return None;
    }
    let code = Owned::new(code)?;
    let mut static_code: Object = std::ptr::null();
    // SAFETY: `code` is a live code object and the place is for one reference.
    if unsafe { SecCodeCopyStaticCode(code.0, 0, &raw mut static_code) } != 0 {
        return None;
    }
    let static_code = Owned::new(static_code)?;
    let mut information: Object = std::ptr::null();
    // SAFETY: `static_code` is live and the place is for one dictionary.
    if unsafe {
        SecCodeCopySigningInformation(static_code.0, SIGNING_INFORMATION, &raw mut information)
    } != 0
    {
        return None;
    }
    let information = Owned::new(information)?;
    // SAFETY: the dictionary and the key are live; the value is borrowed from the dictionary.
    let team = unsafe { CFDictionaryGetValue(information.0, kSecCodeInfoTeamIdentifier) };
    (!team.is_null())
        .then(|| super::cf::text_of(team))
        .flatten()
}

/// A code requirement a peer's code must meet.
pub struct Requirement(Owned);

// SAFETY: a `SecRequirementRef` is an immutable CoreFoundation object, which the Security
// framework documents as usable from any thread.
unsafe impl Send for Requirement {}
// SAFETY: as above: it is only read.
unsafe impl Sync for Requirement {}

impl Requirement {
    /// Compiles `text`, or none when it is not a requirement.
    pub fn new(text: &str) -> Option<Self> {
        let text = Owned::string(text)?;
        let mut requirement: Object = std::ptr::null();
        // SAFETY: `text` is a live string and the place is for one reference.
        let status = unsafe { SecRequirementCreateWithString(text.0, 0, &raw mut requirement) };
        (status == 0).then(|| Owned::new(requirement).map(Self))?
    }

    /// Whether the running process named by `token` is validly signed and meets the requirement.
    pub fn met_by(&self, token: &[u32; 8]) -> bool {
        // SAFETY: the pointer and length are the 32 bytes of `token`, which CFData copies.
        let Some(data) =
            Owned::new(unsafe { CFDataCreate(std::ptr::null(), token.as_ptr().cast::<u8>(), 32) })
        else {
            return false;
        };
        // SAFETY: the key is a constant of the Security framework; the data is live.
        let keys = [unsafe { kSecGuestAttributeAudit }];
        let values = [data.0];
        // SAFETY: one key and one value, both live, with the standard callbacks that retain them.
        let Some(attributes) = Owned::new(unsafe {
            CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
        }) else {
            return false;
        };
        let mut guest: Object = std::ptr::null();
        // SAFETY: a null host is the system; the attributes are live and the place is for one reference.
        let status = unsafe {
            SecCodeCopyGuestWithAttributes(std::ptr::null(), attributes.0, 0, &raw mut guest)
        };
        if status != 0 {
            return false;
        }
        let Some(guest) = Owned::new(guest) else {
            return false;
        };
        // SAFETY: both are live objects.
        unsafe { SecCodeCheckValidity(guest.0, 0, (self.0).0) == 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::peer::peer_token;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_requirement_that_is_not_one_is_refused() {
        assert!(Requirement::new("identifier \"unclosed").is_none());
        assert!(Requirement::new("anchor apple generic and identifier \"x\"").is_some());
    }

    #[test]
    fn this_process_is_not_signed_by_apple_so_the_requirement_is_not_met() {
        // A test program is at most ad-hoc signed: it never meets an anchor of Apple's.
        let requirement = Requirement::new("anchor apple generic").unwrap();
        let (one, _two) = UnixStream::pair().unwrap();
        assert!(!requirement.met_by(&peer_token(&one).unwrap()));
    }

    #[test]
    fn a_token_of_no_process_meets_nothing() {
        let requirement = Requirement::new("anchor apple generic").unwrap();
        assert!(!requirement.met_by(&[0; 8]));
    }

    #[test]
    fn an_unsigned_test_program_has_no_team() {
        assert_eq!(own_team(), None);
    }
}

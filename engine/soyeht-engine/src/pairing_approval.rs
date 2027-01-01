//! How the person approves a pairing on each system (ADR 0164).
//!
//! The rule is chosen by the platform and never by a failed attestation: macOS keeps the signed
//! app's alone, Linux asks the person to type the code the new device shows, and Windows refuses
//! until its app proves itself. In the `PersonsCode` mode the engine makes a six-digit code when a
//! device proves its pairing request, keeps it in memory only, and approves the request only
//! when the person types it at the computer.
//!
//! The code lives only here: it is never a field of a pending request (which the store keeps),
//! of a receipt, of a log line or of an event, and it has no `Debug`, `Serialize` or `Clone`.

use crate::{
    errors::{self, Result},
    pairing_peers::Identity,
    streak::Streak,
};
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{DefaultIgnorableCodePoint, GeneralCategory},
};
use soyeht_protocol::{approval_code, limits};
use std::collections::BTreeMap;
use zeroize::Zeroize;

/// Wrong codes a request tolerates; the last one denies it.
const WRONG_CODES_ALLOWED: u8 = 3;
/// Pairing windows one local connection keeps open; a new one closes its oldest.
const WINDOWS_PER_CONNECTION: usize = 4;

/// Who may approve a pairing on this system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    /// The signed Soyeht app, which the engine attests (macOS).
    SignedApp,
    /// The person at the computer, with the code the new device shows (Linux).
    PersonsCode,
    /// Nobody, until the app can prove itself (Windows).
    Refused,
}

impl Approval {
    /// The rule of the system this engine runs on.
    pub fn for_this_system() -> Self {
        Self::for_system(std::env::consts::OS)
    }

    /// The person's code is Linux's only together with the peer rules of `pairing_peers` and
    /// `pairing_gate`, which serve `pair.begin` and `pair.prove` to another node of the tailnet
    /// and to nothing on this computer (ADR 0164).
    fn for_system(os: &str) -> Self {
        match os {
            "macos" => Self::SignedApp,
            "linux" => Self::PersonsCode,
            _ => Self::Refused,
        }
    }

    /// Whether a local connection that is the human at the computer may start a window, decide a
    /// request and revoke another device. `signed_ui` is whether the engine attested the
    /// connection as the app.
    pub(crate) fn admits_local_human(self, signed_ui: bool) -> bool {
        match self {
            Self::PersonsCode => true,
            Self::SignedApp | Self::Refused => signed_ui,
        }
    }

    /// Whether this engine asks for the code (and so offers the `pairing-code` capability).
    pub fn asks_for_code(self) -> bool {
        self == Self::PersonsCode
    }
}

/// The six digits of one request. No `Debug`, `Serialize` or `Clone`: nothing can print, store or
/// copy it by accident, and its memory is cleared when it is dropped.
pub(crate) struct ApprovalCode([u8; approval_code::DIGITS]);

impl ApprovalCode {
    fn generate() -> Result<Self> {
        Self::from_random(|| {
            let mut bytes = [0u8; 4];
            getrandom::fill(&mut bytes).map_err(|_| errors::Error::RandomUnavailable)?;
            Ok(u32::from_le_bytes(bytes))
        })
    }

    /// Uniform digits from `next` by rejection: a draw in the last, partial run of the range is
    /// thrown away, so no digit is likelier than another.
    fn from_random(mut next: impl FnMut() -> Result<u32>) -> Result<Self> {
        const SPAN: u32 = 10u32.pow(approval_code::DIGITS as u32);
        const LIMIT: u32 = u32::MAX / SPAN * SPAN;
        loop {
            let mut draw = next()?;
            if draw >= LIMIT {
                continue;
            }
            draw %= SPAN;
            let mut digits = [b'0'; approval_code::DIGITS];
            for slot in digits.iter_mut().rev() {
                *slot = b'0' + (draw % 10) as u8;
                draw /= 10;
            }
            return Ok(Self(digits));
        }
    }

    /// Whether `typed` is this code, in time that does not depend on where they differ.
    fn matches(&self, typed: &[u8; approval_code::DIGITS]) -> bool {
        self.0
            .iter()
            .zip(typed)
            .fold(0u8, |difference, (own, other)| difference | (own ^ other))
            == 0
    }

    /// The digits, for the one answer that carries them: the new device's.
    fn reveal(&self) -> String {
        self.0.iter().map(|digit| char::from(*digit)).collect()
    }
}

impl Drop for ApprovalCode {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

struct Entry {
    code: ApprovalCode,
    wrong: u8,
    deadline: i64,
}

/// What the person's typing did to a request's code.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The code was right and is spent.
    Right,
    /// Nothing was typed.
    Missing,
    /// What was typed is not six ASCII digits, so it can never be right. It costs no try: counting
    /// it adds no security and three typos would deny the person.
    Malformed,
    /// The code is wrong; `left` tries remain.
    Wrong { left: u8 },
    /// The last try was wrong: the code is gone and the request is to be denied.
    Exhausted,
    /// The engine holds no live code for the request (it restarted, or the code expired).
    NoCode,
}

/// The live codes by request id, in memory only.
#[derive(Default)]
pub(crate) struct Codes(BTreeMap<String, Entry>);

impl Codes {
    /// The code of `request`, made now when it has none that is live, as the digits to send to the
    /// device that proved it.
    pub(crate) fn issue(&mut self, request: &str, deadline: i64, now: i64) -> Result<String> {
        self.0.retain(|_, entry| entry.deadline > now);
        if let Some(entry) = self.0.get(request) {
            return Ok(entry.code.reveal());
        }
        let code = ApprovalCode::generate()?;
        let digits = code.reveal();
        self.0.insert(
            request.to_owned(),
            Entry {
                code,
                wrong: 0,
                deadline,
            },
        );
        Ok(digits)
    }

    pub(crate) fn check(&mut self, request: &str, typed: Option<&str>, now: i64) -> Verdict {
        if self
            .0
            .get(request)
            .is_none_or(|entry| entry.deadline <= now)
        {
            self.0.remove(request);
            return Verdict::NoCode;
        }
        let Some(typed) = typed else {
            return Verdict::Missing;
        };
        let Some(entry) = self.0.get_mut(request) else {
            return Verdict::NoCode;
        };
        let Some(mut digits) = approval_code::read(typed) else {
            return Verdict::Malformed;
        };
        let right = entry.code.matches(&digits);
        digits.zeroize();
        if right {
            self.0.remove(request);
            return Verdict::Right;
        }
        entry.wrong += 1;
        if entry.wrong >= WRONG_CODES_ALLOWED {
            self.0.remove(request);
            return Verdict::Exhausted;
        }
        Verdict::Wrong {
            left: WRONG_CODES_ALLOWED - entry.wrong,
        }
    }

    pub(crate) fn forget(&mut self, request: &str) {
        self.0.remove(request);
    }
}

struct Bound {
    connection: String,
    order: u64,
}

/// The pairing windows, each bound to the local connection that opened it (in memory only). Only
/// that connection decides the requests that come in on its window and sees them listed; an
/// engine restart or the end of the connection leaves the window with no one to decide for it.
#[derive(Default)]
pub(crate) struct Windows {
    bound: BTreeMap<String, Bound>,
    opened: u64,
}

impl Windows {
    /// Binds `window` to `connection`, closing the connection's oldest window when it would hold
    /// more than `WINDOWS_PER_CONNECTION`, and returns the closed window codes.
    pub(crate) fn bind(&mut self, window: &str, connection: &str) -> Vec<String> {
        self.opened += 1;
        self.bound.insert(
            window.to_owned(),
            Bound {
                connection: connection.to_owned(),
                order: self.opened,
            },
        );
        let mut own: Vec<(u64, String)> = self
            .bound
            .iter()
            .filter(|(_, bound)| bound.connection == connection)
            .map(|(window, bound)| (bound.order, window.clone()))
            .collect();
        own.sort();
        let surplus = own.len().saturating_sub(WINDOWS_PER_CONNECTION);
        let mut evicted = Vec::with_capacity(surplus);
        for (_, window) in own.into_iter().take(surplus) {
            self.bound.remove(&window);
            evicted.push(window);
        }
        evicted
    }

    /// The codes of the windows a connection holds.
    pub(crate) fn held(&self) -> impl Iterator<Item = &str> {
        self.bound.keys().map(String::as_str)
    }

    pub(crate) fn is_bound(&self, window: &str) -> bool {
        self.bound.contains_key(window)
    }

    pub(crate) fn is_bound_to(&self, window: &str, connection: &str) -> bool {
        self.bound
            .get(window)
            .is_some_and(|bound| bound.connection == connection)
    }

    /// The connection that opened `window`, while it is held.
    pub(crate) fn owner(&self, window: &str) -> Option<&str> {
        self.bound
            .get(window)
            .map(|bound| bound.connection.as_str())
    }

    pub(crate) fn release(&mut self, connection: &str) -> Vec<String> {
        let released: Vec<String> = self
            .bound
            .iter()
            .filter(|(_, bound)| bound.connection == connection)
            .map(|(window, _)| window.clone())
            .collect();
        for window in &released {
            self.bound.remove(window);
        }
        released
    }
}

/// What pairing keeps in memory between calls: the address a link names, and for the person's code
/// mode the codes, the windows' connections and what the peer rules refused.
pub(crate) struct Pairing {
    pub(crate) address: String,
    pub(crate) windows: Windows,
    pub(crate) codes: Codes,
    /// The refusals of the peer rules, so a run of the same kind is logged once.
    pub(crate) refusals: Streak,
    /// The identity a pairing was refused for, for the person to confirm (ADR 0164).
    pub(crate) unconfirmed: Option<Identity>,
}

impl Pairing {
    pub(crate) fn at(address: String) -> Self {
        Self {
            address,
            windows: Windows::default(),
            codes: Codes::default(),
            refusals: Streak::once(),
            unconfirmed: None,
        }
    }
}

/// What a device is called when its name has nothing to read in it.
pub(crate) const UNNAMED_DEVICE: &str = "Device";

/// A character that is not text, and is never kept in a name: a control, one that reorders or
/// breaks the lines around it (the bidirectional controls and the line and paragraph separators), and
/// one that is default-ignorable in Unicode, which takes no room on the screen and says nothing
/// (the soft hyphen, the Hangul and Mongolian fillers, the invisible operators, the byte order mark,
/// the tag characters and every unassigned code point of those blocks).
fn is_ignorable(c: char) -> bool {
    // `Default_Ignorable_Code_Point` of the Unicode version of the engine's `icu_properties` data.
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c)
        || c.is_control()
        || matches!(
            c,
            // The bidirectional controls and the separators that DICP leaves out, a blank that
            // is not a space (braille), and the marks that annotate text where they stand.
            '\u{2028}'
                | '\u{2029}'
                | '\u{2066}'..='\u{2069}'
                | '\u{2800}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

/// A variation selector changes the character before it; with none it is nothing. The Mongolian
/// free variation selectors do the same.
fn is_selector(c: char) -> bool {
    matches!(
        c,
        '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' | '\u{180B}'..='\u{180D}' | '\u{180F}'
    )
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// A combining mark: it changes the character it follows, and with none is nothing. (The variation
/// selectors are marks too, and have their own rule.)
fn is_mark(c: char) -> bool {
    !is_ignorable(c)
        && !is_selector(c)
        && matches!(
            CodePointMapData::<GeneralCategory>::new().get(c),
            GeneralCategory::NonspacingMark
                | GeneralCategory::SpacingMark
                | GeneralCategory::EnclosingMark
        )
}

/// Whether `c` is something a person reads: not ignorable, not a selector or a joiner, not a gap
/// and not a combining mark, which needs a letter to stand on.
fn is_text(c: char) -> bool {
    !is_ignorable(c) && !is_selector(c) && !is_joiner(c) && !c.is_whitespace() && !is_mark(c)
}

/// A name a device, a tailnet or a node gives of itself, as the person reads it: the name is the
/// device's own word, so it is cleaned and never refused. What is dropped:
/// - controls, the bidirectional controls, the line and paragraph separators, and every
///   default-ignorable code point (see `is_ignorable`), with braille's blank and the interlinear
///   annotation marks;
/// - a combining mark or a variation selector that does not follow a character it changes, so a
///   name does not begin with marks stacked on nothing;
/// - the joiners U+200D and U+200C that are not between a character a person reads (or a mark on
///   it) and one that follows (a character or a mark: Bengali joins before a virama), so a family
///   emoji (joined with U+200D), a Persian word (U+200C) and the Indic conjuncts keep theirs;
/// - what does not fit in `deviceNameBytes`, cut at a character.
///
/// A name with no character to read in what is left (only marks, selectors, joiners and gaps
/// included) is none.
pub(crate) fn readable_name(name: &str) -> Option<String> {
    let characters: Vec<char> = name.chars().collect();
    let mut kept = String::new();
    // A character is kept that a mark, a selector or a joiner can follow: a letter, or what has
    // followed one since.
    let mut after_text = false;
    for (at, c) in characters.iter().copied().enumerate() {
        let keep = if is_selector(c) || is_mark(c) {
            after_text
        } else if is_joiner(c) {
            after_text
                && characters
                    .get(at + 1)
                    .is_some_and(|next| is_text(*next) || is_mark(*next))
        } else {
            !is_ignorable(c)
        };
        if !keep {
            // What follows a dropped character is not next to what came before it.
            after_text = false;
            continue;
        }
        if kept.len() + c.len_utf8() > limits::DEVICE_NAME_BYTES {
            break;
        }
        kept.push(c);
        // A mark, a selector or a joiner leaves it as it was; a gap ends it.
        after_text = is_text(c) || (after_text && (is_selector(c) || is_mark(c) || is_joiner(c)));
    }
    let kept = kept.trim_end_matches(is_joiner).trim();
    kept.chars().any(is_text).then(|| kept.to_owned())
}

/// The name of a new device as it is stored and shown: cleaned, and [`UNNAMED_DEVICE`] when nothing
/// is left to read. A device that cannot say its name is still a device to pair.
pub(crate) fn device_name(name: &str) -> String {
    readable_name(name).unwrap_or_else(|| UNNAMED_DEVICE.to_owned())
}

/// The kind a device named in `pair.begin`, when it is one this engine knows. Any other text is no
/// kind and never a refusal, so a later device with a kind this engine has not heard of still pairs
/// (contract 22, section 6).
pub(crate) fn known_kind(kind: Option<&str>) -> Option<soyeht_protocol::DeviceKind> {
    // ignored: a text that is not a kind of this engine is no kind, which is the rule
    serde_json::from_value(serde_json::Value::String(kind?.to_owned())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiles only for a type that does not implement the trait: the two impls would be
    /// ambiguous for one that does.
    macro_rules! assert_not_impl {
        ($type:ty, $($trait:path),+) => {
            $(const _: fn() = || {
                trait AmbiguousIfImpl<A> { fn check() {} }
                impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
                struct Invalid;
                impl<T: ?Sized + $trait> AmbiguousIfImpl<Invalid> for T {}
                let _ = <$type as AmbiguousIfImpl<_>>::check;
            };)+
        };
    }
    assert_not_impl!(ApprovalCode, std::fmt::Debug, Clone, serde::Serialize);

    fn code(text: &str) -> ApprovalCode {
        let mut digits = [0u8; approval_code::DIGITS];
        digits.copy_from_slice(text.as_bytes());
        ApprovalCode(digits)
    }

    fn codes_with(request: &str, text: &str, deadline: i64) -> Codes {
        let mut codes = Codes::default();
        codes.0.insert(
            request.into(),
            Entry {
                code: code(text),
                wrong: 0,
                deadline,
            },
        );
        codes
    }

    #[test]
    fn the_rule_follows_the_platform() {
        assert_eq!(Approval::for_system("macos"), Approval::SignedApp);
        assert_eq!(Approval::for_system("windows"), Approval::Refused);
        assert_eq!(Approval::for_system("linux"), Approval::PersonsCode);
        assert_eq!(Approval::for_system("freebsd"), Approval::Refused);
        #[cfg(target_os = "macos")]
        assert_eq!(Approval::for_this_system(), Approval::SignedApp);
        #[cfg(target_os = "linux")]
        assert_eq!(Approval::for_this_system(), Approval::PersonsCode);
        #[cfg(windows)]
        assert_eq!(Approval::for_this_system(), Approval::Refused);
        assert_eq!(
            Approval::for_this_system().asks_for_code(),
            cfg!(target_os = "linux")
        );
    }

    #[test]
    fn only_the_person_s_code_lets_an_unattested_local_human_manage_devices() {
        assert!(Approval::PersonsCode.admits_local_human(false));
        assert!(!Approval::SignedApp.admits_local_human(false));
        assert!(Approval::SignedApp.admits_local_human(true));
        assert!(!Approval::Refused.admits_local_human(false));
    }

    #[test]
    fn a_code_is_six_uniform_digits_drawn_by_rejection() {
        let span = 1_000_000u32;
        let limit = u32::MAX / span * span;
        let mut draws = vec![u32::MAX, limit, limit - 1].into_iter();
        let drawn = ApprovalCode::from_random(|| Ok(draws.next().unwrap())).unwrap();
        // The two draws in the partial run were thrown away; the first below it is used.
        assert_eq!(drawn.reveal(), format!("{:06}", (limit - 1) % span));
        let mut draws = vec![0u32].into_iter();
        let zero = ApprovalCode::from_random(|| Ok(draws.next().unwrap())).unwrap();
        assert_eq!(zero.reveal(), "000000");
        let real = ApprovalCode::generate().unwrap().reveal();
        assert_eq!(real.len(), approval_code::DIGITS);
        assert!(real.bytes().all(|byte| byte.is_ascii_digit()));
    }

    #[test]
    fn a_dropped_code_is_cleared() {
        let mut held = code("482913");
        held.0.zeroize();
        assert_eq!(held.0, [0; approval_code::DIGITS]);
    }

    #[test]
    fn the_right_code_is_single_use() {
        let mut codes = codes_with("r", "482913", 100);
        assert_eq!(codes.check("r", Some("482 913"), 10), Verdict::Right);
        assert_eq!(codes.check("r", Some("482913"), 10), Verdict::NoCode);
    }

    #[test]
    fn three_wrong_codes_end_the_request_s_code_and_a_right_one_after_them_is_too_late() {
        let mut codes = codes_with("r", "482913", 100);
        assert_eq!(
            codes.check("r", Some("000000"), 10),
            Verdict::Wrong { left: 2 }
        );
        // A text that is not six digits can never be right and costs no try.
        for malformed in ["48291", "4829133", "48291a", "", "482-913"] {
            assert_eq!(
                codes.check("r", Some(malformed), 10),
                Verdict::Malformed,
                "{malformed:?}"
            );
        }
        assert_eq!(
            codes.check("r", Some("000001"), 10),
            Verdict::Wrong { left: 1 }
        );
        assert_eq!(codes.check("r", Some("482914"), 10), Verdict::Exhausted);
        assert_eq!(codes.check("r", Some("482913"), 10), Verdict::NoCode);
    }

    #[test]
    fn a_missing_code_uses_no_try_and_a_late_or_unknown_one_finds_nothing() {
        let mut codes = codes_with("r", "482913", 100);
        for _ in 0..5 {
            assert_eq!(codes.check("r", None, 10), Verdict::Missing);
        }
        assert_eq!(codes.check("r", Some("482913"), 100), Verdict::NoCode);
        assert_eq!(codes.check("other", Some("482913"), 10), Verdict::NoCode);
    }

    #[test]
    fn a_code_is_issued_once_per_request_and_expired_ones_are_swept() {
        let mut codes = Codes::default();
        let first = codes.issue("r", 100, 10).unwrap();
        assert_eq!(codes.issue("r", 100, 11).unwrap(), first);
        codes.issue("old", 20, 10).unwrap();
        codes.issue("new", 100, 30).unwrap();
        assert!(!codes.0.contains_key("old"));
        // A request whose code is gone gets another one.
        codes.forget("r");
        assert_eq!(
            codes.issue("r", 100, 31).unwrap().len(),
            approval_code::DIGITS
        );
    }

    #[test]
    fn a_window_belongs_to_the_connection_that_opened_it_and_the_fifth_closes_the_oldest() {
        let mut windows = Windows::default();
        for index in 0..4 {
            windows.bind(&format!("window-{index}"), "app");
        }
        windows.bind("other-window", "another");
        assert!(windows.is_bound_to("window-0", "app"));
        assert!(!windows.is_bound_to("window-0", "another"));
        assert_eq!(windows.bind("window-4", "app"), vec!["window-0"]);
        assert!(!windows.is_bound("window-0"));
        for kept in ["window-1", "window-2", "window-3", "window-4"] {
            assert!(windows.is_bound_to(kept, "app"), "{kept}");
        }
        assert!(windows.is_bound_to("other-window", "another"));
        assert_eq!(
            windows.release("app"),
            vec!["window-1", "window-2", "window-3", "window-4"]
        );
        assert!(!windows.is_bound("window-4"));
        assert!(windows.is_bound("other-window"));
    }

    /// The characters of `Default_Ignorable_Code_Point` that this name rule has a reason for, and
    /// their neighbours that are not ignorable.
    const IGNORABLE: [char; 24] = [
        '\u{00AD}',
        '\u{034F}',
        '\u{061C}',
        '\u{115F}',
        '\u{1160}',
        '\u{17B4}',
        '\u{180E}',
        '\u{200B}',
        '\u{200E}',
        '\u{202E}',
        '\u{2060}',
        '\u{2061}',
        '\u{2065}',
        '\u{206A}',
        '\u{2800}',
        '\u{3164}',
        '\u{FEFF}',
        '\u{FFA0}',
        '\u{FFF0}',
        '\u{FFF9}',
        '\u{FFFB}',
        '\u{E0001}',
        '\u{E0080}',
        '\u{E0FFF}',
    ];

    #[test]
    fn a_name_of_nothing_a_person_reads_is_no_name() {
        for c in IGNORABLE {
            assert_eq!(readable_name(&c.to_string()), None, "{c:?}");
            assert_eq!(readable_name(&format!(" {c}{c} {c}")), None, "{c:?}");
        }
        let all: String = IGNORABLE.iter().collect();
        assert_eq!(readable_name(&all), None);
        // Selectors, joiners, gaps and a combining mark with nothing to stand on.
        for bad in [
            "\u{FE0F}",
            "\u{E0100}",
            "\u{180B}",
            "\u{200D}",
            "\u{200C}",
            "\u{0301}",
            " \u{FE00} ",
            "",
            "   ",
        ] {
            assert_eq!(readable_name(bad), None, "{bad:?}");
        }
        // The text around what is dropped is what is shown, and the first is not a name by itself.
        assert_eq!(
            readable_name("Ana\u{3164}\u{00AD} Lima\u{FFA0}"),
            Some("Ana Lima".into())
        );
        assert_eq!(readable_name("a\u{180E}b"), Some("ab".into()));
        // A mark with no letter before it goes, however many are stacked, and one on a letter stays.
        assert_eq!(
            readable_name("\u{0301}\u{0301}e\u{0301}"),
            Some("e\u{0301}".into())
        );
        assert_eq!(readable_name("a \u{0301}b"), Some("a b".into()));
    }

    #[test]
    fn a_selector_follows_a_character_and_a_joiner_stands_between_two() {
        // An emoji keeps its selector, a family keeps its joiners, a Persian word keeps its half space.
        for kept in [
            "\u{2764}\u{FE0F}",
            // A selector after a mark on a letter.
            "a\u{0301}\u{FE0F}",
            // The Indic conjuncts: Sinhala, Devanagari with either joiner, Kannada, Bengali, and a
            // Persian half space after a vowel mark.
            "\u{0DC1}\u{0DCA}\u{200D}\u{0DBB}\u{0DD3}",
            "\u{0915}\u{094D}\u{200D}\u{0937}",
            "\u{0915}\u{094D}\u{200C}\u{0937}",
            "\u{0CB0}\u{0CCD}\u{200D}\u{0C95}",
            "\u{09B0}\u{200D}\u{09CD}\u{09AF}",
            "\u{0646}\u{064E}\u{200C}\u{0628}",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
            "\u{1820}\u{180B}",
        ] {
            assert_eq!(readable_name(kept), Some(kept.into()), "{kept:?}");
        }
        // Nothing before it, nothing after it, or a gap or an ignorable on a side: it is dropped.
        assert_eq!(readable_name("\u{FE0F}\u{2764}"), Some("\u{2764}".into()));
        assert_eq!(readable_name("\u{200D}a"), Some("a".into()));
        assert_eq!(readable_name("a\u{200D}"), Some("a".into()));
        assert_eq!(readable_name("a\u{200D} b"), Some("a b".into()));
        assert_eq!(readable_name("a\u{200C}\u{200D}b"), Some("ab".into()));
        assert_eq!(readable_name("a\u{3164}\u{FE0F}"), Some("a".into()));
    }

    #[test]
    fn the_neighbours_of_the_ignorable_blocks_are_ordinary_text() {
        for c in [
            '\u{00AC}', '\u{115E}', '\u{1161}', '\u{3163}', '\u{3165}', '\u{FF9F}', '\u{FFA1}',
            '\u{FFFC}', '\u{2801}',
        ] {
            assert_eq!(readable_name(&c.to_string()), Some(c.to_string()), "{c:?}");
        }
    }

    #[test]
    fn a_name_is_cut_at_a_character_and_a_device_with_none_is_called_device() {
        let long = "\u{1F468}".repeat(limits::DEVICE_NAME_BYTES);
        let cut = readable_name(&long).unwrap();
        assert!(cut.len() <= limits::DEVICE_NAME_BYTES && cut.chars().all(|c| c == '\u{1F468}'));
        assert_eq!(device_name("\u{3164}"), UNNAMED_DEVICE);
        assert_eq!(device_name(""), UNNAMED_DEVICE);
        assert_eq!(device_name("Caio's iPhone"), "Caio's iPhone");
    }
}

//! Text a remote engine sends that the window shows (contract 22, section 6): the machine's name
//! and user are scrubbed before they are drawn.

/// `text` without control characters and without the characters that hide or reorder text: an
/// engine is another machine's program, and its names are shown, never trusted.
pub fn scrub(text: &str) -> String {
    text.chars()
        .filter(|letter| !letter.is_control() && !hides_text(*letter))
        .collect()
}

/// The zero width, direction and invisible formatting characters.
fn hides_text(letter: char) -> bool {
    matches!(
        letter,
        '\u{00ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_loses_what_would_hide_or_reorder_text() {
        assert_eq!(scrub("gpu\u{202e}-box\u{200b}\n\t1"), "gpu-box1");
        assert_eq!(scrub("a\u{7}b"), "ab");
        assert_eq!(scrub("m\u{e1}quina"), "m\u{e1}quina");
    }
}

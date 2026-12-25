//! Small rules on text: the one cut of a text to a number of bytes, and the scrub of a name
//! another machine wrote, before it is shown or passed on.

/// `text` cut on a character boundary to at most `limit` bytes.
pub fn bounded(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` without control characters and without the characters that hide or reorder text:
/// another machine's names are shown, never trusted (contract 22, section 6).
pub fn scrub(text: &str) -> String {
    text.chars()
        .filter(|letter| !letter.is_control() && !hides_text(*letter))
        .collect()
}

/// The zero width, direction, separator and invisible formatting characters.
fn hides_text(letter: char) -> bool {
    matches!(
        letter,
        '\u{00ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::{bounded, scrub};

    #[test]
    fn a_name_loses_what_would_hide_or_reorder_text() {
        assert_eq!(scrub("gpu\u{202e}-box\u{200b}\n\t1"), "gpu-box1");
        assert_eq!(scrub("a\u{7}b\u{0}c\u{2028}d\u{1b}[2J"), "abcd[2J");
        assert_eq!(scrub("m\u{e1}quina"), "m\u{e1}quina");
    }

    #[test]
    fn a_cut_never_splits_a_character_and_a_short_text_is_whole() {
        assert_eq!(bounded("abc", 3), "abc");
        assert_eq!(bounded("abc", 2), "ab");
        assert_eq!(bounded("é", 1), "");
        assert_eq!(bounded("aé", 2), "a");
        assert_eq!(bounded("aé", 3), "aé");
        assert_eq!(bounded("", 0), "");
    }
}

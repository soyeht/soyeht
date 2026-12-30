//! Paths and links.

const PATH: &str = "<path>";
const URL: &str = "<url>";

/// The characters that end a link or a relative path in running text.
fn ends_token(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '<' | '>' | '`'
        )
}

/// The characters after which a path or a link may start.
fn starts_token(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '=' | '(' | '[' | '{' | ',' | ':' | ';' | '<' | '>' | '`' | '|'
        )
}

/// Whether `chars[index]` is the backslash of a JSON escape.
fn is_escape(chars: &[char], index: usize) -> bool {
    chars[index] == '\\' && super::is_escape(chars.iter().take(index + 2).copied())
}

fn url_scheme_len(chars: &[char], start: usize) -> Option<usize> {
    let letters = chars[start..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        .count();
    (letters > 0 && chars[start + letters..].starts_with(&[':', '/', '/'])).then_some(letters)
}

/// Whether a name follows the backslashes, as in `\\server`, and not the quote they escape.
fn starts_name_after_slashes(chars: &[char]) -> bool {
    let after = chars.iter().find(|c| **c != '\\');
    after.is_some_and(|c| !c.is_whitespace() && !matches!(c, '"' | '\''))
}

fn is_absolute(chars: &[char], start: usize) -> bool {
    let Some(&first) = chars.get(start) else {
        return false;
    };
    let next = chars.get(start + 1).copied();
    (first == '/' && next.is_some_and(|c| !c.is_whitespace() && c != '"'))
        || (first == '~' && next.is_some_and(is_separator))
        || (first == '\\' && next == Some('\\') && starts_name_after_slashes(&chars[start..]))
        || (first.is_ascii_alphabetic()
            && next == Some(':')
            && chars.get(start + 2).copied().is_some_and(is_separator))
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\')
}

/// Where an absolute path that is not quoted ends. A folder name may hold blanks ("My
/// Projects"), so the path runs through them to a character that cannot be part of a path in
/// text: a quote or bracket, a comma, a new option (` -x`), `: ` and a letter, or the end of the
/// line. It may take words after the path with it; an issue loses a word and no folder name.
fn absolute_end(chars: &[char], from: usize) -> usize {
    let mut end = from;
    while let Some(c) = chars.get(end) {
        let stops = matches!(
            c,
            '"' | '\'' | ')' | ']' | '}' | '<' | '>' | '`' | ',' | ';' | '\n'
        ) || (*c == ':'
            && chars.get(end + 1) == Some(&' ')
            && chars.get(end + 2).is_some_and(|next| next.is_alphabetic()))
            || (*c == ' ' && chars.get(end + 1) == Some(&'-'));
        if stops {
            break;
        }
        end += 1;
    }
    while end > from && chars[end - 1] == ' ' {
        end -= 1;
    }
    end
}

/// Where the value that starts after `quote`'s opening, at `from`, ends: at the closing quote.
fn quoted_end(chars: &[char], from: usize, quote: char) -> usize {
    let mut index = from;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 2,
            c if c == quote => return index,
            _ => index += 1,
        }
    }
    chars.len()
}

/// Where a link or a path that starts at `start` ends, and what it was.
fn token_at(chars: &[char], start: usize) -> Option<(usize, &'static str)> {
    let quote = (start > 0 && matches!(chars[start - 1], '"' | '\'')).then(|| chars[start - 1]);
    let raw_end = |from: usize| {
        (from..chars.len())
            .find(|index| ends_token(chars[*index]))
            .unwrap_or(chars.len())
    };
    let esc_end = |from: usize| {
        (from..chars.len())
            .find(|index| ends_token(chars[*index]) || is_escape(chars, *index))
            .unwrap_or(chars.len())
    };
    if let Some(letters) = url_scheme_len(chars, start) {
        let is_file = letters == 4
            && chars[start..start + 4]
                .iter()
                .zip(['f', 'i', 'l', 'e'])
                .all(|(a, b)| a.eq_ignore_ascii_case(&b));
        let end = if is_file {
            let body = start + letters + 3;
            match quote {
                Some(quote) => quoted_end(chars, body, quote),
                None => absolute_end(chars, body),
            }
        } else {
            esc_end(start + letters)
        };
        return Some((end, URL));
    }
    if is_absolute(chars, start) {
        let end = match quote {
            Some(quote) => quoted_end(chars, start + 1, quote),
            None => absolute_end(chars, start + 1),
        };
        return Some((end, PATH));
    }
    // A `\n`, `\t` or `\r` inside a Windows path (`work\notes\x.txt`) is a folder, and one before an
    // absolute path or a link (`msg\r\nC:\Users`) is the end of a line.
    let full = raw_end(start);
    let next_path = (start..full).find(|index| {
        let after = index + 2;
        chars[*index] == '\\'
            && super::after_escape(chars.iter().take(after).copied())
            && (is_absolute(chars, after) || url_scheme_len(chars, after).is_some())
    });
    let whole = next_path.unwrap_or(full);
    let has_folder = (start..whole).any(|i| chars[i] == '\\' && !is_escape(chars, i));
    let end = if has_folder { whole } else { esc_end(start) };
    let token = &chars[start..end];
    let separators = token
        .iter()
        .enumerate()
        .filter(|(i, c)| is_separator(**c) && (*i == 0 || !is_separator(token[*i - 1])))
        .count();
    let relative = separators >= 2
        && token.iter().any(|c| c.is_alphabetic())
        && !is_separator(chars[start])
        && !token.iter().any(|c| matches!(c, '<' | '{' | '='));
    relative.then_some((end, PATH))
}

pub(super) fn without_paths(text: &str) -> String {
    super::replace_spans(text, |chars, index| {
        let boundary = index == 0
            || starts_token(chars[index - 1])
            || super::after_escape(chars[..index].iter().copied());
        boundary.then(|| token_at(chars, index)).flatten()
    })
}

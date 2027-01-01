//! Closes what a reply that is still arriving has left open.
//!
//! "Here is **the" would show its asterisks until the closing pair arrives, then jump to
//! bold. Closing the open span first shows the style as the words are typed. Only the spans
//! whose delimiters cannot be mistaken for text are tracked: code spans (a run of backticks),
//! bold (`**`) and strikethrough (`~~`). A delimiter opens a span when the next character
//! is not whitespace and closes one when the previous character is not whitespace, as in
//! CommonMark; one that ends the text, with nothing after it yet, is dropped. An open code
//! fence is left alone (the parser already runs it to the end), and a blank line ends every
//! open span. `contracts/vectors/markdown.json` holds the cases the Swift client shares.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delimiter {
    Code(usize),
    Bold,
    Strike,
}

impl Delimiter {
    fn text(self) -> String {
        match self {
            Self::Code(length) => "`".repeat(length),
            Self::Bold => "**".to_owned(),
            Self::Strike => "~~".to_owned(),
        }
    }
}

/// The text with its open spans closed.
pub(super) fn close(text: &str) -> String {
    let mut open: Vec<(Delimiter, usize)> = Vec::new();
    // The open code block: its marker, the marker's length, and whether it is in a quote or a list.
    let mut fence: Option<(char, usize, bool)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim_start();
        if let Some((.., true)) = fence
            && !trimmed.is_empty()
            && !line.starts_with([' ', '\t', '>'])
        {
            // The quote or the list ended, and its code with it.
            fence = None;
        }
        let inner = match fence {
            Some((.., false)) => trimmed,
            Some((.., true)) => line.trim_start_matches([' ', '\t', '>']),
            None => strip_container(trimmed),
        };
        match (fence, fence_run(inner)) {
            (Some((opened, length, _)), Some((marker, count, rest)))
                if opened == marker && count >= length && rest.trim().is_empty() =>
            {
                fence = None;
            }
            (Some(_), _) => {}
            (None, Some((marker, count, rest))) if marker != '`' || !rest.contains('`') => {
                open.clear();
                fence = Some((marker, count, inner.len() < trimmed.len()));
            }
            (None, _) if trimmed.is_empty() => open.clear(),
            (None, _) => scan(line, start, &mut open),
        }
    }
    if fence.is_some() {
        return text.to_owned();
    }
    let mut closed = text.to_owned();
    while let Some(&(delimiter, begin)) = open.last()
        && begin + delimiter.text().len() == closed.len()
    {
        closed.truncate(begin);
        open.pop();
    }
    for (delimiter, _) in open.iter().rev() {
        match delimiter {
            Delimiter::Code(length) => {
                let trailing = closed.bytes().rev().take_while(|&b| b == b'`').count();
                let needed = if trailing < *length {
                    length - trailing
                } else {
                    *length
                };
                for _ in 0..needed {
                    closed.push('`');
                }
            }
            _ => closed.push_str(&delimiter.text()),
        }
    }
    closed
}

/// What is left of a line without the marks of the quotes and lists it is in.
fn strip_container(mut line: &str) -> &str {
    loop {
        line = line.trim_start();
        if let Some(rest) = line.strip_prefix('>') {
            line = rest;
        } else if let Some(rest) = strip_list_marker(line) {
            line = rest;
        } else {
            return line;
        }
    }
}

fn strip_list_marker(line: &str) -> Option<&str> {
    let after = if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
        rest
    } else {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        line[digits..].strip_prefix(['.', ')'])?
    };
    after.starts_with([' ', '\t']).then_some(after)
}

fn fence_run(trimmed: &str) -> Option<(char, usize, &str)> {
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let rest = trimmed.trim_start_matches(marker);
    let length = trimmed.len() - rest.len();
    (length >= 3).then_some((marker, length, rest))
}

/// Tracks the delimiters of one line; `base` is the line's offset in the whole text.
fn scan(line: &str, base: usize, open: &mut Vec<(Delimiter, usize)>) {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut index = 0;
    while index < chars.len() {
        let (position, current) = chars[index];
        let run = chars[index..]
            .iter()
            .take_while(|&&(_, c)| c == current)
            .count();
        let before = index.checked_sub(1).map(|i| chars[i].1);
        let after = chars.get(index + run).map(|&(_, c)| c);
        let in_code = matches!(open.last(), Some((Delimiter::Code(_), _)));
        index += match current {
            '`' => {
                match open.last() {
                    Some(&(Delimiter::Code(length), _)) => {
                        if length == run {
                            open.pop();
                        }
                    }
                    _ => open.push((Delimiter::Code(run), base + position)),
                }
                run
            }
            _ if in_code => run,
            '\\' => 2,
            '*' | '~' if run == 2 => {
                let delimiter = if current == '*' {
                    Delimiter::Bold
                } else {
                    Delimiter::Strike
                };
                toggle(open, delimiter, base + position, before, after);
                run
            }
            '*' if run == 3 => {
                if before.is_some_and(|c| !c.is_whitespace())
                    && let Some(pos) = open.iter().rposition(|&(d, _)| d == Delimiter::Bold)
                {
                    open.remove(pos);
                }
                run
            }
            _ => run,
        };
    }
}

fn toggle(
    open: &mut Vec<(Delimiter, usize)>,
    delimiter: Delimiter,
    position: usize,
    before: Option<char>,
    after: Option<char>,
) {
    if let Some(index) = open.iter().rposition(|&(d, _)| d == delimiter) {
        if before.is_some_and(|c| !c.is_whitespace()) {
            open.remove(index);
        }
    } else if after.is_none_or(|c| !c.is_whitespace()) {
        open.push((delimiter, position));
    }
}

#[cfg(test)]
mod tests {
    use super::close;
    use crate::markdown::{Block, Run, Style, parse};

    #[test]
    fn a_long_run_in_an_open_code_span_is_read_once() {
        let input = format!("`{}", "=".repeat(25_000));
        assert_eq!(close(&input), format!("{input}`"));
    }

    #[test]
    fn streaming_fences_in_quotes_and_lists_stay_clean() {
        let code = Block::Code {
            language: Some("py".into()),
            text: "print(1)".into(),
        };
        assert_eq!(
            parse("> ```py\n> print(1)", true),
            [Block::Quote(vec![code.clone()])]
        );
        assert_eq!(
            parse("- ```py\n  print(1)", true),
            [Block::List {
                start: None,
                items: vec![vec![code.clone()]],
            }]
        );
        assert_eq!(
            parse("1. ```py\n   print(1)", true),
            [Block::List {
                start: Some(1),
                items: vec![vec![code.clone()]],
            }]
        );
        assert_eq!(
            parse("> ```py\n> print(1)\n> ```\n> **hi", true),
            [Block::Quote(vec![
                code,
                Block::Paragraph(vec![Run {
                    text: "hi".into(),
                    style: Style {
                        bold: true,
                        ..Style::default()
                    },
                }]),
            ])]
        );
    }

    #[test]
    fn a_code_block_ends_with_its_quote_or_list_and_not_at_a_fence_it_shows() {
        for ended in ["> ```py\n> x\n\n**hi", "- ```py\n  x\n\n**hi"] {
            assert_eq!(close(ended), format!("{ended}**"));
        }
        for open in ["```md\n- ```\n**hi", "```md\n> ```\n**hi"] {
            assert_eq!(close(open), open);
        }
    }

    #[test]
    fn streaming_back_to_back_empty_delimiters_drop_all() {
        let plain = [Block::Paragraph(vec![Run {
            text: "a".into(),
            style: Style::default(),
        }])];
        assert_eq!(parse("a **`", true), plain);
        assert_eq!(parse("a **~~", true), plain);
        assert_eq!(
            parse("a **b~~", true),
            [Block::Paragraph(vec![
                Run {
                    text: "a ".into(),
                    style: Style::default(),
                },
                Run {
                    text: "b".into(),
                    style: Style {
                        bold: true,
                        ..Style::default()
                    },
                },
            ])]
        );
    }
}

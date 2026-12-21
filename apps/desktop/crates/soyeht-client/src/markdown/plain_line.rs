//! A reply's Markdown as one plain line: what the inbox row, the header's ticker and every other
//! place that shows a line of what an agent wrote draw, so `**run**` is "run" there and not
//! asterisks. The rule is `contracts/vectors/plain-line.json`, which the Mac passes too; the parse
//! is [`parse`], not a second one, and it closes what a cut line left open (`streaming`).

use super::{Block, Run, parse};

/// The text of `markdown` with its markers taken off, on one line: a bullet list's marker goes, an
/// ordered one keeps its number, a link is its text, an image its alt text, code its text. Every
/// run of whitespace, line breaks included, is one space; nothing left is an empty string.
pub fn plain_line(markdown: &str) -> String {
    let mut pieces = Vec::new();
    collect(&parse(markdown, true), &mut pieces);
    pieces
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn runs(content: &[Run]) -> String {
    content.iter().map(|run| run.text.as_str()).collect()
}

fn collect(blocks: &[Block], pieces: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(content) | Block::Heading { runs: content, .. } => {
                pieces.push(runs(content));
            }
            Block::Code { text, .. } => pieces.push(text.clone()),
            Block::Quote(inner) => collect(inner, pieces),
            Block::List { start, items } => {
                for (index, item) in items.iter().enumerate() {
                    if let Some(first) = start {
                        pieces.push(format!("{}.", first + index as u64));
                    }
                    collect(item, pieces);
                }
            }
            Block::Table { header, rows } => {
                for cell in header.iter().chain(rows.iter().flatten()) {
                    pieces.push(runs(cell));
                }
            }
            Block::Rule => {}
        }
    }
}

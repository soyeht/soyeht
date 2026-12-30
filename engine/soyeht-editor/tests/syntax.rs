#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use soyeht_editor::{Error, PARSED_TEXT_BYTES, SyntaxDocument, project, project_bounded};
use soyeht_protocol::{EditorLanguage, ErrorKind, HighlightKind, TextEdit, limits};
use support::edit;

/// The document of `source` with the tree of its text.
fn parsed(source: &str, language: EditorLanguage) -> SyntaxDocument {
    let mut document = SyntaxDocument::new(source, language);
    parse(&mut document);
    document
}

fn parse(document: &mut SyntaxDocument) {
    let tree = document.parse().unwrap().parse_while(|| true).unwrap();
    document.adopt(tree);
    assert!(!document.wants_tree());
}

/// Makes `edits` as the engine does: in a buffer of its own, which the document then takes.
fn change(document: &mut SyntaxDocument, edits: &[TextEdit]) {
    let mut buffer = document.buffer().clone();
    let applied = buffer.apply_all(edits).unwrap();
    buffer.settle();
    document.edited(buffer, &[applied]);
}

/// The text under each color of the whole document, with its kind.
fn colored(document: &SyntaxDocument) -> Vec<(String, HighlightKind)> {
    let lines = document.buffer().line_count();
    let spans = document.highlights(0, lines).unwrap();
    let text_of = |line: usize, from: u32, to: u32| {
        let units: Vec<u16> = document
            .buffer()
            .line(line)
            .unwrap()
            .encode_utf16()
            .collect();
        String::from_utf16(&units[from as usize..to as usize]).unwrap()
    };
    spans
        .into_iter()
        .map(|(line, span)| (text_of(line, span.start_column, span.end_column), span.kind))
        .collect()
}

#[test]
fn every_closed_language_uses_its_parser_and_plain_text_is_explicit() {
    // The shell grammar ships no highlight query; it must still parse.
    let fixtures = [
        (EditorLanguage::Rust, "fn main() {}", true),
        (EditorLanguage::Swift, "func main() {}", true),
        (EditorLanguage::Typescript, "function main() {}", true),
        (EditorLanguage::Python, "def main():\n    pass", true),
        (EditorLanguage::Json, "{\"ok\": true}", true),
        (EditorLanguage::Shell, "echo ok", false),
    ];
    for (language, source, highlighted) in fixtures {
        let spans = colored(&parsed(source, language));
        assert_eq!(!spans.is_empty(), highlighted, "{source}");
    }
}

#[test]
fn plain_text_and_markdown_are_never_parsed_nor_colored() {
    // What the Markdown grammar gave a color: punctuation, a table's rule, a character reference.
    let source = "Title\n\n**bold** a-b https://x.y &#123;\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    for language in [EditorLanguage::Markdown, EditorLanguage::PlainText] {
        let mut document = SyntaxDocument::new(source, language);
        assert!(!document.wants_tree() && document.parse().is_none());
        // This key makes a heading of a paragraph.
        change(&mut document, &[edit((0, 0), (0, 0), "# ")]);
        assert!(document.buffer().text().starts_with("# Title\n"));
        assert!(!document.wants_tree() && document.parse().is_none());
        assert!(document.highlights(0, 7).unwrap().is_empty());
    }
}

#[test]
fn a_parse_after_an_edit_colors_the_new_text_and_projects_only_requested_lines() {
    let mut document = parsed(
        "fn main() {\n    let value = 1;\n}\nunchanged\n",
        EditorLanguage::Rust,
    );
    change(&mut document, &[edit((1, 16), (1, 17), "\"text\"")]);
    assert!(document.wants_tree(), "the tree is of the older text");
    parse(&mut document);

    let viewport = project(&document, 0, 2).unwrap();
    assert_eq!(viewport.len(), 2);
    assert_eq!(viewport[0].line, 0);
    let has = |line: usize, kind: HighlightKind| {
        let spans = &viewport[line].highlights;
        spans.iter().any(|span| span.kind == kind)
    };
    assert!(has(0, HighlightKind::Keyword));
    assert!(has(1, HighlightKind::String));
}

#[test]
fn a_page_far_down_has_the_colors_the_whole_document_has_there() {
    let source = "const A: &str = \"one\ntwo\";\nfn call() { let a = \"b\"; }\n".repeat(400);
    let document = parsed(&source, EditorLanguage::Rust);
    let all = document.highlights(0, 1_200).unwrap();
    for from in [0, 1, 2, 598, 599, 600, 1_199] {
        let page = document.highlights(from, 5).unwrap();
        let expected: Vec<_> = all
            .iter()
            .filter(|(line, _)| (from..from + 5).contains(line))
            .cloned()
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(page, expected, "from line {from}");
    }
}

/// What a person sees between a key and the new tree.
#[test]
fn the_colors_of_an_older_tree_move_with_the_edits() {
    let mut document = parsed(
        "fn one() {}\nlet kept = \"text\";\nlet last = 1;\n",
        EditorLanguage::Rust,
    );
    change(
        &mut document,
        &[
            edit((0, 0), (0, 0), "new line\n"),
            edit((1, 0), (1, 0), "  "),
        ],
    );
    assert!(document.has_tree() && document.wants_tree());
    let line = document.buffer().line(2).unwrap();
    assert_eq!(line, "  let kept = \"text\";");
    let colors = colored(&document);
    assert!(colors.contains(&("fn".into(), HighlightKind::Keyword)));
    assert!(colors.contains(&("let".into(), HighlightKind::Keyword)));
    assert!(colors.contains(&("text".into(), HighlightKind::String)));
    assert!(colors.contains(&("1".into(), HighlightKind::Number)));
}

/// `colored` cuts each span out of its line, so a color outside the text fails it.
#[test]
fn the_colors_of_an_older_tree_never_leave_the_text() {
    let source = "fn um() {\n  let 😀a = \"olá 😀\"; b(\"two\nlines 😀\");\n}\n// fim 😀\n";
    let end = |document: &SyntaxDocument| {
        let line = document.buffer().line_count() - 1;
        let units = document.buffer().line(line).unwrap().encode_utf16().count();
        (line as u32, units as u32)
    };
    let changes: Vec<(&str, Vec<TextEdit>)> = vec![
        ("a line joined to the next", vec![edit((1, 28), (2, 0), "")]),
        ("a character of two units", vec![edit((1, 6), (1, 8), "")]),
        ("the end of a string", vec![edit((2, 0), (2, 11), "")]),
        ("a string cut in two", vec![edit((1, 14), (1, 14), "\n\n")]),
        (
            "two places at once",
            vec![edit((0, 0), (1, 9), "é"), edit((2, 6), (4, 3), "😀\n")],
        ),
        ("the whole text", vec![edit((0, 0), (5, 0), "")]),
        ("the whole text but one", vec![edit((0, 1), (5, 0), "")]),
    ];
    for (what, edits) in changes {
        let mut document = parsed(source, EditorLanguage::Rust);
        assert!(!colored(&document).is_empty());
        change(&mut document, &edits);
        assert!(document.has_tree(), "{what}");
        colored(&document);
        // And once more on the moved tree, at the end of what is left.
        let end = end(&document);
        change(&mut document, &[edit(end, end, "/* 😀\n")]);
        colored(&document);
        let from = document.buffer().line_count();
        // The parse that starts from the moved tree finds what one from nothing finds.
        parse(&mut document);
        let fresh = parsed(&document.buffer().text(), EditorLanguage::Rust);
        assert_eq!(colored(&document), colored(&fresh), "{what}");
        assert_eq!(document.highlights(from, 1), Err(Error::InvalidPosition));
    }
}

#[test]
fn a_parse_that_is_out_of_time_is_given_up() {
    let source = "not a line of code\n".repeat(2_000);
    let mut document = SyntaxDocument::new(source, EditorLanguage::Rust);
    let parse = document.parse().unwrap();
    assert_eq!(
        parse.parse_while(|| false).unwrap_err(),
        Error::ParserStopped
    );
    assert!(document.wants_tree() && !document.has_tree());
}

#[test]
fn a_text_longer_than_the_longest_parsed_has_no_tree() {
    let source = "fn main() {}\n";
    let mut rest = PARSED_TEXT_BYTES - source.len();
    let mut document = parsed(source, EditorLanguage::Rust);
    let mut grow = |bytes: usize| {
        let text = " ".repeat(bytes);
        let mut buffer = document.buffer().clone();
        let applied = buffer.apply_all(&[edit((1, 0), (1, 0), &text)]).unwrap();
        buffer.settle();
        let unused = document.edited(buffer, &[applied]);
        (unused.is_some(), document.has_tree(), document.wants_tree())
    };
    while rest > 0 {
        let bytes = rest.min(limits::EDITOR_EDIT_BYTES);
        assert_eq!(grow(bytes), (false, true, true));
        rest -= bytes;
    }
    assert_eq!(grow(1), (true, false, false), "its tree is let go of");
    assert!(document.parse().is_none());
    assert!(colored(&document).is_empty());
}

#[test]
fn a_tree_of_another_text_is_not_taken() {
    let mut document = SyntaxDocument::new("fn main() {}", EditorLanguage::Rust);
    let made = document.parse().unwrap().parse_while(|| true);
    change(&mut document, &[edit((0, 3), (0, 7), "")]);
    assert!(document.adopt(made.unwrap()).is_some(), "it is given back");
    assert!(document.wants_tree() && !document.has_tree());
}

#[test]
fn highlight_columns_are_utf16_even_after_non_ascii_text() {
    let document = parsed("😀 let value = 1;", EditorLanguage::Rust);
    let spans = document.highlights(0, 1).unwrap();
    let keyword = spans
        .iter()
        .find(|(_, span)| span.kind == HighlightKind::Keyword)
        .unwrap();
    assert_eq!(keyword.1.start_column, 3);
    assert_eq!(keyword.1.end_column, 6);
}

#[test]
fn viewport_projection_stops_before_the_transport_budget() {
    let document = SyntaxDocument::new("one\ntwo\nthree", EditorLanguage::PlainText);
    let lines = project_bounded(&document, 0, 3, 135).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        project_bounded(&document, 0, 1, 10),
        Err(Error::ViewportTooLarge)
    );
    assert_eq!(
        ErrorKind::from(&Error::ViewportTooLarge),
        ErrorKind::FileTooLarge
    );
}

#[test]
fn long_line_highlighting_matches_utf16_columns() {
    let mut source = String::from("fn f() { ");
    for index in 0..2_000 {
        source.push_str(&format!("let v{index} = \"😀\"; "));
    }
    source.push('}');
    let document = parsed(&source, EditorLanguage::Rust);
    let spans = colored(&document);
    assert_eq!(
        spans
            .iter()
            .filter(|(text, kind)| text == "let" && *kind == HighlightKind::Keyword)
            .count(),
        2_000
    );
    assert_eq!(
        spans
            .iter()
            .filter(|(text, kind)| text == "😀" && *kind == HighlightKind::String)
            .count(),
        2_000
    );
}

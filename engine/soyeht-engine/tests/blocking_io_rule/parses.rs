//! The parse of a text for its colors runs off the Core lock (ADR 0079).

use super::{calls_to, shipped_sources};

/// Where a text is parsed for its colors: what makes the tree, the calls to it, and what refuses a
/// thread that holds the Core lock and is the only one that may call it. A parse takes as long as
/// the text is large, and seconds when the text is not what its language says.
const PARSES: &[(&str, &str, usize)] = &[
    (".parse_with_options", "soyeht-editor/src/syntax.rs", 1),
    (
        ".parse_while",
        "soyeht-engine/src/editor/syntax_trees.rs",
        1,
    ),
];

#[test]
fn a_text_is_parsed_only_where_a_thread_with_the_core_lock_is_refused() {
    let sources = shipped_sources();
    let found = PARSES
        .iter()
        .flat_map(|(call, ..)| {
            sources
                .iter()
                .map(move |(file, source)| (*call, file.as_str(), calls_to(source, call)))
        })
        .filter(|(_, _, count)| *count > 0)
        .collect::<Vec<_>>();
    assert_eq!(
        found, PARSES,
        "a parse outside `parse_off_the_lock`, which refuses a thread that holds the Core lock"
    );
    let (_, trees) = sources
        .iter()
        .find(|(file, _)| file == "soyeht-engine/src/editor/syntax_trees.rs")
        .unwrap();
    let guarded = trees.split("fn parse_off_the_lock(").nth(1).unwrap();
    let guarded = guarded.split("\n}\n").next().unwrap();
    assert_eq!(calls_to(guarded, "refuse_under_lock"), 1);
    assert_eq!(calls_to(guarded, ".parse_while"), 1);
}

//! The checks of a link's target against the links of the tree, on the target's side.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;

#[test]
fn a_link_that_goes_through_a_link_of_the_tree_is_refused() {
    let pair = pair();
    let mut chain = String::new();
    for _ in 0..10 {
        chain.push_str("r/");
    }
    let target: &'static str =
        Box::leak(format!("{chain}../../../../../../../../../../etc/passwd").into_boxed_str());
    let entries = vec![("r", Node::Link(".")), ("l", Node::Link(target))];
    assert_eq!(unsafe_name(&pair, &rules(), &entries), Some("l".to_owned()));
    // The same where case is folded: the link is found by its folded name.
    let mut folding = rules();
    folding.fold_case = Some(true);
    let folded = vec![
        ("R", Node::Link(".")),
        ("l", Node::Link("r/../../etc/passwd")),
    ];
    assert_eq!(unsafe_name(&pair, &folding, &folded), Some("l".to_owned()));
    // A link whose last component is a link is that link's own entry, which is checked alone.
    let chained = vec![
        ("r", Node::Link("a.txt")),
        ("l", Node::Link("r")),
        ("a.txt", Node::File("x\n")),
    ];
    assert_eq!(unsafe_name(&pair, &rules(), &chained), None);
}

#[test]
fn a_target_with_a_trailing_dot_or_space_cannot_stand_for_a_link() {
    let pair = pair();
    let mut folding = rules();
    folding.fold_case = Some(true);
    for target in ["r./r./../../x", "r /../x", "r./x"] {
        let entries = vec![("r", Node::Link(".")), ("l", Node::Link(target))];
        assert_eq!(
            unsafe_name(&pair, &folding, &entries),
            Some("l".to_owned()),
            "{target}"
        );
    }
}

#[test]
fn a_short_name_cannot_stand_for_a_link() {
    let pair = pair();
    for target in ["LONGLI~1/../../x", "a/LONGLI~1", "x~2"] {
        let entries = vec![("longlink", Node::Link(".")), ("l", Node::Link(target))];
        assert_eq!(
            unsafe_name(&pair, &rules(), &entries),
            Some("l".to_owned()),
            "{target}"
        );
    }
    let plain = vec![("a.txt", Node::File("x\n")), ("l", Node::Link("a~b"))];
    assert_eq!(unsafe_name(&pair, &rules(), &plain), None);
}

#[test]
fn a_link_is_found_by_its_normalized_name_on_a_machine_that_keeps_case() {
    let pair = pair();
    // `caf\u{e9}` as one character, and the target as a letter and a mark: one name for the file
    // system, so the link on the way is found although case is kept.
    let entries = vec![
        ("caf\u{e9}", Node::Link(".")),
        ("l", Node::Link("cafe\u{301}/cafe\u{301}/../../x")),
    ];
    assert_eq!(unsafe_name(&pair, &rules(), &entries), Some("l".to_owned()));
}

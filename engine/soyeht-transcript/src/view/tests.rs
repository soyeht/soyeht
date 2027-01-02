use super::*;
use crate::draft::PermissionChoice;
use soyeht_protocol::{PermissionOptionKind, TurnStopReason};

fn user(id: &str, text: &str) -> Draft {
    Draft::User {
        id: id.into(),
        at: None,
        text: text.into(),
    }
}

fn tool(id: &str) -> Draft {
    Draft::Tool {
        id: id.into(),
        at: None,
        name: "Bash".into(),
        summary: "Bash  ls\n -la".into(),
    }
}

fn seqs(page: &Page) -> Vec<String> {
    page.items.iter().map(|item| item.seq.clone()).collect()
}

#[test]
fn a_tool_that_ends_comes_again_with_a_higher_seq_and_keeps_its_place() {
    let mut view = View::default();
    view.apply(
        vec![user("u", "hi"), tool("t"), user("v", "more")],
        0,
        false,
        false,
    );
    let first = view.page(None, None);
    assert_eq!(seqs(&first), ["1", "2", "3"]);
    assert_eq!(
        first.items[1].tool.as_ref().map(|t| t.title.as_str()),
        Some("Bash ls -la")
    );

    view.apply(
        vec![Draft::ToolResult {
            call_id: "t".into(),
            failed: false,
        }],
        0,
        false,
        false,
    );
    let after = view.page(Some(3), None);
    assert_eq!(after.items.len(), 1);
    assert_eq!(after.items[0].local_id, "t");
    assert_eq!(after.items[0].seq, "4");
    assert_eq!(
        after.items[0].tool.as_ref().map(|t| t.status.clone()),
        Some(ToolStatus::Completed)
    );
    // A client draws by `order`, the `seq` the item had when it appeared.
    let mut all = view.page(None, None).items;
    all.sort_by_key(|item| item.order.parse::<u64>().unwrap_or(0));
    assert_eq!(
        all.iter().map(|i| i.local_id.as_str()).collect::<Vec<_>>(),
        ["u", "t", "v"]
    );
}

#[test]
fn a_result_for_a_call_the_view_does_not_hold_changes_nothing() {
    let mut view = View::default();
    view.apply(
        vec![Draft::ToolResult {
            call_id: "gone".into(),
            failed: true,
        }],
        0,
        false,
        false,
    );
    assert_eq!(view.last_seq(), 0);
    assert!(view.page(None, None).items.is_empty());
}

/// A question about `call_id` that offers `choices`.
fn question(call_id: &str, choices: Vec<PermissionChoice>) -> Draft {
    Draft::Permission {
        id: "q".into(),
        at: None,
        call_id: call_id.into(),
        name: "Bash".into(),
        summary: "rm x".into(),
        truncated: false,
        choices,
    }
}

#[test]
fn a_question_is_answered_when_its_call_ends() {
    let mut view = View::default();
    view.apply(
        vec![question(
            "t",
            vec![PermissionChoice {
                keys: "1".into(),
                label: "Yes".into(),
                kind: PermissionOptionKind::AllowOnce,
            }],
        )],
        0,
        false,
        false,
    );
    let asked = view.page(None, None);
    let options = asked.items[0].options.as_ref().map(Vec::len);
    assert_eq!(options, Some(1));
    assert_eq!(
        asked.items[0].tool.as_ref().map(|t| t.status.clone()),
        Some(ToolStatus::Pending)
    );
    view.apply(
        vec![Draft::ToolResult {
            call_id: "t".into(),
            failed: false,
        }],
        0,
        false,
        false,
    );
    let answered = view.page(None, None);
    assert_eq!(answered.items[0].options.as_ref().map(Vec::len), Some(0));
}

#[test]
fn a_question_whose_line_was_cut_has_no_answers_and_says_so() {
    let choice = PermissionChoice {
        keys: "1".into(),
        label: "Yes".into(),
        kind: PermissionOptionKind::AllowOnce,
    };
    let mut view = View::default();
    let mut cut = question("t", vec![choice]);
    if let Draft::Permission { truncated, .. } = &mut cut {
        *truncated = true;
    }
    view.apply(vec![cut], 0, false, false);
    let item = &view.page(None, None).items[0];
    assert_eq!(item.options.as_ref().map(Vec::len), Some(0));
    assert_eq!(item.truncated, Some(true));
    // The line the view shows is one line of blanks collapsed, and it says when it is shorter.
    assert!(!summary_cut(&format!("a{}b", " ".repeat(500))));
    assert!(summary_cut(&"x".repeat(201)));
    assert!(!summary_cut(&"x".repeat(200)));
    // A line that is not one plain line is not what a person reads.
    for hidden in [
        "a\nb",
        "a\rb",
        "a\u{1b}b",
        "a\u{202e}b",
        "a\u{200b}b",
        "a\u{2028}b",
        "a\u{a0}b",
        "a\u{600}b",
        "a\u{1d173}b",
        "a\u{fe0f}b",
    ] {
        assert!(summary_cut(hidden), "{hidden:?}");
    }
    assert!(!summary_cut("echo 'héllo wörld'\t| wc"));
}

#[test]
fn pages_stop_at_the_limit_and_say_there_is_more() {
    let mut view = View::default();
    view.apply(
        (0..5).map(|n| user(&format!("u{n}"), "x")).collect(),
        0,
        false,
        false,
    );
    let page = view.page(Some(1), Some(2));
    assert_eq!(seqs(&page), ["2", "3"]);
    assert!(page.has_more);
    assert_eq!(page.last_seq, 5);
    let rest = view.page(Some(3), Some(10));
    assert_eq!(seqs(&rest), ["4", "5"]);
    assert!(!rest.has_more);
}

#[test]
fn the_oldest_items_are_let_go_past_the_window() {
    let mut view = View::default();
    let count = RENDERED_VIEW_WINDOW_ITEMS + 3;
    view.apply(
        (0..count).map(|n| user(&format!("u{n}"), "x")).collect(),
        0,
        false,
        false,
    );
    let all = view.page(None, Some(RENDERED_VIEW_PAGE_ITEMS));
    assert!(all.earlier);
    let held = view.page(Some(0), Some(usize::MAX));
    assert_eq!(held.items.len(), RENDERED_VIEW_PAGE_ITEMS);
    assert_eq!(held.items[0].local_id, "u3");
}

#[test]
fn a_client_that_never_had_an_item_let_go_takes_the_page_whole() {
    let mut view = View::default();
    view.apply(vec![tool("t0"), user("seen", "x")], 0, false, false);
    let held = view.last_seq();
    let many = |from: usize, to: usize| (from..to).map(|n| user(&format!("u{n}"), "x")).collect();
    let end = Draft::ToolResult {
        call_id: "t0".into(),
        failed: false,
    };
    view.apply(vec![end], 0, false, false);
    view.apply(many(0, RENDERED_VIEW_WINDOW_ITEMS), 0, false, false);
    // What went is what that client had: it only holds older items than the view.
    assert!(!view.page(Some(held), None).reset);

    view.apply(
        many(RENDERED_VIEW_WINDOW_ITEMS, RENDERED_VIEW_WINDOW_ITEMS + 2),
        0,
        false,
        false,
    );
    let whole = view.page(Some(held), Some(1));
    assert!(whole.reset);
    assert_eq!(whole.items[0].local_id, "u2");
    // The pages after the first are not a start again.
    let next = whole.items[0].seq.parse().ok();
    assert!(!view.page(next, None).reset);
}

#[test]
fn an_interrupted_turn_leaves_no_call_running() {
    let mut view = View::default();
    let mut question = question("t0", Vec::new());
    if let Draft::Permission { id, .. } = &mut question {
        *id = "q0".into();
    }
    let end = |reason| Draft::TurnEnd {
        id: "end".into(),
        at: None,
        reason,
    };
    let status = |view: &View| -> Vec<_> {
        let items = view.page(None, None).items.into_iter();
        items
            .filter_map(|item| item.tool)
            .map(|tool| tool.status)
            .collect()
    };
    // A call can go on in the background after a turn that ended by itself.
    view.apply(
        vec![tool("t0"), end(TurnStopReason::EndTurn)],
        0,
        false,
        false,
    );
    assert_eq!(status(&view), [ToolStatus::InProgress]);
    view.apply(
        vec![question, end(TurnStopReason::Cancelled)],
        0,
        false,
        false,
    );
    assert_eq!(status(&view), [ToolStatus::Failed, ToolStatus::Failed]);
}

#[test]
fn a_cancelled_turn_settles_a_pending_question_without_a_tool_call() {
    let mut view = View::default();
    let allow = PermissionChoice {
        keys: "1".into(),
        label: "Allow".into(),
        kind: PermissionOptionKind::AllowOnce,
    };
    let cancel = Draft::TurnEnd {
        id: "end".into(),
        at: None,
        reason: TurnStopReason::Cancelled,
    };
    view.apply(vec![question("c1", vec![allow])], 0, false, false);
    assert!(view.asked_since(view.last_seq()));
    view.apply(vec![cancel], 0, false, false);
    let item = &view.page(None, None).items[0];
    assert_eq!(
        item.tool.as_ref().map(|t| t.status.clone()),
        Some(ToolStatus::Failed)
    );
    assert_eq!(item.options.as_ref().map(Vec::len), Some(0));
    assert!(!view.asked_since(view.last_seq()));
}

#[test]
fn a_long_batch_does_not_hold_items_past_the_window_while_applying() {
    let mut view = View::default();
    let mut drafts = vec![tool("t0")];
    drafts.extend((1..=RENDERED_VIEW_WINDOW_ITEMS).map(|n| user(&format!("u{n}"), "x")));
    drafts.push(Draft::ToolResult {
        call_id: "t0".into(),
        failed: false,
    });
    view.apply(drafts, 0, false, false);
    assert_eq!(view.last_seq(), (RENDERED_VIEW_WINDOW_ITEMS + 1) as u64);
}

#[test]
fn a_replaced_record_starts_the_view_again_and_tells_a_client_that_holds_the_old_one() {
    let mut view = View::default();
    view.apply(vec![user("a", "old")], 2, false, false);
    view.apply(vec![user("b", "new")], 1, true, true);
    let fresh = view.page(None, None);
    assert_eq!(fresh.items.len(), 1);
    assert_eq!(fresh.items[0].local_id, "b");
    assert!(fresh.earlier);
    assert_eq!(fresh.ignored, 1);
    // A client that read before the reset is told to drop what it holds; one that read after is not.
    assert!(view.page(Some(1), None).reset);
    assert!(!view.page(Some(fresh.last_seq), None).reset);
}

#[test]
fn a_long_text_is_cut_at_a_character_and_marked() {
    let mut view = View::default();
    let text = "é".repeat(RENDERED_VIEW_ITEM_BYTES);
    view.apply(vec![user("u", &text)], 0, false, false);
    let item = &view.page(None, None).items[0];
    let kept = item.text.as_deref().unwrap_or("");
    assert!(kept.len() <= RENDERED_VIEW_ITEM_BYTES);
    assert!(kept.chars().all(|c| c == 'é'));
    assert_eq!(item.truncated, Some(true));
}

#[test]
fn a_turn_end_carries_its_reason() {
    let mut view = View::default();
    view.apply(
        vec![Draft::TurnEnd {
            id: "e".into(),
            at: Some("2026-12-01T00:00:00Z".into()),
            reason: TurnStopReason::MaxTokens,
        }],
        0,
        false,
        false,
    );
    let item = &view.page(None, None).items[0];
    assert_eq!(item.stop_reason, Some(TurnStopReason::MaxTokens));
    assert_eq!(item.at.as_deref(), Some("2026-12-01T00:00:00Z"));
}

#[test]
fn a_rewind_drops_the_items_after_one_and_tells_a_client_that_holds_them() {
    let mut view = View::default();
    view.apply(
        vec![user("a", "1"), user("b", "2"), user("c", "3")],
        0,
        false,
        false,
    );
    let held = view.last_seq();
    view.apply(
        vec![Draft::Truncate {
            after: Some("a".into()),
        }],
        0,
        false,
        false,
    );

    // A client that holds the three is told to take the page whole, and the page is what is left.
    let page = view.page(Some(held), None);
    assert!(page.reset);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].local_id, "a");
    assert!(page.items[0].seq.parse::<u64>().unwrap_or(0) > held);
    // One that read after the rewind is not told again.
    assert!(!view.page(Some(page.last_seq), None).reset);

    // The conversation goes on from the rewind.
    view.apply(vec![user("d", "4")], 0, false, false);
    let ids: Vec<_> = view
        .page(None, None)
        .items
        .iter()
        .map(|i| i.local_id.clone())
        .collect();
    assert_eq!(ids, ["a", "d"]);
}

#[test]
fn a_rewind_to_nothing_or_to_an_item_the_view_does_not_hold_empties_it() {
    let mut view = View::default();
    view.apply(vec![user("a", "1")], 0, false, false);
    view.apply(vec![Draft::Truncate { after: None }], 0, false, false);
    assert!(view.page(None, None).items.is_empty());
    view.apply(vec![user("b", "2")], 0, false, false);
    view.apply(
        vec![Draft::Truncate {
            after: Some("gone".into()),
        }],
        0,
        false,
        false,
    );
    let page = view.page(None, None);
    assert!(page.items.is_empty() && page.earlier);
}

#[test]
fn a_page_stops_at_its_byte_budget_and_the_last_item_is_the_cursor() {
    let mut view = View::default();
    let long = "x".repeat(60_000);
    let drafts = (0..30).map(|n| user(&format!("m{n}"), &long)).collect();
    view.apply(drafts, 0, false, false);

    let mut after = None;
    let mut seen = Vec::new();
    loop {
        let page = view.page(after, None);
        let bytes = serde_json::to_vec(&page.items).map_or(usize::MAX, |raw| raw.len());
        assert!(
            bytes <= RENDERED_VIEW_PAGE_BYTES + page.items.len(),
            "{bytes} bytes"
        );
        assert!(!page.items.is_empty());
        seen.extend(page.items.iter().map(|item| item.local_id.clone()));
        if !page.has_more {
            break;
        }
        after = page.items.last().and_then(|item| item.seq.parse().ok());
    }
    assert_eq!(seen.len(), 30);
    assert_eq!(seen.first().map(String::as_str), Some("m0"));
    assert_eq!(seen.last().map(String::as_str), Some("m29"));
    // The first page was cut: 30 of these are far over a frame.
    assert!(view.page(None, None).has_more);
}

#[test]
fn what_a_record_names_is_cut_to_what_the_wire_allows() {
    let mut view = View::default();
    let long = "z".repeat(1000);
    view.apply(
        vec![
            Draft::Tool {
                id: long.clone(),
                at: Some(long.clone()),
                name: long.clone(),
                summary: "run".into(),
            },
            Draft::ToolResult {
                call_id: long.clone(),
                failed: false,
            },
        ],
        0,
        false,
        false,
    );
    let page = view.page(None, None);
    let item = &page.items[0];
    assert_eq!(item.local_id.chars().count(), 128);
    assert_eq!(item.at.as_deref().map(|at| at.chars().count()), Some(64));
    let tool = item.tool.as_ref();
    assert_eq!(
        tool.map(|tool| tool.tool_call_id.chars().count()),
        Some(128)
    );
    assert_eq!(
        tool.and_then(|tool| tool.kind.as_deref())
            .map(|kind| kind.chars().count()),
        Some(64)
    );
    // The result found the call under the cut id.
    assert_eq!(
        tool.map(|tool| tool.status.clone()),
        Some(soyeht_protocol::ToolStatus::Completed)
    );
}

#[test]
fn a_reset_forgets_that_the_old_record_had_history_before_it() {
    let mut view = View::default();
    view.apply(vec![user("a", "1")], 0, false, true);
    assert!(view.page(None, None).earlier);
    view.apply(vec![user("b", "2")], 0, true, false);
    assert!(!view.page(None, None).earlier);
    // A reset that finds the new record cut says so.
    view.apply(vec![user("c", "3")], 0, true, true);
    assert!(view.page(None, None).earlier);
}

#[test]
fn the_answers_of_a_question_are_bounded_and_none_is_cut() {
    let choice = |keys: &str, label: &str| PermissionChoice {
        keys: keys.into(),
        label: label.into(),
        kind: PermissionOptionKind::AllowOnce,
    };
    let mut choices = vec![
        choice("1", &"n".repeat(500)),
        // Keys too long for the wire are dropped whole, not shortened to something else.
        choice(&"1".repeat(RENDERED_VIEW_CHOICE_KEYS_BYTES + 1), "long"),
        choice("", "empty"),
    ];
    choices.extend((0..20).map(|index| choice(&index.to_string(), "more")));
    let mut view = View::default();
    view.apply(vec![question("t", choices)], 0, false, false);
    let page = view.page(None, None);
    let options = page.items[0].options.clone().unwrap_or_default();
    assert_eq!(options.len(), RENDERED_VIEW_CHOICES);
    assert_eq!(options[0].option_id, "1");
    assert_eq!(
        options[0].name.chars().count(),
        RENDERED_VIEW_CHOICE_LABEL_CHARS
    );
    assert!(options.iter().all(
        |option| option.option_id.len() <= RENDERED_VIEW_CHOICE_KEYS_BYTES
            && !option.option_id.is_empty()
    ));
    assert!(view.holds_item("q") && !view.holds_item("other"));
}

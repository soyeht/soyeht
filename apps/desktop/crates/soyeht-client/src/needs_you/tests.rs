use super::*;
use crate::testing::{cases, pane, strings, text, vector, workspace};
use serde_json::{Value, json};
use soyeht_protocol::{ElicitationRequest, EventName, PermissionRequest};

fn pane_state_named(name: &str) -> PaneState {
    serde_json::from_value(json!(name)).unwrap()
}

fn unseen(value: &Value) -> Option<Unseen> {
    match value.as_str() {
        None => None,
        Some("reply") => Some(Unseen::Reply),
        Some("failure") => Some(Unseen::Failure),
        Some(other) => panic!("{other}"),
    }
}

fn state_named(name: &str) -> State {
    *[State::NeedsYou, State::Error, State::Working, State::Done]
        .iter()
        .find(|state| state_id(**state) == name)
        .unwrap()
}

fn state_id(state: State) -> &'static str {
    match state {
        State::NeedsYou => "needs_you",
        State::Error => "error",
        State::Working => "working",
        State::Done => "done",
    }
}

#[test]
fn the_shortcut_and_the_words_are_the_shared_vector() {
    let vector = vector("needs-you");
    assert_eq!(
        SHORTCUT_KEY.to_string(),
        vector["shortcut"]["key"].as_str().unwrap()
    );
    for state in [State::NeedsYou, State::Error, State::Working, State::Done] {
        assert_eq!(
            state.label(),
            vector["labels"][state_id(state)].as_str().unwrap()
        );
    }
    let order: Vec<&str> = [State::NeedsYou, State::Error, State::Working, State::Done]
        .into_iter()
        .map(state_id)
        .collect();
    assert_eq!(order, strings(&vector["order"]));
}

#[test]
fn a_pane_state_gives_the_state_of_the_shared_vector() {
    let mut named = std::collections::HashSet::new();
    for case in cases("needs-you", "states") {
        let pane = pane_state_named(text(&case["paneState"]));
        named.insert(text(&case["paneState"]).to_owned());
        assert_eq!(
            state_of(
                pane,
                case["request"].as_bool().unwrap(),
                unseen(&case["unseen"])
            ),
            state_named(text(&case["state"])),
            "{}",
            text(&case["name"])
        );
    }
    assert_eq!(named.len(), 9, "every pane state has a case");
}

#[test]
fn a_turn_that_ended_leaves_what_the_shared_vector_says() {
    for case in cases("needs-you", "outcomes") {
        let reason: TurnStopReason = serde_json::from_value(case["stopReason"].clone()).unwrap();
        assert_eq!(unseen_after(&reason), unseen(&case["unseen"]), "{reason:?}");
    }
}

fn ended(state: &mut crate::State, reason: &str) {
    state
        .agent_notification(
            EventName::PaneTurnEnded,
            json!({"paneId": "p", "stopReason": reason}),
        )
        .unwrap();
}

/// The window draws the panes of the selected workspace, or none.
fn show(state: &mut crate::State, shown: bool) {
    state.show(if shown {
        crate::InView::All
    } else {
        crate::InView::Nothing
    });
}

#[test]
fn the_marks_of_a_pane_follow_the_shared_vector() {
    for case in cases("needs-you", "marks") {
        let mut state = crate::testing::connected(&[("p", "agent")]);
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            match text(&step["event"]) {
                "turn_ended" => {
                    show(&mut state, step["shown"].as_bool().unwrap());
                    ended(&mut state, text(&step["stopReason"]));
                }
                "shown" => show(&mut state, true),
                _ => {
                    let mut running = pane("p", "w", "agent");
                    running.state = PaneState::Working;
                    tell(&mut state, &running);
                }
            }
            assert_eq!(
                state.unseen.get("p").copied(),
                unseen(&step["unseen"]),
                "{}, step {index}",
                text(&case["name"])
            );
        }
    }
}

#[test]
fn a_line_is_made_as_the_shared_vector_says() {
    for case in cases("needs-you", "summaries") {
        let messages: Vec<TranscriptMessage> = case["messages"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, message)| {
                serde_json::from_value(json!({
                    "localId": format!("m{index}"), "generation": 1, "seq": index.to_string(),
                    "role": message["role"], "kind": message["kind"], "text": message["text"],
                    "complete": true
                }))
                .unwrap()
            })
            .collect();
        let source = LineSource {
            request_title: case["request"].as_str(),
            phrase: text(&case["phrase"]),
            messages: &messages,
        };
        assert_eq!(
            line(state_named(text(&case["state"])), &source),
            text(&case["summary"]),
            "{}",
            text(&case["name"])
        );
    }
}

#[test]
fn a_long_line_is_cut_with_an_ellipsis() {
    let extra = vector("needs-you")["clip"]["extra"].as_u64().unwrap() as usize;
    let cut = clipped(&"x".repeat(CAPS_INBOX_SUMMARY_CHARS + extra));
    assert_eq!(cut.chars().count(), CAPS_INBOX_SUMMARY_CHARS);
    assert!(cut.ends_with('\u{2026}'));
    let whole = "x".repeat(CAPS_INBOX_SUMMARY_CHARS);
    assert_eq!(clipped(&whole), whole);
}

#[test]
fn the_list_is_ordered_filtered_and_searched_as_the_shared_vector_says() {
    for case in cases("needs-you", "views") {
        let rows: Vec<Row> = case["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| Row {
                pane_id: text(&row["paneId"]).to_owned(),
                workspace_id: text(&row["workspace"]).to_owned(),
                workspace_name: text(&row["workspace"]).to_owned(),
                pane_name: text(&row["pane"]).to_owned(),
                state: state_named(text(&row["state"])),
                summary: text(&row["summary"]).to_owned(),
            })
            .collect();
        let filter = match text(&case["filter"]) {
            "all" => Filter::All,
            "needs_you" => Filter::NeedsYou,
            _ => Filter::Working,
        };
        let ids: Vec<String> = shown(&rows, filter, text(&case["query"]))
            .into_iter()
            .map(|row| row.pane_id)
            .collect();
        assert_eq!(ids, strings(&case["ids"]), "{}", text(&case["name"]));
        let needing = rows.iter().filter(|row| row.state == State::NeedsYou);
        assert_eq!(
            needing.count() as u64,
            case["needsYou"].as_u64().unwrap(),
            "{}",
            text(&case["name"])
        );
    }
}

#[test]
fn the_choice_follows_the_shared_vector() {
    for case in cases("needs-you", "choice") {
        let ids = strings(&case["ids"]);
        let listed: Vec<&str> = ids.iter().map(String::as_str).collect();
        assert_eq!(
            choice(
                &listed,
                case["current"].as_str(),
                case["step"].as_i64().unwrap() as isize
            ),
            case["chosen"].as_str(),
            "{}",
            text(&case["name"])
        );
    }
}

fn asking(state: &mut crate::State, pane_id: &str) {
    let view = state.agents.get_mut(pane_id).unwrap();
    view.permission = Some(
        serde_json::from_value::<PermissionRequest>(json!({
            "requestId": "r", "paneId": pane_id, "generation": 1, "promptId": "prompt",
            "title": "Run the tests?", "detail": "", "options": [], "expiresAt": "later"
        }))
        .unwrap(),
    );
    view.cards.elicitation = None::<ElicitationRequest>;
}

#[test]
fn the_rows_follow_the_workspaces_and_say_what_each_pane_asks() {
    let mut state = crate::testing::connected(&[("a", "agent"), ("b", "agent"), ("t", "terminal")]);
    asking(&mut state, "b");
    ended(&mut state, "end_turn");
    let rows = state.needs_you_rows();
    assert_eq!(
        rows.iter()
            .map(|row| row.pane_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"],
        "a plain shell is not listed"
    );
    assert_eq!(rows[1].state, State::NeedsYou);
    assert_eq!(rows[1].summary, "Run the tests?");
    assert_eq!(rows[1].workspace_name, workspace("w").name);
    assert_eq!(state.needs_you_count(), 1);
}

#[test]
fn a_pane_is_listed_as_the_shared_vector_says() {
    for case in cases("needs-you", "panes") {
        let pane = described(&case);
        let mut state = crate::testing::connected(&[]);
        state.panes = vec![pane];
        if let Some(left) = unseen(&case["unseen"]) {
            state.unseen.insert("p".to_owned(), left);
        }
        let listed = state.needs_you_rows();
        assert_eq!(
            listed.first().map(|row| state_id(row.state)),
            case["state"].as_str(),
            "{}",
            text(&case["name"])
        );
    }
}

/// The pane a case describes: its mode (a terminal when left out), its state and whether a known
/// harness runs in it (one does when left out).
fn described(case: &Value) -> Pane {
    let mode = case["mode"].as_str().unwrap_or("terminal");
    let mut pane = pane(case["paneId"].as_str().unwrap_or("p"), "w", mode);
    pane.state = pane_state_named(text(&case["paneState"]));
    if mode == "terminal" && case["harness"].as_bool().unwrap_or(true) {
        pane.terminal_harness =
            Some(serde_json::from_value(json!({"id": "harness", "name": "Harness"})).unwrap());
    }
    pane
}

/// The first view of a connection: the workspaces `w` and `other`, and `panes` in `w`.
fn connect(state: &mut crate::State, panes: Vec<Pane>) {
    state.apply(crate::Event::Connected(crate::Snapshot {
        workspaces: vec![workspace("w"), workspace("other")],
        panes,
        ..crate::Snapshot::default()
    }));
}

/// Tells a change of a pane the way the engine does: the pane, then its state.
fn tell(state: &mut crate::State, pane: &Pane) {
    state.apply(crate::testing::event(
        EventName::PaneUpdated,
        json!({"pane": pane}),
    ));
    state.apply(crate::testing::event(
        EventName::PaneStateChanged,
        json!({"paneId": pane.pane_id, "state": pane.state, "source": pane.source,
            "confidence": pane.confidence, "phrase": pane.phrase}),
    ));
}

#[test]
fn the_marks_of_a_terminal_follow_the_shared_vector() {
    for case in cases("needs-you", "terminalMarks") {
        let mut state = crate::State::default();
        connect(&mut state, Vec::new());
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let shown = step["shown"].as_bool().unwrap();
            show(&mut state, shown);
            match text(&step["event"]) {
                "change" => tell(&mut state, &described(step)),
                "snapshot" => connect(&mut state, vec![described(step)]),
                _ => {}
            }
            assert_eq!(
                state.unseen.get("p").copied(),
                unseen(&step["unseen"]),
                "{}, step {index}",
                text(&case["name"])
            );
        }
    }
}

#[test]
fn the_badges_count_as_the_shared_vector_says() {
    for case in cases("needs-you", "badges") {
        let panes = case["panes"].as_array().unwrap();
        let mut state = crate::State::default();
        connect(&mut state, panes.iter().map(described).collect());
        for pane in panes.iter().filter(|pane| pane["request"] == true) {
            asking(&mut state, text(&pane["paneId"]));
        }
        let (needing, requests) = (&case["needsYou"], &case["requests"]);
        assert_eq!(json!(state.needs_you_count()), *needing);
        assert_eq!(json!(state.waiting_requests(None)), *requests);
        assert_eq!(
            json!(state.attention().len()),
            *requests,
            "and notifications"
        );
    }
}

#[test]
fn the_row_of_a_terminal_says_the_engines_phrase_in_the_place_of_its_pane() {
    let mut state = crate::State::default();
    let mut waits = described(&json!({"paneId": "t", "paneState": "waiting_for_you"}));
    waits.phrase = "Asks for permission".to_owned();
    connect(&mut state, vec![waits, pane("a", "w", "agent")]);
    asking(&mut state, "a");
    let rows = shown(&state.needs_you_rows(), Filter::NeedsYou, "");
    let ids: Vec<&str> = rows.iter().map(|row| row.pane_id.as_str()).collect();
    assert_eq!(
        ids,
        ["t", "a"],
        "in the order of the panes, not agents first"
    );
    assert_eq!(rows[0].summary, "Asks for permission");
    assert_eq!(rows[0].workspace_name, "w");
}

#[test]
fn a_terminal_that_closed_leaves_no_mark() {
    for away in [false, true] {
        let mut state = crate::State::default();
        connect(&mut state, Vec::new());
        for name in ["working", "idle"] {
            tell(&mut state, &described(&json!({"paneState": name})));
        }
        assert_eq!(state.needs_you_count(), 1);
        if away {
            connect(&mut state, Vec::new());
        } else {
            state.apply(crate::testing::event(
                EventName::PaneClosed,
                json!({"paneId": "p", "workspaceId": "w"}),
            ));
        }
        assert!(state.unseen.is_empty(), "away: {away}");
    }
}

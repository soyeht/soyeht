//! `contracts/vectors/avatar-pane.json`: the rules of an avatar pane, which the Apple clients pass
//! too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_protocol::TranscriptMessage;
use soyeht_voice::{
    Face, Mode, ReplyDiff, SpeechGate, VoiceTurnPhase, caption, face, mode, prompt_for,
};

const VECTORS: &str = include_str!("../../../../../contracts/vectors/avatar-pane.json");

fn cases(key: &str) -> Vec<Value> {
    let vector: Value = serde_json::from_str(VECTORS).unwrap();
    let cases = vector[key].as_array().unwrap().clone();
    assert!(!cases.is_empty(), "no cases under {key}");
    cases
}

fn name(case: &Value) -> &str {
    case["name"].as_str().unwrap()
}

/// A message of the vector, as the wire carries it.
fn message(entry: &Value) -> TranscriptMessage {
    let subagent = entry["subagent"].as_bool().unwrap_or(false);
    serde_json::from_value(json!({
        "localId": entry["id"], "generation": 1, "seq": entry["seq"], "role": entry["role"],
        "kind": entry["kind"], "text": entry["text"], "complete": entry["complete"],
        "subagentId": subagent.then_some("sub"),
    }))
    .unwrap()
}

fn messages(entries: &Value) -> Vec<TranscriptMessage> {
    entries.as_array().unwrap().iter().map(message).collect()
}

/// The replies the pane holds, named by their ids alone.
fn held(ids: &Value) -> Vec<TranscriptMessage> {
    ids.as_array()
        .unwrap()
        .iter()
        .map(|id| {
            message(&json!({"id": id, "role": "assistant", "kind": "message",
                "text": "x", "complete": true, "seq": "1"}))
        })
        .collect()
}

/// The updates a step of the vector expects.
fn expect_updates(got: &[Value], step: &Value, case: &Value, index: usize) {
    let expected = step["updates"].as_array().unwrap();
    assert_eq!(got, expected.as_slice(), "{}, step {index}", name(case));
}

fn phase(word: &str) -> VoiceTurnPhase {
    match word {
        "off" => VoiceTurnPhase::Off,
        "waiting" => VoiceTurnPhase::Waiting,
        "hearing" => VoiceTurnPhase::Hearing,
        "deciding" => VoiceTurnPhase::Deciding,
        "finalizing" => VoiceTurnPhase::Finalizing,
        "waitingReply" => VoiceTurnPhase::WaitingReply,
        "probingWait" => VoiceTurnPhase::ProbingWait,
        "playing" => VoiceTurnPhase::Playing,
        "probing" => VoiceTurnPhase::Probing,
        other => panic!("a phase the contract does not have: {other}"),
    }
}

fn face_named(word: &str) -> Face {
    match word {
        "idle" => Face::Idle,
        "listening" => Face::Listening,
        "thinking" => Face::Thinking,
        "speaking" => Face::Speaking,
        other => panic!("a face the contract does not have: {other}"),
    }
}

#[test]
fn the_mode_follows_the_voice_the_speaker_and_the_stage() {
    for case in cases("mode") {
        let expected = match case["mode"].as_str().unwrap() {
            "off" => Mode::Off,
            "speaking" => Mode::Speaking,
            "listening" => Mode::Listening,
            other => panic!("a mode the contract does not have: {other}"),
        };
        let got = mode(
            case["voiceOn"].as_bool().unwrap(),
            case["speakReplies"].as_bool().unwrap(),
            case["stageShown"].as_bool().unwrap(),
        );
        assert_eq!(got, expected, "{}", name(&case));
    }
}

#[test]
fn the_caption_names_the_state_and_gives_way_to_a_notice() {
    for case in cases("caption") {
        let got = caption(
            face_named(case["face"].as_str().unwrap()),
            case["notice"].as_str(),
        );
        let expected = case["text"]
            .as_str()
            .map(|text| (text.to_owned(), case["isNotice"].as_bool().unwrap()));
        assert_eq!(got, expected, "{}", name(&case));
    }
}

#[test]
fn the_face_follows_the_phase_the_person_and_the_agent() {
    for case in cases("face") {
        let expected = face_named(case["face"].as_str().unwrap());
        let got = face(
            phase(case["phase"].as_str().unwrap()),
            case["hearsPerson"].as_bool().unwrap(),
            case["agentWorking"].as_bool().unwrap(),
        );
        assert_eq!(got, expected, "{}", name(&case));
    }
}

#[test]
fn the_agent_is_told_how_much_of_its_reply_was_heard() {
    for case in cases("prompt") {
        let heard = case["heard"].as_str();
        let got = prompt_for(case["text"].as_str().unwrap(), heard);
        assert_eq!(got, case["prompt"].as_str().unwrap(), "{}", name(&case));
    }
}

#[test]
fn the_replies_of_a_transcript_are_reported_as_they_grow() {
    for case in cases("replies") {
        let mut diff = ReplyDiff::with_history(&messages(&case["history"]));
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let got: Vec<Value> = diff
                .updates(&messages(&step["messages"]))
                .into_iter()
                .map(|u| json!({"id": u.id, "markdown": u.markdown, "final": u.is_final}))
                .collect();
            expect_updates(&got, step, &case, index);
        }
    }
}

#[test]
fn a_cancelled_turn_is_dropped_whole_and_history_is_not_spoken() {
    for case in cases("gate") {
        let mut gate = SpeechGate::default();
        gate.begin(&messages(&case["history"]));
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let active = step["activePrompt"].as_str();
            match step["op"].as_str().unwrap() {
                "cancel" => gate.cancel(&held(&step["ids"]), active),
                "admits" => {
                    let got = gate.admits(step["id"].as_str().unwrap(), active);
                    let expected = step["admitted"].as_bool().unwrap();
                    assert_eq!(got, expected, "{}, step {index}", name(&case));
                }
                other => panic!("an operation the vector does not have: {other}"),
            }
        }
    }
}

#[test]
fn a_pane_read_again_keeps_the_reply_that_was_spoken_and_the_cancellation() {
    for case in cases("reread") {
        let history = messages(&case["history"]);
        let mut diff = ReplyDiff::with_history(&history);
        let mut gate = SpeechGate::default();
        gate.begin(&history);
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let active = step["activePrompt"].as_str();
            match step["op"].as_str().unwrap() {
                "look" => {
                    let got: Vec<Value> = diff
                        .updates(&messages(&step["messages"]))
                        .into_iter()
                        .map(|reply| {
                            let spoken = gate.admits(&reply.id, active);
                            json!({"id": reply.id, "final": reply.is_final, "spoken": spoken})
                        })
                        .collect();
                    expect_updates(&got, step, &case, index);
                }
                "reread" => gate.skip_unknown(&messages(&step["messages"]), &diff),
                "begin" => gate.begin(&messages(&step["messages"])),
                "cancel" => gate.cancel(&held(&step["ids"]), active),
                other => panic!("an operation the vector does not have: {other}"),
            }
        }
    }
}

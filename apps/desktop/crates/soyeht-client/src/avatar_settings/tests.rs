//! The avatar screen's rules, against the vectors the Mac's `AvatarSettingsModel` passes as well
//! (`contracts/vectors/avatar-settings.json`), and the flow of a save through the replica.

use super::*;
use crate::{
    Effect, State,
    commands::Command as Request,
    testing,
    testing::{avatar, vector},
};
use serde_json::json;
use soyeht_protocol::{ErrorKind, HarnessInfo};

fn harness(id: &str, available: bool) -> HarnessInfo {
    serde_json::from_value(json!({"id": id, "name": id, "available": available,
        "capabilities": [], "options": [], "authMethods": []}))
    .unwrap()
}

/// The binding of `w` that hears in Portuguese with Whisper and speaks with Kokoro.
fn binding(revision: &str, persona: &str) -> soyeht_protocol::AvatarBinding {
    let mut bound = testing::binding(revision, persona);
    bound.hearing =
        serde_json::from_value(json!({"providerId": "whisper", "language": "pt-BR"})).ok();
    bound.voice =
        serde_json::from_value(json!({"providerId": "kokoro", "voiceId": "af_heart"})).ok();
    bound
}

fn row(id: &str, usable: bool) -> ProviderRow {
    ProviderRow {
        id: id.to_owned(),
        name: id.to_owned(),
        summary: String::new(),
        unavailable_reason: (!usable).then(|| "Not here.".to_owned()),
        needs_model: false,
        disclosure: None,
        license_label: None,
    }
}

pub(super) fn choices() -> Choices {
    Choices {
        hearing: vec![
            HearingOption {
                row: row("whisper", true),
                languages: vec!["en".into(), "pt-BR".into()],
            },
            HearingOption {
                row: row("cloud.hear", false),
                languages: Vec::new(),
            },
        ],
        voices: vec![
            VoiceOption {
                row: row("kokoro", true),
                voices: vec![
                    VoiceChoice {
                        id: "af_heart".into(),
                        name: "Heart".into(),
                        language: "en-US".into(),
                    },
                    VoiceChoice {
                        id: "bm_george".into(),
                        name: "George".into(),
                        language: "en-GB".into(),
                    },
                ],
            },
            VoiceOption {
                row: row("cloud.say", false),
                voices: Vec::new(),
            },
        ],
    }
}

/// A replica that is connected, holds the library, the agents, and the binding of `w` when asked.
pub(super) fn replica(bound: bool) -> State {
    let mut state = testing::connected(&[]);
    state.apply(crate::Event::Harnesses(
        vec![harness("claude", true), harness("old", false)],
        None,
    ));
    let mut bindings = Vec::new();
    if bound {
        bindings.push(binding("3", "Be brief."));
    }
    state.apply(crate::Event::Avatars(
        serde_json::from_value(json!({"avatars": [avatar("a1", "Ada"), avatar("a2", "Bo")],
            "bindings": bindings}))
        .unwrap(),
    ));
    state
}

fn edit(state: &mut State, change: impl FnOnce(&mut Sheet, &Facts)) {
    state.edit_avatar_settings(&choices(), change);
}

pub(super) fn sheet(state: &State) -> &Sheet {
    state.avatar_settings().unwrap()
}

fn can_save(state: &State) -> bool {
    let choices = choices();
    sheet(state).can_save(&state.avatar_facts(&choices))
}

fn blocker(state: &State) -> Option<Blocker> {
    let choices = choices();
    sheet(state).blocker(&state.avatar_facts(&choices))
}

pub(super) fn sent(effects: &[Effect]) -> Vec<&Command> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(Request::Avatar(command)) => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn what_stops_save_is_said_as_the_vector_says() {
    let all = [
        ("noAvatar", Blocker::NoAvatar),
        ("noAgent", Blocker::NoAgent),
        ("agentNotReady", Blocker::AgentNotReady),
        ("nameBlank", Blocker::NameBlank),
        ("nameTooLong", Blocker::NameTooLong),
        ("personaTooLong", Blocker::PersonaTooLong),
        ("hearingNotReady", Blocker::HearingNotReady),
        ("voiceNotReady", Blocker::VoiceNotReady),
    ];
    let cases = testing::cases("avatar-settings", "blockers");
    assert_eq!(cases.len(), all.len());
    for case in cases {
        let named = case["blocker"].as_str().unwrap();
        let (_, blocker) = all.iter().find(|(name, _)| *name == named).unwrap();
        assert_eq!(
            blocker.explanation(),
            case["text"].as_str().unwrap(),
            "{named}"
        );
    }
}

#[test]
fn the_suggested_persona_the_sample_line_and_a_provider_of_another_device_are_said_as_the_vector_says()
 {
    let vector = vector("avatar-settings");
    assert_eq!(PERSONA_SUGGESTION, vector["persona"].as_str().unwrap());
    for case in testing::cases("avatar-settings", "samples") {
        assert_eq!(
            sample_line(case["name"].as_str().unwrap()),
            case["text"].as_str().unwrap()
        );
    }
    let elsewhere = ProviderRow::elsewhere(vector["elsewhere"]["id"].as_str().unwrap());
    assert_eq!(
        elsewhere.name,
        vector["elsewhere"]["name"].as_str().unwrap()
    );
    assert_eq!(
        elsewhere.summary,
        vector["elsewhere"]["summary"].as_str().unwrap()
    );
    assert_eq!(
        elsewhere.unavailable_reason.as_deref(),
        vector["elsewhere"]["reason"].as_str()
    );
    assert!(!elsewhere.is_usable());
}

#[test]
fn a_workspace_with_no_avatar_starts_from_the_agent_and_the_first_hearing_and_voice_that_work() {
    let mut state = replica(false);
    let effects = state.open_avatar_settings("w", &choices());
    let start = &sheet(&state).draft;
    assert_eq!(start.harness, "claude");
    assert_eq!(start.hearing_provider, "whisper");
    assert_eq!(
        (start.voice_provider.as_str(), start.voice_id.as_str()),
        ("kokoro", "af_heart")
    );
    assert_eq!(start.persona, PERSONA_SUGGESTION);
    // The models of the agent are asked for, and nothing is saved before something is chosen.
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Send(Request::LoadCatalogue { harness }) if harness == "claude"
    )));
    assert_eq!(blocker(&state), Some(Blocker::NoAvatar));
    assert!(!can_save(&state));
}

#[test]
fn a_workspace_with_an_avatar_starts_from_its_binding_and_has_nothing_to_save() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    let start = &sheet(&state).draft;
    assert_eq!(
        (start.avatar_id.as_str(), start.persona.as_str()),
        ("a1", "Be brief.")
    );
    assert_eq!(start.hearing_language, "pt-BR");
    assert!(blocker(&state).is_none() && !can_save(&state));
}

#[test]
fn what_blocks_save_is_found_in_the_order_the_screen_lists_it() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, facts| sheet.set_name("   ", facts));
    assert_eq!(blocker(&state), Some(Blocker::NameBlank));
    edit(&mut state, |sheet, facts| {
        sheet.set_name(&"x".repeat(81), facts)
    });
    assert_eq!(blocker(&state), Some(Blocker::NameTooLong));
    edit(&mut state, |sheet, facts| sheet.set_name("Ada", facts));
    assert!(blocker(&state).is_none());
    state.choose_avatar_harness("old");
    assert_eq!(blocker(&state), Some(Blocker::AgentNotReady));
    state.choose_avatar_harness("");
    assert_eq!(blocker(&state), Some(Blocker::NoAgent));
    state.choose_avatar_harness("claude");
    edit(&mut state, |sheet, _| {
        sheet.draft.persona = "p".repeat(16_001)
    });
    assert_eq!(blocker(&state), Some(Blocker::PersonaTooLong));
    edit(&mut state, |sheet, _| {
        sheet.draft.persona.clear();
        sheet.draft.hearing_provider = "cloud.hear".to_owned();
    });
    assert_eq!(blocker(&state), Some(Blocker::HearingNotReady));
    edit(&mut state, |sheet, _| {
        sheet.draft.hearing_provider = "whisper".to_owned();
        sheet.draft.voice_provider = "cloud.say".to_owned();
    });
    assert_eq!(blocker(&state), Some(Blocker::VoiceNotReady));
    // A provider this device does not know is another device's, and blocks nothing.
    edit(&mut state, |sheet, _| {
        sheet.draft.voice_provider = "set-up-elsewhere".to_owned();
    });
    assert!(blocker(&state).is_none());
}

#[test]
fn choosing_a_hearing_or_a_voice_that_cannot_run_here_changes_nothing_and_a_usable_one_resets_its_detail()
 {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, _| {
        sheet.choose_hearing("cloud.hear", &choices());
        sheet.choose_voice_provider("cloud.say", &choices());
    });
    assert_eq!(sheet(&state).draft.hearing_provider, "whisper");
    assert_eq!(sheet(&state).draft.voice_provider, "kokoro");
    edit(&mut state, |sheet, _| {
        sheet.draft.voice_id = "bm_george".to_owned();
        sheet.choose_voice_provider("kokoro", &choices());
    });
    // The same provider again keeps its voice; the language of a hearing that stays is kept.
    assert_eq!(sheet(&state).draft.voice_id, "bm_george");
    assert_eq!(sheet(&state).draft.hearing_language, "pt-BR");
    assert_eq!(
        choices()
            .hearing_choices("elsewhere")
            .last()
            .map(|row| row.id.as_str()),
        Some("elsewhere")
    );
    assert_eq!(choices().voice_choices("kokoro").len(), 1);
}

#[test]
fn an_avatar_with_a_voice_of_its_own_brings_it_to_a_workspace_that_has_none_yet() {
    let mut state = replica(false);
    state.open_avatar_settings("w", &choices());
    let mut owned = avatar("a2", "Bo");
    owned.voice =
        serde_json::from_value(json!({"providerId": "kokoro", "voiceId": "bm_george"})).ok();
    edit(&mut state, |sheet, _| sheet.select(&owned, &choices()));
    assert_eq!(sheet(&state).draft.voice_id, "bm_george");
    assert_eq!(sheet(&state).draft.avatar_id, "a2");
}

#[test]
fn a_save_renames_the_avatar_when_its_name_changed_and_then_gives_the_workspace_the_avatar() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, facts| {
        sheet.set_name("Ada Lovelace", facts);
        sheet.draft.persona = "Be warm.".to_owned();
    });
    assert!(can_save(&state));
    let effects = state.save_avatar_settings(&choices());
    assert!(matches!(
        sent(&effects).as_slice(),
        [Command::Rename { avatar_id, name }] if avatar_id == "a1" && name == "Ada Lovelace"
    ));
    assert!(sheet(&state).is_saving() && !can_save(&state));
    let renamed = avatar("a1", "Ada Lovelace");
    let effects = state.apply(crate::Event::Avatar(Event::Renamed(renamed)));
    let [Command::Assign(assignment)] = sent(&effects).as_slice() else {
        panic!("the workspace is given the avatar next: {effects:?}");
    };
    assert_eq!(assignment.base_revision, "3");
    assert_eq!(assignment.persona, "Be warm.");
    assert_eq!(
        assignment
            .hearing
            .as_ref()
            .and_then(|h| h.language.as_deref()),
        Some("pt-BR")
    );
    assert_eq!(
        assignment.voice.as_ref().map(|v| v.voice_id.as_str()),
        Some("af_heart")
    );
    // The engine's answer is kept at once and closes the screen.
    let bound = serde_json::from_value(json!({"workspaceId": "w", "avatarId": "a1",
        "harness": "claude", "persona": "Be warm.", "revision": "4"}))
    .unwrap();
    state.apply(crate::Event::Avatar(Event::Assigned(bound)));
    assert!(state.avatar_settings().is_none());
    assert_eq!(
        state.avatars.binding_for("w").map(|b| b.revision.as_str()),
        Some("4")
    );
}

#[test]
fn a_save_that_changes_no_name_gives_the_avatar_at_once() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, _| {
        sheet.draft.persona = "Be warm.".to_owned()
    });
    let effects = state.save_avatar_settings(&choices());
    assert!(matches!(sent(&effects).as_slice(), [Command::Assign(_)]));
}

/// A workspace with an avatar whose person changed its persona and chose Save.
fn saved_with_persona(persona: &str) -> State {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, _| {
        persona.clone_into(&mut sheet.draft.persona)
    });
    state.save_avatar_settings(&choices());
    state
}

#[test]
fn a_binding_changed_elsewhere_is_taken_and_the_person_makes_the_change_again() {
    let mut state = saved_with_persona("Mine.");
    // Another device bound the workspace meanwhile.
    state.avatars.record_binding(binding("4", "Theirs."));
    let stale = Command::Assign(Box::new(sheet(&state).assignment("3"))).failure(
        &crate::Error::Remote(soyeht_protocol::RpcError {
            code: -32000,
            message: "stale".to_owned(),
            data: soyeht_protocol::ErrorData {
                kind: ErrorKind::StaleVersion,
                detail: None,
                retry_after_sec: None,
                move_reason: None,
                side: None,
            },
        }),
    );
    state.apply(crate::Event::Avatar(stale));
    assert_eq!(sheet(&state).draft.persona, "Theirs.");
    assert!(!sheet(&state).has_changes() && !sheet(&state).is_saving());
    assert!(
        sheet(&state)
            .failure
            .as_deref()
            .unwrap()
            .contains("changed elsewhere")
    );
}

#[test]
fn another_refusal_keeps_the_draft_and_says_why() {
    let mut state = saved_with_persona("Mine.");
    let refused = Command::Assign(Box::new(sheet(&state).assignment("3")))
        .failure(&crate::Error::Disconnected);
    state.apply(crate::Event::Avatar(refused));
    assert_eq!(sheet(&state).draft.persona, "Mine.");
    assert!(sheet(&state).failure.is_some() && can_save(&state));
}

/// A plain picture of `width` by `height`, encoded as `format`.
fn picture(format: image::ImageFormat, width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut std::io::Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

fn png(width: u32, height: u32) -> Vec<u8> {
    picture(image::ImageFormat::Png, width, height)
}

#[test]
fn a_png_the_engine_takes_is_kept_as_it_is_and_another_picture_becomes_one() {
    let small = png(64, 48);
    let kept = AvatarPicture::prepare(&small).unwrap();
    assert_eq!(
        (kept.png.as_slice(), kept.width, kept.height),
        (small.as_slice(), 64, 48)
    );
    let converted = AvatarPicture::prepare(&picture(image::ImageFormat::Jpeg, 40, 40)).unwrap();
    assert_eq!(&converted.png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(kept.face().is_some());
    assert_eq!(
        AvatarPicture::prepare(b"not a picture"),
        Err(PictureFailure::Unreadable)
    );
    assert_eq!(
        AvatarPicture::prepare(&vec![0; FILE_LIMIT_BYTES + 1]),
        Err(PictureFailure::FileTooLarge)
    );
}

#[test]
fn a_picture_taller_than_the_limit_is_made_smaller() {
    let shrunk = AvatarPicture::prepare(&png(5_000, 8)).unwrap();
    assert!(shrunk.width <= 4_096 && shrunk.height >= 1);
}

#[test]
fn a_picture_is_added_with_a_name_and_then_chosen_for_the_workspace() {
    let mut state = replica(false);
    state.open_avatar_settings("w", &choices());
    assert!(
        state.add_avatar_picture().is_empty(),
        "no picture chosen yet"
    );
    state.avatar_picture_chosen(AvatarPicture::prepare(&png(32, 32)), "face.jpg");
    assert_eq!(sheet(&state).intake.name, "face.jpg");
    assert_eq!(sheet(&state).intake_blocker(2), None);
    let effects = state.add_avatar_picture();
    let [
        Command::Create {
            name,
            picture,
            face,
        },
    ] = sent(&effects).as_slice()
    else {
        panic!("one picture is added: {effects:?}");
    };
    assert_eq!(name, "face.jpg");
    assert!(!picture.is_empty() && face.is_some());
    assert!(sheet(&state).intake.working);
    let made = avatar("a3", "face.jpg");
    state.apply(crate::Event::Avatar(Event::Created(made)));
    assert_eq!(sheet(&state).draft.avatar_id, "a3");
    assert!(sheet(&state).intake.picture.is_none());
    assert_eq!(
        state.avatars.avatar("a3").map(|a| a.name.as_str()),
        Some("face.jpg")
    );
}

#[test]
fn a_picture_that_cannot_be_read_or_added_says_so_and_the_screen_stays() {
    let mut state = replica(false);
    state.open_avatar_settings("w", &choices());
    state.avatar_picture_chosen(Err(PictureFailure::Unreadable), "x");
    assert_eq!(
        sheet(&state).intake.failure.as_deref(),
        Some(PictureFailure::Unreadable.message())
    );
    state.avatar_picture_chosen(AvatarPicture::prepare(&png(8, 8)), "x");
    state.add_avatar_picture();
    let refused = Command::Create {
        name: "x".into(),
        picture: Vec::new(),
        face: None,
    }
    .failure(&crate::Error::Disconnected);
    state.apply(crate::Event::Avatar(refused));
    assert!(!sheet(&state).intake.working && sheet(&state).intake.failure.is_some());
    assert!(
        sheet(&state).intake.picture.is_some(),
        "the picture stays to try again"
    );
}

#[test]
fn a_face_is_kept_in_a_file_named_by_a_plain_id_only() {
    let root = std::path::Path::new("/data");
    assert_eq!(
        face_file(root, "a-1_b").unwrap(),
        std::path::Path::new("/data/avatar-pictures/a-1_b.png")
    );
    assert!(face_file(root, "../x").is_none() && face_file(root, "").is_none());
}

#[test]
fn what_arrives_after_the_screen_opened_fills_in_what_a_workspace_with_no_avatar_starts_from() {
    let mut state = testing::connected(&[]);
    state.apply(crate::Event::Avatars(
        serde_json::from_value(json!({"avatars": [avatar("a1", "Ada")], "bindings": []})).unwrap(),
    ));
    // The agents and the catalogue of this device are not there yet.
    let nothing = Choices::default();
    state.open_avatar_settings("w", &nothing);
    assert!(state.settle_avatar_settings(&nothing).is_empty());
    assert!(
        sheet(&state).draft.harness.is_empty() && sheet(&state).draft.voice_provider.is_empty()
    );
    state.apply(crate::Event::Harnesses(vec![harness("claude", true)], None));
    let effects = state.settle_avatar_settings(&choices());
    assert_eq!(sheet(&state).draft.harness, "claude");
    assert_eq!(sheet(&state).draft.hearing_provider, "whisper");
    assert_eq!(sheet(&state).draft.voice_id, "af_heart");
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Send(Request::LoadCatalogue { harness }) if harness == "claude"
    )));
    // What the person chose is left alone, and what was filled in is nothing to save.
    edit(&mut state, |sheet, _| {
        sheet.draft.hearing_provider = "other".to_owned()
    });
    state.settle_avatar_settings(&choices());
    assert_eq!(sheet(&state).draft.hearing_provider, "other");
    assert_eq!(sheet(&state).saved.harness, "claude");
}

#[test]
fn the_voice_test_speaks_the_sample_line_with_the_chosen_voice_and_refuses_a_voice_that_is_not_ready()
 {
    let mut state = replica(true);
    let choices = choices();
    state.open_avatar_settings("w", &choices);
    let facts = state.avatar_facts(&choices);
    // The binding hears in Portuguese and speaks with Kokoro's Heart; the avatar is Ada.
    assert_eq!(
        sheet(&state).voice_test(&facts),
        Ok(VoiceTest {
            provider: "kokoro".to_owned(),
            voice: Some("af_heart".to_owned()),
            language: Some("pt-BR".to_owned()),
            line: sample_line("Ada"),
        })
    );
    edit(&mut state, |sheet, _| {
        sheet.draft.voice_provider = "cloud.say".to_owned();
    });
    let refused = sheet(&state).voice_test(&state.avatar_facts(&choices));
    let vector = vector("avatar-settings");
    assert_eq!(refused, Err(vector["voiceTestNotReady"].as_str().unwrap()));
    // No voice chosen at all is refused the same way.
    edit(&mut state, |sheet, _| sheet.draft.voice_provider.clear());
    assert_eq!(
        sheet(&state).voice_test(&state.avatar_facts(&choices)),
        Err(VOICE_TEST_NOT_READY)
    );
}

#[test]
fn a_hearing_language_is_named_in_its_own_words_as_the_vector_says() {
    let vector = vector("avatar-settings");
    for case in testing::cases("avatar-settings", "languageNames") {
        let tag = case["tag"].as_str().unwrap();
        assert_eq!(language_name(tag), case["name"].as_str().unwrap(), "{tag}");
    }
    let unknown = &vector["languageNameOfAnUnknownTag"];
    assert_eq!(
        language_name(unknown["tag"].as_str().unwrap()),
        unknown["name"].as_str().unwrap()
    );
}

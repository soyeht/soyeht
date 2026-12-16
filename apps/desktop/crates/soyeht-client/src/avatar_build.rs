//! What a client says of the face of an avatar while it is made and when it was not (contract 19
//! sections 7 and 10): the sentence of each failure kind, how a step of the build reads, and the line
//! an avatar pane shows in place of a face. The words are `contracts/vectors/avatar-build.json`,
//! which the Apple clients pass too.

use soyeht_protocol::AvatarBuild;

/// The line of a pane whose engine does not build faces, or knows nothing of this avatar.
const NO_PICTURE: &str = "This avatar has no picture on this device yet";
const NO_FACE: &str = "This avatar has no face yet.";
const MAKING: &str = "Making the face";
const ON_ITS_WAY: &str = "The face is on its way to this device.";
/// What an unknown failure kind says: the kind of any failure that is not listed.
const GENERIC_KIND: &str = "build_failed";

/// What each stage of the job is called: `generate` is the frames being made (contract 19 section 10),
/// the rest are the build's own (section 7).
const STAGES: [(&str, &str); 6] = [
    ("generate", "Making the pictures"),
    ("source", "Reading the picture"),
    ("frame", "Reading the pictures"),
    ("landmarks", "Finding the face"),
    ("mesh", "Shaping the mouth"),
    ("package", "Putting the face together"),
];

/// How the stage of a picture made again begins: the frame follows.
const REMAKE_PREFIX: &str = "remake:";

/// The sentence of each failure kind, in the order of the contract.
const FAILURES: [(&str, &str); 26] = [
    (
        "missing_frame",
        "One of the face's pictures is missing. Make the face again.",
    ),
    (
        "frame_size",
        "A picture of the face is not the size of the original. Make the face again.",
    ),
    (
        "no_face",
        "No face was found in the picture. Choose a picture with one face that looks at the camera.",
    ),
    (
        "face_too_small",
        "The face in the picture is too small. Choose a closer picture.",
    ),
    (
        "face_too_large",
        "The face fills too much of the picture. Choose a picture with more room around it.",
    ),
    (
        "lips_outside",
        "The mouth opens wider than the face can show. Make the face again.",
    ),
    (
        "face_near_edge",
        "The face is too close to the edge of the picture. Choose a picture with more room around it.",
    ),
    (
        "out_not_empty",
        "The place for the face was not empty. Try again.",
    ),
    (
        "model_missing",
        "The face models are not installed. Install them, then try again.",
    ),
    (
        "model_checksum",
        "A face model on the engine's computer is not the one expected. Install the face models again.",
    ),
    (
        "model_download",
        "The face models could not be downloaded. Check the connection and try again.",
    ),
    (
        "package",
        "The face that was made did not check out. Try again.",
    ),
    ("picture", "This picture cannot be used. Choose another."),
    (
        "runtime",
        "The face models could not start on the engine's computer.",
    ),
    (
        "unsupported",
        "Making a face is not available on the engine's system yet.",
    ),
    (
        "io",
        "The face could not be saved on the engine's computer. Check the free space and try again.",
    ),
    (
        "build_program_missing",
        "The program that makes the face is not installed with the engine.",
    ),
    ("build_failed", "The face could not be made. Try again."),
    ("timed_out", "Making the face took too long. Try again."),
    (
        "interrupted",
        "The engine stopped while the face was being made. Try again.",
    ),
    (
        "provider_unknown",
        "That image service is not one of the engine's. Choose another.",
    ),
    (
        "provider_settings",
        "The image service's address or model is not usable. Check it and try again.",
    ),
    (
        "provider_key",
        "The image service needs a key that is not stored on the engine's computer, or it refused the key.",
    ),
    (
        "provider_unreachable",
        "The image service could not be reached. Check that it is running and try again.",
    ),
    (
        "provider_failed",
        "The image service did not make the pictures. Try again.",
    ),
    (
        "picture_size",
        "The image service needs a picture whose sides are a multiple of 16 pixels. Choose another picture.",
    ),
];

/// The last `avatar.build.progress` heard for an avatar: what the job is doing, and how far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStep {
    pub stage: String,
    pub done: u32,
    pub total: u32,
}

/// The sentence of a failure kind; a kind this client does not know says what `build_failed` says.
pub fn failure_text(kind: &str) -> &'static str {
    failure_sentence(kind)
}

fn failure_sentence(kind: &str) -> &'static str {
    let named = |wanted: &str| {
        FAILURES
            .iter()
            .find(|(known, _)| *known == wanted)
            .map(|(_, sentence)| *sentence)
    };
    named(kind)
        .or_else(|| named(GENERIC_KIND))
        .unwrap_or(MAKING)
}

/// "Reading the pictures (4 of 28)"; a stage this client does not know is "Making the face", and a
/// step with no total says no count.
pub fn progress_text(step: &BuildStep) -> String {
    let label = match step
        .stage
        .strip_prefix(REMAKE_PREFIX)
        .filter(|id| !id.is_empty())
    {
        // A picture the build refused, made again (contract 19 section 10).
        Some(frame) => format!("Making picture {frame} again"),
        None => STAGES
            .iter()
            .find(|(stage, _)| *stage == step.stage)
            .map_or(MAKING, |(_, label)| *label)
            .to_owned(),
    };
    if step.total == 0 {
        label
    } else {
        format!("{label} ({} of {})", step.done, step.total)
    }
}

/// What a pane says in place of a face the device does not have, from what the engine says of the
/// avatar's build (`None` for an engine that does not build) and the last step it reported.
pub fn face_caption(build: Option<&AvatarBuild>, step: Option<&BuildStep>) -> String {
    let Some(build) = build else {
        return NO_PICTURE.to_owned();
    };
    match build.state.as_str() {
        "none" => NO_FACE.to_owned(),
        "building" => step.map_or_else(|| MAKING.to_owned(), progress_text),
        "ready" => ON_ITS_WAY.to_owned(),
        // `failed`, and any state this client does not know: an open string reads as a failure.
        _ => failure_sentence(build.failure.as_deref().unwrap_or(GENERIC_KIND)).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, vector};
    use serde_json::Value;

    fn build_of(value: &Value) -> Option<AvatarBuild> {
        (!value.is_null()).then(|| serde_json::from_value(value.clone()).unwrap())
    }

    #[test]
    fn every_failure_kind_and_every_step_and_every_caption_is_said_as_the_vector_says() {
        let vector = vector("avatar-build");
        for case in cases("avatar-build", "failures") {
            let kind = case["kind"].as_str().unwrap();
            assert_eq!(
                failure_sentence(kind),
                case["text"].as_str().unwrap(),
                "{kind}"
            );
        }
        let unknown = &vector["unknownFailure"];
        assert_eq!(
            failure_sentence(unknown["kind"].as_str().unwrap()),
            unknown["text"].as_str().unwrap()
        );
        for case in cases("avatar-build", "progress") {
            let step = BuildStep {
                stage: case["stage"].as_str().unwrap().to_owned(),
                done: u32::try_from(case["done"].as_u64().unwrap()).unwrap(),
                total: u32::try_from(case["total"].as_u64().unwrap()).unwrap(),
            };
            assert_eq!(
                progress_text(&step),
                case["text"].as_str().unwrap(),
                "{step:?}"
            );
        }
        for case in cases("avatar-build", "captions") {
            let step = case.get("step").map(|step| BuildStep {
                stage: step["stage"].as_str().unwrap().to_owned(),
                done: u32::try_from(step["done"].as_u64().unwrap()).unwrap(),
                total: u32::try_from(step["total"].as_u64().unwrap()).unwrap(),
            });
            let build = build_of(&case["build"]);
            assert_eq!(
                face_caption(build.as_ref(), step.as_ref()),
                case["text"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn the_sentences_cover_the_kinds_of_the_contract_and_the_stages_of_the_events() {
        let schema: Value = serde_json::from_str(soyeht_protocol::SCHEMA).unwrap();
        let text = schema["$defs"]["AvatarBuild"]["properties"]["failure"]["description"]
            .as_str()
            .unwrap();
        let (_, after) = text.split_once("The kinds are: ").unwrap();
        let (list, _) = after.split_once(". Present").unwrap();
        let listed: Vec<&str> = list
            .split(", ")
            .map(|kind| kind.trim_matches('`'))
            .collect();
        let said: Vec<&str> = FAILURES.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(
            said, listed,
            "one sentence for each kind of the contract, in its order"
        );
        let stage =
            &schema["$defs"]["AvatarBuildProgressEvent"]["properties"]["stage"]["description"];
        for (name, _) in STAGES {
            assert!(
                stage.as_str().unwrap().contains(&format!("`{name}`")),
                "{name}"
            );
        }
    }
}

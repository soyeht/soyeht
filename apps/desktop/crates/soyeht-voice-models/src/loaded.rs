//! What the loop is given: the two models when they are installed and load, and the floor of each
//! when they are not (the loudness of the microphone; the pause alone), with the reason, as the Apple
//! clients' catalogues do. A model that is not there is not an error of the loop.

use crate::catalogue::{SILERO_VAD, SMART_TURN};
use crate::install::VoiceModelStore;
use crate::runtime::environment;
use crate::{SileroVoiceActivity, SmartTurnEndOfTurn};
use soyeht_voice::{EndOfTurn, EnergyVoiceActivity, SilenceEndOfTurn, VoiceActivity};
use std::sync::Arc;

/// The voice-activity model and the end-of-turn model of a loop, and why either is a floor.
pub struct LoadedModels {
    pub activity: Box<dyn VoiceActivity>,
    pub end_of_turn: Arc<dyn EndOfTurn>,
    /// One sentence for the person for each model that was not loaded.
    pub notes: Vec<String>,
}

/// Loads the models that `store` holds. Nothing is fetched: a model the person has not installed, or a
/// runtime that will not load, leaves the floor in its place.
pub fn load_installed_models(store: &VoiceModelStore) -> LoadedModels {
    let mut notes = Vec::new();
    let environment = match store.runtime_library() {
        Some(library) => match environment(&library) {
            Ok(environment) => Some(environment),
            Err(error) => {
                notes.push(error.to_string());
                None
            }
        },
        None => {
            notes.push("The ONNX Runtime is not installed.".to_owned());
            None
        }
    };
    let mut activity: Box<dyn VoiceActivity> = Box::new(EnergyVoiceActivity::default());
    let mut end_of_turn: Arc<dyn EndOfTurn> = Arc::new(SilenceEndOfTurn);
    if let Some(environment) = &environment {
        if store.is_installed(&SILERO_VAD) {
            match SileroVoiceActivity::load(environment, &store.model_path(&SILERO_VAD)) {
                Ok(model) => activity = Box::new(model),
                Err(error) => {
                    notes.push(format!("{error} The loudness of the microphone is used."))
                }
            }
        } else {
            notes.push(
                "Silero VAD is not installed: the loudness of the microphone is used.".to_owned(),
            );
        }
        if store.is_installed(&SMART_TURN) {
            match SmartTurnEndOfTurn::load(environment, &store.model_path(&SMART_TURN)) {
                Ok(model) => end_of_turn = Arc::new(model),
                Err(error) => notes.push(format!("{error} The pause alone ends a turn.")),
            }
        } else {
            notes.push("Smart Turn is not installed: the pause alone ends a turn.".to_owned());
        }
    }
    LoadedModels {
        activity,
        end_of_turn,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_nothing_installed_the_loop_gets_the_floor_and_the_reason() {
        let root = std::env::temp_dir().join(format!("soyeht-voice-loaded-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let loaded = load_installed_models(&VoiceModelStore::new(root));
        assert_eq!(loaded.notes, ["The ONNX Runtime is not installed."]);
        // The floors answer: a silent frame is not speech, and the pause alone ends a turn.
        let mut activity = loaded.activity;
        assert_eq!(
            activity.probability(&[0.0; soyeht_voice::FRAME_SAMPLES]),
            Ok(0.0)
        );
        assert_eq!(loaded.end_of_turn.is_complete(&[]), Ok(true));
    }
}

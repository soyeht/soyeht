//! The voice session of the avatar panes of this app (ADR 0166, slice 8a; contract 20, section 7): the
//! voice loop on this machine's microphone and loudspeaker, with the models and the providers the
//! person installed. The window makes one when a pane starts to talk (`Workbench::voice`); everything
//! that takes time (the speech runtime, the models, the devices) happens on the loop's own thread,
//! behind the session, so the window's drawing never waits for it.

use soyeht_voice::{
    Authorization, LoopSession, RecognitionSink, RefusedSession, SessionConfig, SessionFactory,
    SpeechError, SpeechRecognizer, SpeechRecognizing, SpeechSession, VoiceLoopOptions, VoicePorts,
    VoiceSession, Wake,
};
use soyeht_voice_audio::{CpalMicrophone, CpalSpeaker};
use soyeht_voice_models::{VoiceModelStore, load_installed_models};
use soyeht_voice_providers::{FileKeyVault, VoiceCatalogue};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// The pace of a voice that the person has not changed.
const NORMAL_PACE: f64 = 1.0;

/// The factory of the window's voice sessions. The models, the keys and the catalogue live under
/// `folder`, which the person's own account owns.
pub(crate) fn session_factory(folder: &Path) -> SessionFactory {
    let store = Arc::new(VoiceModelStore::new(folder.join("models")));
    let vault = Arc::new(FileKeyVault::new(folder.join("keys")));
    let catalogue = Arc::new(VoiceCatalogue::new(Arc::clone(&store), vault, &[]));
    Rc::new(
        move |config: &SessionConfig, wake: Wake| -> Box<dyn VoiceSession> {
            let (store, catalogue, config) =
                (Arc::clone(&store), Arc::clone(&catalogue), config.clone());
            let heard = config.clone();
            let ports = move || ports_of(&store, &catalogue, &config);
            let mut options = VoiceLoopOptions::half_duplex();
            options.session = SpeechSession {
                language: heard.language.clone(),
                vocabulary: Vec::new(),
            };
            match LoopSession::spawn(ports, options, &wake) {
                Ok(session) => Box::new(session),
                Err(error) => {
                    soyeht_platform::log::failure("voice.loop_not_started", &error);
                    Box::new(RefusedSession("The voice could not start.".to_owned()))
                }
            }
        },
    )
}

/// What the loop runs on, built on the loop's thread: the devices, the two models of the loop (or the
/// floor of each, with the reason logged), and the recognizer and the voice the avatar chose.
fn ports_of(
    store: &VoiceModelStore,
    catalogue: &VoiceCatalogue,
    config: &SessionConfig,
) -> Result<VoicePorts, String> {
    // The voice is needed to start at all: the loop reads the agent's replies aloud whether or not
    // the person talks. The recognizer is needed only to listen, so a recognizer that cannot be made
    // is a refusal at the first `listen` and leaves the reading aloud alone.
    let voice_provider = config
        .voice_provider
        .as_deref()
        .ok_or("This avatar has no voice chosen.")?;
    let synthesizer = catalogue
        .synthesizing(
            voice_provider,
            config.voice.as_deref(),
            config.language.as_deref(),
            NORMAL_PACE,
        )
        .map_err(|error| error.to_string())?;
    let recognizing: Box<dyn SpeechRecognizing> = match config.hearing_provider.as_deref() {
        None => Box::new(Refusing(
            "This avatar has no way of hearing you chosen.".to_owned(),
        )),
        Some(id) => match catalogue.recognizing(id) {
            Ok(recognizing) => recognizing,
            Err(error) => Box::new(Refusing(error.to_string())),
        },
    };
    let models = load_installed_models(store);
    for note in &models.notes {
        soyeht_platform::log::event("voice.model_note", &[("note", note)]);
    }
    Ok(VoicePorts {
        microphone: Box::new(CpalMicrophone::default()),
        speaker: Box::new(CpalSpeaker::default()),
        recognizing,
        synthesizer,
        activity: models.activity,
        end_of_turn: models.end_of_turn,
    })
}

/// A recognizer that says why it cannot listen, so the loop that only reads aloud still runs.
struct Refusing(String);

impl SpeechRecognizing for Refusing {
    fn authorize(&mut self) -> Authorization {
        Authorization::Unavailable(self.0.clone())
    }

    fn start(
        &mut self,
        _session: &SpeechSession,
        _events: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError> {
        Err(SpeechError(self.0.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_voice::VoiceTurnPhase;
    use std::time::Duration;

    fn made(config: SessionConfig, folder: &str) -> Box<dyn VoiceSession> {
        let folder = std::env::temp_dir().join(format!("soyeht-voice-session-{folder}"));
        let wake: Wake = Arc::new(|| {});
        session_factory(&folder)(&config, wake)
    }

    fn failure_of(session: &dyn VoiceSession) -> Option<String> {
        for _ in 0..2_000 {
            if let Some(failure) = session.failure() {
                return Some(failure);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn an_avatar_with_no_voice_chosen_does_not_start_and_says_so_without_blocking() {
        let mut session = made(SessionConfig::default(), "no-voice");
        // Both starts return at once: the reason arrives from the loop's thread.
        assert!(session.listen().is_ok());
        assert_eq!(
            failure_of(session.as_ref()).as_deref(),
            Some("This avatar has no voice chosen.")
        );
        assert_eq!(session.phase(), VoiceTurnPhase::Off);
    }

    #[test]
    fn a_voice_that_is_not_installed_is_the_reason_and_nothing_is_opened() {
        let config = SessionConfig {
            voice_provider: Some("kokoro".to_owned()),
            voice: Some("af_heart".to_owned()),
            ..SessionConfig::default()
        };
        let mut session = made(config, "not-installed");
        assert!(session.speak_only().is_ok());
        assert_eq!(
            failure_of(session.as_ref()).as_deref(),
            Some("Install the model first.")
        );
        assert_eq!(session.phase(), VoiceTurnPhase::Off);
    }
}

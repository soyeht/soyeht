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
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

/// The pace of a voice that the person has not changed.
const NORMAL_PACE: f64 = 1.0;

/// What every session of the window shares: where the models and the keys are, and the catalogue over
/// them, which keeps the models it has loaded. The catalogue is made by the first loop thread that
/// asks, not by the window's thread: it looks at the disk.
struct Shared {
    folder: PathBuf,
    store: Arc<VoiceModelStore>,
    catalogue: OnceLock<Arc<VoiceCatalogue>>,
}

impl Shared {
    fn catalogue(&self) -> &Arc<VoiceCatalogue> {
        self.catalogue.get_or_init(|| {
            let vault = Arc::new(FileKeyVault::new(self.folder.join("keys")));
            Arc::new(VoiceCatalogue::new(Arc::clone(&self.store), vault, &[]))
        })
    }
}

/// The factory of the window's voice sessions. The models, the keys and the catalogue live under
/// `folder`, which the person's own account owns.
pub(crate) fn session_factory(folder: &Path) -> SessionFactory {
    let shared = Arc::new(Shared {
        folder: folder.to_path_buf(),
        store: Arc::new(VoiceModelStore::new(folder.join("models"))),
        catalogue: OnceLock::new(),
    });
    Rc::new(
        move |config: &SessionConfig, wake: Wake| -> Box<dyn VoiceSession> {
            let (shared, config) = (Arc::clone(&shared), config.clone());
            let mut options = VoiceLoopOptions::half_duplex();
            options.session = SpeechSession {
                language: config.language.clone(),
                vocabulary: Vec::new(),
            };
            let ports = move || ports_of(&shared, &config);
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
/// floor of each, with the count logged), the voice the avatar chose, and its recognizer, which is
/// only made when the person first talks.
fn ports_of(shared: &Arc<Shared>, config: &SessionConfig) -> Result<VoicePorts, String> {
    // The voice is needed to start at all: the loop reads the agent's replies aloud whether or not
    // the person talks.
    let voice_provider = config
        .voice_provider
        .as_deref()
        .ok_or("This avatar has no voice chosen.")?;
    let synthesizer = shared
        .catalogue()
        .synthesizing(
            voice_provider,
            config.voice.as_deref(),
            config.language.as_deref(),
            NORMAL_PACE,
        )
        .map_err(|error| error.to_string())?;
    let models = load_installed_models(&shared.store);
    if !models.notes.is_empty() {
        // The sentences are for the person; the log keeps how many models fell back to the floor.
        soyeht_platform::log::event(
            "voice.models_on_the_floor",
            &[("notes", &models.notes.len().to_string())],
        );
    }
    Ok(VoicePorts {
        microphone: Box::new(CpalMicrophone::default()),
        speaker: Box::new(CpalSpeaker::default()),
        recognizing: Box::new(Hearing::new(
            Arc::clone(shared),
            config.hearing_provider.clone(),
        )),
        synthesizer,
        activity: models.activity,
        end_of_turn: models.end_of_turn,
    })
}

/// The recognizer of the avatar's binding, made at the first `authorize` (which the loop asks on its
/// own thread when the person first talks), so a session that only reads aloud never loads the
/// recognizer's model. One that cannot be made is a refusal with its reason, tried again at the next
/// `authorize`: the person may have installed the model since.
struct Hearing {
    shared: Arc<Shared>,
    provider: Option<String>,
    made: Option<Box<dyn SpeechRecognizing>>,
}

impl Hearing {
    fn new(shared: Arc<Shared>, provider: Option<String>) -> Self {
        Self {
            shared,
            provider,
            made: None,
        }
    }

    fn recognizing(&mut self) -> Result<&mut Box<dyn SpeechRecognizing>, String> {
        if self.made.is_none() {
            let id = self
                .provider
                .as_deref()
                .ok_or("This avatar has no way of hearing you chosen.")?;
            let made = self
                .shared
                .catalogue()
                .recognizing(id)
                .map_err(|error| error.to_string())?;
            self.made = Some(made);
        }
        self.made
            .as_mut()
            .ok_or_else(|| "The recognizer is not there.".to_owned())
    }
}

impl SpeechRecognizing for Hearing {
    fn authorize(&mut self) -> Authorization {
        match self.recognizing() {
            Ok(recognizing) => recognizing.authorize(),
            Err(reason) => Authorization::Unavailable(reason),
        }
    }

    fn start(
        &mut self,
        session: &SpeechSession,
        events: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError> {
        self.recognizing()
            .map_err(SpeechError)?
            .start(session, events)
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
    fn a_voice_that_is_not_installed_is_the_reason_and_the_session_stays_off() {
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

    #[test]
    fn the_recognizer_is_not_made_until_it_is_asked_for_and_says_why_when_it_cannot_be() {
        let folder = std::env::temp_dir().join("soyeht-voice-session-hearing");
        let shared = Arc::new(Shared {
            folder: folder.clone(),
            store: Arc::new(VoiceModelStore::new(folder.join("models"))),
            catalogue: OnceLock::new(),
        });
        let mut hearing = Hearing::new(Arc::clone(&shared), Some("whisper-small".to_owned()));
        // Nothing was built by making the port: neither the recognizer nor the catalogue.
        assert!(hearing.made.is_none() && shared.catalogue.get().is_none());
        assert_eq!(
            hearing.authorize(),
            Authorization::Unavailable("Install the model first.".to_owned())
        );
        let mut deaf = Hearing::new(shared, None);
        assert_eq!(
            deaf.authorize(),
            Authorization::Unavailable("This avatar has no way of hearing you chosen.".to_owned())
        );
    }
}

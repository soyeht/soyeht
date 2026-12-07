//! The catalogue of voice providers of the Windows and Linux app (ADR 0166, slice 8b): the providers
//! the app offers, how each is installed and checked, and how one becomes the loop's recognizer or
//! voice. The ids are the Apple clients': `kokoro` for the English voice, `cloud.<name>` for a
//! provider the person added; the local recognizer is `whisper-small`, which the Apple clients do
//! not have (they have Apple's speech and Nemotron).
//!
//! **No fallback.** The Apple catalogues start with the entry that needs no download, no key and no
//! network (Apple's own speech and voices), which the loop uses until the person installs another.
//! This system has none: the app ships no voice and no recognizer, and the platform's own (SAPI, speech
//! dispatcher) are not wired. So a recognizer or a voice that is not ready is an error with its reason
//! (`ProviderError`), the loop does not start, and the avatar only shows what the agent does; a reply
//! is never spoken by a voice the person did not choose.

use crate::cloud::{
    CloudRequests, CloudSpeechConfiguration, CurlTransport, Transport, clamp_speed,
};
use crate::descriptor::{
    Availability, RecognizerProvider, RecognizerSource, SynthesizerProvider, SynthesizerSource,
};
use crate::ports::{
    BufferedRecognizing, CloudTranscriber, CloudVoice, LocalTranscriber, LocalVoice, Transcriber,
};
use crate::vault::ProviderKeyVault;
use soyeht_platform::log;
use soyeht_voice::{SpeechRecognizing, SpeechSynthesizing};
use soyeht_voice_models::catalogue::PinnedModel;
use soyeht_voice_models::speech_catalogue::{KOKORO, WHISPER_SMALL};
use soyeht_voice_models::{
    InstallError, Kokoro, SpeechModel, SpeechModelError, VoiceModelStore, Whisper,
};
use std::sync::{Arc, Mutex, PoisonError};

/// Why a recognizer or a voice could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// The catalogue has no provider of that id.
    Unknown,
    /// The model is not installed: the person installs it first.
    NotInstalled,
    /// The runtime the local models need is not installed or will not load.
    Runtime,
    /// The model would not load.
    Model(SpeechModelError),
    /// The provider's configuration or key is not usable now, with the reason in words.
    Unavailable(String),
    /// The voice is not one of the provider's, or the language is not one it speaks.
    NoVoice,
}

impl ProviderError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NotInstalled => "not_installed",
            Self::Runtime => "runtime",
            Self::Model(_) => "model",
            Self::Unavailable(_) => "unavailable",
            Self::NoVoice => "no_voice",
        }
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => formatter.write_str("This provider is not in the list."),
            Self::NotInstalled => formatter.write_str("Install the model first."),
            Self::Runtime => {
                formatter.write_str("The ONNX Runtime is not installed, or cannot be loaded.")
            }
            Self::Model(error) => error.fmt(formatter),
            Self::Unavailable(reason) => formatter.write_str(reason),
            Self::NoVoice => formatter.write_str("No voice is available for this language."),
        }
    }
}

impl std::error::Error for ProviderError {}

impl soyeht_platform::log::Failure for ProviderError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}

/// The two local models, loaded once and kept.
#[derive(Default)]
struct Loaded {
    whisper: Option<Arc<Whisper>>,
    kokoro: Option<Arc<Kokoro>>,
}

pub struct VoiceCatalogue {
    store: Arc<VoiceModelStore>,
    vault: Arc<dyn ProviderKeyVault>,
    transport: Arc<dyn Transport>,
    recognizers: Vec<RecognizerProvider>,
    synthesizers: Vec<SynthesizerProvider>,
    loaded: Mutex<Loaded>,
}

impl VoiceCatalogue {
    /// The providers of this app and the cloud ones the person added, reached over the system's
    /// `curl`.
    pub fn new(
        store: Arc<VoiceModelStore>,
        vault: Arc<dyn ProviderKeyVault>,
        cloud: &[CloudSpeechConfiguration],
    ) -> Self {
        Self::with_transport(store, vault, Arc::new(CurlTransport), cloud)
    }

    pub(crate) fn with_transport(
        store: Arc<VoiceModelStore>,
        vault: Arc<dyn ProviderKeyVault>,
        transport: Arc<dyn Transport>,
        cloud: &[CloudSpeechConfiguration],
    ) -> Self {
        let mut recognizers = vec![RecognizerProvider::whisper(&WHISPER_SMALL)];
        let mut synthesizers = vec![SynthesizerProvider::kokoro(&KOKORO)];
        // An id already in the list is ignored, so the first one wins and a cloud provider never
        // takes the name of a local one.
        for configuration in cloud {
            if let Some(provider) = RecognizerProvider::cloud(configuration)
                && recognizers
                    .iter()
                    .all(|known| known.info.id != provider.info.id)
            {
                recognizers.push(provider);
            }
            if let Some(provider) = SynthesizerProvider::cloud(configuration)
                && synthesizers
                    .iter()
                    .all(|known| known.info.id != provider.info.id)
            {
                synthesizers.push(provider);
            }
        }
        Self {
            store,
            vault,
            transport,
            recognizers,
            synthesizers,
            loaded: Mutex::new(Loaded::default()),
        }
    }

    pub fn recognizers(&self) -> &[RecognizerProvider] {
        &self.recognizers
    }

    pub fn synthesizers(&self) -> &[SynthesizerProvider] {
        &self.synthesizers
    }

    fn requests(&self, configuration: &CloudSpeechConfiguration) -> CloudRequests {
        CloudRequests {
            configuration: configuration.clone(),
            vault: self.vault.clone(),
            transport: self.transport.clone(),
        }
    }

    /// Whether the provider can run on this system now, short of an install: a system with no runtime
    /// to install, or a cloud provider with a wrong address or no key.
    fn availability_of(
        &self,
        model: Option<&PinnedModel>,
        cloud: Option<&CloudSpeechConfiguration>,
    ) -> Availability {
        if let Some(configuration) = cloud {
            return match configuration.credential(self.vault.as_ref()) {
                Ok(_) => Availability::Available,
                Err(error) => Availability::Unavailable(error.to_string()),
            };
        }
        if model.is_some() && soyeht_voice_models::catalogue::RUNTIME.is_none() {
            return Availability::Unavailable(
                "Needs Windows or Linux on an x86-64 or Arm64 processor".to_owned(),
            );
        }
        Availability::Available
    }

    pub fn recognizer_availability(&self, provider: &RecognizerProvider) -> Availability {
        match &provider.source {
            RecognizerSource::Whisper => self.availability_of(provider.info.model, None),
            RecognizerSource::Cloud(configuration) => {
                self.availability_of(None, Some(configuration))
            }
        }
    }

    pub fn synthesizer_availability(&self, provider: &SynthesizerProvider) -> Availability {
        match &provider.source {
            SynthesizerSource::Kokoro => self.availability_of(provider.info.model, None),
            SynthesizerSource::Cloud(configuration) => {
                self.availability_of(None, Some(configuration))
            }
        }
    }

    /// Whether the model and the runtime it runs on are on disk.
    pub fn is_installed(&self, model: &PinnedModel) -> bool {
        self.store.is_installed(model) && self.store.runtime_library().is_some()
    }

    /// Fetches the runtime, when it is missing, and the model; each file is kept only if it is the
    /// pinned one. `report` gets the share done, from 0 to 1.
    pub fn install(
        &self,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
    ) -> Result<(), InstallError> {
        // The runtime is a share of the work that is small beside the models'.
        const RUNTIME_SHARE: f64 = 0.1;
        let installed = self
            .store
            .install_runtime(&mut |share| report(share * RUNTIME_SHARE))
            .and_then(|()| {
                self.store.install(model, &mut |share| {
                    report(RUNTIME_SHARE + share * (1.0 - RUNTIME_SHARE))
                })
            });
        if let Err(error) = &installed {
            log::failure_with("voice.model_install_failed", &[("model", model.id)], error);
        }
        installed
    }

    /// Takes the model off the disk, and the runtime when no other model of this catalogue needs it.
    pub fn remove(&self, model: &PinnedModel) -> std::io::Result<()> {
        self.store.remove(model)?;
        let others = [&WHISPER_SMALL, &KOKORO]
            .into_iter()
            .any(|other| other.id != model.id && self.store.is_installed(other));
        if !others {
            self.store.remove_runtime()?;
        }
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if model.id == WHISPER_SMALL.id {
            loaded.whisper = None;
        } else {
            loaded.kokoro = None;
        }
        Ok(())
    }

    /// Whether `model` and the runtime it runs on are installed, as the loop needs them to load.
    fn ready(&self, model: &PinnedModel) -> Result<(), ProviderError> {
        if self.store.is_installed(model) && self.store.runtime_library().is_some() {
            Ok(())
        } else {
            Err(ProviderError::NotInstalled)
        }
    }

    fn model_error(error: SpeechModelError) -> ProviderError {
        log::failure("voice.model_load_failed", &error);
        match error {
            SpeechModelError::Runtime => ProviderError::Runtime,
            other => ProviderError::Model(other),
        }
    }

    fn whisper(&self) -> Result<Arc<Whisper>, ProviderError> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(whisper) = &loaded.whisper {
            return Ok(whisper.clone());
        }
        self.ready(&WHISPER_SMALL)?;
        let whisper = Arc::new(Whisper::load_installed(&self.store).map_err(Self::model_error)?);
        loaded.whisper = Some(whisper.clone());
        Ok(whisper)
    }

    fn kokoro(&self) -> Result<Arc<Kokoro>, ProviderError> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kokoro) = &loaded.kokoro {
            return Ok(kokoro.clone());
        }
        self.ready(&KOKORO)?;
        let kokoro = Arc::new(Kokoro::load_installed(&self.store).map_err(Self::model_error)?);
        loaded.kokoro = Some(kokoro.clone());
        Ok(kokoro)
    }

    /// The recognizer of the loop for the provider `id`: it starts one recognizer for each turn.
    pub fn recognizing(&self, id: &str) -> Result<Box<dyn SpeechRecognizing>, ProviderError> {
        let provider = self
            .recognizers
            .iter()
            .find(|provider| provider.info.id == id)
            .ok_or(ProviderError::Unknown)?;
        let engine: Arc<dyn Transcriber> = match &provider.source {
            RecognizerSource::Whisper => Arc::new(LocalTranscriber(self.whisper()?)),
            RecognizerSource::Cloud(configuration) => {
                Arc::new(CloudTranscriber(self.requests(configuration)))
            }
        };
        Ok(Box::new(BufferedRecognizing::new(engine)))
    }

    /// The voice of the loop for the provider `id`, in `voice` (the provider's first when none is
    /// named) at `speed` (1 is the provider's own pace, kept within 0.25 to 4). `language` is the
    /// person's, as a BCP-47 tag: Kokoro speaks English only, and a request for another language is
    /// refused (`NoVoice`) as the Apple clients refuse it.
    pub fn synthesizing(
        &self,
        id: &str,
        voice: Option<&str>,
        language: Option<&str>,
        speed: f64,
    ) -> Result<Arc<dyn SpeechSynthesizing>, ProviderError> {
        let provider = self
            .synthesizers
            .iter()
            .find(|provider| provider.info.id == id)
            .ok_or(ProviderError::Unknown)?;
        match &provider.source {
            SynthesizerSource::Kokoro => {
                let english = language.is_none_or(|tag| tag.to_lowercase().starts_with("en"));
                let voice =
                    voice.or_else(|| provider.voices.first().map(|voice| voice.id.as_str()));
                match voice {
                    Some(voice)
                        if english && provider.voices.iter().any(|known| known.id == voice) =>
                    {
                        Ok(Arc::new(LocalVoice {
                            kokoro: self.kokoro()?,
                            voice: voice.to_owned(),
                            speed: clamp_speed(speed) as f32,
                        }))
                    }
                    _ => Err(ProviderError::NoVoice),
                }
            }
            SynthesizerSource::Cloud(configuration) => {
                configuration
                    .credential(self.vault.as_ref())
                    .map_err(|error| ProviderError::Unavailable(error.to_string()))?;
                Ok(Arc::new(CloudVoice {
                    requests: self.requests(configuration),
                    voice: voice.map(str::to_owned),
                    speed,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::fake::{Fake, serve};
    use crate::vault::memory::MemoryKeyVault;
    use crate::wav;
    use soyeht_voice::{CancelToken, RecognitionSink, SpeechEvent, SpeechSession};
    use std::time::Duration;

    fn cloud(base: &str, requires_key: bool) -> CloudSpeechConfiguration {
        serde_json::from_value(serde_json::json!({
            "id": "cloud.example", "name": "Example", "baseURL": base, "requiresKey": requires_key,
            "transcriptionModel": "listen-1", "speechModel": "speak-1", "voices": ["river", "stone"],
        }))
        .unwrap()
    }

    fn catalogue(cloud: &[CloudSpeechConfiguration], key: Option<&str>) -> VoiceCatalogue {
        let folder = std::env::temp_dir().join(format!("soyeht-catalogue-{}", std::process::id()));
        VoiceCatalogue::with_transport(
            Arc::new(VoiceModelStore::new(folder)),
            Arc::new(key.map_or_else(MemoryKeyVault::default, |key| {
                MemoryKeyVault::with("cloud.example", key)
            })),
            Arc::new(Fake::answering(200, b"{}")),
            cloud,
        )
    }

    #[test]
    fn the_local_providers_come_first_and_a_cloud_provider_is_offered_for_what_it_does() {
        let mut speak_only = cloud("https://speech.example.com/v1", true);
        speak_only.id = "cloud.speak".to_owned();
        speak_only.transcription_model = None;
        let mut listen_only = cloud("https://speech.example.com/v1", true);
        listen_only.id = "cloud.listen".to_owned();
        listen_only.speech_model = None;
        let both = cloud("https://speech.example.com/v1", true);
        let catalogue = catalogue(&[speak_only, listen_only, both], None);
        let listening: Vec<&str> = catalogue
            .recognizers()
            .iter()
            .map(|p| p.info.id.as_str())
            .collect();
        let speaking: Vec<&str> = catalogue
            .synthesizers()
            .iter()
            .map(|p| p.info.id.as_str())
            .collect();
        assert_eq!(
            listening,
            ["whisper-small", "cloud.listen", "cloud.example"]
        );
        assert_eq!(speaking, ["kokoro", "cloud.speak", "cloud.example"]);
    }

    #[test]
    fn a_cloud_provider_cannot_take_the_id_of_a_local_one_or_of_another_cloud_one() {
        let mut named = cloud("https://speech.example.com/v1", true);
        named.id = "kokoro".to_owned();
        let twin = cloud("https://other.example.com/v1", true);
        let catalogue = catalogue(
            &[named, cloud("https://speech.example.com/v1", true), twin],
            None,
        );
        assert_eq!(catalogue.synthesizers().len(), 2);
        assert_eq!(catalogue.synthesizers()[0].info.cloud, None);
        assert_eq!(
            catalogue.synthesizers()[1]
                .info
                .cloud
                .as_ref()
                .unwrap()
                .host,
            "speech.example.com"
        );
    }

    #[test]
    fn the_descriptors_say_what_the_person_needs_to_know_before_choosing() {
        let catalogue = catalogue(&[cloud("http://192.168.1.20:8880/v1", false)], None);
        let whisper = &catalogue.recognizers()[0];
        assert_eq!(whisper.info.license.name, "MIT");
        assert_eq!(whisper.info.license.commercial_use, Some(true));
        assert!(
            whisper.info.requires_install()
                && whisper.info.cloud.is_none()
                && !whisper.uses_vocabulary
        );
        let kokoro = &catalogue.synthesizers()[0];
        assert_eq!(kokoro.info.name, "Kokoro (English)");
        assert_eq!(kokoro.info.license.name, "Apache-2.0");
        assert_eq!(kokoro.voices[0].id, "af_heart");
        assert!(
            kokoro
                .voices
                .iter()
                .all(|voice| voice.language.starts_with("en-")),
            "English only"
        );
        let listening = &catalogue.recognizers()[1];
        let info = listening.info.cloud.as_ref().unwrap();
        assert_eq!(
            info.sends,
            [
                crate::descriptor::CloudPayload::Audio,
                crate::descriptor::CloudPayload::Vocabulary
            ]
        );
        assert!(info.sent_unencrypted && !info.requires_key && listening.uses_vocabulary);
        assert!(listening.info.summary.contains("192.168.1.20"));
        assert_eq!(
            catalogue.synthesizers()[1]
                .info
                .cloud
                .as_ref()
                .unwrap()
                .sends,
            [crate::descriptor::CloudPayload::Text]
        );
        assert!(!listening.info.requires_install());
    }

    #[test]
    fn a_cloud_provider_with_no_key_or_a_bad_address_is_unavailable_with_the_reason() {
        let catalogue = catalogue(&[cloud("https://speech.example.com/v1", true)], None);
        assert_eq!(
            catalogue.recognizer_availability(&catalogue.recognizers()[1]),
            Availability::Unavailable("Add the provider's API key first.".to_owned())
        );
        let keyed =
            super::tests::catalogue(&[cloud("http://speech.example.com/v1", true)], Some("sk-1"));
        assert_eq!(
            keyed.synthesizer_availability(&keyed.synthesizers()[1]),
            Availability::Unavailable(
                "The address must use https, unless the server runs on this computer or takes no key.".to_owned()
            )
        );
        let ready = super::tests::catalogue(
            &[cloud("https://speech.example.com/v1", true)],
            Some("sk-1"),
        );
        assert_eq!(
            ready.recognizer_availability(&ready.recognizers()[1]),
            Availability::Available
        );
    }

    #[test]
    fn a_local_model_that_is_not_installed_is_not_made_and_says_so() {
        let catalogue = catalogue(&[], None);
        assert!(!catalogue.is_installed(&WHISPER_SMALL));
        assert_eq!(
            catalogue.recognizing("whisper-small").err(),
            Some(ProviderError::NotInstalled)
        );
        assert_eq!(
            catalogue.synthesizing("kokoro", None, None, 1.0).err(),
            Some(ProviderError::NotInstalled)
        );
        assert_eq!(
            catalogue.recognizing("nobody").err(),
            Some(ProviderError::Unknown)
        );
    }

    #[test]
    fn kokoro_speaks_english_only_and_only_its_own_voices() {
        let catalogue = catalogue(&[], None);
        for (voice, language) in [
            (Some("zf_xiaobei"), None),
            (Some("nobody"), Some("en-US")),
            (None, Some("pt-BR")),
            (Some("af_heart"), Some("fr")),
        ] {
            assert_eq!(
                catalogue.synthesizing("kokoro", voice, language, 1.0).err(),
                Some(ProviderError::NoVoice),
                "{voice:?} {language:?}"
            );
        }
    }

    #[test]
    fn a_cloud_voice_with_no_key_is_refused_before_anything_is_sent() {
        let catalogue = catalogue(&[cloud("https://speech.example.com/v1", true)], None);
        assert_eq!(
            catalogue
                .synthesizing("cloud.example", None, None, 1.0)
                .err(),
            Some(ProviderError::Unavailable(
                "Add the provider's API key first.".to_owned()
            ))
        );
        assert!(
            catalogue.recognizing("cloud.example").is_ok(),
            "it asks again when the turn starts"
        );
    }

    #[test]
    fn a_cloud_provider_listens_and_speaks_over_the_real_transport_to_a_server_of_the_persons_own()
    {
        let (url, listening) = serve(200, br#"{"text": " it works \n"}"#.to_vec());
        let base = url.trim_end_matches("/audio/speech").to_owned();
        let configuration = cloud(&base, false);
        let folder =
            std::env::temp_dir().join(format!("soyeht-catalogue-net-{}", std::process::id()));
        let catalogue = VoiceCatalogue::new(
            Arc::new(VoiceModelStore::new(folder.clone())),
            Arc::new(MemoryKeyVault::default()),
            std::slice::from_ref(&configuration),
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut recognizing = catalogue.recognizing("cloud.example").unwrap();
        let session = SpeechSession {
            language: Some("pt-BR".to_owned()),
            vocabulary: vec!["Soyeht".to_owned()],
        };
        let mut recognizer = recognizing
            .start(
                &session,
                RecognitionSink::new(move |event| drop(sender.send(event))),
            )
            .unwrap();
        recognizer.feed(&[0.1; 1600]);
        recognizer.finish();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(20)),
            Ok(SpeechEvent::Final("it works".to_owned()))
        );
        let request = listening.join().unwrap();
        assert!(
            request.contains("POST /v1/audio/transcriptions")
                || request.contains("/audio/transcriptions"),
            "{request}"
        );
        assert!(request.contains("name=\"language\"\r\n\r\npt"));
        assert!(request.contains("name=\"prompt\"\r\n\r\nSoyeht"));
        assert!(
            !request.contains("Authorization"),
            "a server that takes no key is sent none"
        );

        let (url, speaking) = serve(200, wav::encode(&[0.25; 2400], 24_000));
        let voice = VoiceCatalogue::new(
            Arc::new(VoiceModelStore::new(folder)),
            Arc::new(MemoryKeyVault::default()),
            &[cloud(url.trim_end_matches("/audio/speech"), false)],
        )
        .synthesizing("cloud.example", Some("stone"), None, 1.5)
        .unwrap();
        let speech = voice
            .synthesize("Hello there.", &CancelToken::default())
            .unwrap();
        assert_eq!((speech.samples.len(), speech.sample_rate), (2400, 24_000));
        assert!(speech.timings.is_empty());
        let request = speaking.join().unwrap();
        assert!(
            request.contains("\"input\":\"Hello there.\"")
                && request.contains("\"voice\":\"stone\""),
            "{request}"
        );
        assert!(request.contains("\"speed\":1.5"));
    }
}

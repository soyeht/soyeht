//! The two requests of a cloud provider, and the reading of their answers: `/audio/transcriptions`
//! (a recording in, its words out) and `/audio/speech` (a text in, a WAV file out). The shapes are the
//! OpenAI-compatible ones that several providers copy, and the Apple clients send the same.

use super::config::CloudSpeechConfiguration;
use super::error::CloudSpeechError;
use super::transport::{Body, FormFile, Post, Transport};
use crate::vault::ProviderKeyVault;
use crate::wav::{self, RECORDING_SAMPLE_RATE, WaveError};
use serde::{Deserialize, Serialize};
use soyeht_protocol::client_policy::{
    VOICE_CLOUD_MAX_RECORDING_SECONDS, VOICE_CLOUD_PROMPT_MAX_CHARS, VOICE_SPEECH_SPEED_MAX,
    VOICE_SPEECH_SPEED_MIN,
};
use std::sync::Arc;

/// A recording longer than this is cut: the endpoints refuse files over 25 MB, which is more than ten
/// minutes of 16 kHz mono audio.
pub const MAXIMUM_RECORDING_SECONDS: usize = VOICE_CLOUD_MAX_RECORDING_SECONDS as usize;

#[derive(Clone)]
pub struct CloudRequests {
    pub configuration: CloudSpeechConfiguration,
    pub vault: Arc<dyn ProviderKeyVault>,
    pub transport: Arc<dyn Transport>,
}

/// The endpoints take an ISO 639-1 code: `pt` for `pt-BR`.
pub fn primary_language(tag: &str) -> Option<String> {
    tag.split(['-', '_'])
        .find(|part| !part.is_empty())
        .map(str::to_lowercase)
}

/// The words the recognizer is told to expect, as one prompt: the phrases joined by commas, as many
/// as fit in `VOICE_CLOUD_PROMPT_MAX_CHARS` characters (counted as Unicode scalar values).
pub fn prompt(vocabulary: &[String]) -> String {
    let mut prompt = String::new();
    for phrase in vocabulary {
        let next = if prompt.is_empty() {
            phrase.clone()
        } else {
            format!("{prompt}, {phrase}")
        };
        if next.chars().count() as u64 > VOICE_CLOUD_PROMPT_MAX_CHARS {
            break;
        }
        prompt = next;
    }
    prompt
}

/// The pace a provider accepts: 0.25 to 4, and 1 for a value that is not a number.
pub fn clamp_speed(speed: f64) -> f64 {
    if speed.is_nan() {
        1.0
    } else {
        speed.clamp(VOICE_SPEECH_SPEED_MIN, VOICE_SPEECH_SPEED_MAX)
    }
}

#[derive(Deserialize)]
struct Transcription {
    text: String,
}

#[derive(Serialize)]
struct SpeechBody<'a> {
    model: &'a str,
    input: &'a str,
    voice: &'a str,
    response_format: &'static str,
    speed: f64,
}

/// What a provider spoke.
pub struct Spoken {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl CloudRequests {
    pub fn transcribe(
        &self,
        samples: &[f32],
        language: Option<&str>,
        vocabulary: &[String],
    ) -> Result<String, CloudSpeechError> {
        let model = self
            .configuration
            .transcription_model
            .as_deref()
            .filter(|_| self.configuration.transcribes())
            .ok_or(CloudSpeechError::NotOffered)?;
        let mut fields = vec![
            ("model".to_owned(), model.to_owned()),
            ("response_format".to_owned(), "json".to_owned()),
        ];
        if let Some(code) = language.and_then(primary_language) {
            fields.push(("language".to_owned(), code));
        }
        let prompt = prompt(vocabulary);
        if !prompt.is_empty() {
            fields.push(("prompt".to_owned(), prompt));
        }
        let body = Body::Form {
            fields,
            file: FormFile {
                field: "file",
                name: "audio.wav",
                content_type: "audio/wav",
                bytes: wav::encode(samples, RECORDING_SAMPLE_RATE),
            },
        };
        let answer = self.send("audio/transcriptions", body)?;
        let transcription: Transcription =
            serde_json::from_slice(&answer).map_err(|_| CloudSpeechError::BadResponse)?;
        Ok(transcription.text.trim().to_owned())
    }

    /// `text` in `voice` (the provider's first when none is named) at `speed`.
    pub fn speak(
        &self,
        text: &str,
        voice: Option<&str>,
        speed: f64,
    ) -> Result<Spoken, CloudSpeechError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CloudSpeechError::EmptyText);
        }
        let model = self
            .configuration
            .speech_model
            .as_deref()
            .filter(|_| self.configuration.speaks())
            .ok_or(CloudSpeechError::NotOffered)?;
        let voice = voice
            .or_else(|| self.configuration.voices.first().map(String::as_str))
            .ok_or(CloudSpeechError::NoVoice)?;
        let json = serde_json::to_string(&SpeechBody {
            model,
            input: text,
            voice,
            response_format: "wav",
            speed: clamp_speed(speed),
        })
        .map_err(|_| CloudSpeechError::BadResponse)?;
        let answer = self.send("audio/speech", Body::Json(json))?;
        let decoded = wav::decode(&answer).map_err(|error| match error {
            WaveError::NoAudio => CloudSpeechError::NoAudio,
            other => CloudSpeechError::UnsupportedAudio(other.reason()),
        })?;
        Ok(Spoken {
            samples: decoded.samples,
            sample_rate: decoded.sample_rate,
        })
    }

    /// A POST to `path` with the key, when the provider takes one. A configuration that cannot be
    /// used, or a missing key, fails before anything is sent.
    fn send(&self, path: &str, body: Body) -> Result<Vec<u8>, CloudSpeechError> {
        let key = self.configuration.credential(self.vault.as_ref())?;
        let reply = self.transport.post(&Post {
            url: self.configuration.endpoint(path),
            key,
            body,
        })?;
        if (300..400).contains(&reply.status) {
            return Err(CloudSpeechError::Redirected);
        }
        if !(200..300).contains(&reply.status) {
            return Err(CloudSpeechError::Rejected(reply.status));
        }
        Ok(reply.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::fake::Fake;
    use crate::vault::memory::MemoryKeyVault;

    const SECRET: &str = "sk-test-0123456789";

    fn configuration() -> CloudSpeechConfiguration {
        serde_json::from_str(
            r#"{"id": "cloud.example", "name": "Example", "baseURL": "https://speech.example.com/v1",
                "transcriptionModel": "listen-1", "speechModel": "speak-1", "voices": ["river"]}"#,
        )
        .unwrap()
    }

    fn client(
        configuration: CloudSpeechConfiguration,
        key: Option<&str>,
        transport: &Arc<Fake>,
    ) -> CloudRequests {
        CloudRequests {
            configuration,
            vault: Arc::new(key.map_or_else(MemoryKeyVault::default, |key| {
                MemoryKeyVault::with("cloud.example", key)
            })),
            transport: transport.clone(),
        }
    }

    #[test]
    fn a_refusal_says_what_happened_and_never_quotes_the_provider() {
        let body = br#"{"error":{"message":"Incorrect API key provided: sk-test-0123****6789"}}"#;
        for status in [401, 403, 429, 500] {
            let transport = Arc::new(Fake::answering(status, body));
            let error = client(configuration(), Some(SECRET), &transport)
                .transcribe(&[0.0], None, &[])
                .unwrap_err();
            assert_eq!(error, CloudSpeechError::Rejected(status));
            assert!(!error.to_string().contains("sk-test"));
        }
    }

    #[test]
    fn a_redirect_is_reported_and_an_answer_that_is_not_what_was_asked_is_a_fixed_message() {
        let transport = Arc::new(Fake::answering(302, b""));
        assert_eq!(
            client(configuration(), Some(SECRET), &transport).transcribe(&[0.0], None, &[]),
            Err(CloudSpeechError::Redirected)
        );
        let transport = Arc::new(Fake::answering(200, b"<html>sk-test-0123456789</html>"));
        let error = client(configuration(), Some(SECRET), &transport)
            .transcribe(&[0.0], None, &[])
            .unwrap_err();
        assert_eq!(error, CloudSpeechError::BadResponse);
        assert!(!error.to_string().contains("sk-test"));
        let transport = Arc::new(Fake::answering(200, b"ID3 mp3 bytes"));
        assert_eq!(
            client(configuration(), Some(SECRET), &transport)
                .speak("Hi", None, 1.0)
                .err(),
            Some(CloudSpeechError::UnsupportedAudio(
                "not a WAV file".to_owned()
            ))
        );
    }

    #[test]
    fn nothing_is_sent_without_a_key_with_an_address_that_cannot_be_used_or_for_what_is_not_offered()
     {
        let transport = Arc::new(Fake::answering(200, b"{}"));
        assert_eq!(
            client(configuration(), None, &transport).transcribe(&[0.0], None, &[]),
            Err(CloudSpeechError::MissingKey)
        );
        let mut insecure = configuration();
        insecure.base_url = "http://speech.example.com/v1".to_owned();
        assert!(matches!(
            client(insecure, Some(SECRET), &transport).speak("Hi", None, 1.0),
            Err(CloudSpeechError::InvalidConfiguration(_))
        ));
        let mut listen_only = configuration();
        listen_only.speech_model = None;
        assert_eq!(
            client(listen_only, Some(SECRET), &transport)
                .speak("Hi", None, 1.0)
                .err(),
            Some(CloudSpeechError::NotOffered)
        );
        let mut speak_only = configuration();
        speak_only.transcription_model = None;
        assert_eq!(
            client(speak_only, Some(SECRET), &transport).transcribe(&[0.0], None, &[]),
            Err(CloudSpeechError::NotOffered)
        );
        assert_eq!(
            client(configuration(), Some(SECRET), &transport)
                .speak(" \n ", None, 1.0)
                .err(),
            Some(CloudSpeechError::EmptyText)
        );
        assert!(transport.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_server_that_takes_no_key_is_called_without_one_and_the_vault_is_not_read() {
        let transport = Arc::new(Fake::answering(200, br#"{"text": "ok"}"#));
        let mut local = configuration();
        local.base_url = "http://localhost:8880/v1".to_owned();
        local.requires_key = false;
        let vault = Arc::new(MemoryKeyVault::default());
        let client = CloudRequests {
            configuration: local,
            vault: vault.clone(),
            transport: transport.clone(),
        };
        assert_eq!(client.transcribe(&[0.0], None, &[]).as_deref(), Ok("ok"));
        assert!(transport.seen.lock().unwrap()[0].key.is_none());
        assert_eq!(vault.reads(), 0);
    }

    #[test]
    fn a_configuration_survives_the_file_it_is_saved_in_and_reads_as_the_apple_clients_write_it() {
        let saved = serde_json::to_value(configuration()).unwrap();
        assert_eq!(saved["baseURL"], "https://speech.example.com/v1");
        assert_eq!(saved["requiresKey"], true);
        assert!(
            saved.get("termsURL").is_none(),
            "an empty value is left out"
        );
        let read: CloudSpeechConfiguration = serde_json::from_value(saved).unwrap();
        assert_eq!(read, configuration());
        assert_eq!(
            read.languages.len(),
            9,
            "the common languages are the default"
        );
    }
}

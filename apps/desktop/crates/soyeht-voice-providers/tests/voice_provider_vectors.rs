//! The cloud provider rules and the Kokoro voices against `contracts/vectors/voice-providers.json`,
//! which the Apple clients pass too: what makes a configuration usable and where its endpoints are,
//! how its key is read, what each request holds, the language code, the vocabulary prompt, the
//! deadline, the pace, the WAV files that go out and come back, and the words of each failure.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../soyeht-voice/tests/common/mod.rs"]
mod common;

use common::{Obj, parse, read_groups};
use serde_json::Value;
use soyeht_platform::secret::Secret;
use soyeht_voice_providers::wav::{self, WaveError};
use soyeht_voice_providers::{
    Body, CloudRequests, CloudSpeechConfiguration, CloudSpeechError, FileKeyVault, KeyFailure,
    Post, ProviderKeyVault, Reply, Transport, VoiceCatalogue, clamp_speed, deadline,
    primary_language, prompt,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const VECTORS: &str = include_str!("../../../../../contracts/vectors/voice-providers.json");

fn configuration(value: &Value) -> CloudSpeechConfiguration {
    serde_json::from_value(value.clone()).unwrap()
}

/// A vault that holds what a case names and counts its reads.
struct Vault(HashMap<String, String>, Mutex<usize>);

impl ProviderKeyVault for Vault {
    fn key(&self, provider: &str) -> Result<Option<Secret>, KeyFailure> {
        *self.1.lock().unwrap() += 1;
        Ok(self.0.get(provider).map(Secret::new))
    }

    fn save(&self, _: &str, _: &str) -> Result<(), KeyFailure> {
        Err(KeyFailure::Storage)
    }

    fn forget(&self, _: &str) -> Result<(), KeyFailure> {
        Err(KeyFailure::Storage)
    }
}

fn vault(entries: &[(&str, &str)]) -> Arc<Vault> {
    Arc::new(Vault(
        entries
            .iter()
            .map(|(provider, key)| ((*provider).to_owned(), (*key).to_owned()))
            .collect(),
        Mutex::new(0),
    ))
}

/// Keeps what it was sent and answers with a wave file of three samples, or a text.
struct Recording(Mutex<Vec<Post>>);

impl Transport for Recording {
    fn post(&self, post: &Post) -> Result<Reply, CloudSpeechError> {
        self.0.lock().unwrap().push(post.clone());
        let body = if post.url.ends_with("speech") {
            wav::encode(&[0.25, -0.25, 0.5], 24_000)
        } else {
            br#"{"text": " hello \n"}"#.to_vec()
        };
        Ok(Reply { status: 200, body })
    }
}

fn requests(configuration: CloudSpeechConfiguration) -> (CloudRequests, Arc<Recording>) {
    let transport = Arc::new(Recording(Mutex::new(Vec::new())));
    let requests = CloudRequests {
        configuration,
        vault: vault(&[("cloud.example", "sk-test-0123456789")]),
        transport: transport.clone(),
    };
    (requests, transport)
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn the_provider_rules_are_those_of_the_vectors() {
    let file = parse(VECTORS);
    read_groups(&file, "voice-providers.json", |groups| {
        for (path, case) in groups.group("configurations") {
            let mut case = Obj::new(case, path);
            let name = case.string("name");
            let configuration = configuration(case.get("configuration"));
            let problem = case.get("problem").as_str();
            assert_eq!(configuration.problem(), problem, "{name}");
            assert_eq!(
                configuration.sent_unencrypted(),
                case.boolean("sentUnencrypted"),
                "{name}"
            );
            let host = case.get("host").as_str();
            assert_eq!(
                Some(configuration.host())
                    .filter(|host| !host.is_empty())
                    .as_deref(),
                host,
                "{name}"
            );
            let (speech, transcriptions) = (
                case.get("speechEndpoint").as_str(),
                case.get("transcriptionEndpoint").as_str(),
            );
            assert_eq!(
                Some(configuration.endpoint("audio/speech"))
                    .filter(|url| !url.is_empty())
                    .as_deref(),
                speech,
                "{name}"
            );
            assert_eq!(
                Some(configuration.endpoint("audio/transcriptions"))
                    .filter(|url| !url.is_empty())
                    .as_deref(),
                transcriptions,
                "{name}"
            );
            case.done();
        }
        for (path, case) in groups.group("saved") {
            let read: CloudSpeechConfiguration = serde_json::from_value(case.clone()).unwrap();
            assert_eq!(serde_json::to_value(read).unwrap(), *case, "{path}");
        }
        for (path, case) in groups.group("credentials") {
            let mut case = Obj::new(case, path);
            let name = case.string("name");
            let configuration = configuration(case.get("configuration"));
            let held: Vec<(String, String)> = case
                .object("vault")
                .entries()
                .into_iter()
                .map(|(provider, key)| (provider.to_owned(), key.as_str().unwrap().to_owned()))
                .collect();
            let held: Vec<(&str, &str)> =
                held.iter().map(|(p, k)| (p.as_str(), k.as_str())).collect();
            let keys = vault(&held);
            let got = configuration.credential(keys.as_ref());
            let got = match &got {
                Ok(Some(key)) => {
                    assert_eq!(key.expose(), "sk-test-0123456789", "{name}");
                    "key"
                }
                Ok(None) => "none",
                Err(CloudSpeechError::MissingKey) => "missingKey",
                Err(CloudSpeechError::InvalidConfiguration(_)) => "invalidConfiguration",
                Err(other) => panic!("{name}: {other:?}"),
            };
            assert_eq!(got, case.string("expect"), "{name}");
            assert_eq!(
                i64::try_from(*keys.1.lock().unwrap()).unwrap(),
                case.integer("reads"),
                "{name}"
            );
            case.done();
        }
        let mut shapes = groups.object("requests");
        for (index, case) in shapes.array("transcriptions").iter().enumerate() {
            let mut case = Obj::new(case, format!("requests.transcriptions[{index}]"));
            let name = case.string("name");
            let (client, transport) = requests(configuration(case.get("configuration")));
            let vocabulary = case.strings("vocabulary");
            let language = case.get("language").as_str();
            assert_eq!(
                client
                    .transcribe(&[0.0, 0.5], language, &vocabulary)
                    .as_deref(),
                Ok("hello"),
                "{name}"
            );
            let sent = transport.0.lock().unwrap().remove(0);
            let Body::Form { fields, file } = sent.body else {
                panic!("{name}: not a form");
            };
            let want: Vec<(String, String)> = case
                .array("fields")
                .iter()
                .map(|pair| {
                    (
                        pair[0].as_str().unwrap().to_owned(),
                        pair[1].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
            assert_eq!(fields, want, "{name}");
            assert_eq!(
                (file.field, file.name, file.content_type),
                ("file", "audio.wav", "audio/wav")
            );
            assert!(file.bytes.starts_with(b"RIFF"), "{name}");
            assert_eq!(sent.key.unwrap().expose(), "sk-test-0123456789");
            case.done();
        }
        for (index, case) in shapes.array("speech").iter().enumerate() {
            let mut case = Obj::new(case, format!("requests.speech[{index}]"));
            let name = case.string("name");
            let (client, transport) = requests(configuration(case.get("configuration")));
            let spoken = client
                .speak(
                    case.string("text"),
                    case.get("voice").as_str(),
                    case.number("speed"),
                )
                .unwrap();
            assert_eq!(
                (spoken.samples.len(), spoken.sample_rate),
                (3, 24_000),
                "{name}"
            );
            let sent = transport.0.lock().unwrap().remove(0);
            let Body::Json(json) = sent.body else {
                panic!("{name}: not json");
            };
            assert_eq!(
                serde_json::from_str::<Value>(&json).unwrap(),
                *case.get("body"),
                "{name}"
            );
            case.done();
        }
        shapes.done();
        for (path, case) in groups.group("primaryLanguages") {
            let mut case = Obj::new(case, path);
            let (tag, code) = (case.string("tag"), case.get("code").as_str());
            assert_eq!(primary_language(tag).as_deref(), code, "{tag}");
            case.done();
        }
        for (path, case) in groups.group("prompts") {
            let mut case = Obj::new(case, path);
            let name = case.string("name");
            assert_eq!(
                prompt(&case.strings("vocabulary")),
                case.string("prompt"),
                "{name}"
            );
            case.done();
        }
        for (path, case) in groups.group("deadlines") {
            let mut case = Obj::new(case, path);
            let size = usize::try_from(case.integer("bytes")).unwrap();
            let seconds = deadline(size).as_secs_f64();
            assert!(
                (seconds - case.number("seconds")).abs() < 1e-6,
                "{size}: {seconds}"
            );
            case.done();
        }
        for (path, case) in groups.group("speeds") {
            let mut case = Obj::new(case, path);
            let speed = case.get("speed").as_f64().unwrap_or(f64::NAN);
            assert!(
                (clamp_speed(speed) - case.number("kept")).abs() < 1e-12,
                "{speed}"
            );
            case.done();
        }
        for (path, case) in groups.group("decodes") {
            let mut case = Obj::new(case, path);
            let name = case.string("name");
            let got = wav::decode(&bytes(case.string("hex")));
            if case.has("error") {
                let (kind, reason) = (case.string("error"), case.get("reason").as_str());
                let (want_kind, want_reason) = match &got {
                    Err(WaveError::NoAudio) => ("noAudio", None),
                    Err(error) => ("unsupportedAudio", Some(error.reason())),
                    Ok(_) => panic!("{name}: decoded"),
                };
                assert_eq!(
                    (kind, reason.map(str::to_owned)),
                    (want_kind, want_reason),
                    "{name}"
                );
            } else {
                let decoded = got.unwrap();
                assert_eq!(
                    i64::from(decoded.sample_rate),
                    case.integer("sampleRate"),
                    "{name}"
                );
                let want: Vec<f64> = case
                    .array("samples")
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect();
                assert_eq!(decoded.samples.len(), want.len(), "{name}");
                for (got, want) in decoded.samples.iter().zip(want) {
                    assert!(
                        (f64::from(*got) - want).abs() < 1e-6,
                        "{name}: {got} is not {want}"
                    );
                }
            }
            case.done();
        }
        for (path, case) in groups.group("encodes") {
            let mut case = Obj::new(case, path);
            let name = case.string("name");
            let samples: Vec<f32> = case
                .array("samples")
                .iter()
                .map(|v| v.as_f64().map_or(f32::NAN, |sample| sample as f32))
                .collect();
            let rate = u32::try_from(case.integer("sampleRate")).unwrap();
            assert_eq!(
                wav::encode(&samples, rate),
                bytes(case.string("hex")),
                "{name}"
            );
            case.done();
        }
        for (path, case) in groups.group("errors") {
            let mut case = Obj::new(case, path);
            let name = case.string("error");
            let error = match name {
                "invalidConfiguration" => CloudSpeechError::InvalidConfiguration(
                    configuration(&serde_json::json!({"id": "x", "name": "x", "baseURL": "nope"}))
                        .problem()
                        .unwrap(),
                ),
                "missingKey" => CloudSpeechError::MissingKey,
                "redirected" => CloudSpeechError::Redirected,
                "responseTooLarge" => CloudSpeechError::ResponseTooLarge,
                "timedOut" => CloudSpeechError::TimedOut,
                "badResponse" => CloudSpeechError::BadResponse,
                "notOffered" => CloudSpeechError::NotOffered,
                "emptyText" => CloudSpeechError::EmptyText,
                "noVoice" => CloudSpeechError::NoVoice,
                "noAudio" => CloudSpeechError::NoAudio,
                "unsupportedAudio not a WAV file" => {
                    CloudSpeechError::UnsupportedAudio("not a WAV file".to_owned())
                }
                rejected => CloudSpeechError::Rejected(
                    rejected.strip_prefix("rejected ").unwrap().parse().unwrap(),
                ),
            };
            assert_eq!(error.to_string(), case.string("text"), "{name}");
            case.done();
        }
        for (path, case) in groups.group("kokoroVoices") {
            let mut case = Obj::new(case, path);
            let want = (
                case.string("id"),
                case.string("name"),
                case.string("language"),
            );
            let catalogue = VoiceCatalogue::new(
                Arc::new(soyeht_voice_models::VoiceModelStore::new(
                    std::env::temp_dir(),
                )),
                Arc::new(FileKeyVault::new(std::env::temp_dir())),
                &[],
            );
            let kokoro = &catalogue.synthesizers()[0];
            assert!(
                kokoro.voices.iter().any(|voice| (
                    voice.id.as_str(),
                    voice.name.as_str(),
                    voice.language.as_str()
                ) == want),
                "{want:?}"
            );
            case.done();
        }
    });
}

#[test]
fn the_vector_lists_every_voice_of_the_catalogue_in_its_order() {
    let file = parse(VECTORS);
    let listed: Vec<&str> = file["kokoroVoices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|voice| voice["id"].as_str().unwrap())
        .collect();
    let catalogue = VoiceCatalogue::new(
        Arc::new(soyeht_voice_models::VoiceModelStore::new(
            std::env::temp_dir(),
        )),
        Arc::new(FileKeyVault::new(std::env::temp_dir())),
        &[],
    );
    let ids: Vec<&str> = catalogue.synthesizers()[0]
        .voices
        .iter()
        .map(|voice| voice.id.as_str())
        .collect();
    assert_eq!(ids, listed);
}

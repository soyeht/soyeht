//! The cloud provider rules and the Kokoro voices against `contracts/vectors/voice-providers.json`,
//! which the Apple clients pass too: what makes a configuration usable and where its endpoints are,
//! how its key is read, what each request holds, the language code, the vocabulary prompt, the
//! deadline, the pace, the WAV files that go out and come back, and the words of each failure.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../soyeht-voice/tests/common/mod.rs"]
mod common;

use common::{Groups, Obj, parse, read_groups};
use serde_json::Value;
use soyeht_platform::secret::Secret;
use soyeht_voice_providers::wav::{self, WaveError};
use soyeht_voice_providers::{
    Body, CloudPayload, CloudProviderInfo, CloudProviderStore, CloudRequests,
    CloudSpeechConfiguration, CloudSpeechError, CloudSpeechForm, FileKeyVault, KeyFailure, Post,
    ProviderKeyVault, Reply, Transport, VoiceCatalogue, clamp_speed, deadline, primary_language,
    prompt, slug,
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

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

/// The catalogue of this app with no cloud provider, over folders that hold nothing.
fn catalogue() -> VoiceCatalogue {
    VoiceCatalogue::new(
        Arc::new(soyeht_voice_models::VoiceModelStore::new(
            std::env::temp_dir(),
        )),
        Arc::new(FileKeyVault::new(std::env::temp_dir())),
        &[],
    )
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

fn configurations(groups: &mut Groups) {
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
}

fn slugs(groups: &mut Groups) {
    for (path, case) in groups.group("slugs") {
        let mut case = Obj::new(case, path);
        let name = case.string("name");
        assert_eq!(slug(name), case.string("slug"), "{name:?}");
        case.done();
    }
}

fn typed(mut form: Obj) -> CloudSpeechForm {
    let typed = CloudSpeechForm {
        name: form.string("name").to_owned(),
        address: form.string("address").to_owned(),
        hearing_model: form.string("hearingModel").to_owned(),
        speech_model: form.string("speechModel").to_owned(),
        voices: form.string("voices").to_owned(),
        requires_key: form.boolean("requiresKey"),
        key: form.string("key").to_owned(),
    };
    form.done();
    typed
}

fn forms(groups: &mut Groups) {
    for (path, case) in groups.group("forms") {
        let mut case = Obj::new(case, path);
        let name = case.string("name");
        let made = typed(case.object("form")).configuration("cloud.example");
        let problem = case.get("problem").as_str();
        let expected = case.get("configuration");
        match (made, problem) {
            (Err(said), Some(problem)) => assert_eq!(said, problem, "{name}"),
            (Ok(made), None) => {
                let mut want = Obj::new(expected, format!("{name} configuration"));
                assert_eq!(made.name, want.string("name"), "{name}");
                assert_eq!(made.base_url, want.string("baseURL"), "{name}");
                assert_eq!(
                    made.transcription_model.as_deref(),
                    want.get("transcriptionModel").as_str(),
                    "{name}"
                );
                assert_eq!(
                    made.speech_model.as_deref(),
                    want.get("speechModel").as_str(),
                    "{name}"
                );
                assert_eq!(made.voices, want.strings("voices"), "{name}");
                assert_eq!(made.requires_key, want.boolean("requiresKey"), "{name}");
                want.done();
            }
            (made, problem) => panic!("{name}: {made:?} against {problem:?}"),
        }
        case.done();
    }
}

fn voice_lists(groups: &mut Groups) {
    for (path, case) in groups.group("voiceLists") {
        let mut case = Obj::new(case, path);
        let form = CloudSpeechForm {
            voices: case.string("text").to_owned(),
            ..CloudSpeechForm::default()
        };
        assert_eq!(form.voice_list(), case.strings("voices"));
        case.done();
    }
}

fn offers(groups: &mut Groups) {
    for (path, case) in groups.group("offers") {
        let mut case = Obj::new(case, path);
        let mut configuration = CloudSpeechConfiguration {
            id: "cloud.example".to_owned(),
            name: "Example".to_owned(),
            base_url: "https://speech.example.com/v1".to_owned(),
            transcription_model: case.get("transcriptionModel").as_str().map(str::to_owned),
            speech_model: case.get("speechModel").as_str().map(str::to_owned),
            voices: Vec::new(),
            languages: Vec::new(),
            requires_key: true,
            terms_url: None,
        };
        assert_eq!(configuration.offers(), case.string("label"));
        configuration.voices.push("river".to_owned());
        assert_eq!(configuration.offers(), case.string("label"));
        case.done();
    }
}

fn disclosures(groups: &mut Groups) {
    for (path, case) in groups.group("disclosures") {
        let mut case = Obj::new(case, path);
        let sends = case
            .strings("sends")
            .iter()
            .map(|payload| match payload.as_str() {
                "audio" => CloudPayload::Audio,
                "vocabulary" => CloudPayload::Vocabulary,
                "text" => CloudPayload::Text,
                other => panic!("{other} is not a payload"),
            })
            .collect();
        let info = CloudProviderInfo {
            host: case.string("host").to_owned(),
            sends,
            terms_url: None,
            requires_key: true,
            sent_unencrypted: case.boolean("sentUnencrypted"),
        };
        assert_eq!(info.disclosure(), case.string("sentence"));
        case.done();
    }
}

/// A folder that is removed when the case ends: the cases leave fake key files in it.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

fn lists(groups: &mut Groups) {
    for (index, (path, case)) in groups.group("lists").into_iter().enumerate() {
        let mut case = Obj::new(case, path);
        let name = case.string("name");
        let folder = Scratch(std::env::temp_dir().join(format!(
            "soyeht-vector-lists-{}-{index}",
            std::process::id()
        )));
        drop(std::fs::remove_dir_all(&folder.0));
        std::fs::create_dir_all(&folder.0).unwrap();
        let file = folder.0.join("cloud-providers.json");
        let saved = case.get("saved");
        if !saved.is_null() {
            std::fs::write(&file, serde_json::to_vec(saved).unwrap()).unwrap();
        }
        let vault = Arc::new(FileKeyVault::new(folder.0.join("keys")));
        let mut store = CloudProviderStore::open(&file, vault);
        let ids: Vec<String> = store
            .configurations()
            .iter()
            .map(|configuration| configuration.id.clone())
            .collect();
        assert_eq!(ids, case.strings("ids"), "{name}");
        assert_eq!(store.failure(), case.get("failure").as_str(), "{name}");
        let form = CloudSpeechForm {
            name: "Added".to_owned(),
            address: "https://speech.example.com/v1".to_owned(),
            hearing_model: "listen-1".to_owned(),
            requires_key: true,
            key: "sk-test-1".to_owned(),
            ..CloudSpeechForm::default()
        };
        let added = store.add(&form);
        match case.string("add") {
            "ok" => assert!(added.is_ok(), "{name}: {added:?}"),
            said => assert_eq!(added.err().as_deref(), Some(said), "{name}"),
        }
        let written: Value = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        for keep in case.array("keeps") {
            let mut keep = Obj::new(keep, format!("{name} keeps"));
            let (id, field) = (keep.string("id"), keep.string("field"));
            let entry = written
                .as_array()
                .and_then(|list| list.iter().find(|entry| entry["id"] == id))
                .unwrap_or_else(|| panic!("{name}: {id} is not in the written list"));
            assert_eq!(&entry[field], keep.get("value"), "{name}: {id}.{field}");
            keep.done();
        }
        case.done();
    }
}

fn saved(groups: &mut Groups) {
    for (path, case) in groups.group("saved") {
        let read: CloudSpeechConfiguration = serde_json::from_value(case.clone()).unwrap();
        assert_eq!(serde_json::to_value(read).unwrap(), *case, "{path}");
    }
}

fn credentials(groups: &mut Groups) {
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
        let held: Vec<(&str, &str)> = held.iter().map(|(p, k)| (p.as_str(), k.as_str())).collect();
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
}

fn requests_of(groups: &mut Groups) {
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
            .map(|pair| (text(&pair[0]), text(&pair[1])))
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
}

fn languages(groups: &mut Groups) {
    for (path, case) in groups.group("primaryLanguages") {
        let mut case = Obj::new(case, path);
        let (tag, code) = (case.string("tag"), case.get("code").as_str());
        assert_eq!(primary_language(tag).as_deref(), code, "{tag}");
        case.done();
    }
}

fn prompts(groups: &mut Groups) {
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
}

fn deadlines(groups: &mut Groups) {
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
}

fn speeds(groups: &mut Groups) {
    for (path, case) in groups.group("speeds") {
        let mut case = Obj::new(case, path);
        let speed = case.get("speed").as_f64().unwrap_or(f64::NAN);
        assert!(
            (clamp_speed(speed) - case.number("kept")).abs() < 1e-12,
            "{speed}"
        );
        case.done();
    }
}

fn decodes(groups: &mut Groups) {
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
}

fn encodes(groups: &mut Groups) {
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
}

fn errors(groups: &mut Groups) {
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
}

fn voices(groups: &mut Groups) {
    for (path, case) in groups.group("kokoroVoices") {
        let mut case = Obj::new(case, path);
        let want = (
            case.string("id"),
            case.string("name"),
            case.string("language"),
        );
        let catalogue = catalogue();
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
}

#[test]
fn the_provider_rules_are_those_of_the_vectors() {
    let file = parse(VECTORS);
    read_groups(&file, "voice-providers.json", |groups| {
        configurations(groups);
        saved(groups);
        slugs(groups);
        forms(groups);
        voice_lists(groups);
        offers(groups);
        disclosures(groups);
        lists(groups);
        credentials(groups);
        requests_of(groups);
        languages(groups);
        prompts(groups);
        deadlines(groups);
        speeds(groups);
        decodes(groups);
        encodes(groups);
        errors(groups);
        voices(groups);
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
    let catalogue = catalogue();
    let ids: Vec<&str> = catalogue.synthesizers()[0]
        .voices
        .iter()
        .map(|voice| voice.id.as_str())
        .collect();
    assert_eq!(ids, listed);
}

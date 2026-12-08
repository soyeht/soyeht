//! The models against the reference values that their own Python code computed
//! (`apps/desktop/crates/soyeht-voice-models/tests/data/reference.py`, `tests/data/onnx_reference.json`), on waveforms that this file
//! rebuilds sample for sample.
//!
//! The first test needs nothing: it compares the Rust log-mel features with the reference's. The
//! other two run the real models, which need the ONNX Runtime library and the two model files, so they
//! are ignored by default. Run them where those are: `SOYEHT_VOICE_STORE` is the folder the models
//! were installed into (`cargo run -p soyeht-voice-models --example install_check -- FOLDER`), and
//! `SOYEHT_ONNX_LIBRARY` names the runtime's library when the system pins none (the Mac this is
//! developed on):
//!
//!     SOYEHT_VOICE_STORE=FOLDER cargo test -p soyeht-voice-models -- --ignored

use crate::catalogue::{SILERO_VAD, SMART_TURN};
use crate::mel::{FRAMES, LogMel, MELS, TURN};
use crate::{SileroVoiceActivity, SmartTurnEndOfTurn, VoiceModelStore, environment};
use serde_json::Value;
use soyeht_voice::{EndOfTurn, FRAME_SAMPLES, VoiceActivity, pad_turn_window};
use std::f64::consts::PI;
use std::path::PathBuf;

const REFERENCE: &str = include_str!("../tests/data/onnx_reference.json");

/// The signal of `apps/desktop/crates/soyeht-voice-models/tests/data/reference.py`: two harmonics under a slow envelope, and the noise of
/// a 32-bit linear congruential generator.
fn waveform(count: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..count)
        .map(|index| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(state) / 2_147_483_648.0 - 1.0;
            let i = index as f64;
            let envelope = 0.5 + 0.5 * (2.0 * PI * 1.7 * i / 16_000.0).sin();
            let voice = 0.25
                * envelope
                * ((2.0 * PI * 140.0 * i / 16_000.0).sin()
                    + 0.5 * (2.0 * PI * 420.0 * i / 16_000.0).sin());
            (voice + 0.02 * noise) as f32
        })
        .collect()
}

fn reference() -> Value {
    serde_json::from_str(REFERENCE).unwrap()
}

fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap()
}

#[test]
fn the_log_mel_features_are_those_of_the_reference_implementation() {
    let mel = LogMel::new();
    let reference = reference();
    let cases = reference["smartTurn"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let count = case["samples"].as_u64().unwrap() as usize;
        let seed = u32::try_from(case["seed"].as_u64().unwrap()).unwrap();
        let name = case["name"].as_str().unwrap();
        let features = mel.features(&pad_turn_window(&waveform(count, seed)), TURN);
        assert_eq!(features.len(), MELS * FRAMES, "{name}");
        let mean =
            features.iter().map(|value| f64::from(*value)).sum::<f64>() / features.len() as f64;
        assert!(
            (mean - number(case, "mean")).abs() < 2e-3,
            "{name}: mean {mean}"
        );
        let (low, high) = features
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), value| {
                (low.min(*value), high.max(*value))
            });
        assert!(
            (f64::from(low) - number(case, "min")).abs() < 2e-3,
            "{name}: min {low}"
        );
        assert!(
            (f64::from(high) - number(case, "max")).abs() < 2e-3,
            "{name}: max {high}"
        );
        for (pick, want) in case["picks"].as_object().unwrap() {
            let (row, column) = pick.split_once(':').unwrap();
            let (row, column): (usize, usize) = (row.parse().unwrap(), column.parse().unwrap());
            let got = f64::from(features[row * FRAMES + column]);
            assert!(
                (got - want.as_f64().unwrap()).abs() < 2e-3,
                "{name} {pick}: {got}"
            );
        }
    }
}

/// The installed store, and the runtime's library: the one the store holds, or the one named.
pub(crate) fn installed() -> (VoiceModelStore, PathBuf) {
    let store = VoiceModelStore::new(PathBuf::from(
        std::env::var_os("SOYEHT_VOICE_STORE").unwrap(),
    ));
    let library = std::env::var_os("SOYEHT_ONNX_LIBRARY")
        .map(PathBuf::from)
        .or_else(|| store.runtime_library())
        .unwrap();
    (store, library)
}

#[test]
#[ignore = "needs the models and the ONNX Runtime installed (SOYEHT_VOICE_STORE)"]
fn silero_gives_the_probabilities_of_its_own_wrapper() {
    let (store, library) = installed();
    let environment = environment(&library).unwrap();
    let mut detector =
        SileroVoiceActivity::load(&environment, &store.model_path(&SILERO_VAD)).unwrap();
    let reference = reference();
    let audio = waveform(reference["silero"]["samples"].as_u64().unwrap() as usize, 5);
    let wanted = reference["silero"]["probabilities"].as_array().unwrap();
    assert_eq!(audio.len() / FRAME_SAMPLES, wanted.len());
    for (frame, want) in audio.as_chunks::<FRAME_SAMPLES>().0.iter().zip(wanted) {
        let got = detector.probability(frame).unwrap();
        assert!((got - want.as_f64().unwrap()).abs() < 1e-3, "{got} {want}");
    }
    // A new stream starts as the first did.
    detector.reset();
    let first = detector.probability(&audio[..FRAME_SAMPLES]).unwrap();
    assert!((first - wanted[0].as_f64().unwrap()).abs() < 1e-3);
}

#[test]
#[ignore = "needs the models and the ONNX Runtime installed (SOYEHT_VOICE_STORE)"]
fn smart_turn_gives_the_probabilities_of_its_own_code() {
    let (store, library) = installed();
    let environment = environment(&library).unwrap();
    let model = SmartTurnEndOfTurn::load(&environment, &store.model_path(&SMART_TURN)).unwrap();
    for case in reference()["smartTurn"].as_array().unwrap() {
        let count = case["samples"].as_u64().unwrap() as usize;
        let seed = u32::try_from(case["seed"].as_u64().unwrap()).unwrap();
        let got = model.probability(&waveform(count, seed)).unwrap();
        let want = number(case, "probability");
        assert!((got - want).abs() < 2e-3, "{}: {got} {want}", case["name"]);
        assert_eq!(
            model.is_complete(&waveform(count, seed)).unwrap(),
            want > 0.5
        );
    }
}

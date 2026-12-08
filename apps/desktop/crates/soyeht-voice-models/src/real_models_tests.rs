//! The plumbing of the two speech models that the scripted graphs of `whisper` and `kokoro` cannot
//! reach: the real inputs and outputs of the ONNX files (`OrtWhisper::run_decoder` with and without
//! its cache, `OrtKokoro::run`). They run the real models, so they are ignored by default; run them
//! where the models and the runtime are installed (see `reference_tests`):
//!
//!     SOYEHT_VOICE_STORE=FOLDER cargo test -p soyeht-voice-models -- --ignored

use crate::reference_tests::installed;
use crate::{Kokoro, SpeechModel, Whisper};

/// What Kokoro says, from 24 kHz to the 16 kHz the recognizer reads (a linear interpolation, which
/// speech survives).
fn at_16_khz(audio: &[f32]) -> Vec<f32> {
    (0..audio.len() * 2 / 3)
        .map(|at| {
            let source = at as f32 * 1.5;
            let (low, fraction) = (source as usize, source.fract());
            let next = audio.get(low + 1).copied().unwrap_or(audio[low]);
            audio[low] * (1.0 - fraction) + next * fraction
        })
        .collect()
}

#[test]
#[ignore = "needs the models and the ONNX Runtime installed (SOYEHT_VOICE_STORE)"]
fn kokoro_speaks_in_each_accent_with_the_real_model() {
    let (store, library) = installed();
    let kokoro = Kokoro::load_from_library(&library, &store).unwrap();
    let text = "Please open the settings panel.";
    let american = kokoro.synthesize(text, "af_heart", 1.0, &|| false).unwrap();
    let british = kokoro
        .synthesize(text, "bm_george", 1.0, &|| false)
        .unwrap();
    for audio in [&american, &british] {
        let seconds = audio.len() as f32 / 24_000.0;
        assert!((1.0..6.0).contains(&seconds), "{seconds} s");
        let rms =
            (audio.iter().map(|sample| sample * sample).sum::<f32>() / audio.len() as f32).sqrt();
        assert!((0.01..0.5).contains(&rms), "{rms}");
    }
    // The pace is the model's: a faster voice is shorter.
    let fast = kokoro.synthesize(text, "af_heart", 1.5, &|| false).unwrap();
    assert!(fast.len() < american.len() * 4 / 5);
}

#[test]
#[ignore = "needs the models and the ONNX Runtime installed (SOYEHT_VOICE_STORE)"]
fn whisper_reads_what_kokoro_says_and_keeps_a_quiet_room_short_with_the_real_model() {
    let (store, library) = installed();
    let kokoro = Kokoro::load_from_library(&library, &store).unwrap();
    let whisper = Whisper::load_from_library(&library, &store).unwrap();
    let speech = kokoro
        .synthesize("Please open the settings panel.", "af_heart", 1.0, &|| {
            false
        })
        .unwrap();
    let audio = at_16_khz(&speech);
    // With the language named, and with the decoder's own choice, with and without the cache.
    for language in [Some("en"), None] {
        let heard = whisper.transcribe(&audio, language, &|| false).unwrap();
        let heard = heard.to_lowercase();
        assert!(
            heard.contains("settings") && heard.contains("panel"),
            "{heard:?}"
        );
    }
    // A quiet room (a noise floor of about -60 dB, which no microphone is below): no words.
    let mut state = 12_345_u32;
    let room: Vec<f32> = (0..3 * 16_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (f64::from(state) / 2_147_483_648.0 - 1.0) as f32 * 0.001
        })
        .collect();
    let heard = whisper.transcribe(&room, None, &|| false).unwrap();
    // The guard is the reference's (quiet and not sure), so a sure guess may stay; it is a word or
    // two at most, and the voice-activity model keeps a quiet room from being heard at all.
    assert!(heard.chars().count() <= 4, "a quiet room gave {heard:?}");
}

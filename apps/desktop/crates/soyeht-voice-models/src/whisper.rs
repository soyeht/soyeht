//! Whisper small on the ONNX Runtime, on the processor: the speech of a turn in, its words out
//! (ADR 0166, slice 8b). The audio is turned into Whisper's log-mel features (thirty seconds, padded
//! with silence), the encoder reads them once, and the decoder says one token at a time, always the
//! likeliest one (greedy), with its cache, until it says the end or the text is as long as the audio
//! allows. The language is the person's, or the decoder's own choice when the person named none.
//!
//! A turn longer than thirty seconds is cut into equal parts of at most thirty, each read on its own
//! and the texts joined: Whisper's window is a fixed thirty seconds, and a cut may split a word.
//! The model is not told the person's vocabulary (the Apple recognizers are, as the prompt of a
//! cloud one is): that would need Whisper's tokenizer in the other direction.

use crate::catalogue::PinnedModel;
use crate::install::VoiceModelStore;
use crate::mel::{LogMel, MELS, WHISPER};
use crate::runtime::{session_with_threads, speech_threads};
use crate::speech_catalogue::{
    WHISPER_CONFIG, WHISPER_DECODER, WHISPER_ENCODER, WHISPER_GENERATION, WHISPER_SMALL,
    WHISPER_TOKENIZER,
};
use crate::speech_error::SpeechModelError;
use crate::speech_model::SpeechModel;
use crate::whisper_text::{Shape, WhisperText, log_probability};
use ort::environment::Environment;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor};
use soyeht_onnx_runtime::ort;
use soyeht_voice::SAMPLE_RATE;
use std::borrow::Cow;
use std::sync::Mutex;

/// A window of audio, in samples: what the encoder reads at a time.
const WINDOW_SAMPLES: usize = WHISPER.samples;
/// The tokens a second of speech may need, and a margin: a text longer than this is the decoder
/// repeating itself.
const TOKENS_PER_SECOND: usize = 8;
const TOKEN_MARGIN: usize = 12;

/// What the model computes, with the decoder's cache and the encoder's answer kept between calls.
pub(crate) trait WhisperGraph: Send {
    /// Runs the encoder on `features` (80 rows of 3000) and keeps its answer for the decoder.
    fn encode(&mut self, features: &[f32]) -> Result<(), SpeechModelError>;
    /// Runs the decoder on a whole prompt with no cache, starting a new cache: the logits of its last
    /// position.
    fn begin(&mut self, prompt: &[i64]) -> Result<Vec<f32>, SpeechModelError>;
    /// Runs the decoder on one more token with the cache: its logits.
    fn step(&mut self, token: i64) -> Result<Vec<f32>, SpeechModelError>;
}

pub struct Whisper {
    graph: Mutex<Box<dyn WhisperGraph>>,
    mel: LogMel,
    text: WhisperText,
}

impl SpeechModel for Whisper {
    /// Loads the model of `store` into `environment`: two sessions of several threads, and the three
    /// small files. The model must be installed.
    fn load(environment: &Environment, store: &VoiceModelStore) -> Result<Self, SpeechModelError> {
        let model: &PinnedModel = &WHISPER_SMALL;
        let read = |index| {
            std::fs::read(store.file_path(model, index)).map_err(|_| SpeechModelError::Files)
        };
        let text = WhisperText::parse(
            &read(WHISPER_TOKENIZER)?,
            &read(WHISPER_GENERATION)?,
            &read(WHISPER_CONFIG)?,
        )?;
        let load = |index| {
            session_with_threads(
                environment,
                &store.file_path(model, index),
                speech_threads(),
            )
            .map_err(|_| SpeechModelError::Load)
        };
        let graph = OrtWhisper::new(load(WHISPER_ENCODER)?, load(WHISPER_DECODER)?, text.shape);
        Ok(Self::with_graph(Box::new(graph), text))
    }
}

impl Whisper {
    pub(crate) fn with_graph(graph: Box<dyn WhisperGraph>, text: WhisperText) -> Self {
        Self {
            graph: Mutex::new(graph),
            mel: LogMel::new(),
            text,
        }
    }

    /// The words of `audio` (mono, 16 kHz). `language` is a Whisper language code (`pt`) or none for
    /// the decoder's own choice. `cancelled` is asked between tokens and between windows.
    pub fn transcribe(
        &self,
        audio: &[f32],
        language: Option<&str>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, SpeechModelError> {
        let language = language.and_then(|code| self.text.language_token(code));
        let mut graph = self.graph.lock().unwrap_or_else(|held| held.into_inner());
        let mut words = Vec::new();
        for part in windows(audio) {
            if cancelled() {
                return Err(SpeechModelError::Cancelled);
            }
            let features = self.mel.features(part, WHISPER);
            graph.encode(&features)?;
            let seconds = part.len().div_ceil(SAMPLE_RATE);
            let limit = TOKEN_MARGIN + TOKENS_PER_SECOND * seconds;
            let text = say(graph.as_mut(), &self.text, language, limit, cancelled)?;
            if !text.is_empty() {
                words.push(text);
            }
        }
        Ok(words.join(" "))
    }
}

/// How far before the end of a window a cut may be looked for, and how long a stretch is measured.
const LOOK_BACK: usize = 2 * SAMPLE_RATE;
const STRETCH: usize = SAMPLE_RATE / 50;

/// The turn in parts of at most a window, each cut at the quietest stretch of 20 ms in the last two
/// seconds of its window, where a word is least likely to be split.
fn windows(audio: &[f32]) -> Vec<&[f32]> {
    let mut parts = Vec::new();
    let mut rest = audio;
    while rest.len() > WINDOW_SAMPLES {
        let from = WINDOW_SAMPLES - LOOK_BACK;
        let quietest = rest[from..WINDOW_SAMPLES]
            .chunks(STRETCH)
            .enumerate()
            .map(|(at, stretch)| {
                (
                    at,
                    stretch.iter().map(|sample| sample * sample).sum::<f32>(),
                )
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map_or(0, |(at, _)| at);
        let (head, tail) = rest.split_at(from + quietest * STRETCH + STRETCH / 2);
        parts.push(head);
        rest = tail;
    }
    parts.push(rest);
    parts
}

fn likeliest(logits: &[f32], allowed: impl Fn(usize) -> bool) -> Option<i64> {
    logits
        .iter()
        .enumerate()
        .filter(|(token, value)| allowed(*token) && value.is_finite())
        .max_by(|left, right| left.1.total_cmp(right.1))
        .and_then(|(token, _)| i64::try_from(token).ok())
}

/// A window is taken for silence, as in OpenAI's own code, when the chance of no speech is above
/// this and the text it gave is not confident: its average log-probability per token is below the
/// second number. A quiet "yes" that the decoder is sure of is kept.
const NO_SPEECH_LIMIT: f64 = 0.6;
const CONFIDENT_LOG_PROBABILITY: f64 = -1.0;
/// How many times a run of tokens must repeat at the end of a text that ran out of room to be taken
/// for the decoder going round in a circle, and the longest run it looks for.
const REPEATS: usize = 4;
const LONGEST_RUN: usize = 16;

/// Keeps one copy of the run of tokens that ends `said` and repeats `REPEATS` times or more; says
/// whether there was one.
fn collapse_repeats(said: &mut Vec<i64>) -> bool {
    for run in 1..=LONGEST_RUN.min(said.len() / REPEATS) {
        let last = &said[said.len() - run..];
        let repeats = said.rchunks(run).take_while(|chunk| *chunk == last).count();
        if repeats >= REPEATS {
            said.truncate(said.len() - (repeats - 1) * run);
            return true;
        }
    }
    false
}

/// The text of the window the encoder holds.
fn say(
    graph: &mut dyn WhisperGraph,
    text: &WhisperText,
    language: Option<i64>,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, SpeechModelError> {
    // What the decoder says after the start token alone: whether there is speech, and which language.
    let first = graph.begin(&[text.start])?;
    let quiet = text.no_speech_probability(&first) > NO_SPEECH_LIMIT;
    let language = match language {
        Some(token) => token,
        None => {
            let languages: Vec<i64> = text.language_tokens().collect();
            likeliest(&first, |token| {
                i64::try_from(token).is_ok_and(|token| languages.contains(&token))
            })
            .ok_or(SpeechModelError::Run)?
        }
    };
    let prompt = [text.start, language, text.transcribe, text.no_timestamps];
    let room = text.max_positions.saturating_sub(prompt.len());
    let mut logits = graph.begin(&prompt)?;
    let mut said = Vec::new();
    let mut ended = false;
    let mut log_sum = 0.0;
    for step in 0..limit.min(room) {
        if cancelled() {
            return Err(SpeechModelError::Cancelled);
        }
        // What the decoder may not say is out before the choice and before the probability of the
        // choice is taken, as in the reference.
        let allowed: Vec<f32> = logits
            .iter()
            .enumerate()
            .map(|(token, logit)| {
                let suppressed =
                    i64::try_from(token).is_ok_and(|token| text.suppressed(token, step == 0));
                if suppressed {
                    f32::NEG_INFINITY
                } else {
                    *logit
                }
            })
            .collect();
        let token = likeliest(&allowed, |_| true).ok_or(SpeechModelError::Run)?;
        log_sum += log_probability(&allowed, token);
        if token == text.end {
            ended = true;
            break;
        }
        said.push(token);
        logits = graph.step(token)?;
    }
    // A window that is quiet and gave a text the decoder was not sure of is silence that it filled.
    if quiet && log_sum / (said.len() + 1) as f64 <= CONFIDENT_LOG_PROBABILITY {
        return Ok(String::new());
    }
    // A text that ran out of room, and ends in the same words over and over, is the decoder going
    // round in a circle: it keeps one of them.
    if !ended && collapse_repeats(&mut said) {
        soyeht_platform::log::event("voice.whisper_repeated", &[]);
    }
    Ok(text.decode(&said))
}

/// The two sessions and what the decoder carries from one token to the next.
struct OrtWhisper {
    encoder: Session,
    decoder: Session,
    shape: Shape,
    /// The encoder's answer, which every decoder call reads.
    hidden: Option<DynValue>,
    /// The attention keys and values of the audio, made once, by the first decoder call.
    audio_cache: Vec<(String, DynValue)>,
    /// The keys and values of the tokens said so far.
    token_cache: Vec<(String, DynValue)>,
}

/// The names of the cache's four tensors of a layer: for the tokens, then for the audio.
fn cache_names(layer: usize) -> [(String, String); 4] {
    let name = |side: &str, kind: &str| {
        (
            format!("past_key_values.{layer}.{side}.{kind}"),
            format!("present.{layer}.{side}.{kind}"),
        )
    };
    [
        name("decoder", "key"),
        name("decoder", "value"),
        name("encoder", "key"),
        name("encoder", "value"),
    ]
}

impl OrtWhisper {
    fn new(encoder: Session, decoder: Session, shape: Shape) -> Self {
        Self {
            encoder,
            decoder,
            shape,
            hidden: None,
            audio_cache: Vec::new(),
            token_cache: Vec::new(),
        }
    }

    fn run_decoder(&mut self, tokens: &[i64], cached: bool) -> Result<Vec<f32>, SpeechModelError> {
        let failed = |_| SpeechModelError::Run;
        let hidden = self.hidden.as_ref().ok_or(SpeechModelError::Run)?;
        let ids = Tensor::from_array(([1_usize, tokens.len()], tokens.to_vec())).map_err(failed)?;
        let switch = Tensor::from_array(([1_usize], vec![cached])).map_err(failed)?;
        // With no cache the decoder reads none of the past, but its graph wants the inputs: one
        // position of zeros stands in for each.
        let Shape {
            heads, head_width, ..
        } = self.shape;
        let none = Tensor::from_array((
            [1_usize, heads, 1, head_width],
            vec![0.0_f32; heads * head_width],
        ))
        .map_err(failed)?;
        let mut inputs: Vec<(Cow<'_, str>, SessionInputValue<'_>)> = vec![
            ("input_ids".into(), ids.into()),
            ("encoder_hidden_states".into(), hidden.into()),
            ("use_cache_branch".into(), switch.into()),
        ];
        for layer in 0..self.shape.layers {
            for (index, (past, _)) in cache_names(layer).into_iter().enumerate() {
                let kept = if index < 2 {
                    &self.token_cache
                } else {
                    &self.audio_cache
                };
                let value: SessionInputValue<'_> = if cached {
                    kept.iter()
                        .find(|(name, _)| *name == past)
                        .map(|(_, value)| value)
                        .ok_or(SpeechModelError::Run)?
                        .into()
                } else {
                    (&none).into()
                };
                inputs.push((past.into(), value));
            }
        }
        let mut outputs = self.decoder.run(inputs).map_err(failed)?;
        let last = {
            let (shape, logits) = outputs["logits"]
                .try_extract_tensor::<f32>()
                .map_err(failed)?;
            let width = shape
                .last()
                .copied()
                .and_then(|width| usize::try_from(width).ok());
            let width = width
                .filter(|width| *width > 0)
                .ok_or(SpeechModelError::Run)?;
            logits
                .get(logits.len().saturating_sub(width)..)
                .ok_or(SpeechModelError::Run)?
                .to_vec()
        };
        let mut token_cache = Vec::new();
        let mut audio_cache = Vec::new();
        for layer in 0..self.shape.layers {
            for (index, (past, present)) in cache_names(layer).into_iter().enumerate() {
                // The audio's keys and values are made by the call with no cache and kept.
                if index >= 2 && cached {
                    continue;
                }
                let value = outputs.remove(&present).ok_or(SpeechModelError::Run)?;
                if index < 2 {
                    token_cache.push((past, value));
                } else {
                    audio_cache.push((past, value));
                }
            }
        }
        self.token_cache = token_cache;
        if !cached {
            self.audio_cache = audio_cache;
        }
        Ok(last)
    }
}

impl WhisperGraph for OrtWhisper {
    fn encode(&mut self, features: &[f32]) -> Result<(), SpeechModelError> {
        let failed = |_| SpeechModelError::Run;
        let frames = features.len() / MELS;
        let input =
            Tensor::from_array(([1_usize, MELS, frames], features.to_vec())).map_err(failed)?;
        let mut outputs = self
            .encoder
            .run(ort::inputs!["input_features" => input])
            .map_err(failed)?;
        self.hidden = Some(
            outputs
                .remove("last_hidden_state")
                .ok_or(SpeechModelError::Run)?,
        );
        Ok(())
    }

    fn begin(&mut self, prompt: &[i64]) -> Result<Vec<f32>, SpeechModelError> {
        self.run_decoder(prompt, false)
    }

    fn step(&mut self, token: i64) -> Result<Vec<f32>, SpeechModelError> {
        self.run_decoder(&[token], true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A decoder that says what it was scripted to say, one token at a time, and records the calls.
    struct Scripted {
        words: Vec<i64>,
        spoken: usize,
        /// What it says after the start token alone: the language, or "no speech".
        first: i64,
        /// How sure it is of each word: the logit of the one it says, the others being 0.
        peak: f32,
        calls: Arc<Mutex<Vec<String>>>,
    }

    const VOCABULARY: usize = 12;
    const LANGUAGE_PORTUGUESE: i64 = 7;
    const NO_SPEECH: i64 = 9;

    fn logits_with(token: i64, peak: f32) -> Vec<f32> {
        let mut logits = vec![0.0; VOCABULARY];
        logits[token as usize] = peak;
        logits
    }

    fn logits_for(token: i64) -> Vec<f32> {
        logits_with(token, 5.0)
    }

    impl WhisperGraph for Scripted {
        fn encode(&mut self, features: &[f32]) -> Result<(), SpeechModelError> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("encode {}", features.len()));
            self.spoken = 0;
            Ok(())
        }

        fn begin(&mut self, prompt: &[i64]) -> Result<Vec<f32>, SpeechModelError> {
            self.calls.lock().unwrap().push(format!("begin {prompt:?}"));
            Ok(if prompt.len() == 1 {
                logits_for(self.first)
            } else {
                logits_with(self.words[0], self.peak)
            })
        }

        fn step(&mut self, token: i64) -> Result<Vec<f32>, SpeechModelError> {
            self.calls.lock().unwrap().push(format!("step {token}"));
            self.spoken += 1;
            let next = self.words.get(self.spoken).copied();
            Ok(logits_with(
                next.unwrap_or(WhisperText::for_tests().end),
                self.peak,
            ))
        }
    }

    fn whisper_hearing(first: i64, words: &[i64]) -> (Whisper, Arc<Mutex<Vec<String>>>) {
        whisper_unsure(first, 5.0, words)
    }

    fn whisper_unsure(first: i64, peak: f32, words: &[i64]) -> (Whisper, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let graph = Scripted {
            words: words.to_vec(),
            spoken: 0,
            first,
            peak,
            calls: calls.clone(),
        };
        (
            Whisper::with_graph(Box::new(graph), WhisperText::for_tests()),
            calls,
        )
    }

    fn whisper(words: &[i64]) -> (Whisper, Arc<Mutex<Vec<String>>>) {
        whisper_hearing(LANGUAGE_PORTUGUESE, words)
    }

    #[test]
    fn the_decoder_says_its_words_until_the_end_with_the_language_it_was_given() {
        let (model, calls) = whisper(&[0, 2]);
        let heard = model.transcribe(&[0.1; 16_000], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok("helloorld"));
        let calls = calls.lock().unwrap().clone();
        assert_eq!(calls[0], format!("encode {}", MELS * 3000));
        // After the start token alone (is there speech?), then the prompt: start, language,
        // transcribe, no timestamps.
        assert_eq!(calls[1], "begin [4]");
        assert_eq!(calls[2], "begin [4, 6, 7, 8]");
        assert_eq!(calls[3..], ["step 0", "step 2"]);
    }

    #[test]
    fn with_no_language_or_one_whisper_does_not_know_the_decoder_chooses() {
        for language in [None, Some("xx")] {
            let (model, calls) = whisper(&[0]);
            assert_eq!(
                model
                    .transcribe(&[0.1; 100], language, &|| false)
                    .as_deref(),
                Ok("hello")
            );
            // It said Portuguese (7) after the start token.
            assert_eq!(calls.lock().unwrap()[2], "begin [4, 7, 7, 8]");
        }
    }

    #[test]
    fn a_quiet_window_is_silence_only_when_what_the_decoder_made_of_it_is_not_confident() {
        // It calls the window quiet and is not sure of the words it made: silence.
        let (model, _) = whisper_unsure(NO_SPEECH, 0.5, &[0, 2]);
        let heard = model.transcribe(&[0.0; 16_000], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok(""));
        // It calls the window quiet and is sure of a word, as of a quiet "yes": the word is kept.
        let (model, _) = whisper_hearing(NO_SPEECH, &[0, 2]);
        let heard = model.transcribe(&[0.01; 16_000], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok("helloorld"));
        // Not sure, and no call of silence: kept too.
        let (model, _) = whisper_unsure(LANGUAGE_PORTUGUESE, 0.5, &[0, 2]);
        assert_eq!(
            model
                .transcribe(&[0.1; 16_000], Some("en"), &|| false)
                .as_deref(),
            Ok("helloorld")
        );
    }

    #[test]
    fn a_suppressed_word_is_never_chosen() {
        // Token 3 is on the model's own list: the next likeliest is the end.
        let (model, _) = whisper(&[3]);
        let heard = model.transcribe(&[0.1; 100], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok(""));
    }

    #[test]
    fn a_decoder_that_goes_round_in_a_circle_is_cut_by_the_audio_and_keeps_one_round() {
        // One second allows 8 tokens and 12 more, and the room is 12: the circle is cut there.
        let (model, calls) = whisper(&[0; 500]);
        let heard = model.transcribe(&[0.1; 16_000], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok("hello"));
        // The encoder, the start token, the prompt, and 12 tokens.
        assert_eq!(calls.lock().unwrap().len(), 3 + 12);
        // A text that fills its room with other words is whole.
        let words = [0, 1, 2, 2, 1, 0, 1, 1, 2, 0, 2, 2];
        let (model, _) = whisper(&words);
        let heard = model.transcribe(&[0.1; 16_000], Some("en"), &|| false);
        assert_eq!(
            heard.unwrap().matches(" w").count() + 1,
            5,
            "its words are all there"
        );
    }

    #[test]
    fn repeats_at_the_end_collapse_to_one_and_other_texts_stay() {
        let mut said = vec![1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3];
        assert!(collapse_repeats(&mut said));
        assert_eq!(said, [1, 2, 3]);
        let mut said = vec![1, 2, 3, 1, 2, 3, 1, 2, 3];
        assert!(!collapse_repeats(&mut said), "three rounds are not enough");
        assert!(!collapse_repeats(&mut Vec::new()));
    }

    #[test]
    fn a_long_turn_is_cut_in_the_quietest_stretch_before_the_end_of_a_window() {
        let mut audio = vec![0.5; WINDOW_SAMPLES + 3 * SAMPLE_RATE];
        // A pause 1.5 s before the end of the first window.
        let pause = WINDOW_SAMPLES - SAMPLE_RATE * 3 / 2;
        audio[pause..pause + 2 * STRETCH].fill(0.0);
        let parts = windows(&audio);
        assert_eq!(parts.len(), 2);
        let cut = parts[0].len();
        assert!(
            (pause..=pause + 2 * STRETCH).contains(&cut),
            "{cut} is not in the pause"
        );
        assert_eq!(parts[0].len() + parts[1].len(), audio.len());
        assert_eq!(windows(&audio[..WINDOW_SAMPLES]).len(), 1);
        assert_eq!(windows(&[]).len(), 1);
    }

    #[test]
    fn audio_longer_than_a_window_is_read_in_parts_and_the_texts_joined() {
        let (model, calls) = whisper(&[0]);
        let heard = model.transcribe(&vec![0.1; WINDOW_SAMPLES + 10], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok("hello hello"));
        let encodes = calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.starts_with("encode"))
            .count();
        assert_eq!(encodes, 2);
    }

    #[test]
    fn a_turn_that_is_cancelled_stops_before_it_runs_the_model() {
        let (model, calls) = whisper(&[0]);
        assert_eq!(
            model.transcribe(&[0.1; 100], Some("en"), &|| true),
            Err(SpeechModelError::Cancelled)
        );
        assert!(calls.lock().unwrap().is_empty());
    }
}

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
use crate::runtime::{environment, session_with_threads, speech_threads};
use crate::speech_catalogue::{
    WHISPER_CONFIG, WHISPER_DECODER, WHISPER_ENCODER, WHISPER_GENERATION, WHISPER_SMALL,
    WHISPER_TOKENIZER,
};
use crate::speech_error::SpeechModelError;
use crate::whisper_text::{Shape, WhisperText};
use ort::environment::Environment;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor};
use soyeht_voice::SAMPLE_RATE;
use std::borrow::Cow;
use std::path::Path;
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

impl Whisper {
    /// Loads the model that `store` holds, on the runtime it holds.
    pub fn load_installed(store: &VoiceModelStore) -> Result<Self, SpeechModelError> {
        let library = store.runtime_library().ok_or(SpeechModelError::Runtime)?;
        Self::load_from_library(&library, store)
    }

    /// Loads the model that `store` holds, on the runtime library at `library`.
    pub fn load_from_library(
        library: &Path,
        store: &VoiceModelStore,
    ) -> Result<Self, SpeechModelError> {
        let environment = environment(library).map_err(|_| SpeechModelError::Runtime)?;
        Self::load(&environment, store)
    }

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
        let windows = audio.len().div_ceil(WINDOW_SAMPLES).max(1);
        let length = audio.len().div_ceil(windows);
        let mut graph = self.graph.lock().unwrap_or_else(|held| held.into_inner());
        let mut words = Vec::new();
        for part in audio.chunks(length.max(1)) {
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

fn likeliest(logits: &[f32], allowed: impl Fn(usize) -> bool) -> Option<i64> {
    logits
        .iter()
        .enumerate()
        .filter(|(token, value)| allowed(*token) && value.is_finite())
        .max_by(|left, right| left.1.total_cmp(right.1))
        .and_then(|(token, _)| i64::try_from(token).ok())
}

/// The text of the window the encoder holds.
fn say(
    graph: &mut dyn WhisperGraph,
    text: &WhisperText,
    language: Option<i64>,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, SpeechModelError> {
    let language = match language {
        Some(token) => token,
        None => {
            // The decoder's own choice: the likeliest language token after the start token alone.
            let logits = graph.begin(&[text.start])?;
            let languages: Vec<i64> = text.language_tokens().collect();
            likeliest(&logits, |token| {
                i64::try_from(token).is_ok_and(|token| languages.contains(&token))
            })
            .ok_or(SpeechModelError::Run)?
        }
    };
    let prompt = [text.start, language, text.transcribe, text.no_timestamps];
    let room = text.max_positions.saturating_sub(prompt.len());
    let mut logits = graph.begin(&prompt)?;
    let mut said = Vec::new();
    for step in 0..limit.min(room) {
        if cancelled() {
            return Err(SpeechModelError::Cancelled);
        }
        let token = likeliest(&logits, |token| {
            i64::try_from(token).is_ok_and(|token| !text.suppressed(token, step == 0))
        })
        .ok_or(SpeechModelError::Run)?;
        if token == text.end {
            break;
        }
        said.push(token);
        logits = graph.step(token)?;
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
        calls: Arc<Mutex<Vec<String>>>,
    }

    const VOCABULARY: usize = 12;

    fn logits_for(token: i64) -> Vec<f32> {
        let mut logits = vec![0.0; VOCABULARY];
        logits[token as usize] = 5.0;
        logits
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
            // Asked for its language it says Portuguese (7), else the first word.
            Ok(if prompt.len() == 1 {
                logits_for(7)
            } else {
                logits_for(self.words[0])
            })
        }

        fn step(&mut self, token: i64) -> Result<Vec<f32>, SpeechModelError> {
            self.calls.lock().unwrap().push(format!("step {token}"));
            self.spoken += 1;
            Ok(logits_for(
                self.words
                    .get(self.spoken)
                    .copied()
                    .unwrap_or(WhisperText::for_tests().end),
            ))
        }
    }

    fn whisper(words: &[i64]) -> (Whisper, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let graph = Scripted {
            words: words.to_vec(),
            spoken: 0,
            calls: calls.clone(),
        };
        (
            Whisper::with_graph(Box::new(graph), WhisperText::for_tests()),
            calls,
        )
    }

    #[test]
    fn the_decoder_says_its_words_until_the_end_with_the_language_it_was_given() {
        let (model, calls) = whisper(&[0, 2]);
        let heard = model.transcribe(&[0.1; 16_000], Some("en"), &|| false);
        assert_eq!(heard.as_deref(), Ok("helloorld"));
        let calls = calls.lock().unwrap().clone();
        assert_eq!(calls[0], format!("encode {}", MELS * 3000));
        // The prompt: start, language, transcribe, no timestamps.
        assert_eq!(calls[1], "begin [4, 6, 7, 8]");
        assert_eq!(calls[2..], ["step 0", "step 2"]);
    }

    #[test]
    fn with_no_language_the_decoder_chooses_one_first() {
        let (model, calls) = whisper(&[0]);
        assert_eq!(
            model.transcribe(&[0.1; 100], None, &|| false).as_deref(),
            Ok("hello")
        );
        let calls = calls.lock().unwrap().clone();
        assert_eq!(calls[1], "begin [4]");
        assert_eq!(calls[2], "begin [4, 7, 7, 8]");
        // A code Whisper does not know is no language: the decoder chooses.
        let (model, calls) = whisper(&[0]);
        model.transcribe(&[0.1; 100], Some("xx"), &|| false).ok();
        assert_eq!(calls.lock().unwrap()[1], "begin [4]");
    }

    #[test]
    fn a_suppressed_word_is_never_chosen() {
        // Token 3 is on the model's own list: the next likeliest is taken.
        let (model, _) = whisper(&[3]);
        let heard = model.transcribe(&[0.1; 100], Some("en"), &|| false);
        assert_ne!(heard.as_deref(), Ok("\u{e9}"));
    }

    #[test]
    fn a_decoder_that_never_stops_is_cut_by_the_length_of_the_audio() {
        let (model, calls) = whisper(&[0; 500]);
        let heard = model.transcribe(&[0.1; 16_000], Some("en"), &|| false);
        let said = heard.unwrap().matches("hello").count();
        // One second allows 8 tokens and a margin of 12, and the text holds at most 16.
        assert!(said <= 16, "{said}");
        assert_eq!(calls.lock().unwrap().len(), 2 + said);
    }

    #[test]
    fn audio_longer_than_a_window_is_read_in_equal_parts_and_the_texts_joined() {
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

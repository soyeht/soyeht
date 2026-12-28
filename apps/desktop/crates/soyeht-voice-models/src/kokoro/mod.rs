//! Kokoro 82M on the ONNX Runtime, speaking English on the processor (ADR 0166, slice 8b): a text
//! goes in as phonemes (`phonemes`, from misaki's pronunciation lists), the model reads their ids
//! and the style of a voice for that length, and 24 kHz audio comes out. A long text is said in
//! passes, one after the other, with a short silence between; the model keeps no state between them.
//!
//! Kokoro has no timings to give (the ONNX file answers with the waveform only), so the mouth of the
//! avatar follows the loudness of what plays, the energy tier of ADR 0166 section 6.
//!
//! English only, as on the Apple clients: the phonemizer other languages need (espeak-ng) is GPL and
//! is not used (ADR 0149).

mod letters;
mod lexicon;
mod numbers;
mod phonemes;

use crate::install::VoiceModelStore;
use crate::runtime::{session_with_threads, speech_threads};
use crate::speech_catalogue::{
    KOKORO, KOKORO_FIRST_VOICE, KOKORO_GB_GOLD, KOKORO_GB_SILVER, KOKORO_MODEL, KOKORO_TOKENS,
    KOKORO_US_GOLD, KOKORO_US_SILVER, VOICE_BYTES,
};
use crate::speech_error::SpeechModelError;
use crate::speech_model::SpeechModel;
use lexicon::Lexicon;
use ort::environment::Environment;
use ort::value::Tensor;
use serde_json::Value;
use soyeht_onnx_runtime::ort;
use soyeht_protocol::client_policy::VOICE_KOKORO_GAP_SECONDS;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What Kokoro writes: mono samples at this rate.
pub const SAMPLE_RATE: u32 = 24_000;
/// The longest text of a pass the model reads, without its two pads.
const MAX_TOKENS: usize = 510;
/// How many phonemes a pass holds. The model reads up to `MAX_TOKENS`, but a long pass is slower to
/// start and drifts; a sentence of the loop (at most 240 characters) is one or two.
const PASS_PHONEMES: usize = 220;
const STYLE_WIDTH: usize = 256;

/// What the model computes for one pass.
pub(crate) trait KokoroGraph: Send {
    /// The audio of `ids` (padded at both ends) in the voice `style`, at `speed`.
    fn run(&mut self, ids: &[i64], style: &[f32], speed: f32)
    -> Result<Vec<f32>, SpeechModelError>;
}

/// The two ways English is said by the voices: American (`a`) and British (`b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Accent {
    American,
    British,
}

/// The ids of the voices of the model: the names of its voice files without their extension.
pub fn voice_ids() -> impl Iterator<Item = &'static str> {
    KOKORO.files[KOKORO_FIRST_VOICE..]
        .iter()
        .map(|file| file.name.trim_end_matches(".bin"))
}

pub struct Kokoro {
    graph: Mutex<Box<dyn KokoroGraph>>,
    /// The id of each phoneme character; a character the model does not know is left out.
    tokens: HashMap<char, i64>,
    /// Where each file of the model is, by its place in `KOKORO.files`.
    paths: Vec<PathBuf>,
    lexicons: Mutex<HashMap<Accent, Arc<Lexicon>>>,
    /// Style rows kept per voice in use so removing the model folder does not break a session.
    styles: Mutex<HashMap<String, Arc<[f32]>>>,
}

fn accent_of(voice: &str) -> Accent {
    if voice.starts_with('b') {
        Accent::British
    } else {
        Accent::American
    }
}

fn token_table(tokenizer: &[u8]) -> Result<HashMap<char, i64>, SpeechModelError> {
    let tokenizer: Value =
        serde_json::from_slice(tokenizer).map_err(|_| SpeechModelError::Files)?;
    let table: HashMap<char, i64> = tokenizer["model"]["vocab"]
        .as_object()
        .ok_or(SpeechModelError::Files)?
        .iter()
        .filter_map(|(token, id)| {
            let mut characters = token.chars();
            match (characters.next(), characters.next(), id.as_i64()) {
                (Some(character), None, Some(id)) => Some((character, id)),
                _ => None,
            }
        })
        .collect();
    if table.is_empty() {
        return Err(SpeechModelError::Files);
    }
    Ok(table)
}

impl SpeechModel for Kokoro {
    /// Loads the model of `store` into `environment`. The model must be installed.
    fn load(environment: &Environment, store: &VoiceModelStore) -> Result<Self, SpeechModelError> {
        let paths: Vec<PathBuf> = (0..KOKORO.files.len())
            .map(|index| store.file_path(&KOKORO, index))
            .collect();
        let tokens = token_table(
            &std::fs::read(&paths[KOKORO_TOKENS]).map_err(|_| SpeechModelError::Files)?,
        )?;
        let session = session_with_threads(environment, &paths[KOKORO_MODEL], speech_threads())
            .map_err(|_| SpeechModelError::Load)?;
        Ok(Self::with_graph(
            Box::new(OrtKokoro { session }),
            tokens,
            paths,
        ))
    }
}

impl Kokoro {
    pub(crate) fn with_graph(
        graph: Box<dyn KokoroGraph>,
        tokens: HashMap<char, i64>,
        paths: Vec<PathBuf>,
    ) -> Self {
        Self {
            graph: Mutex::new(graph),
            tokens,
            paths,
            lexicons: Mutex::new(HashMap::new()),
            styles: Mutex::new(HashMap::new()),
        }
    }

    /// Reads the voice's style rows and its accent's lexicon once, so removing the model's folder
    /// later cannot break a conversation that already holds it.
    pub fn prepare(&self, voice: &str) -> Result<(), SpeechModelError> {
        self.style_rows(voice)?;
        self.lexicon(accent_of(voice))?;
        Ok(())
    }

    fn lexicon(&self, accent: Accent) -> Result<Arc<Lexicon>, SpeechModelError> {
        let mut lexicons = self
            .lexicons
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        if let Some(lexicon) = lexicons.get(&accent) {
            return Ok(lexicon.clone());
        }
        let (gold, silver) = match accent {
            Accent::American => (KOKORO_US_GOLD, KOKORO_US_SILVER),
            Accent::British => (KOKORO_GB_GOLD, KOKORO_GB_SILVER),
        };
        let read =
            |index: usize| std::fs::read(&self.paths[index]).map_err(|_| SpeechModelError::Files);
        let lexicon = Arc::new(Lexicon::parse(&read(gold)?, &read(silver)?)?);
        lexicons.insert(accent, lexicon.clone());
        Ok(lexicon)
    }

    /// The style rows of a voice: one of 256 numbers for each length of text, read once per voice.
    fn style_rows(&self, voice: &str) -> Result<Arc<[f32]>, SpeechModelError> {
        let mut styles = self.styles.lock().unwrap_or_else(|held| held.into_inner());
        if let Some(rows) = styles.get(voice) {
            return Ok(Arc::clone(rows));
        }
        let at = voice_ids()
            .position(|id| id == voice)
            .ok_or(SpeechModelError::NoVoice)?;
        let bytes = std::fs::read(&self.paths[KOKORO_FIRST_VOICE + at])
            .map_err(|_| SpeechModelError::Files)?;
        if u64::try_from(bytes.len()) != Ok(VOICE_BYTES) {
            return Err(SpeechModelError::Files);
        }
        let rows: Arc<[f32]> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f32::from_le_bytes(*word))
            .collect();
        styles.insert(voice.to_owned(), Arc::clone(&rows));
        Ok(rows)
    }

    /// The audio of `text` in `voice` at `speed` (1 is the voice's own pace), at `SAMPLE_RATE`.
    /// `cancelled` is asked between passes.
    pub fn synthesize(
        &self,
        text: &str,
        voice: &str,
        speed: f32,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<f32>, SpeechModelError> {
        let rows = self.style_rows(voice)?;
        let passes = self.lexicon(accent_of(voice))?.passes(text, PASS_PHONEMES);
        if passes.is_empty() {
            return Err(SpeechModelError::NothingToSay);
        }
        let gap = vec![0.0_f32; (VOICE_KOKORO_GAP_SECONDS * f64::from(SAMPLE_RATE)) as usize];
        let mut graph = self.graph.lock().unwrap_or_else(|held| held.into_inner());
        let mut audio: Vec<f32> = Vec::new();
        for pass in &passes {
            if cancelled() {
                return Err(SpeechModelError::Cancelled);
            }
            let tokens: Vec<i64> = pass
                .chars()
                .filter_map(|phoneme| self.tokens.get(&phoneme).copied())
                .take(MAX_TOKENS)
                .collect();
            if tokens.is_empty() {
                continue;
            }
            // The model reads the style of the row that is the length of the text.
            let row = tokens.len().min(rows.len() / STYLE_WIDTH - 1);
            let style = &rows[row * STYLE_WIDTH..(row + 1) * STYLE_WIDTH];
            let ids: Vec<i64> = std::iter::once(0)
                .chain(tokens)
                .chain(std::iter::once(0))
                .collect();
            let heard = graph.run(&ids, style, speed)?;
            if !audio.is_empty() {
                audio.extend_from_slice(&gap);
            }
            audio.extend(heard);
        }
        if audio.is_empty() {
            return Err(SpeechModelError::NothingToSay);
        }
        Ok(audio)
    }
}

struct OrtKokoro {
    session: ort::session::Session,
}

impl KokoroGraph for OrtKokoro {
    fn run(
        &mut self,
        ids: &[i64],
        style: &[f32],
        speed: f32,
    ) -> Result<Vec<f32>, SpeechModelError> {
        let failed = |_| SpeechModelError::Run;
        let ids = Tensor::from_array(([1_usize, ids.len()], ids.to_vec())).map_err(failed)?;
        let style = Tensor::from_array(([1_usize, style.len()], style.to_vec())).map_err(failed)?;
        let speed = Tensor::from_array(([1_usize], vec![speed])).map_err(failed)?;
        let outputs = self
            .session
            .run(ort::inputs!["input_ids" => ids, "style" => style, "speed" => speed])
            .map_err(failed)?;
        let (_, audio) = outputs["waveform"]
            .try_extract_tensor::<f32>()
            .map_err(failed)?;
        Ok(audio.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a pass was given: the ids, the first number of the style and the pace.
    type Call = (Vec<i64>, f32, f32);

    /// Says one second of its input's length for every pass, and records what it was given.
    struct Recording(Arc<Mutex<Vec<Call>>>);

    impl KokoroGraph for Recording {
        fn run(
            &mut self,
            ids: &[i64],
            style: &[f32],
            speed: f32,
        ) -> Result<Vec<f32>, SpeechModelError> {
            self.0.lock().unwrap().push((ids.to_vec(), style[0], speed));
            Ok(vec![0.5; ids.len()])
        }
    }

    /// A model with two files on disk: a voice of rows that start with their own number, and
    /// the two lists (of one word).
    fn kokoro(name: &str) -> (Kokoro, Arc<Mutex<Vec<Call>>>) {
        let folder =
            std::env::temp_dir().join(format!("soyeht-kokoro-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        let mut paths = vec![folder.join("none"); KOKORO.files.len()];
        let list = r#"{"hi": "hˈI", "there": "ðˈɛɹ"}"#.as_bytes();
        for index in [
            KOKORO_US_GOLD,
            KOKORO_US_SILVER,
            KOKORO_GB_GOLD,
            KOKORO_GB_SILVER,
        ] {
            paths[index] = folder.join(format!("list{index}.json"));
            std::fs::write(&paths[index], list).unwrap();
        }
        let rows = 510;
        let voice: Vec<u8> = (0..rows)
            .flat_map(|row| (0..STYLE_WIDTH).flat_map(move |_| (row as f32).to_le_bytes()))
            .collect();
        for (index, path) in paths.iter_mut().enumerate().skip(KOKORO_FIRST_VOICE) {
            *path = folder.join(format!("voice{index}.bin"));
            std::fs::write(&*path, &voice).unwrap();
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let tokens = "hIˈðɛɹ .,"
            .chars()
            .enumerate()
            .map(|(id, character)| (character, id as i64 + 10))
            .collect();
        (
            Kokoro::with_graph(Box::new(Recording(seen.clone())), tokens, paths),
            seen,
        )
    }

    #[test]
    fn a_text_is_phonemes_padded_with_the_style_of_its_length() {
        let (model, seen) = kokoro("one");
        let audio = model
            .synthesize("Hi there.", "af_heart", 1.2, &|| false)
            .unwrap();
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        let (ids, style, speed) = &calls[0];
        // The pad, the phonemes of "hi there." the model knows, and the pad.
        assert_eq!(ids.first(), Some(&0));
        assert_eq!(ids.last(), Some(&0));
        let inner = ids.len() - 2;
        assert!(inner > 5, "{ids:?}");
        // The style is the row of that many tokens, and the pace is the one asked.
        assert_eq!(*style, inner as f32);
        assert_eq!(*speed, 1.2);
        assert_eq!(audio.len(), ids.len());
    }

    #[test]
    fn passes_are_joined_by_a_short_silence() {
        let (model, seen) = kokoro("passes");
        let text = "Hi there. ".repeat(60);
        let audio = model
            .synthesize(&text, "bm_george", 1.0, &|| false)
            .unwrap();
        let calls = seen.lock().unwrap();
        assert!(calls.len() >= 2, "{}", calls.len());
        let gap = (VOICE_KOKORO_GAP_SECONDS * f64::from(SAMPLE_RATE)) as usize;
        let said: usize = calls.iter().map(|(ids, _, _)| ids.len()).sum();
        assert_eq!(audio.len(), said + gap * (calls.len() - 1));
    }

    #[test]
    fn a_voice_the_model_does_not_have_and_a_text_with_nothing_to_say_are_refused() {
        let (model, seen) = kokoro("refused");
        assert_eq!(
            model.synthesize("Hi", "zf_xiaobei", 1.0, &|| false),
            Err(SpeechModelError::NoVoice)
        );
        assert_eq!(
            model.synthesize("... !?", "af_heart", 1.0, &|| false),
            Err(SpeechModelError::NothingToSay)
        );
        assert_eq!(
            model.synthesize("Hi", "af_heart", 1.0, &|| true),
            Err(SpeechModelError::Cancelled)
        );
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn the_voices_are_the_28_english_ones_in_the_order_of_the_catalogue() {
        let ids: Vec<&str> = voice_ids().collect();
        assert_eq!(ids.len(), 28);
        assert_eq!(ids[0], "af_heart");
        assert!(ids.iter().all(|id| id.starts_with(['a', 'b'])));
    }

    #[test]
    fn the_token_table_is_the_single_characters_of_the_vocabulary() {
        let table =
            token_table(r#"{"model": {"vocab": {"a": 1, "ˈ": 2, "ab": 3}}}"#.as_bytes()).unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(table[&'a'], 1);
        assert!(token_table(b"{}").is_err());
    }

    #[test]
    fn a_voice_keeps_speaking_after_the_models_folder_is_removed() {
        let (model, _) = kokoro("removed");
        model.prepare("af_heart").unwrap();
        let folder = model.paths[KOKORO_US_GOLD].parent().unwrap().to_path_buf();
        std::fs::remove_dir_all(&folder).unwrap();
        for _ in 0..2 {
            assert!(
                model
                    .synthesize("Hi there.", "af_heart", 1.0, &|| false)
                    .is_ok()
            );
        }
        assert_eq!(
            model.synthesize("Hi there.", "am_adam", 1.0, &|| false),
            Err(SpeechModelError::Files)
        );
        assert_eq!(
            model.synthesize("Hi there.", "bm_george", 1.0, &|| false),
            Err(SpeechModelError::Files)
        );
    }
}

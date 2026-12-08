//! What Whisper's decoder needs besides the model: the token table that turns ids into text, the ids
//! of the special tokens, the languages, the tokens never to say, and the shape of the decoder's cache.
//! All of it is read from the three small files pinned with the model (`tokenizer.json`,
//! `generation_config.json`, `config.json`), so a new model of the family needs no code.

use crate::speech_error::SpeechModelError;
use serde_json::Value;

/// The decoder's cache: how many layers, heads and the width of one head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) layers: usize,
    pub(crate) heads: usize,
    pub(crate) head_width: usize,
}

pub(crate) struct WhisperText {
    /// The bytes of each token, by id; a special token has none.
    pieces: Vec<Vec<u8>>,
    pub(crate) start: i64,
    pub(crate) end: i64,
    pub(crate) transcribe: i64,
    pub(crate) no_timestamps: i64,
    /// Language code and token id, in the order of the ids.
    languages: Vec<(String, i64)>,
    /// Whether each id up to the end is never said (the model's list), as a table to look up.
    never: Vec<bool>,
    begin_suppress: Vec<i64>,
    /// The token that says there is no speech in the window.
    no_speech: Option<i64>,
    pub(crate) shape: Shape,
    /// The longest text the decoder holds, the prompt included.
    pub(crate) max_positions: usize,
}

/// GPT-2's table from a byte to the printable character that stands for it in a token.
fn byte_of(character: char) -> Option<u8> {
    let code = u32::from(character);
    let printable = |range: std::ops::RangeInclusive<u32>| range.contains(&code);
    if printable(33..=126) || printable(161..=172) || printable(174..=255) {
        return u8::try_from(code).ok();
    }
    // The other 68 bytes follow, in order, from 256.
    let others = (0_u32..=255).filter(|byte| {
        !(33..=126).contains(byte) && !(161..=172).contains(byte) && !(174..=255).contains(byte)
    });
    others
        .enumerate()
        .find(|(index, _)| 256 + *index as u32 == code)
        .and_then(|(_, byte)| u8::try_from(byte).ok())
}

/// The log of the share of `token` among all the tokens the decoder weighed (minus infinity for a
/// token it has no logit for).
pub(crate) fn log_probability(logits: &[f32], token: i64) -> f64 {
    let largest = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let total: f64 = logits
        .iter()
        .map(|logit| f64::from(logit - largest).exp())
        .sum();
    usize::try_from(token)
        .ok()
        .and_then(|at| logits.get(at))
        .map_or(f64::NEG_INFINITY, |logit| {
            f64::from(logit - largest) - total.ln()
        })
}

fn id(value: &Value) -> Result<i64, SpeechModelError> {
    value.as_i64().ok_or(SpeechModelError::Files)
}

fn ids(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn size(value: &Value) -> Result<usize, SpeechModelError> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .ok_or(SpeechModelError::Files)
}

impl WhisperText {
    pub(crate) fn parse(
        tokenizer: &[u8],
        generation: &[u8],
        config: &[u8],
    ) -> Result<Self, SpeechModelError> {
        let read = |bytes: &[u8]| {
            serde_json::from_slice::<Value>(bytes).map_err(|_| SpeechModelError::Files)
        };
        let (tokenizer, generation, config) = (read(tokenizer)?, read(generation)?, read(config)?);
        let vocabulary = tokenizer["model"]["vocab"]
            .as_object()
            .ok_or(SpeechModelError::Files)?;
        let mut pieces = vec![Vec::new(); vocabulary.len() + 1];
        for (token, token_id) in vocabulary {
            let index = usize::try_from(id(token_id)?).map_err(|_| SpeechModelError::Files)?;
            let bytes: Option<Vec<u8>> = token.chars().map(byte_of).collect();
            if let (Some(slot), Some(bytes)) = (pieces.get_mut(index), bytes) {
                *slot = bytes;
            }
        }
        let mut languages = Vec::new();
        for (token, token_id) in generation["lang_to_id"]
            .as_object()
            .ok_or(SpeechModelError::Files)?
        {
            let code = token.trim_start_matches("<|").trim_end_matches("|>");
            languages.push((code.to_owned(), id(token_id)?));
        }
        languages.sort_by_key(|(_, token_id)| *token_id);
        let end = id(&generation["eos_token_id"])?;
        let mut never = vec![false; usize::try_from(end).map_or(0, |end| end + 1)];
        for token in ids(&generation["suppress_tokens"]) {
            if let Some(slot) = usize::try_from(token).ok().and_then(|at| never.get_mut(at)) {
                *slot = true;
            }
        }
        let no_speech = tokenizer["added_tokens"].as_array().and_then(|tokens| {
            tokens
                .iter()
                .find(|token| token["content"] == "<|nocaptions|>")
                .and_then(|token| token["id"].as_i64())
        });
        Ok(Self {
            pieces,
            start: id(&generation["decoder_start_token_id"])?,
            end,
            transcribe: id(&generation["task_to_id"]["transcribe"])?,
            no_timestamps: id(&generation["no_timestamps_token_id"])?,
            languages,
            never,
            no_speech,
            begin_suppress: ids(&generation["begin_suppress_tokens"]),
            shape: Shape {
                layers: size(&config["decoder_layers"])?,
                heads: size(&config["decoder_attention_heads"])?,
                head_width: size(&config["d_model"])?
                    .checked_div(size(&config["decoder_attention_heads"])?)
                    .ok_or(SpeechModelError::Files)?,
            },
            max_positions: size(&config["max_target_positions"])?,
        })
    }

    /// The token of a language code (`pt`), or none when Whisper does not know it.
    pub(crate) fn language_token(&self, code: &str) -> Option<i64> {
        let code = code.to_ascii_lowercase();
        self.languages
            .iter()
            .find(|(known, _)| *known == code)
            .map(|(_, token_id)| *token_id)
    }

    /// The ids of the language tokens, for the choice of a language by the decoder.
    pub(crate) fn language_tokens(&self) -> impl Iterator<Item = i64> + '_ {
        self.languages.iter().map(|(_, token_id)| *token_id)
    }

    /// Whether the decoder must not say `token` at this step: a special token (the end excepted), a
    /// timestamp, one of the model's own list, and at the first step the ones of its begin list.
    pub(crate) fn suppressed(&self, token: i64, first: bool) -> bool {
        (token > self.end)
            || usize::try_from(token)
                .ok()
                .and_then(|at| self.never.get(at))
                .copied()
                .unwrap_or(false)
            || (first && self.begin_suppress.contains(&token))
    }

    /// The chance, from 0 to 1, that the window holds no speech, which the decoder says by its
    /// answer at the start token: the share of the token that stands for it among all the tokens.
    pub(crate) fn no_speech_probability(&self, logits: &[f32]) -> f64 {
        self.no_speech
            .map_or(0.0, |token| log_probability(logits, token).exp())
    }

    /// The text of the tokens, without the special ones, in UTF-8 (a character cut in two between
    /// tokens is whole again here; a byte that is no character becomes the replacement character).
    pub(crate) fn decode(&self, tokens: &[i64]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter(|token| **token < self.end)
            .filter_map(|token| usize::try_from(*token).ok())
            .filter_map(|index| self.pieces.get(index))
            .flatten()
            .copied()
            .collect();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }

    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        let table: std::collections::HashMap<&str, i64> =
            [("Ġhello", 0), ("Ġw", 1), ("orld", 2), ("Ã©", 3)].into();
        let mut pieces = vec![Vec::new(); 6];
        for (token, token_id) in table {
            pieces[token_id as usize] = token.chars().filter_map(byte_of).collect();
        }
        Self {
            pieces,
            start: 4,
            end: 5,
            transcribe: 7,
            no_timestamps: 8,
            languages: vec![("en".to_owned(), 6), ("pt".to_owned(), 7)],
            never: vec![false, false, false, true, false, false],
            begin_suppress: vec![1],
            no_speech: Some(9),
            shape: Shape {
                layers: 2,
                heads: 2,
                head_width: 4,
            },
            max_positions: 16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_byte_table_is_gpt2s() {
        // The printable bytes stand for themselves; the space, a control and a high byte follow.
        assert_eq!(byte_of('a'), Some(b'a'));
        assert_eq!(byte_of('\u{120}'), Some(b' '));
        assert_eq!(byte_of('\u{100}'), Some(0));
        assert_eq!(byte_of('\u{ff}'), Some(0xff));
        assert_eq!(byte_of('\u{2603}'), None);
    }

    #[test]
    fn a_text_is_the_bytes_of_its_tokens_with_no_special_one_and_a_split_character_whole() {
        let text = WhisperText::for_tests();
        assert_eq!(text.decode(&[0, 1, 2]), "hello world");
        assert_eq!(text.decode(&[4, 0, 5, 6]), "hello");
        // `Ã©` is the two bytes of an e with an acute accent, as the token table spells it.
        assert_eq!(text.decode(&[3]), "\u{e9}");
        assert_eq!(text.decode(&[]), "");
    }

    #[test]
    fn what_the_decoder_must_not_say_is_special_tokens_the_list_and_the_first_begin_list() {
        let text = WhisperText::for_tests();
        assert!(text.suppressed(6, false) && text.suppressed(100, false));
        assert!(!text.suppressed(5, false), "the end is allowed");
        assert!(text.suppressed(3, false) && !text.suppressed(1, false));
        assert!(text.suppressed(1, true));
        assert_eq!(text.language_token("PT"), Some(7));
        assert_eq!(text.language_token("xx"), None);
    }

    #[test]
    fn a_file_that_is_not_the_expected_shape_is_refused() {
        assert_eq!(
            WhisperText::parse(b"{}", b"{}", b"{}").err(),
            Some(SpeechModelError::Files)
        );
        assert_eq!(
            WhisperText::parse(b"no", b"{}", b"{}").err(),
            Some(SpeechModelError::Files)
        );
    }
}

//! The pronunciation lists of misaki (Apache-2.0), the grapheme-to-phoneme project of Kokoro's author:
//! a gold list and a silver list of English words, each word with the phonemes Kokoro was trained on.
//! A word that depends on its part of speech has an entry for each; with no tagger the default one
//! is read.

use crate::speech_error::SpeechModelError;
use serde_json::Value;
use std::collections::HashMap;

pub(crate) struct Lexicon {
    gold: HashMap<String, String>,
    silver: HashMap<String, String>,
}

/// The entries of one list, each as the phonemes of its default reading.
fn read(list: &[u8]) -> Result<HashMap<String, String>, SpeechModelError> {
    let entries: HashMap<String, Value> =
        serde_json::from_slice(list).map_err(|_| SpeechModelError::Files)?;
    Ok(entries
        .into_iter()
        .filter_map(|(word, entry)| {
            let phonemes = match entry {
                Value::String(phonemes) => Some(phonemes),
                Value::Object(readings) => readings
                    .get("DEFAULT")
                    .or_else(|| readings.values().find(|reading| reading.is_string()))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                _ => None,
            };
            phonemes
                .filter(|phonemes| !phonemes.is_empty())
                .map(|phonemes| (word, phonemes))
        })
        .collect())
}

impl Lexicon {
    pub(crate) fn parse(gold: &[u8], silver: &[u8]) -> Result<Self, SpeechModelError> {
        Ok(Self {
            gold: read(gold)?,
            silver: read(silver)?,
        })
    }

    /// The phonemes of `word` as written, or of its lowercase form; the gold list first.
    pub(crate) fn find(&self, word: &str) -> Option<&str> {
        let lowercase = word.to_lowercase();
        [word, lowercase.as_str()]
            .into_iter()
            .find_map(|key| self.gold.get(key).or_else(|| self.silver.get(key)))
            .map(String::as_str)
    }

    #[cfg(test)]
    pub(crate) fn for_tests(words: &[(&str, &str)]) -> Self {
        Self {
            gold: words
                .iter()
                .map(|(word, phonemes)| ((*word).to_owned(), (*phonemes).to_owned()))
                .collect(),
            silver: HashMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_its_phonemes_or_its_default_reading_and_gold_wins() {
        let gold = r#"{"hello": "həlˈO", "read": {"VERB": "rˈɛd", "DEFAULT": "rˈid"},
            "only": {"NOUN": "ˈOn"}, "none": {"NOUN": null}, "Paris": "pˈɛɹɪs"}"#;
        let silver = r#"{"hello": "silver", "extra": "ɛks"}"#;
        let lexicon = Lexicon::parse(gold.as_bytes(), silver.as_bytes()).unwrap();
        assert_eq!(lexicon.find("hello"), Some("həlˈO"));
        assert_eq!(lexicon.find("read"), Some("rˈid"));
        assert_eq!(lexicon.find("only"), Some("ˈOn"));
        assert_eq!(lexicon.find("none"), None);
        assert_eq!(lexicon.find("extra"), Some("ɛks"));
        // A word is looked up as written, then in lowercase.
        assert_eq!(lexicon.find("Hello"), Some("həlˈO"));
        assert_eq!(lexicon.find("Paris"), Some("pˈɛɹɪs"));
        assert_eq!(lexicon.find("PARIS"), None);
        assert!(Lexicon::parse(b"[]", b"{}").is_err());
    }
}

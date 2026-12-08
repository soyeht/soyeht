//! English text into the phonemes Kokoro reads, as the pronunciation lists give them, with no part
//! of speech and no neural model for the words the lists lack. In order, for each word: a few words
//! of grammar (an article is not stressed), the lists, the word without its ending (-s, -ed, -ing,
//! -ly, -er), an acronym spelled by letters, two listed words joined ("lockfile"), and last a guess
//! from the spelling (`letters`). Numbers are said as words. Punctuation that Kokoro pauses on stays.
//!
//! The text is cut into passes of at most `budget` phonemes, at a word, so no pass is longer than the
//! model reads well.

use super::letters::{guess, is_vowel, spell};
use super::lexicon::Lexicon;
use super::numbers::{cardinal, digits, ordinal, year};

/// What the text is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A run of letters and digits: a word, a name, a number.
    Word(String),
    Mark(char),
}

/// The marks Kokoro knows how to pause on.
const MARKS: &str = ";:,.!?—…\"()“”";

/// A Latin letter with an accent, as the same letter without it.
fn fold(character: char) -> char {
    const FROM: &str = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿÀÁÂÃÄÅÇÈÉÊËÌÍÎÏÑÒÓÔÕÖÙÚÛÜÝ";
    const TO: &str = "aaaaaaceeeeiiiinooooouuuuyyAAAAAACEEEEIIIINOOOOOUUUUY";
    FROM.chars()
        .position(|accented| accented == character)
        .and_then(|at| TO.chars().nth(at))
        .unwrap_or(character)
}

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '\'' || character == '_'
}

/// The runs of letters and digits of a text, and its marks; every other character is a break.
fn tokenize(text: &str) -> Vec<Token> {
    let original: Vec<char> = text.chars().collect();
    let mut characters: Vec<char> = original
        .iter()
        .map(|character| match *character {
            '’' | '‘' => '\'',
            '–' => '—',
            other => fold(other),
        })
        .collect();
    // An en dash between two numbers is the hyphen of a range ("10–20").
    for at in 1..characters.len().saturating_sub(1) {
        if original[at] == '–'
            && characters[at - 1].is_ascii_digit()
            && characters[at + 1].is_ascii_digit()
        {
            characters[at] = '-';
        }
    }
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < characters.len() {
        let character = characters[at];
        if is_word_character(character) {
            let mut end = at;
            while end < characters.len() {
                let next = characters[end];
                let joins = is_word_character(next)
                    || (matches!(next, '-' | '.' | ',')
                        && end > at
                        && characters[end - 1].is_ascii_alphanumeric()
                        && characters
                            .get(end + 1)
                            .is_some_and(|after| after.is_ascii_alphanumeric())
                        && (next == '-'
                            || (characters[at].is_ascii_digit()
                                && characters[end - 1].is_ascii_digit()
                                && characters[end + 1].is_ascii_digit())));
                if !joins {
                    break;
                }
                end += 1;
            }
            let run: String = characters[at..end].iter().collect();
            tokens.push(Token::Word(run));
            at = end;
        } else if MARKS.contains(character)
            || matches!(character, '$' | '%' | '&' | '@' | '+' | '=')
        {
            // Dots run together are one pause.
            let mut end = at + 1;
            while character == '.' && characters.get(end) == Some(&'.') {
                end += 1;
            }
            tokens.push(Token::Mark(if end - at > 1 { '…' } else { character }));
            at = end;
        } else if character == '-'
            && characters.get(at + 1).is_some_and(char::is_ascii_digit)
            && (at == 0 || !characters[at - 1].is_ascii_alphanumeric())
        {
            // "-5" is "minus five"; the hyphen of "10-20" is inside its run.
            tokens.push(Token::Word("minus".to_owned()));
            at += 1;
        } else {
            at += 1;
        }
    }
    tokens
}

/// A number alone, as digits (with commas and a point) and perhaps the end of an ordinal: "1,204",
/// "3.14", "21st"; not "2x4" or "3-4".
fn is_plain_number(run: &str) -> bool {
    let end = run
        .find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '.'))
        .unwrap_or(run.len());
    run.starts_with(|first: char| first.is_ascii_digit())
        && matches!(&run[end..], "" | "st" | "nd" | "rd" | "th")
}

/// An acronym with its plural, "APIs" or "GPU's": the stem of capitals.
fn plural_acronym(word: &str) -> Option<&str> {
    let stem = word.strip_suffix("'s").or_else(|| word.strip_suffix('s'))?;
    ((2..=6).contains(&stem.len()) && stem.chars().all(|letter| letter.is_ascii_uppercase()))
        .then_some(stem)
}

/// A run cut into the words it is made of: at `_` and `-`, between a letter and a digit, and at the
/// capitals of a name in camel case ("fooBar", "HTTPServer").
fn parts(run: &str) -> Vec<String> {
    let characters: Vec<char> = run.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();
    for (at, character) in characters.iter().enumerate() {
        if matches!(character, '_' | '-') {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some(before) = current.chars().last() {
            let after = characters.get(at + 1).copied();
            let boundary = (before.is_ascii_digit() != character.is_ascii_digit()
                && *character != '\''
                && before != '\'')
                || (before.is_ascii_lowercase() && character.is_ascii_uppercase())
                || (before.is_ascii_uppercase()
                    && character.is_ascii_uppercase()
                    && after.is_some_and(|next| next.is_ascii_lowercase()));
            if boundary {
                parts.push(std::mem::take(&mut current));
            }
        }
        current.push(*character);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

/// What a sentence is made of, in order, ready to be said.
enum Unit {
    Phonemes(String),
    /// "the", which is not said the same before a vowel.
    The,
    Mark(char),
}

impl Lexicon {
    /// The passes of `text`, each at most `budget` phonemes (a word longer than that is a pass alone).
    pub(crate) fn passes(&self, text: &str, budget: usize) -> Vec<String> {
        let mut passes = Vec::new();
        let mut current = String::new();
        for rendered in render(&self.units(text)) {
            let long = current.chars().count() + rendered.chars().count() + 1 > budget;
            if long && !current.trim().is_empty() {
                passes.push(std::mem::take(&mut current));
            }
            let closes =
                rendered.starts_with(|first| MARKS.contains(first) && !"(“".contains(first));
            if !current.is_empty() && !closes && !current.ends_with(['(', '“']) {
                current.push(' ');
            }
            current.push_str(&rendered);
        }
        passes.push(current);
        passes
            .into_iter()
            .map(|pass| pass.trim().to_owned())
            // A pass of marks alone has nothing to say.
            .filter(|pass| pass.chars().any(char::is_alphabetic))
            .collect()
    }

    fn units(&self, text: &str) -> Vec<Unit> {
        let tokens = tokenize(text);
        let mut units = Vec::new();
        let mut quote_open = false;
        let mut at = 0;
        while at < tokens.len() {
            match &tokens[at] {
                Token::Mark('$') => {
                    // "$5" is said after the number, which comes next.
                    if let Some(Token::Word(number)) = tokens.get(at + 1)
                        && number.starts_with(|first: char| first.is_ascii_digit())
                    {
                        self.say_run(number, &mut units);
                        self.say_word(if number == "1" { "dollar" } else { "dollars" }, &mut units);
                        at += 1;
                    }
                }
                Token::Mark('%') => self.say_word("percent", &mut units),
                Token::Mark('&') => self.say_word("and", &mut units),
                Token::Mark('@') => self.say_word("at", &mut units),
                Token::Mark('+') => self.say_word("plus", &mut units),
                Token::Mark('=') => self.say_word("equals", &mut units),
                Token::Mark('"') => {
                    // A straight quote opens, then closes.
                    units.push(Unit::Mark(if quote_open { '”' } else { '“' }));
                    quote_open = !quote_open;
                }
                Token::Mark(mark) => units.push(Unit::Mark(*mark)),
                // A capital "A" is the article before a word in lowercase ("A new idea") or when it
                // starts a sentence ("A Tale"); elsewhere ("Plan A", "(A)", "A:") it is the letter.
                Token::Word(run) if run == "A" => {
                    let starts = units.last().is_none_or(|last| {
                        matches!(last, Unit::Mark('.' | '!' | '?' | '…' | '\u{201c}'))
                    });
                    let before_a_word = matches!(tokens.get(at + 1), Some(Token::Word(next))
                        if next.starts_with(|c: char| c.is_ascii_lowercase()));
                    self.say_word(if starts || before_a_word { "a" } else { "A" }, &mut units);
                }
                Token::Word(run) => self.say_run(run, &mut units),
            }
            at += 1;
        }
        units
    }

    /// A run as the words it holds, whole when the lists hold it so.
    fn say_run(&self, run: &str, units: &mut Vec<Unit>) {
        let whole = run.trim_matches('\'');
        if is_plain_number(whole) {
            return self.say_number(whole, units);
        }
        // "10-20" is a range; "2026-12-07" and "2x4" are numbers and words, each said on its own.
        if let Some((from, to)) = whole.split_once('-')
            && is_plain_number(from)
            && is_plain_number(to)
        {
            // A telephone number ("555-1234": three digits, four digits) is read digit by digit.
            if from.len() == 3
                && to.len() == 4
                && from.bytes().chain(to.bytes()).all(|b| b.is_ascii_digit())
            {
                for digit in from.chars().chain(to.chars()) {
                    self.say_number(&digit.to_string(), units);
                }
                return;
            }
            self.say_number(from, units);
            self.say_word("to", units);
            return self.say_number(to, units);
        }
        if self.find(whole).is_some()
            || plural_acronym(whole).is_some()
            || !whole.contains(['_', '-']) && parts(whole).len() == 1
        {
            return self.say_word(whole, units);
        }
        for part in parts(whole) {
            if part.starts_with(|first: char| first.is_ascii_digit()) {
                self.say_number(&part, units);
            } else {
                self.say_word(&part, units);
            }
        }
    }

    /// A number written with digits: "1,204", "3.14", "21st", "1984".
    fn say_number(&self, number: &str, units: &mut Vec<Unit>) {
        let split = number
            .find(|character: char| {
                !character.is_ascii_digit() && character != ',' && character != '.'
            })
            .unwrap_or(number.len());
        let (value, suffix) = number.split_at(split);
        let value = value.replace(',', "");
        let (whole, fraction) = value
            .split_once('.')
            .map_or((value.as_str(), ""), |(whole, fraction)| (whole, fraction));
        let ordinal_suffix = matches!(suffix, "st" | "nd" | "rd" | "th");
        let words: Vec<String> = if let Ok(number) = whole.parse::<u64>() {
            if ordinal_suffix && fraction.is_empty() {
                ordinal(number)
            } else {
                year(number)
                    .filter(|_| fraction.is_empty() && whole.len() == 4)
                    .unwrap_or_else(|| cardinal(number))
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            }
        } else {
            Vec::new()
        };
        // A number too long to say is its digits.
        let words = if words.is_empty() {
            digits(whole).into_iter().map(str::to_owned).collect()
        } else {
            words
        };
        for word in words {
            self.say_word(&word, units);
        }
        if !fraction.is_empty() {
            self.say_word("point", units);
            for word in digits(fraction) {
                self.say_word(word, units);
            }
        }
        if !suffix.is_empty() && !ordinal_suffix {
            self.say_word(suffix, units);
        }
    }

    fn say_word(&self, word: &str, units: &mut Vec<Unit>) {
        let word = word.trim_matches('\'');
        match word.to_lowercase().as_str() {
            "" => {}
            "the" => units.push(Unit::The),
            "a" => units.push(Unit::Phonemes(if word == "A" {
                spell("a")
            } else {
                "ɐ".to_owned()
            })),
            _ => {
                let phonemes = self.word(word);
                if !phonemes.is_empty() {
                    units.push(Unit::Phonemes(phonemes));
                }
            }
        }
    }

    /// The phonemes of a word of letters.
    fn word(&self, word: &str) -> String {
        // An acronym in the plural: its listed entry (as written, or in lowercase: "IDs", "AIs",
        // "RAMs", "DOs") with the plural of it, else its letters ("APIs", "TVs", "USDs").
        if let Some(stem) = plural_acronym(word) {
            let said = self.find(stem).map_or_else(|| spell(stem), str::to_owned);
            return format!("{said}{}", plural(&said));
        }
        if let Some(phonemes) = self.known(word) {
            return phonemes;
        }
        let acronym = word.len() >= 2
            && word.len() <= 6
            && word.chars().all(|letter| letter.is_ascii_uppercase());
        if acronym || !word.chars().any(|letter| "aeiouyAEIOUY".contains(letter)) {
            return spell(word);
        }
        self.compound(word).unwrap_or_else(|| guess(word))
    }

    /// A word the lists hold, with or without its ending.
    fn known(&self, word: &str) -> Option<String> {
        if let Some(phonemes) = self.find(word) {
            return Some(phonemes.to_owned());
        }
        let lowercase = word.to_lowercase();
        let stems = |ending: &str, extra: &[&str]| -> Vec<String> {
            let base = lowercase.strip_suffix(ending).unwrap_or_default();
            let mut stems = vec![base.to_owned()];
            stems.extend(extra.iter().map(|extra| format!("{base}{extra}")));
            // A doubled consonant ("stopped", "running") is one in the stem.
            let mut letters = base.chars().rev();
            if let (Some(last), Some(before)) = (letters.next(), letters.next())
                && last == before
            {
                stems.push(base[..base.len() - 1].to_owned());
            }
            stems.retain(|stem| stem.len() >= 2);
            stems
        };
        let found = |stems: Vec<String>| {
            stems
                .into_iter()
                .find_map(|stem| self.find(&stem).map(str::to_owned))
        };
        if let Some(stem) = lowercase.strip_suffix("'s")
            && let Some(phonemes) = self.find(stem)
        {
            return Some(format!("{phonemes}{}", plural(phonemes)));
        }
        if lowercase.ends_with("ies")
            && let Some(phonemes) = found(vec![format!("{}y", &lowercase[..lowercase.len() - 3])])
        {
            return Some(format!("{phonemes}z"));
        }
        if lowercase.ends_with("es")
            && let Some(phonemes) = found(stems("es", &[]))
        {
            return Some(format!("{phonemes}{}", plural(&phonemes)));
        }
        if lowercase.ends_with('s')
            && !lowercase.ends_with("ss")
            && let Some(phonemes) = found(stems("s", &[]))
        {
            return Some(format!("{phonemes}{}", plural(&phonemes)));
        }
        if lowercase.ends_with("ing")
            && let Some(phonemes) = found(stems("ing", &["e"]))
        {
            return Some(format!("{}ɪŋ", phonemes.trim_end_matches('ᵊ')));
        }
        if lowercase.ends_with("ed")
            && let Some(phonemes) = found(stems("ed", &["e"]))
        {
            return Some(format!("{phonemes}{}", past(&phonemes)));
        }
        if lowercase.ends_with('d')
            && let Some(phonemes) = found(stems("d", &[]))
        {
            return Some(format!("{phonemes}{}", past(&phonemes)));
        }
        if lowercase.ends_with("ly")
            && let Some(phonemes) = found(stems("ly", &[]))
        {
            return Some(format!("{phonemes}li"));
        }
        if lowercase.ends_with("er")
            && let Some(phonemes) = found(stems("er", &["e"]))
        {
            return Some(format!("{phonemes}ɚ"));
        }
        None
    }

    /// Two words the lists hold, joined: the split whose shorter half is the longest.
    fn compound(&self, word: &str) -> Option<String> {
        let lowercase = word.to_lowercase();
        if !lowercase.is_ascii() {
            return None;
        }
        (3..lowercase.len().saturating_sub(2))
            .filter_map(|at| {
                let (first, second) = lowercase.split_at(at);
                let first = self.known(first)?;
                let second = self.known(second)?;
                Some((at.min(lowercase.len() - at), first, second))
            })
            .max_by_key(|(shorter, _, _)| *shorter)
            .map(|(_, first, second)| format!("{first}{}", second.replace('ˈ', "ˌ")))
    }
}

/// How the plural of a word with these phonemes ends: "cats", "dogs", "boxes".
fn plural(phonemes: &str) -> &'static str {
    match phonemes.chars().last() {
        Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
        Some('s' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ') => "ᵻz",
        _ => "z",
    }
}

/// How the past of a word with these phonemes ends: "stopped", "played", "wanted".
fn past(phonemes: &str) -> &'static str {
    match phonemes.chars().last() {
        Some('p' | 'k' | 'f' | 'θ' | 'ʃ' | 's' | 'ʧ') => "t",
        Some('d' | 't') => "ᵻd",
        _ => "d",
    }
}

/// The phonemes of each unit, in order; "the" by what follows it.
fn render(units: &[Unit]) -> Vec<String> {
    units
        .iter()
        .enumerate()
        .map(|(at, unit)| match unit {
            Unit::Phonemes(phonemes) => phonemes.clone(),
            Unit::Mark(mark) => mark.to_string(),
            Unit::The => {
                let vowel_next = units.get(at + 1).is_some_and(|next| match next {
                    Unit::Phonemes(phonemes) => phonemes
                        .chars()
                        .find(|phoneme| !"ˈˌ".contains(*phoneme))
                        .is_some_and(is_vowel),
                    _ => false,
                });
                (if vowel_next { "ði" } else { "ðə" }).to_owned()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon() -> Lexicon {
        Lexicon::for_tests(&[
            ("please", "plˈiz"),
            ("open", "ˈOpᵊn"),
            ("the", "ðə"),
            ("settings", "sˈɛɾɪŋz"),
            ("panel", "pˈænᵊl"),
            ("lock", "lˈɑk"),
            ("file", "fˈIl"),
            ("stop", "stˈɑp"),
            ("run", "ɹˈʌn"),
            ("play", "plˈA"),
            ("want", "wˈɔnt"),
            ("cat", "kˈæt"),
            ("dog", "dˈɔɡ"),
            ("box", "bˈɑks"),
            ("quick", "kwˈɪk"),
            ("one", "wˈʌn"),
            ("hundred", "hˈʌndɹᵻd"),
            ("twenty", "twˈɛnti"),
            ("three", "θɹˈi"),
            ("dollars", "dˈɑləɹz"),
            ("apple", "ˈæpᵊl"),
            ("point", "pˈYnt"),
            // A word listed in capitals only, as misaki lists "ID" and "AI".
            ("ID", "ˈɪd"),
            ("AI", "ˈAˌI"),
        ])
    }

    fn said(text: &str) -> String {
        lexicon().passes(text, 400).join("|")
    }

    #[test]
    fn listed_words_keep_their_phonemes_and_marks_attach_to_the_word_before() {
        assert_eq!(said("Please open the panel."), "plˈiz ˈOpᵊn ðə pˈænᵊl.");
        assert_eq!(said("Open, please!"), "ˈOpᵊn, plˈiz!");
    }

    #[test]
    fn the_is_said_by_what_follows() {
        assert_eq!(said("the apple the cat"), "ði ˈæpᵊl ðə kˈæt");
        // An article is not stressed.
        assert_eq!(said("a cat"), "ɐ kˈæt");
    }

    #[test]
    fn an_ending_is_added_to_the_listed_stem() {
        for (text, phonemes) in [
            ("cats", "kˈæts".to_owned()),
            ("dogs", "dˈɔɡz".to_owned()),
            ("boxes", "bˈɑksᵻz".to_owned()),
            ("stopped", "stˈɑpt".to_owned()),
            ("wanted", "wˈɔntᵻd".to_owned()),
            ("played", "plˈAd".to_owned()),
            ("running", "ɹˈʌnɪŋ".to_owned()),
            ("quickly", "kwˈɪkli".to_owned()),
            ("opened", "ˈOpᵊnd".to_owned()),
        ] {
            assert_eq!(said(text), phonemes, "{text}");
        }
    }

    #[test]
    fn a_name_made_of_listed_words_is_said_as_them() {
        // A compound's second part takes the secondary stress.
        assert_eq!(said("lockfile"), "lˈɑkfˌIl");
        assert_eq!(said("lock_file"), "lˈɑk fˈIl");
        assert_eq!(said("lockFile"), "lˈɑk fˈIl");
        assert_eq!(said("lock-file"), "lˈɑk fˈIl");
    }

    #[test]
    fn an_acronym_and_a_word_with_no_vowel_are_spelled_and_the_rest_is_guessed() {
        assert_eq!(said("API"), "ˈA pˈi ˈI");
        assert_eq!(said("cfg"), "sˈi ˈɛf ʤˈi");
        assert_eq!(said("flub"), "flˈʌb");
    }

    #[test]
    fn numbers_are_said_as_words() {
        assert_eq!(said("one hundred"), "wˈʌn hˈʌndɹᵻd");
        assert_eq!(said("120"), "wˈʌn hˈʌndɹᵻd twˈɛnti");
        assert_eq!(said("3 dollars"), "θɹˈi dˈɑləɹz");
        assert_eq!(said("$3"), "θɹˈi dˈɑləɹz");
        assert_eq!(said("3.1"), "θɹˈi pˈYnt wˈʌn");
        assert_eq!(said("3rd"), said("third"));
    }

    #[test]
    fn a_text_is_cut_into_passes_at_a_word_and_a_pass_of_marks_is_dropped() {
        let passes = lexicon().passes("please open the panel please open the panel", 20);
        assert!(passes.len() >= 3, "{passes:?}");
        assert!(
            passes.iter().all(|pass| pass.chars().count() <= 20),
            "{passes:?}"
        );
        assert!(lexicon().passes("... !? -- ", 100).is_empty());
        assert!(lexicon().passes("", 100).is_empty());
    }

    #[test]
    fn numbers_beside_hyphens_signs_and_letters_are_each_said() {
        for (written, said_as) in [
            ("10-20 cat", "10 to 20 cat"),
            ("2026-12-07", "2026 12 07"),
            ("3-4 dog", "3 to 4 dog"),
            ("2x4", "2 x 4"),
            ("-5 cat", "minus 5 cat"),
            ("10\u{2013}20 cat", "10 to 20 cat"),
            ("555-1234", "5 5 5 1 2 3 4"),
            ("a -5", "a minus 5"),
        ] {
            assert_eq!(said(written), said(said_as), "{written}");
        }
        // A hyphen after a word is a join, not a sign.
        assert_eq!(said("lock-5"), said("lock 5"));
    }

    #[test]
    fn an_acronym_in_the_plural_is_its_letters_and_a_z_and_a_capital_a_alone_is_a_letter() {
        assert_eq!(said("APIs"), "ˈA pˈi ˈIz");
        // Listed in capitals only, the entry takes the plural; unlisted, the letters do, and a
        // word that only looks like a past ("USD") is not taken for one.
        assert_eq!(said("IDs"), "ˈɪdz");
        assert_eq!(said("ID's"), "ˈɪdz");
        assert_eq!(said("AIs"), "ˈAˌIz");
        assert_eq!(said("TVs"), "tˈi vˈiz");
        assert_eq!(said("USDs"), "jˈu ˈɛs dˈiz");
        assert_eq!(
            said("PRs and GPU's"),
            "pˈi ˈɑɹz ænd ʤˈi pˈi jˈuz".replace("ænd", &said("and"))
        );
        assert_eq!(said("A cat"), "ɐ kˈæt");
        assert_eq!(said("a cat. A cat"), "ɐ kˈæt. ɐ kˈæt");
        assert_eq!(said("Plan A"), format!("{} ˈA", said("Plan")));
        // Beside a word in lowercase it is the article, after a colon, a comma or a bracket too.
        for text in ["Plan: A cat", "Plan, A cat", "(A cat)"] {
            assert!(said(text).contains("ɐ kˈæt"), "{text}");
        }
        assert!(said("(A)").contains("ˈA"));
        // The listed word in the plural is the word, not its letters.
        assert_eq!(said("CATs"), "kˈæts");
    }

    #[test]
    fn a_character_that_is_no_word_or_mark_is_a_break() {
        assert_eq!(said("lock/file `cat` [dog]"), "lˈɑk fˈIl kˈæt dˈɔɡ");
        assert_eq!(said("“cat” (dog)"), "“kˈæt” (dˈɔɡ)");
        assert_eq!(said("caf\u{e9}"), guess("cafe"));
    }
}

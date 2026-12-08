//! The reading of a word the pronunciation lists do not hold and that is not made of words they do:
//! the names of the letters for an acronym, and a plain letter-to-sound rule for the rest. Both are
//! guesses; the lists answer for almost every word a person says, and a guess that is understood
//! is better than a word left out.

/// The phonemes that are vowels, for the stress mark and for the article before a vowel.
pub(super) const VOWELS: &str = "AIOWYaeiouæɑɔəɛɜɪʊʌɐɚᵻ";

pub(super) fn is_vowel(phoneme: char) -> bool {
    VOWELS.contains(phoneme)
}

/// The name of a letter, stressed.
fn letter_name(letter: char) -> &'static str {
    match letter.to_ascii_lowercase() {
        'a' => "ˈA",
        'b' => "bˈi",
        'c' => "sˈi",
        'd' => "dˈi",
        'e' => "ˈi",
        'f' => "ˈɛf",
        'g' => "ʤˈi",
        'h' => "ˈAʧ",
        'i' => "ˈI",
        'j' => "ʤˈA",
        'k' => "kˈA",
        'l' => "ˈɛl",
        'm' => "ˈɛm",
        'n' => "ˈɛn",
        'o' => "ˈO",
        'p' => "pˈi",
        'q' => "kjˈu",
        'r' => "ˈɑɹ",
        's' => "ˈɛs",
        't' => "tˈi",
        'u' => "jˈu",
        'v' => "vˈi",
        'w' => "dˈʌbᵊljˌu",
        'x' => "ˈɛks",
        'y' => "wˈI",
        _ => "zˈi",
    }
}

/// The letters one by one, as an acronym is said: "API" is "A", "P", "I".
pub(super) fn spell(word: &str) -> String {
    word.chars()
        .filter(char::is_ascii_alphabetic)
        .map(letter_name)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Spellings, longest first, and what they sound like.
const RULES: [(&str, &str); 34] = [
    ("tch", "ʧ"),
    ("dge", "ʤ"),
    ("igh", "I"),
    ("sch", "sk"),
    ("sh", "ʃ"),
    ("ch", "ʧ"),
    ("th", "θ"),
    ("ph", "f"),
    ("ck", "k"),
    ("ng", "ŋ"),
    ("qu", "kw"),
    ("wh", "w"),
    ("gh", ""),
    ("ee", "i"),
    ("ea", "i"),
    ("oo", "u"),
    ("ai", "A"),
    ("ay", "A"),
    ("oa", "O"),
    ("ou", "W"),
    ("ow", "O"),
    ("oi", "Y"),
    ("oy", "Y"),
    ("au", "ɔ"),
    ("aw", "ɔ"),
    ("ie", "i"),
    ("ei", "A"),
    ("er", "ɚ"),
    ("ar", "ɑɹ"),
    ("or", "ɔɹ"),
    ("ur", "ɜɹ"),
    ("ir", "ɜɹ"),
    ("kn", "n"),
    ("wr", "ɹ"),
];

fn is_vowel_letter(letter: char) -> bool {
    "aeiouy".contains(letter)
}

/// What a letter sounds like by itself; `next` is the letter after it.
fn single(letter: char, next: Option<char>, at_end: bool) -> &'static str {
    let soft = next.is_some_and(|next| "eiy".contains(next));
    match letter {
        'a' => "æ",
        'c' if soft => "s",
        'c' | 'k' | 'q' => "k",
        'e' if at_end => "",
        'e' => "ɛ",
        'g' if soft => "ʤ",
        'g' => "ɡ",
        'i' => "ɪ",
        'j' => "ʤ",
        'o' => "ɑ",
        'u' => "ʌ",
        'x' => "ks",
        'y' if at_end => "i",
        'y' => "ɪ",
        'b' => "b",
        'd' => "d",
        'f' => "f",
        'h' => "h",
        'l' => "l",
        'm' => "m",
        'n' => "n",
        'p' => "p",
        'r' => "ɹ",
        's' => "s",
        't' => "t",
        'v' => "v",
        'w' => "w",
        'z' => "z",
        _ => "",
    }
}

/// The long vowel of a letter before a consonant and a final `e` ("make", "time").
fn long(letter: char) -> Option<&'static str> {
    match letter {
        'a' => Some("A"),
        'e' => Some("i"),
        'i' => Some("I"),
        'o' => Some("O"),
        'u' => Some("u"),
        _ => None,
    }
}

/// The word, by the rules above, with the stress on its first vowel. A word of no letters is nothing.
pub(super) fn guess(word: &str) -> String {
    let letters: Vec<char> = word
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|letter| letter.to_ascii_lowercase())
        .collect();
    let count = letters.len();
    let magic_e = count >= 3
        && letters[count - 1] == 'e'
        && !is_vowel_letter(letters[count - 2])
        && is_vowel_letter(letters[count - 3]);
    let mut phonemes = String::new();
    let mut at = 0;
    while at < count {
        let rest: String = letters[at..].iter().collect();
        if let Some((spelling, sound)) = RULES
            .iter()
            .find(|(spelling, _)| rest.starts_with(spelling))
        {
            phonemes.push_str(sound);
            at += spelling.len();
            continue;
        }
        let letter = letters[at];
        if at > 0 && letters[at - 1] == letter && !is_vowel_letter(letter) {
            // A doubled consonant is one sound.
            at += 1;
            continue;
        }
        let at_end = at + 1 == count;
        if magic_e && at + 3 == count {
            // The vowel before the consonant and the silent e.
            if let Some(sound) = long(letter) {
                phonemes.push_str(sound);
                at += 1;
                continue;
            }
        }
        phonemes.push_str(single(letter, letters.get(at + 1).copied(), at_end));
        at += 1;
    }
    stress_first_vowel(&phonemes)
}

/// The mark of the main stress before the first vowel, when there is one.
fn stress_first_vowel(phonemes: &str) -> String {
    match phonemes
        .char_indices()
        .find(|(_, phoneme)| is_vowel(*phoneme))
    {
        Some((at, _)) => format!("{}ˈ{}", &phonemes[..at], &phonemes[at..]),
        None => phonemes.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acronym_is_the_names_of_its_letters() {
        assert_eq!(spell("API"), "ˈA pˈi ˈI");
        assert_eq!(spell("cpu"), "sˈi pˈi jˈu");
        assert_eq!(spell("1"), "");
    }

    #[test]
    fn a_word_nobody_listed_is_given_a_pronounceable_guess() {
        for (word, sound) in [
            ("make", "mˈAk"),
            ("shed", "ʃˈɛd"),
            ("night", "nˈIt"),
            ("brook", "bɹˈuk"),
            ("flub", "flˈʌb"),
            ("cell", "sˈɛl"),
        ] {
            assert_eq!(guess(word), sound, "{word}");
        }
        assert_eq!(guess("123"), "");
        assert_eq!(guess(""), "");
    }
}

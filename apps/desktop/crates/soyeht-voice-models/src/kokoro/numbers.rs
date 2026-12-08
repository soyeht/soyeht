//! Numbers read as English words: the cardinal and the ordinal of an integer, a year, and a run of
//! digits one by one. The pronunciation lists hold words, not numbers, so a number is spelled before
//! it is looked up.

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

const SCALES: [&str; 5] = ["", "thousand", "million", "billion", "trillion"];

/// The words of a number under a thousand, none for zero.
fn below_thousand(number: u64) -> Vec<&'static str> {
    let mut words = Vec::new();
    if number >= 100 {
        words.push(ONES[(number / 100) as usize % 10]);
        words.push("hundred");
    }
    let rest = number % 100;
    if rest >= 20 {
        words.push(TENS[(rest / 10) as usize]);
        if !rest.is_multiple_of(10) {
            words.push(ONES[(rest % 10) as usize]);
        }
    } else if rest > 0 {
        words.push(ONES[rest as usize]);
    }
    words
}

/// `1204` is "one thousand two hundred four". A number past the trillions is its digits one by one.
pub(super) fn cardinal(number: u64) -> Vec<&'static str> {
    if number == 0 {
        return vec![ONES[0]];
    }
    let mut groups = Vec::new();
    let mut rest = number;
    while rest > 0 {
        groups.push(rest % 1000);
        rest /= 1000;
    }
    if groups.len() > SCALES.len() {
        return Vec::new();
    }
    let mut words = Vec::new();
    for (scale, group) in groups.iter().enumerate().rev() {
        if *group > 0 {
            words.extend(below_thousand(*group));
            if !SCALES[scale].is_empty() {
                words.push(SCALES[scale]);
            }
        }
    }
    words
}

/// The word that follows `word` in counting: "two" is "second", "twenty" is "twentieth".
fn ordinal_of(word: &str) -> String {
    match word {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        other => match other.strip_suffix('y') {
            Some(stem) => format!("{stem}ieth"),
            None => format!("{other}th"),
        },
    }
}

/// `21` is "twenty first".
pub(super) fn ordinal(number: u64) -> Vec<String> {
    let mut words: Vec<String> = cardinal(number)
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
    if let Some(last) = words.last_mut() {
        *last = ordinal_of(last);
    }
    words
}

/// A year as it is said: `1984` is "nineteen eighty four", `1905` "nineteen oh five", `1900`
/// "nineteen hundred". Only 1100 to 2099 outside the first decade of a millennium, where the number
/// is said whole (`2005` is "two thousand five").
pub(super) fn year(number: u64) -> Option<Vec<&'static str>> {
    if !(1100..=2099).contains(&number)
        || (2000..2010).contains(&number)
        || number.is_multiple_of(1000)
    {
        return None;
    }
    let (high, low) = (number / 100, number % 100);
    let mut words = below_thousand(high);
    match low {
        0 => words.push("hundred"),
        1..=9 => {
            words.push("oh");
            words.push(ONES[low as usize]);
        }
        _ => words.extend(below_thousand(low)),
    }
    Some(words)
}

/// `14` as "one four": what follows a decimal point.
pub(super) fn digits(text: &str) -> Vec<&'static str> {
    text.chars()
        .filter_map(|digit| digit.to_digit(10))
        .map(|digit| ONES[digit as usize])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(words: Vec<&str>) -> String {
        words.join(" ")
    }

    #[test]
    fn a_cardinal_reads_by_groups_of_three() {
        for (number, text) in [
            (0, "zero"),
            (7, "seven"),
            (13, "thirteen"),
            (21, "twenty one"),
            (100, "one hundred"),
            (305, "three hundred five"),
            (1204, "one thousand two hundred four"),
            (1_000_000, "one million"),
            (
                12_345_678,
                "twelve million three hundred forty five thousand six hundred seventy eight",
            ),
        ] {
            assert_eq!(said(cardinal(number)), text, "{number}");
        }
        assert!(
            cardinal(u64::MAX).is_empty(),
            "past the trillions it is digits"
        );
    }

    #[test]
    fn an_ordinal_changes_the_last_word() {
        assert_eq!(ordinal(1), ["first"]);
        assert_eq!(ordinal(22), ["twenty", "second"]);
        assert_eq!(ordinal(40), ["fortieth"]);
        assert_eq!(ordinal(12), ["twelfth"]);
        assert_eq!(ordinal(104), ["one", "hundred", "fourth"]);
    }

    #[test]
    fn a_year_is_said_in_pairs_and_other_numbers_are_not_years() {
        assert_eq!(said(year(1984).unwrap()), "nineteen eighty four");
        assert_eq!(said(year(2026).unwrap()), "twenty twenty six");
        assert_eq!(said(year(1905).unwrap()), "nineteen oh five");
        assert_eq!(said(year(1900).unwrap()), "nineteen hundred");
        for number in [2005, 2000, 999, 2100, 5000] {
            assert_eq!(year(number), None, "{number}");
        }
    }

    #[test]
    fn digits_are_read_one_by_one() {
        assert_eq!(said(digits("14")), "one four");
        assert_eq!(said(digits("")), "");
    }
}

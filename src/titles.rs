//! Prepares book headings for the engines inside the program.
//! In "Systems Programmers Can Have Nice Things" every word looks like a name, so a small
//! engine drops words or leaves them in English, and the glossary skips its own terms.
use std::collections::HashMap;

const SMALL_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "do", "does", "for", "from",
    "has", "have", "how", "in", "into", "is", "it", "its", "not", "of", "on", "or", "our", "that",
    "the", "their", "these", "this", "to", "versus", "was", "we", "what", "when", "where", "which",
    "why", "will", "with", "without", "you", "your",
];

const LABELS: &[(&str, &str)] = &[
    ("Chapter", "فصل"),
    ("Part", "بخش"),
    ("Section", "بخش"),
    ("Appendix", "پیوست"),
];

/// How often each word is written with a small and with a capital first letter.
#[derive(Default)]
pub struct Usage(HashMap<String, (usize, usize)>);

impl Usage {
    pub fn read<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut seen: HashMap<String, (usize, usize)> = HashMap::new();
        for word in texts
            .into_iter()
            .flat_map(|text| text.split(|c: char| !c.is_alphabetic()))
            .filter(|word| !word.is_empty())
        {
            let count = seen.entry(word.to_lowercase()).or_default();
            if word.starts_with(char::is_lowercase) {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
        }
        Self(seen)
    }

    /// Only a word that the book itself mostly writes small is ordinary; `Rust` stays a name.
    fn ordinary(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        SMALL_WORDS.contains(&lower.as_str())
            || self
                .0
                .get(&lower)
                .is_some_and(|(small, capital)| *small > 0 && small >= capital)
    }
}

/// Is this short line written In Title Case?
fn is_title(line: &str) -> bool {
    let long: Vec<&str> = line
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| word.chars().count() > 4)
        .collect();
    line.split_whitespace().count() <= 16
        && line.split_whitespace().count() >= 2
        && !long.is_empty()
        && long.iter().all(|word| word.starts_with(char::is_uppercase))
}

/// Writes a title like an ordinary sentence and leaves every other line as it is.
pub fn plain_case(line: &str, usage: &Usage) -> String {
    if !is_title(line) {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut first = true;
    for piece in line.split_inclusive(|c: char| !c.is_alphabetic()) {
        let word = piece.trim_end_matches(|c: char| !c.is_alphabetic());
        // `TCP` and `McCool` have capitals inside, so they are not ordinary words.
        let simple = word.chars().skip(1).all(char::is_lowercase);
        if !first && !word.is_empty() && simple && usage.ordinary(word) {
            out.push_str(&piece.to_lowercase());
        } else {
            out.push_str(piece);
        }
        first &= word.is_empty();
    }
    out
}

/// Splits "Chapter 4. Ownership" into the Persian label "فصل 4." and the rest.
pub fn label(line: &str) -> Option<(String, &str)> {
    LABELS.iter().find_map(|(english, persian)| {
        let rest = line.strip_prefix(english)?.strip_prefix(' ')?;
        let (number, title) = rest.split_once(['.', ':'])?;
        let short = number.chars().all(|c| c.is_ascii_digit())
            || number.chars().all(|c| matches!(c, 'I' | 'V' | 'X' | 'L'))
            || (number.len() == 1 && number.starts_with(|c: char| c.is_ascii_uppercase()));
        let title = title.strip_prefix(char::is_whitespace)?.trim();
        (short && !number.is_empty() && number.len() <= 5 && !title.is_empty())
            .then(|| (format!("{persian} {number}."), title))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_ordinary_sentences_and_names_stay() {
        let usage = Usage::read([
            "Most systems programmers like nice things. Rust helps. The rust-lang site. Rust!",
            "Memory is shared.",
        ]);
        let plain = |line| plain_case(line, &usage);
        assert_eq!(
            plain("Systems Programmers Can Have Nice Things"),
            "Systems programmers can have nice things"
        );
        assert_eq!(
            plain("Why Rust Has Shared TCP Things"),
            "Why Rust has shared TCP things"
        );
        assert_eq!(plain("Graydon Hoare"), "Graydon Hoare");
        assert_eq!(plain("Michael McCool"), "Michael McCool");
        let sentence = "Most programmers like Rust.";
        assert_eq!(plain(sentence), sentence);
        assert_eq!(plain(""), "");
        assert_eq!(plain("متن فارسی"), "متن فارسی");
    }

    #[test]
    fn chapter_labels_are_translated_without_the_engine() {
        assert_eq!(
            label("Chapter 4. Ownership and Moves"),
            Some(("فصل 4.".to_owned(), "Ownership and Moves"))
        );
        assert_eq!(label("Appendix B: Tools").unwrap().0, "پیوست B.");
        for line in [
            "Chapter 4",
            "Part of the work. Done",
            "Chapter 4.2 Moves",
            "Chapters 1. A",
        ] {
            assert_eq!(label(line), None, "{line}");
        }
    }
}

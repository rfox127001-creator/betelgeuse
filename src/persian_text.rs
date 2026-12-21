//! Small spelling repairs for Persian that an engine wrote: half-spaces, letters and punctuation.
//! Only Persian words are touched, so code, formulas and Latin names stay as they are.

const ZWNJ: char = '\u{200c}';

/// Endings that belong to the word before them.
const SUFFIXES: &[&str] = &[
    "ها",
    "های",
    "هایی",
    "هایم",
    "هایت",
    "هایش",
    "هایمان",
    "هایتان",
    "هایشان",
    "ترین",
];

/// After «می» these are words of their own, so it is not the beginning of a verb.
const NOT_VERBS: &[&str] = &[
    "و", "را", "از", "که", "به", "در", "با", "تا", "یا", "است", "بود",
];

/// Verbs written as one word with «می». Whole forms are compared, so «میدان» and «میز» are safe.
const PRESENT: &str =
    "کن شو ده گیر توان خواه گوی گو رو آور آی یاب ساز نویس خوان دان بین بر زن گذار \
    گذر رس مان پذیر پرداز فرست سنج شناس گرد چرخ افت انداز افزای کاه بخش پرس شکن بند کش خور دار یاب \
    آموز آزمای پوش ریز نشین خیز جوی فهم لرز ترس سوز دو گنج";
const PAST: &str =
    "کرد شد داد گرفت توانست خواست گفت رفت آورد آمد یافت ساخت نوشت خواند دانست دید برد \
    زد گذاشت گذشت رسید ماند پذیرفت پرداخت فرستاد شناخت گشت چرخید افتاد انداخت افزود کاست بخشید \
    پرسید شکست بست کشید خورد داشت";
/// «میدانی» is also "of a field", and the others are also ordinary words.
const AMBIGUOUS: &[&str] = &["میدانی", "میزنی", "میرسی", "میبری", "میکشی"];

fn letter(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic()
}

/// The Persian word at the start of `text`, with its half-spaces.
fn first_word(text: &str) -> &str {
    let end = text
        .find(|c: char| !letter(c) && c != ZWNJ)
        .unwrap_or(text.len());
    &text[..end]
}

fn last_word(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take_while(|&(_, c)| letter(c) || c == ZWNJ)
        .last()
        .map_or(text.len(), |(at, _)| at);
    &text[start..]
}

fn is_verb(rest: &str) -> bool {
    let with = |stems: &str, endings: &[&str]| {
        endings
            .iter()
            .filter_map(|ending| rest.strip_suffix(ending))
            .any(|stem| stems.split_whitespace().any(|known| known == stem))
    };
    with(PRESENT, &["م", "ی", "د", "یم", "ید", "ند"])
        || with(PAST, &["", "م", "ی", "یم", "ید", "ند"])
}

/// «میکند» becomes «می‌کند».
fn split_verb(word: &str) -> Option<(&str, &str)> {
    ["نمی", "می"].into_iter().find_map(|prefix| {
        let rest = word.strip_prefix(prefix)?;
        (is_verb(rest) && !AMBIGUOUS.contains(&word)).then_some((prefix, rest))
    })
}

fn tidy_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 16);
    for (index, token) in line.split(' ').enumerate() {
        let word = first_word(token);
        let before = last_word(&out);
        let verb_begins = matches!(before.trim_end_matches(ZWNJ), "می" | "نمی")
            && !word.is_empty()
            && !NOT_VERBS.contains(&word);
        if verb_begins || !before.is_empty() && SUFFIXES.contains(&word) {
            if !out.ends_with(ZWNJ) {
                out.push(ZWNJ);
            }
        } else if index > 0
            && !(before.chars().next().is_some()
                && matches!(token, "." | "،" | "؛" | "؟" | "!" | ":"))
        {
            out.push(' ');
        }
        // An opening quotation mark or bracket may stand before the word.
        let start = token.find(letter).unwrap_or(token.len());
        let word = first_word(&token[start..]);
        match split_verb(word) {
            Some((prefix, rest)) => {
                out.push_str(&token[..start]);
                out.push_str(prefix);
                out.push(ZWNJ);
                out.push_str(rest);
                out.push_str(&token[start + word.len()..]);
            }
            None => out.push_str(token),
        }
    }
    out
}

/// Arabic keyboards write other forms of two letters. One that stands alone is meant as it is.
fn persian_letters(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut inside = false;
    while let Some(c) = chars.next() {
        inside |= chars.peek().copied().is_some_and(letter);
        out.push(match c {
            'ي' if inside => 'ی',
            'ك' if inside => 'ک',
            other => other,
        });
        inside = letter(c);
    }
    out
}

pub fn tidy(text: &str) -> String {
    persian_letters(text)
        .split('\n')
        .map(tidy_line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_spaces_letters_and_punctuation_are_repaired() {
        for (wrong, right) in [
            ("پاد ها را می خواند .", "پادها را می‌خواند."),
            ("كتاب هاي بزرگ ترین", "کتاب‌های بزرگ‌ترین"),
            ("نمی توان گفت", "نمی‌توان گفت"),
            ("«میکند» و نمیشوند، میخواهیم", "«می‌کند» و نمی‌شوند، می‌خواهیم"),
            ("می\u{200c} کند", "می‌کند"),
            ("چرا ؟ بله ،", "چرا؟ بله،"),
        ] {
            // «پادها» is also written with a half-space; both sides are compared with it.
            let right = right.replace("پادها", "پاد‌ها");
            assert_eq!(tidy(wrong), right);
            assert_eq!(tidy(&right), right);
        }
    }

    #[test]
    fn code_names_and_ordinary_words_stay() {
        for text in [
            "میدان و میز و میان و میزان و میدانی و میراث",
            "می و معشوق",
            "حرف `ي` و ك",
            "دستور ls . و ./run ها را ببینید",
            "a . b ; c != d ? e : f",
            "fn main() {\n    let x = 1;\n}\n\n  دو فاصله  می‌ماند",
            "Pod ها در mq0 . هستند ...",
            "",
        ] {
            assert_eq!(tidy(text), text);
        }
    }

    /// Run by hand: `TIDY_IN=a.txt TIDY_OUT=b.txt cargo test live_tidy -- --ignored`
    #[test]
    #[ignore = "needs a file with Persian text"]
    fn live_tidy() {
        let path = |name| std::env::var_os(name).unwrap();
        let text = std::fs::read_to_string(path("TIDY_IN")).unwrap();
        std::fs::write(path("TIDY_OUT"), tidy(&text)).unwrap();
    }
}

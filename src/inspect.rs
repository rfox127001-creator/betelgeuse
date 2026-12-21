//! Cheap, deterministic checks on one translated piece.
fn broken(source: &str, answer: &str) -> bool {
    let answer = answer.trim();
    let length = source.chars().count();
    let size = answer.chars().count();
    if size == 0 || (length > 40 && (size > 4 * length || size * 5 < length)) {
        return true;
    }
    let mut previous = "";
    let mut run = 0;
    for word in answer
        .split(|c: char| !c.is_alphanumeric() && c != '\u{200c}')
        .filter(|w| !w.is_empty())
    {
        run = if word == previous { run + 1 } else { 1 };
        if run >= 4 {
            return true;
        }
        previous = word;
    }
    let mut mark = None;
    run = 0;
    for c in answer.chars().filter(|c| !c.is_whitespace()) {
        if c.is_alphanumeric() {
            mark = None;
        } else {
            run = if mark == Some(c) { run + 1 } else { 1 };
            if run >= 4 {
                return true;
            }
            mark = Some(c);
        }
    }
    false
}

#[derive(Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problems {
    // A lost number or command outweighs any number of terminology preferences.
    pub serious: usize,
    pub missing_terms: usize,
}

impl Problems {
    pub fn retry(&self) -> bool {
        self.serious > 0 || self.missing_terms >= 2
    }
}

fn numbers(text: &str) -> Vec<String> {
    text.chars()
        .map(|c| match c {
            '۰'..='۹' => (b'0' + (c as u32 - '۰' as u32) as u8) as char,
            '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
            _ => c,
        })
        .collect::<String>()
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

fn normalize(text: &str) -> String {
    text.replace(['\u{200c}', 'ٔ'], "")
        .split_whitespace()
        .filter(|word| !matches!(*word, "ها" | "های" | "هایی"))
        .map(|word| {
            ["هایی", "های", "ها"]
                .iter()
                .find_map(|ending| word.strip_suffix(ending))
                .unwrap_or(word)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn script(c: char) -> u8 {
    match c {
        '\u{400}'..='\u{52f}' => 1,
        '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{323af}' => 2,
        '⁇' => 4,
        '�' => 8,
        _ => 0,
    }
}

fn latin_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|word| !word.is_empty())
}

pub(crate) fn invented<'a>(source: &str, answer: &'a str, terms: &[String]) -> Option<&'a str> {
    latin_words(answer).find(|&word| {
        // An English plural acronym can take a Persian suffix instead.
        let contains = |text: &str| {
            latin_words(text).any(|w| {
                w.eq_ignore_ascii_case(word)
                    || (word.len() >= 2
                        && w.strip_suffix('s').is_some_and(|base| {
                            base.bytes().all(|c| c.is_ascii_uppercase())
                                && base.eq_ignore_ascii_case(word)
                        }))
            })
        };
        !contains(source)
            && !terms.iter().any(|term| {
                contains(
                    term.split_once(" = ")
                        .map_or(term.as_str(), |(_, result)| result),
                )
            })
    })
}

pub fn problems(source: &str, answer: &str, terms: &[String]) -> Problems {
    let mut serious = usize::from(broken(source, answer));
    let scripts = |text: &str| text.chars().fold(0, |bits, c| bits | script(c));
    serious += (scripts(answer) & !scripts(source)).count_ones() as usize;
    serious += usize::from(
        crate::built_in::sentences(source).len() > crate::built_in::sentences(answer).len() + 1,
    );
    let mut have = numbers(answer);
    for n in numbers(source) {
        if let Some(i) = have.iter().position(|a| *a == n) {
            have.swap_remove(i);
        } else {
            serious += 1;
        }
    }
    for (_, word) in crate::libre::code_words(source) {
        let identifier = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if !answer.match_indices(word).any(|(i, _)| {
            let before = &answer[..i];
            let after = &answer[i + word.len()..];
            !(word.starts_with(identifier) && before.ends_with(identifier)
                || word.starts_with('-') && before.ends_with('-')
                || word.ends_with(identifier) && after.starts_with(identifier))
        }) {
            serious += 1;
        }
    }
    if serious == 0 {
        serious = usize::from(invented(source, answer, terms).is_some());
    }
    if terms.is_empty() {
        return Problems {
            serious,
            missing_terms: 0,
        };
    }
    let lower = answer.to_ascii_lowercase();
    let plain = normalize(answer);
    let missing_terms = terms
        .iter()
        .filter_map(|line| line.split_once(" = "))
        .filter(|(en, fa)| {
            let fa = fa.split(" (").next().unwrap();
            let kept = lower.match_indices(en).any(|(i, _)| {
                let letter = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let after = &lower[i + en.len()..];
                !lower[..i].ends_with(letter)
                    && !after.strip_prefix('s').unwrap_or(after).starts_with(letter)
            });
            !kept && !plain.contains(&normalize(fa))
        })
        .count();
    Problems {
        serious,
        missing_terms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_runs_and_extreme_sentence_lengths() {
        for bad in ["  ", "سلام سلام سلام سلام.", "پایان!!!!", "؟ ؟ ؟ ؟"] {
            assert!(broken("Short.", bad));
        }
        assert!(!broken("Short.", "سلام سلام سلام..."));
        let source = "x".repeat(50);
        assert!(broken(&source, &"ب".repeat(9)));
        assert!(!broken(&source, &"ب".repeat(10)));
        assert!(!broken(&source, &"ب".repeat(200)));
        assert!(broken(&source, &"ب".repeat(201)));
        assert!(!broken(&"x".repeat(40), "ب"));
    }
    #[test]
    fn digits_and_literals() {
        let check = |a: &str, b: &str| problems(a, b, &[]).serious;
        assert_eq!(check("One or two, 5-4", "۴ تا ٥"), 0);
        assert_eq!(check("12 12", "۱۲ ۱۲۰"), 1);
        for literal in [
            "--all",
            "-r",
            "/etc/passwd",
            "FileReader",
            "file_name",
            "./src/lib.rs",
        ] {
            assert_eq!(check(literal, &format!("از {literal} استفاده کنید.")), 0);
            assert_eq!(check(literal, "حذف شد"), 1);
        }
        assert_eq!(check("-r", "--read"), 1);
    }

    #[test]
    fn sentence_loss_and_unexpected_scripts() {
        let source = "See Fig. 2 in Cargo.toml. Use v1.3. Done.";
        assert!(!problems(source, "Cargo.toml ۲. v1.3", &[]).retry());
        assert!(problems(source, "Cargo.toml ۲ v1.3", &[]).retry());
        for mark in ["⁇", "�", "Ж", "中", "あ", "한"] {
            assert!(problems("Word", mark, &[]).retry());
            assert!(!problems(mark, mark, &[]).retry());
        }
    }

    #[test]
    fn latin_words_are_whole_and_case_insensitive() {
        let terms = ["shell = پوسته (CLI)".into()];
        assert!(!problems(
            "Use Rust and foo_bar.",
            "از RUST و foo_bar و CLI استفاده کنید.",
            &terms
        )
        .retry());
        assert!(!problems("APIs", "APIها", &[]).retry());
        assert!(problems("Use Rust.", "rusted", &terms).retry());
        assert!(problems("Use Rust.", "shell", &terms).retry());
    }

    #[test]
    fn terminology_is_mild() {
        let terms = ["loop = حلقهٔ بی‌پایان".into(), "probe = پروب (probe)".into()];
        for answer in ["حلقه‌های بیپایان و پروب‌ها", "Loops and probe"] {
            assert_eq!(
                problems("loops and probe", answer, &terms),
                Problems::default()
            );
        }
        assert!(!problems("loop and probe", "پروب", &terms).retry());
        assert!(problems("loop and probe", "دیگر", &terms).retry());
        assert!(problems("loop and probe", "loophole", &terms).retry());
    }
}

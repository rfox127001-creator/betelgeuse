//! Translation inside the program itself: no server, no Python and no internet.
//! It runs the same English-Persian model files as LibreTranslate, through CTranslate2.
use std::path::{Path, PathBuf};

use crate::glossary::Glossary;

pub const MISSING: &str =
    "The English-Persian model files are not installed yet, so get them in AI Setup.";

/// A folder that holds `model/model.bin` and `sentencepiece.model`.
fn is_model(folder: &Path) -> bool {
    folder.join("model/model.bin").is_file() && folder.join("sentencepiece.model").is_file()
}

/// Looks in Betelgeuse's own folder first, then uses the files LibreTranslate downloaded.
pub fn find_model() -> Option<PathBuf> {
    let own = crate::model_files::folder().join("en_fa");
    if is_model(&own) {
        return Some(own);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    find_model_in(&home.join(".local/share"))
}

fn find_model_in(data: &Path) -> Option<PathBuf> {
    let own = data.join("betelgeuse/translation/en_fa");
    if is_model(&own) {
        return Some(own);
    }
    libre_models(data).pop()
}

fn libre_models(data: &Path) -> Vec<PathBuf> {
    let Ok(folder) = std::fs::read_dir(data.join("argos-translate/packages")) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = folder
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().replace('-', "_");
            name.starts_with("translate_en_fa") || name.starts_with("en_fa")
        })
        .map(|entry| entry.path())
        .filter(|path| is_model(path))
        .collect();
    found.sort();
    found
}

/// Does LibreTranslate on this computer already have its English-Persian model?
pub fn libre_has_model() -> bool {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| PathBuf::from(home).join(".local/share"));
    data.into_iter()
        .chain(home)
        .any(|data| !libre_models(&data).is_empty())
}

const SHORT_FORMS: &[&str] = &[
    "e.g.", "i.e.", "etc.", "vs.", "cf.", "fig.", "figs.", "no.", "dr.", "mr.", "mrs.", "ms.",
    "prof.", "st.", "ch.", "sec.", "eq.", "vol.", "pp.", "p.", "al.", "approx.",
];

/// The model learned single sentences, so a paragraph is cut before it is translated.
pub(crate) fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut spaces = text.char_indices().filter(|(_, c)| c.is_whitespace());
    while let Some((at, space)) = spaces.next() {
        let before = &text[start..at];
        let word = before.rsplit(char::is_whitespace).next().unwrap_or("");
        let bare = word.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
        let next = text[at + space.len_utf8()..]
            .trim_start_matches(|c: char| c.is_whitespace() || "\"'“‘([".contains(c))
            .chars()
            .next();
        let opener = bare.trim_start_matches(['"', '\'', '“', '‘', '(', '[']);
        // Keep initials in J. Smith, but end a sentence after a variable like x.
        let initial = opener.len() == 2 && opener.starts_with(|c: char| c.is_ascii_uppercase());
        let opener = opener.to_lowercase();
        // A lone `?` or a macro such as `assert_eq!` is part of its sentence.
        let has_word = opener.contains(char::is_alphanumeric);
        let ends = (has_word && bare.ends_with(['?', '؟']))
            || (has_word && bare.ends_with('!') && !bare.contains('_'))
            || (bare.ends_with('.') && !SHORT_FORMS.contains(&opener.as_str()) && !initial);
        if ends && next.is_some_and(|c| !c.is_lowercase() || !bare.is_ascii()) {
            out.push(before.trim());
            start = at + space.len_utf8();
        }
    }
    out.push(text[start..].trim());
    out.retain(|sentence| !sentence.is_empty());
    out
}

/// Sends all sentences of a page together, which is faster, and joins them to paragraphs again.
fn by_sentence(
    paragraphs: &[String],
    run: impl FnOnce(&[&str]) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    let split: Vec<Vec<&str>> = paragraphs.iter().map(|text| sentences(text)).collect();
    let all: Vec<&str> = split.iter().flatten().copied().collect();
    let done = run(&all)?;
    if done.len() != all.len() {
        return Err("The built-in translator returned an unexpected answer.".to_owned());
    }
    let mut done = done.into_iter();
    Ok(split
        .iter()
        .map(|own| {
            let texts: Vec<String> = done.by_ref().take(own.len()).collect();
            let texts: Vec<&str> = texts.iter().map(|text| text.trim()).collect();
            texts.join(" ")
        })
        .collect())
}

pub fn translate(
    text: &str,
    glossary: &Glossary,
    cancel: Option<&dyn Fn() -> bool>,
) -> Result<String, String> {
    crate::libre::translate_prose(text, |batch| {
        let run = |sentences: &[&str]| engine::run(sentences, glossary);
        let Some(cancel) = cancel else {
            return by_sentence(batch, run);
        };
        // Release the engine between speculative paragraphs for the open page.
        let mut out = Vec::new();
        for paragraph in batch {
            if cancel() {
                break;
            }
            out.extend(by_sentence(std::slice::from_ref(paragraph), run)?);
        }
        Ok(out)
    })
}

#[cfg(not(feature = "built-in-translator"))]
mod engine {
    pub fn run(_: &[&str], _: &super::Glossary) -> Result<Vec<String>, String> {
        Err("This copy of Betelgeuse was built without the built-in translator. Choose another engine in AI Setup.".to_owned())
    }
}

#[cfg(feature = "built-in-translator")]
mod engine {
    use std::path::Path;
    use std::sync::Mutex;

    use ct2rs::tokenizers::sentencepiece::Tokenizer as Pieces;
    use ct2rs::{ComputeType, Config, Tokenizer, TranslationOptions, Translator};

    /// These models were trained without the end mark that ct2rs adds to each sentence.
    struct Plain(Pieces);

    impl Tokenizer for Plain {
        fn encode(&self, input: &str) -> anyhow::Result<Vec<String>> {
            let mut pieces = self.0.encode(input)?;
            pieces.pop();
            Ok(pieces)
        }

        fn decode(&self, tokens: Vec<String>) -> anyhow::Result<String> {
            self.0.decode(tokens)
        }
    }

    /// Opened at the first use and kept, because opening costs more than translating a page.
    static OPEN: Mutex<Option<Translator<Plain>>> = Mutex::new(None);

    fn open(folder: &Path) -> anyhow::Result<Translator<Plain>> {
        let pieces = folder.join("sentencepiece.model");
        let mut config = Config::default();
        config.compute_type = ComputeType::INT8;
        // Real cores only: a second thread on the same core makes this work slower.
        config.num_threads_per_replica = std::env::var("BETELGEUSE_THREADS")
            .ok()
            .and_then(|count| count.parse().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism().map_or(2, |count| (count.get() / 2).max(1))
            });
        Translator::with_tokenizer(
            folder.join("model"),
            Plain(Pieces::from_file(&pieces, &pieces)?),
            &config,
        )
    }

    pub fn run(sentences: &[&str], glossary: &super::Glossary) -> Result<Vec<String>, String> {
        let explain = |err: anyhow::Error| format!("Built-in translator: {err}");
        let mut slot = OPEN.lock().unwrap_or_else(|err| err.into_inner());
        if slot.is_none() {
            let folder = super::find_model().ok_or(super::MISSING)?;
            *slot = Some(open(&folder).map_err(|_| "The English-Persian model could not be opened, so check that its files are complete and readable.")?);
        }
        let mut options: TranslationOptions<String, String> = TranslationOptions {
            beam_size: 4,
            length_penalty: 0.2,
            replace_unknowns: true,
            max_batch_size: 32,
            ..Default::default()
        };
        let translator = slot.as_ref().unwrap();
        super::checked_batch(sentences, glossary, |inputs, retry| {
            if retry {
                options.beam_size = 1;
                options.no_repeat_ngram_size = 3;
            }
            translator
                .translate_batch(inputs, &options, None)
                .map(|batch| batch.into_iter().map(|(answer, _)| answer).collect())
                .map_err(explain)
        })
    }
}

#[cfg(any(feature = "built-in-translator", test))]
fn programming_call(source: &str, answer: &mut String) {
    // Only repair a single telephone noun with evidence of a function invocation.
    let Some((before, after)) = answer.split_once("تماس") else {
        return;
    };
    if before.ends_with(char::is_alphabetic)
        || after.starts_with(char::is_alphabetic)
        || after.contains("تماس")
        || after.starts_with(" بگیر")
    {
        return;
    }
    let lower = source.to_ascii_lowercase();
    let phrase = |pattern: &str| {
        lower.match_indices(pattern).find_map(|(at, matched)| {
            let rest = &lower[at + matched.len()..];
            (!lower[..at].ends_with(char::is_alphanumeric)
                && !rest.starts_with(char::is_alphanumeric))
            .then_some(rest)
        })
    };
    let target = phrase("calling").or_else(|| phrase("call to"));
    let identifier = target.is_some_and(|tail| {
        let name = tail
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches(['.', ',', ';']);
        (name.len() == 1 && name != "a" && name.starts_with(|c: char| c.is_ascii_lowercase()))
            || name.contains(['(', '_'])
            || name.contains("::")
    });
    let technical = [
        "call stack",
        "call chain",
        "calling the method",
        "calling trait methods",
    ]
    .iter()
    .any(|term| phrase(term).is_some())
        || (phrase("the call").is_some()
            && lower.split(|c: char| !c.is_alphabetic()).any(|w| {
                matches!(
                    w,
                    "rust" | "lifetime" | "lifetimes" | "compiler" | "function"
                )
            }));
    if identifier || technical {
        let start = before.len();
        let noun = if after.starts_with(" با ") {
            "تماس با"
        } else {
            "تماس"
        };
        let end = start + noun.len();
        answer.replace_range(start..end, "فراخوانی");
    }
}

#[cfg(any(feature = "built-in-translator", test))]
fn mark_source_form(input: &mut String, kept: &mut Vec<String>, unexpected: &str) -> bool {
    // When the model split a compound or fused two words, keep the original spelling
    // on the one retry. Never copy the model's invented spelling into the glossary.
    if unexpected.len() < 4 {
        return false;
    }
    let target = unexpected.to_ascii_lowercase();
    let lower = input.to_ascii_lowercase();
    let letter = |c: char| c.is_ascii_alphabetic();
    for (at, c) in lower.char_indices() {
        if !letter(c) || lower[..at].ends_with(letter) {
            continue;
        }
        let rest = &lower[at..];
        let word = rest.split(|c| !letter(c)).next().unwrap();
        let length = if word.len() > target.len()
            && (word.starts_with(&target) || word.ends_with(&target))
        {
            word.len()
        } else if target.strip_prefix(word).is_some_and(|tail| {
            !tail.is_empty()
                && rest[word.len()..]
                    .strip_prefix(' ')
                    .and_then(|s| s.strip_prefix(tail))
                    .is_some_and(|end| !end.starts_with(letter))
        }) {
            target.len() + 1
        } else {
            continue;
        };
        let mark = format!("ZQ{}", kept.len());
        kept.push(input[at..at + length].to_owned());
        input.replace_range(at..at + length, &mark);
        return true;
    }
    false
}

#[cfg(any(feature = "built-in-translator", test))]
fn checked_batch(
    sentences: &[&str],
    glossary: &Glossary,
    mut send: impl FnMut(&[&str], bool) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    // Restore each sentence before checking its length. Keep the unmarked
    // English for a lost glossary mark or a failed second translation.
    let mut protected: Vec<_> = sentences
        .iter()
        .map(|s| crate::libre::protect(s, glossary))
        .collect();
    let inputs: Vec<_> = protected.iter().map(|(text, _)| text.as_str()).collect();
    let done = send(&inputs, false)?;
    let mut answers = Vec::with_capacity(done.len());
    let mut failed = Vec::new();
    for ((&source, (input, kept)), text) in sentences.iter().zip(&mut protected).zip(done) {
        let answer = crate::libre::restore(&text, kept);
        if let Some(answer) = answer {
            if crate::inspect::problems(source, &answer, kept).serious == 0 {
                answers.push(answer);
                continue;
            }
            let marked = crate::inspect::invented(source, &answer, kept)
                .is_some_and(|word| mark_source_form(input, kept, word));
            failed.push((answers.len(), marked));
        } else {
            failed.push((answers.len(), false));
        }
        answers.push(source.to_owned());
    }
    if !failed.is_empty() {
        let retry: Vec<_> = failed
            .iter()
            .map(|&(i, marked)| {
                if marked {
                    protected[i].0.as_str()
                } else {
                    sentences[i]
                }
            })
            .collect();
        let retries = send(&retry, true)?;
        for ((index, marked), mut answer) in failed.into_iter().zip(retries) {
            let kept = &protected[index].1;
            if marked {
                let Some(restored) = crate::libre::restore(&answer, kept) else {
                    continue;
                };
                answer = restored;
            }
            if crate::inspect::problems(sentences[index], &answer, kept).serious == 0 {
                answers[index] = answer;
            }
        }
    }
    for ((source, (_, kept)), answer) in sentences.iter().zip(&protected).zip(&mut answers) {
        if !kept.iter().any(|value| value.contains("تماس")) {
            programming_call(source, answer);
        }
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run by hand: LIVE_LINES=file.txt prints the translation of each line.
    #[cfg(feature = "built-in-translator")]
    #[test]
    #[ignore = "needs the model files"]
    fn live_lines() {
        let file = std::env::var_os("LIVE_LINES").unwrap();
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let glossary = Glossary::for_page(crate::glossary::DEFAULT, line);
            println!("{line}\n    {}", translate(line, &glossary, None).unwrap());
        }
    }

    #[test]
    fn cuts_paragraphs_into_sentences() {
        assert_eq!(
            sentences("Cargo runs it. See Fig. 5 for details, e.g. Linux. “Is it safe?” Yes."),
            [
                "Cargo runs it.",
                "See Fig. 5 for details, e.g. Linux.",
                "“Is it safe?”",
                "Yes."
            ]
        );
        assert_eq!(
            sentences("Version 1.2 of J. Smith's crate"),
            ["Version 1.2 of J. Smith's crate"]
        );
        assert_eq!(sentences("Use * and ? now. The assert_eq! X").len(), 2);
        assert_eq!(
            sentences("Call f. Then use x. Ask J. Smith."),
            ["Call f.", "Then use x.", "Ask J. Smith."]
        );
        assert!(sentences("  ").is_empty());
    }

    #[test]
    fn only_the_sentence_with_a_lost_mark_is_retried() {
        let result = by_sentence(
            &["Read it. Open file_name. Close it.".into()],
            |sentences| {
                checked_batch(sentences, &Glossary::default(), |batch, retry| {
                    if retry {
                        assert_eq!(batch, ["Open file_name."]);
                        Ok(vec!["file_name را باز کنید.".into()])
                    } else {
                        assert_eq!(batch, ["Read it.", "Open ZQ0.", "Close it."]);
                        Ok(vec![
                            "بخوانید.".into(),
                            "باز کنید.".into(),
                            "ببندید.".into(),
                        ])
                    }
                })
            },
        )
        .unwrap();
        assert_eq!(result, ["بخوانید. file_name را باز کنید. ببندید."]);
    }

    #[test]
    fn only_invented_words_retry_and_a_second_invention_falls_back() {
        let sentences = ["Read it.", "It doesn't outlive x.", "Use the shell."];
        let answers = checked_batch(
            &sentences,
            &Glossary::parse("shell = پوسته (CLI)"),
            |batch, retry| {
                if retry {
                    assert_eq!(batch, ["It doesn't outlive x."]);
                    Ok(vec!["xghost".into()])
                } else {
                    Ok(vec![
                        "بخوانید.".into(),
                        "آن را xlive نمی کند".into(),
                        "از ZQ0 استفاده کنید.".into(),
                    ])
                }
            },
        )
        .unwrap();
        assert_eq!(
            answers,
            ["بخوانید.", sentences[1], "از پوسته (CLI) استفاده کنید."]
        );
    }

    #[test]
    fn retries_keep_the_source_spelling_of_split_and_fused_words() {
        let answers = checked_batch(
            &["Use filehandles.", "Try dyn Read.", "Use indexes."],
            &Glossary::default(),
            |batch, retry| {
                if retry {
                    assert_eq!(batch, ["Use ZQ0.", "Try ZQ0.", "Use ZQ0."]);
                    Ok(vec![
                        "از ZQ0 استفاده کنید.".into(),
                        "ZQ0 را امتحان کنید.".into(),
                        "از ZQ0 استفاده کنید.".into(),
                    ])
                } else {
                    Ok(vec![
                        "file handles".into(),
                        "dynRead".into(),
                        "index".into(),
                    ])
                }
            },
        )
        .unwrap();
        assert_eq!(
            answers,
            [
                "از filehandles استفاده کنید.",
                "dyn Read را امتحان کنید.",
                "از indexes استفاده کنید."
            ]
        );
    }

    #[test]
    fn telephone_and_ordinary_verbs_stay_unchanged() {
        for source in [
            "Answer the call.",
            "The caller uses a function.",
            "Recalling g.",
            "We call this a function.",
            "Calling a friend.",
            "Calling my mother.",
        ] {
            let mut text = "تماس با دوست".to_owned();
            programming_call(source, &mut text);
            assert_eq!(text, "تماس با دوست");
        }
        for source in ["Calling h.", "The call to h.", "Calling h()."] {
            let mut text = "تماس با h".to_owned();
            programming_call(source, &mut text);
            assert_eq!(text, "فراخوانی h");
        }
    }

    #[test]
    fn joins_sentences_to_their_own_paragraph() {
        let paragraphs = ["One. Two.".to_owned(), "Three.".to_owned()];
        let echo = |all: &[&str]| Ok(all.iter().map(|text| format!(" <{text}>")).collect());
        assert_eq!(
            by_sentence(&paragraphs, echo).unwrap(),
            ["<One.> <Two.>", "<Three.>"]
        );
        assert!(by_sentence(&paragraphs, |_| Ok(Vec::new())).is_err());
    }

    #[test]
    fn prefers_its_own_model_folder() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(find_model_in(data.path()), None);
        let make = |name: &str| {
            let folder = data.path().join(name);
            std::fs::create_dir_all(folder.join("model")).unwrap();
            std::fs::write(folder.join("model/model.bin"), "").unwrap();
            std::fs::write(folder.join("sentencepiece.model"), "").unwrap();
            folder
        };
        let libre = make("argos-translate/packages/translate-en_fa-1_5");
        assert_eq!(find_model_in(data.path()), Some(libre));
        let own = make("betelgeuse/translation/en_fa");
        assert_eq!(find_model_in(data.path()), Some(own));
    }
}

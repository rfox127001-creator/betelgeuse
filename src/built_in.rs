//! Translation inside the program itself: no server, no Python and no internet.
//! It runs the same English-Persian model files as LibreTranslate, through CTranslate2.
use std::path::{Path, PathBuf};

use crate::glossary::Glossary;

pub const MISSING: &str = "The English-Persian model files were not found. Betelgeuse looks in its own data folder (translation/en_fa) and in the LibreTranslate model folder.";

/// A folder that holds `model/model.bin` and `sentencepiece.model`.
fn is_model(folder: &Path) -> bool {
    folder.join("model/model.bin").is_file() && folder.join("sentencepiece.model").is_file()
}

/// Looks in Betelgeuse's own folder first, then uses the files LibreTranslate downloaded.
pub fn find_model() -> Option<PathBuf> {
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
    let mut found: Vec<PathBuf> = std::fs::read_dir(data.join("argos-translate/packages"))
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().replace('-', "_");
            name.starts_with("translate_en_fa") || name.starts_with("en_fa")
        })
        .map(|entry| entry.path())
        .filter(|path| is_model(path))
        .collect();
    found.sort();
    found.pop()
}

const SHORT_FORMS: &[&str] = &[
    "e.g.", "i.e.", "etc.", "vs.", "cf.", "fig.", "figs.", "no.", "dr.", "mr.", "mrs.", "ms.",
    "prof.", "st.", "ch.", "sec.", "eq.", "vol.", "pp.", "p.", "al.", "approx.",
];

/// The model learned single sentences, so a paragraph is cut before it is translated.
fn sentences(text: &str) -> Vec<&str> {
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
        let opener = bare
            .trim_start_matches(['"', '\'', '“', '‘', '(', '['])
            .to_lowercase();
        // `J. Smith`: one letter with a dot is part of a name.
        let initial = opener.len() == 2 && opener.starts_with(|c: char| c.is_ascii_alphabetic());
        // A lone `?` or a macro such as `assert_eq!` is part of its sentence.
        let has_word = opener.contains(char::is_alphanumeric);
        let ends = (has_word && bare.ends_with('?'))
            || (has_word && bare.ends_with('!') && !bare.contains('_'))
            || (bare.ends_with('.') && !SHORT_FORMS.contains(&opener.as_str()) && !initial);
        if ends && next.is_some_and(|c| !c.is_lowercase()) {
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

#[cfg(any(feature = "built-in-translator", test))]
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
            *slot = Some(open(&folder).map_err(explain)?);
        }
        let mut options: TranslationOptions<String, String> = TranslationOptions {
            beam_size: 4,
            length_penalty: 0.2,
            replace_unknowns: true,
            max_batch_size: 32,
            ..Default::default()
        };
        let translator = slot.as_ref().unwrap();
        // Restore each sentence before checking its length. Keep the unmarked
        // English for a lost glossary mark or a failed second translation.
        let protected: Vec<_> = sentences
            .iter()
            .map(|s| crate::libre::protect(s, glossary))
            .collect();
        let inputs: Vec<_> = protected.iter().map(|(text, _)| text.as_str()).collect();
        let done = translator
            .translate_batch(&inputs, &options, None)
            .map_err(explain)?;
        let mut answers = Vec::with_capacity(done.len());
        let mut failed = Vec::new();
        for ((&source, (_, kept)), (text, _)) in sentences.iter().zip(&protected).zip(done) {
            let answer =
                crate::libre::restore(&text, kept).filter(|answer| !super::broken(source, answer));
            if answer.is_none() {
                failed.push(answers.len());
            }
            answers.push(answer.unwrap_or_else(|| source.to_owned()));
        }
        if !failed.is_empty() {
            options.beam_size = 1;
            options.no_repeat_ngram_size = 3;
            let plain: Vec<_> = failed.iter().map(|&i| sentences[i]).collect();
            let retries = translator
                .translate_batch(&plain, &options, None)
                .map_err(explain)?;
            for (index, (answer, _)) in failed.into_iter().zip(retries) {
                if !super::broken(sentences[index], &answer) {
                    answers[index] = answer;
                }
            }
        }
        Ok(answers)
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
        assert!(sentences("  ").is_empty());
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

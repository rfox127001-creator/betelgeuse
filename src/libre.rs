//! LibreTranslate works sentence by sentence and knows nothing about books or code.
//! This module repairs PDF line breaks, keeps code out of its reach and gives it a glossary.
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::ai_server::{agent, host, is_local, read_json, HttpError};
use crate::glossary::Glossary;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Blank,
    Code(String),
    Prose(String),
}

const CODE_STARTS: &[&str] = &[
    "$ ",
    "# ",
    "//",
    "/*",
    "#include",
    "#!",
    "func ",
    "fn ",
    "def ",
    "package ",
    "import ",
    "var ",
    "const ",
    "let ",
    "return ",
    "kubectl ",
    "docker ",
    "git ",
    "sudo ",
    "curl ",
    "apiVersion:",
    "type ",
    "class ",
];

pub fn looks_like_code(line: &str) -> bool {
    let text = line.trim();
    if text.is_empty() {
        return false;
    }
    let words = text.split_whitespace().count();
    let sentence = text.ends_with(['.', ',', '?']) || (words > 9 && !text.ends_with([';', '{']));
    let operator = [" := ", " == ", " != ", "=> ", "();"]
        .iter()
        .any(|mark| text.contains(mark));
    let opening = CODE_STARTS.iter().any(|start| text.starts_with(start));
    // A printed prose line can end at a semicolon inside a sentence.
    if text.ends_with(';')
        && words > 9
        && !operator
        && !opening
        && !text.contains([
            '=', '{', '}', '[', ']', '"', '_', '+', '$', '<', '>', '|', '&',
        ])
        && !text.contains("()")
        && !text[..text.len() - 1].contains(';')
        && !text
            .match_indices('(')
            .any(|(at, _)| text[..at].ends_with(char::is_alphanumeric))
    {
        return false;
    }
    if text.ends_with([';', '{', '}']) || (!sentence && (operator || opening)) {
        return true;
    }
    // YAML such as `containerPort: 8080` or `- name: kiada`
    let yaml = text.strip_prefix("- ").unwrap_or(text);
    if let Some((key, value)) = yaml.split_once(':') {
        let plain_key = !key.is_empty()
            && key.starts_with(|c: char| c.is_ascii_lowercase())
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-/".contains(c));
        let value = value.trim();
        if plain_key && (value.is_empty() || !value.contains(' ')) && words <= 3 {
            return true;
        }
    }
    let marks = text
        .chars()
        .filter(|c| "{}()[]<>=;&|\\\"$_*+".contains(*c))
        .count();
    !sentence && marks >= 3 && marks * 8 >= text.chars().count()
}

/// Reflow the untranslated PDF pane with the same boundaries as translation.
pub(crate) fn reflow(text: &str) -> String {
    parts(text)
        .into_iter()
        .map(|part| match part {
            Part::Blank => String::new(),
            Part::Code(line) | Part::Prose(line) => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn separate_line(line: &str) -> bool {
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.contains(['\t', '|'])
        || line.contains("  ")
        || line.starts_with("- ")
        || line.starts_with("* ")
        || (number.len() < line.len() && (number.starts_with(". ") || number.starts_with(") ")))
        || (line.split_whitespace().count() <= 8
            && !line.ends_with(['.', ',', '?', '!'])
            && line.starts_with(char::is_uppercase)
            && line.split_whitespace().all(|w| {
                w.starts_with(char::is_uppercase) || matches!(w, "of" | "and" | "the" | "in" | "to")
            }))
}

/// Splits a page into code lines and whole paragraphs.
pub(crate) fn parts(text: &str) -> Vec<Part> {
    let mut widths: Vec<usize> = text
        .lines()
        .map(|line| line.trim().chars().count())
        .filter(|&width| width >= 40)
        .collect();
    widths.sort_unstable();
    // A line much shorter than the others ends its paragraph.
    let full = widths
        .get(widths.len() / 2)
        .map_or(usize::MAX, |median| median * 3 / 4);
    let mut out: Vec<Part> = Vec::new();
    let mut previous = 0;
    let mut separate = false;
    for raw in text.lines() {
        let line = raw.trim();
        let boundary = separate;
        separate = separate_line(line);
        if line.is_empty() {
            out.push(Part::Blank);
        } else if looks_like_code(raw) {
            out.push(Part::Code(raw.trim_end().to_owned()));
        } else {
            let bullet = line.starts_with(['•', '\u{f0a1}', '\u{f0a7}', '■', '–', '▪']);
            let continues = line.starts_with(|c: char| c.is_lowercase()) || previous >= full;
            match out.last_mut() {
                Some(Part::Prose(open)) if continues && !bullet && !boundary && !separate => {
                    if !open.ends_with('-') {
                        open.push(' ');
                    }
                    open.push_str(line);
                }
                _ => out.push(Part::Prose(line.to_owned())),
            }
        }
        previous = line.chars().count();
    }
    out
}

const NOT_CODE: &[&str] = &[
    "e.g",
    "i.e",
    "and/or",
    "a.k.a",
    "NOTE",
    "TIP",
    "WARNING",
    "IMPORTANT",
    "CHAPTER",
    "PART",
    "FIGURE",
    "TABLE",
    "LISTING",
    "EXAMPLE",
    "NOT",
    "AND",
    "OR",
];

fn is_code_word(word: &str) -> bool {
    let inner = |mark: char| {
        word.char_indices().any(|(i, c)| {
            c == mark
                && word[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
                && word[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic())
        })
    };
    if word.is_empty() || !word.is_ascii() || NOT_CODE.contains(&word) {
        return false;
    }
    let chars: Vec<char> = word.chars().collect();
    let letters = chars.iter().filter(|c| c.is_ascii_alphabetic()).count();
    let camel = chars
        .windows(2)
        .any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase());
    let acronym = letters >= 2 && !chars.iter().any(|c| c.is_ascii_lowercase());
    let ordinal = chars[0].is_ascii_digit()
        && ["st", "nd", "rd", "th", "s"]
            .iter()
            .any(|end| word.ends_with(end));
    // uint32, 0o644, v1, k8s
    let number = letters > 0
        && letters < chars.len()
        && !ordinal
        && chars.iter().all(char::is_ascii_alphanumeric);
    let option = word
        .strip_prefix('-')
        .is_some_and(|flag| flag.len() == 1 && flag.starts_with(|c: char| c.is_ascii_alphabetic()));
    let reference = word.strip_prefix(['&', '*']).is_some_and(|name| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    option
        || reference
        || ["./", "../", "~/"]
            .iter()
            .any(|prefix| word.starts_with(prefix))
        || word.contains('\\')
        || camel
        || acronym
        || number
        || (letters > 0 && (word.contains('_') || word.contains("::") || word.contains("()")))
        || (letters > 0 && (word.starts_with("--") || word.starts_with(['/', '$', '@'])))
        || inner('.')
        || (inner('/') && word.matches('/').count() > 1)
}

// A call or generic must be attached to an identifier. Stop at its matching
// delimiter, even if another call or type is nested inside it.
fn expression(text: &str) -> Option<&str> {
    let head = match text.as_bytes() {
        [b'A'..=b'Z', b':', b' ', ..] => &text[3..],
        _ => text,
    };
    let open = head.find(|c: char| !c.is_ascii_alphanumeric() && !"_:.!".contains(c))?;
    if open == 0 || !head[..open].contains(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let (left, right) = match head.as_bytes()[open] {
        b'(' => ('(', ')'),
        b'<' if head.starts_with(|c: char| c.is_ascii_uppercase()) => ('<', '>'),
        _ => return None,
    };
    let mut depth = 0;
    for (i, c) in head.char_indices().skip_while(|(i, _)| *i < open) {
        if c == left {
            depth += 1;
        }
        if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(&text[..text.len() - head.len() + i + 1]);
            }
        }
    }
    None
}

pub(crate) fn code_words(mut text: &str) -> Vec<(usize, &str)> {
    let length = text.len();
    let mut words = Vec::new();
    while !text.is_empty() {
        text = text.trim_start_matches(|c: char| c.is_whitespace() || "(\"'“‘[`".contains(c));
        let start = length - text.len();
        if let Some(expr) = expression(text) {
            words.push((start, expr));
            text = text[expr.len()..].trim_start_matches(['!', '?']);
            continue;
        }
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        let word = &text[..end];
        text = &text[end..];
        let bare = word.trim_end_matches(['.', ',', ';', ':', '"', '\'', '”', '’', ']', ')', '`']);
        if matches!(bare, "*" | "?" | "!" | "&" | "|" | "~" | ">" | "<") {
            words.push((start, bare));
            continue;
        }
        let core = bare.trim_end_matches(['!', '?']);
        let core = core
            .strip_suffix("’s")
            .or_else(|| core.strip_suffix("'s"))
            .unwrap_or(core);
        // Some typesetters insert a zero-width joiner before the operator.
        let increment = core.strip_suffix("++").is_some_and(|name| {
            let name = name.trim_end_matches('\u{200d}');
            !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        });
        if increment || is_code_word(core) {
            words.push((start, core));
        }
    }
    words
}

/// Replaces code words and glossary terms by marks that LibreTranslate copies unchanged.
pub(crate) fn protect(text: &str, glossary: &Glossary) -> (String, Vec<String>) {
    let mut kept = Vec::new();
    if text.contains("ZQ") {
        return (text.to_owned(), kept);
    }
    let mut mark = |value: String| {
        kept.push(value);
        format!("ZQ{}", kept.len() - 1)
    };
    let mut out = String::with_capacity(text.len());
    let mut previous = 0;
    for (start, code) in code_words(text) {
        out.push_str(&text[previous..start]);
        out.push_str(&mark(code.to_owned()));
        previous = start + code.len();
        if let Some(owner) = ["’s", "'s"]
            .iter()
            .find(|suffix| text[previous..].starts_with(**suffix))
        {
            previous += owner.len();
        }
    }
    out.push_str(&text[previous..]);
    let (out, _) = glossary.replace(&out, &mut mark);
    (out, kept)
}

/// Puts the kept words back. `None` means LibreTranslate lost or repeated one.
pub(crate) fn restore(text: &str, kept: &[String]) -> Option<String> {
    restore_marks(text, kept, "ZQ")
}

pub(crate) fn restore_marks(text: &str, kept: &[String], prefix: &str) -> Option<String> {
    let mut seen = vec![0_usize; kept.len()];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        out.push_str(&rest[..at]);
        rest = &rest[at + prefix.len()..];
        let (mut index, mut used) = (0_usize, 0);
        for c in rest.chars() {
            let digit = c
                .to_digit(10)
                .or_else(|| ('۰'..='۹').contains(&c).then(|| c as u32 - '۰' as u32));
            let Some(digit) = digit else { break };
            index = index.checked_mul(10)?.checked_add(digit as usize)?;
            used += c.len_utf8();
        }
        if used == 0 {
            return None;
        }
        *seen.get_mut(index)? += 1;
        out.push_str(&kept[index]);
        rest = &rest[used..];
    }
    out.push_str(rest);
    seen.iter().all(|&count| count == 1).then_some(out)
}

/// `TYPES OF PROBES` is read as unknown names; normal letters translate well.
fn calm_heading(text: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let capitals = text.chars().filter(|c| c.is_uppercase()).count();
    if letters < 8 || capitals != letters || !text.contains(' ') {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

pub fn translate(url: &str, text: &str, glossary: &Glossary) -> Result<String, String> {
    translate_with(text, glossary, |batch| request(url, batch))
}

pub(crate) fn translate_with(
    text: &str,
    glossary: &Glossary,
    mut send: impl FnMut(&[String]) -> Result<Vec<String>, String>,
) -> Result<String, String> {
    translate_prose(text, |prose| {
        let protected: Vec<_> = prose.iter().map(|text| protect(text, glossary)).collect();
        let sent: Vec<String> = protected.iter().map(|(text, _)| text.clone()).collect();
        let mut done: Vec<Option<String>> = send(&sent)?
            .iter()
            .zip(&protected)
            .map(|(text, (_, kept))| restore(text, kept))
            .collect();
        let failed: Vec<usize> = (0..done.len()).filter(|&i| done[i].is_none()).collect();
        if !failed.is_empty() {
            let plain: Vec<String> = failed.iter().map(|&i| prose[i].clone()).collect();
            for (index, text) in failed.into_iter().zip(send(&plain)?) {
                done[index] = Some(text);
            }
        }
        Ok(done.into_iter().flatten().collect())
    })
}

pub(crate) fn translate_prose(
    text: &str,
    translate: impl FnOnce(&[String]) -> Result<Vec<String>, String>,
) -> Result<String, String> {
    let parts = parts(text);
    let prose: Vec<String> = parts
        .iter()
        .filter_map(|part| match part {
            Part::Prose(text) if text.chars().any(char::is_alphabetic) => Some(calm_heading(text)),
            _ => None,
        })
        .collect();
    let mut done = if prose.is_empty() {
        Vec::new()
    } else {
        translate(&prose)?
    }
    .into_iter();
    let mut out = String::new();
    for part in &parts {
        match part {
            Part::Blank => {}
            Part::Code(line) => out.push_str(line),
            Part::Prose(text) if text.chars().any(char::is_alphabetic) => {
                out.push_str(done.next().unwrap_or_default().trim());
            }
            Part::Prose(text) => out.push_str(text),
        }
        out.push('\n');
    }
    Ok(out.trim().to_owned())
}

fn request(url: &str, batch: &[String]) -> Result<Vec<String>, String> {
    let base = url.trim().trim_end_matches('/');
    let full = format!("{base}/translate");
    let post = || {
        let body = json!({ "q": batch, "source": "en", "target": "fa", "format": "text" });
        read_json(agent(10, 300).post(&full).send_json(body))
    };
    let answer = match post() {
        Err(error) if error.refused && is_local(base) => {
            start(base)?;
            post()
        }
        other => other,
    };
    let answer = answer
        .map_err(|err: HttpError| format!("LibreTranslate at {}: {}", host(base), err.message))?;
    let texts: Vec<String> = answer["translatedText"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|text| text.as_str().map(str::to_owned))
        .collect();
    if texts.len() != batch.len() {
        return Err("LibreTranslate returned an unexpected answer.".to_owned());
    }
    Ok(texts)
}

static CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STARTED: Mutex<Option<Child>> = Mutex::new(None);

fn program() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    crate::tts::find_tool("libretranslate").or_else(|| {
        let venv = home?.join(".libretranslate-venv");
        [
            venv.join("bin/libretranslate"),
            venv.join("Scripts/libretranslate.exe"),
        ]
        .into_iter()
        .find(|path| path.is_file())
    })
}

const NO_MODEL: &str = "LibreTranslate has no Persian model yet and would download it now. To allow that, run `libretranslate --load-only en,fa` yourself once, or choose Built-in in AI Setup.";

/// Starts the installed LibreTranslate when the address is this computer.
fn start(base: &str) -> Result<(), String> {
    const ADVICE: &str =
        "LibreTranslate is not running, so start it or choose another engine in AI Setup.";
    if !matches!(host(base), "127.0.0.1" | "localhost") {
        return Err(format!("LibreTranslate is not running at {}.", host(base)));
    }
    let port = base
        .rsplit(':')
        .next()
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(5000);
    let mut slot = STARTED.lock().unwrap_or_else(|err| err.into_inner());
    if CLOSED.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("LibreTranslate was closed.".into());
    }
    let running = slot
        .as_mut()
        .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
    if !running {
        let program = program().ok_or(ADVICE)?;
        // Without its model LibreTranslate would start a large download unasked.
        if std::env::var_os("ARGOS_PACKAGES_DIR").is_none() && !crate::built_in::libre_has_model() {
            return Err(NO_MODEL.into());
        }
        let child = crate::process::command(program)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--load-only",
                "en,fa",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("Could not start LibreTranslate: {err}"))?;
        *slot = Some(child);
    }
    drop(slot);
    let deadline = Instant::now() + Duration::from_secs(90);
    let check = agent(2, 5);
    while Instant::now() < deadline {
        if check.get(&format!("{base}/languages")).call().is_ok() {
            return Ok(());
        }
        let mut slot = STARTED.lock().unwrap_or_else(|err| err.into_inner());
        if slot.is_none() {
            return Err("LibreTranslate was closed.".into());
        }
        if let Some(Ok(Some(status))) = slot.as_mut().map(Child::try_wait) {
            *slot = None;
            return Err(format!("LibreTranslate stopped while starting ({status}). Its Persian model may be missing."));
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("LibreTranslate is still starting, so try again in a minute.".to_owned())
}

/// Stops only the copy that this program started.
pub fn stop() {
    CLOSED.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut slot = STARTED.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(mut child) = slot.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "\
Octal integers are useful in different scenarios. For instance, suppose we want to
open a file using os.OpenFile. This function requires passing a permission as a
uint32.
file, err := os.OpenFile(\"foo\", os.O_RDONLY, 0644)

TYPES OF PROBES
The container is restarted.";

    #[cfg(unix)]
    #[test]
    fn closing_during_libre_startup_reaps_the_child() {
        let child = crate::process::command("sleep").arg("10").spawn().unwrap();
        *STARTED.lock().unwrap() = Some(child);
        let worker = std::thread::spawn(|| start("http://127.0.0.1:0"));
        std::thread::sleep(Duration::from_millis(100));
        stop();
        assert!(worker.join().unwrap().is_err());
        assert!(STARTED.lock().unwrap().is_none());
        CLOSED.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn reflow_preserves_structured_lines() {
        let structured = "User Space\nlowercase heading text.\n- first\n- second\n1. first\n2) second\nname  value\nalpha  beta\n$ echo hello";
        assert_eq!(reflow(structured), structured);
        assert_eq!(reflow("The first group contains all of the smaller services (including the browser);\nthe rest are utilities."), "The first group contains all of the smaller services (including the browser); the rest are utilities.");
        assert!(looks_like_code("return sum(a, b, c, d, e, f, g, h, i, j);"));
        assert_eq!(reflow("A long sentence about operating systems and their many features\ncontinues here.\n\nNext."), "A long sentence about operating systems and their many features continues here.\n\nNext.");
    }

    #[test]
    fn broken_lines_become_paragraphs_and_code_stays_exact() {
        let parts = parts(PAGE);
        assert_eq!(parts.len(), 5);
        assert!(
            matches!(&parts[0], Part::Prose(text) if text.contains("want to open a file") && text.ends_with("uint32."))
        );
        assert_eq!(
            parts[1],
            Part::Code("file, err := os.OpenFile(\"foo\", os.O_RDONLY, 0644)".into())
        );
        for prose in [
            "In this example, 0644 represents a specific Linux permission (read for all).",
            "NOTE We can also use an uppercase O character.",
            "Binary: Uses a 0b or 0B prefix",
            "Kubernetes can check a container in one of three ways:",
        ] {
            assert!(!looks_like_code(prose), "{prose}");
        }
        for code in [
            "kind: Pod",
            "  - containerPort: 8080",
            "}",
            "$ kubectl get pods",
            "if err != nil {",
        ] {
            assert!(looks_like_code(code), "{code}");
        }
    }

    #[test]
    fn code_words_and_terms_survive_translation() {
        let glossary = Glossary::parse("container = کانتینر");
        let mut sent = Vec::new();
        let output = translate_with(PAGE, &glossary, |batch| {
            sent = batch.to_vec();
            Ok(batch.to_vec())
        })
        .unwrap();
        assert!(!sent[0].contains("os.OpenFile") && !sent[0].contains("uint32"));
        assert_eq!(sent[1], "Types of probes");
        assert!(output.contains("using os.OpenFile. This"));
        assert!(output.contains("file, err := os.OpenFile(\"foo\", os.O_RDONLY, 0644)\n"));
        assert!(output.contains("The کانتینر is restarted."));
    }

    #[test]
    fn a_lost_mark_is_translated_again_without_marks() {
        let mut calls = 0;
        let output = translate_with("Open os.File now.", &Glossary::parse(""), |batch| {
            calls += 1;
            Ok(if calls == 1 {
                vec!["باز کن".into()]
            } else {
                batch.to_vec()
            })
        })
        .unwrap();
        assert_eq!((calls, output.as_str()), (2, "Open os.File now."));
        assert_eq!(
            restore("ZQ۱ و ZQ0", &["a".into(), "b".into()]).unwrap(),
            "b و a"
        );
        assert!(restore("ZQ0 ZQ0", &["a".into()]).is_none());
    }

    #[test]
    fn symbols_and_expressions_round_trip() {
        assert_eq!(
            code_words("C\u{200d}++ and i++."),
            [(0, "C\u{200d}++"), (11, "i++")]
        );
        let code = [
            "*",
            "?",
            "!",
            "&",
            "|",
            "~",
            ">",
            "<",
            "-r",
            "--all",
            "&x",
            "*r",
            "&K",
            "Cargo.toml",
            "HashMap<K, V>",
            "Vec<T>",
            "T: Borrow<T>",
            "gcd(14, 15)",
            "foo()",
            "../src/lib.rs",
        ];
        let text = code.join(", ");
        let (marked, kept) = protect(&text, &Glossary::parse("cargo = کارگو"));
        assert_eq!(kept, code);
        assert_eq!(restore(&marked, &kept).unwrap(), text);
        assert_eq!(code_words("Call read()?"), [(5, "read()")]);
        assert_eq!(
            protect("What? Use ? here.", &Glossary::default()).0,
            "What? Use ZQ0 here."
        );
        let prose = "What? A well-known read/write rule (see below) - yes!";
        assert!(code_words(prose).is_empty());
    }

    #[test]
    fn ordinary_words_are_left_for_translation() {
        for word in [
            "uint32",
            "0o644",
            "JVM",
            "CrashLoopBackOff",
            "os.OpenFile",
            "my_var",
            "--watch",
            "/etc/hosts",
        ] {
            assert!(is_code_word(word), "{word}");
        }
        for word in [
            "Kubernetes",
            "read",
            "10th",
            "1980s",
            "100",
            "well-known",
            "A",
            "and/or",
            "e.g",
            "read/write",
        ] {
            assert!(!is_code_word(word), "{word}");
        }
    }

    /// Run by hand: `LIVE_PAGE=page.txt cargo test live_page -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a running translation engine"]
    fn live_page() {
        use crate::translator::{translate_or_explain, TranslatorBackend, TranslatorConfig};
        let page = std::fs::read_to_string(std::env::var("LIVE_PAGE").unwrap()).unwrap();
        let mut cfg = TranslatorConfig::default();
        if let Ok(url) = std::env::var("LIVE_AI") {
            cfg.backend = TranslatorBackend::OpenAiCompatible;
            cfg.openai_base_url = url;
            cfg.openai_model = std::env::var("LIVE_MODEL").unwrap_or_default();
        }
        if std::env::var_os("LIVE_BUILT_IN").is_some() {
            cfg.backend = TranslatorBackend::BuiltIn;
        }
        if std::env::var_os("LIVE_MATH").is_some() {
            cfg.math_book = true;
            if let Some(entries) = crate::glossary::for_book(&cfg.glossary, "Mathematics", "") {
                cfg.glossary = entries;
            }
        }
        // LIVE_GGUF=model.gguf, and LIVE_LLAMA=llama-server when it is not installed.
        if let Ok(model) = std::env::var("LIVE_GGUF") {
            cfg.backend = TranslatorBackend::OfflineModel;
            cfg.offline_model = model;
            cfg.offline_program = std::env::var("LIVE_LLAMA").unwrap_or_default();
        }
        let started = Instant::now();
        let text = translate_or_explain(&cfg, &page, false);
        println!(
            "{:?}\n{}",
            started.elapsed(),
            text.unwrap_or_else(|err| format!("ERROR {err}"))
        );
        stop();
        crate::offline_model::stop();
    }

    #[test]
    fn pages_without_words_need_no_server() {
        let output = translate_with("57\n}", &Glossary::parse(""), |_| unreachable!()).unwrap();
        assert_eq!(output, "57\n}");
    }
}

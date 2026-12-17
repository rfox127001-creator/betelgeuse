//! A small translation model on this computer, without an AI program to set up.
//! Everything here is optional: the reader chooses a model file, and `llama-server`
//! from llama.cpp runs it only while pages are translated.
use serde_json::json;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ai_server;
use crate::glossary::Glossary;
use crate::libre::{parts, Part};

pub const PROGRAM_PAGE: &str = "https://github.com/ggml-org/llama.cpp/releases";
/// The model needs one to two gigabytes of memory, so it does not stay after the work.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Opening a model from a slow disk can take minutes.
const START_LIMIT: Duration = Duration::from_secs(180);
/// Small models lose sentences in long texts.
const MAX_CHARS: usize = 1_500;

struct Running {
    child: Child,
    program: PathBuf,
    model: PathBuf,
    base: String,
    users: usize,
    last_used: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// Never held while waiting, so closing the program is never blocked.
fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|err| err.into_inner())
}

/// The chosen program, or the installed one when none was chosen.
pub fn find_program(chosen: &str) -> Option<PathBuf> {
    match chosen.trim() {
        "" => crate::tts::find_tool("llama-server"),
        path => Some(PathBuf::from(path)).filter(|path| path.is_file()),
    }
}

/// What is still missing, in words for the reader.
pub fn check(program: &str, model: &str) -> Result<(PathBuf, PathBuf), String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("Choose a model file (.gguf) in AI Setup, or choose another engine.".into());
    }
    let model = PathBuf::from(model);
    if !model.is_file() {
        return Err(format!(
            "The model file {} is not there any more. Choose it again in AI Setup.",
            name(&model)
        ));
    }
    let program = find_program(program).ok_or(
        "The program llama-server was not found. Get llama.cpp and choose llama-server in AI Setup.",
    )?;
    Ok((program, model))
}

pub fn name(model: &Path) -> String {
    model
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

pub fn translate(
    program: &str,
    model: &str,
    text: &str,
    glossary: &Glossary,
) -> Result<String, String> {
    let (program, model) = check(program, model)?;
    // A page that holds only code or numbers does not need the model.
    let mut server = None;
    translate_with(text, glossary, |prompt| {
        if server.is_none() {
            server = Some(InUse::start(&program, &model)?);
        }
        let base = &server.as_ref().unwrap().0;
        ai_server::chat(
            base,
            "",
            "offline",
            json!([{ "role": "user", "content": prompt }]),
        )
    })
}

/// Small translation models follow one short request better than many rules.
fn prompt(text: &str, terms: &[String]) -> String {
    let request = format!(
        "Translate the following text into Persian, without additional explanation.\n\n{text}"
    );
    if terms.is_empty() {
        return request;
    }
    let terms = terms.join("\n").replace(" = ", " -> ");
    format!("Refer to the following translations:\n{terms}\n\n{request}")
}

fn translate_with(
    text: &str,
    glossary: &Glossary,
    mut ask: impl FnMut(String) -> Result<String, String>,
) -> Result<String, String> {
    let mut out = String::new();
    for part in parts(text) {
        match part {
            Part::Blank => {}
            Part::Code(line) => out.push_str(&line),
            Part::Prose(prose) if prose.chars().any(char::is_alphabetic) => {
                for (index, piece) in crate::translator::chapter_chunks(&prose, MAX_CHARS)
                    .into_iter()
                    .enumerate()
                {
                    let answer = ask(prompt(piece, &glossary.lines_for(piece)))?;
                    if answer.chars().count() > piece.chars().count() * 4 + 200 {
                        return Err("This model repeats itself instead of translating. Choose a translation model.".into());
                    }
                    if index > 0 {
                        out.push(' ');
                    }
                    out.push_str(answer.trim());
                }
            }
            Part::Prose(other) => out.push_str(&other),
        }
        out.push('\n');
    }
    Ok(out.trim().to_owned())
}

/// Keeps the server open while a page is translated.
struct InUse(String);

impl InUse {
    fn start(program: &Path, model: &Path) -> Result<Self, String> {
        let base = {
            let mut slot = running();
            let usable = slot.as_mut().is_some_and(|server| {
                server.program == program
                    && server.model == model
                    && matches!(server.child.try_wait(), Ok(None))
            });
            if !usable {
                // Closes the server of another model first, so that both never fill the memory.
                *slot = None;
                *slot = Some(spawn(program, model)?);
                std::thread::spawn(close_when_idle);
            }
            let server = slot.as_mut().unwrap();
            server.users += 1;
            server.base.clone()
        };
        let in_use = Self(base);
        in_use.wait_until_ready()?;
        Ok(in_use)
    }

    fn wait_until_ready(&self) -> Result<(), String> {
        let deadline = Instant::now() + START_LIMIT;
        let check = ai_server::agent(2, 5);
        while Instant::now() < deadline {
            if check.get(&format!("{}/health", self.0)).call().is_ok() {
                return Ok(());
            }
            let mut slot = running();
            match slot.as_mut().filter(|server| server.base == self.0) {
                None => return Err("The offline model was closed.".into()),
                Some(server) => {
                    if let Ok(Some(_)) = server.child.try_wait() {
                        *slot = None;
                        return Err("llama-server could not open this model. The file may be incomplete, there may be too little free memory, or the model needs a newer llama.cpp.".into());
                    }
                }
            }
            drop(slot);
            std::thread::sleep(Duration::from_millis(300));
        }
        Err("The model needs too long to open. Try a smaller one.".into())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        if let Some(server) = running().as_mut().filter(|server| server.base == self.0) {
            server.users -= 1;
            server.last_used = Instant::now();
        }
    }
}

fn spawn(program: &Path, model: &Path) -> Result<Running, String> {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .map_err(|err| format!("Could not find a free port: {err}"))?
        .port();
    // 127.0.0.1: no other computer can reach the model.
    let child = crate::process::command(program)
        .arg("-m")
        .arg(model)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .args(["-c", "4096", "-np", "1", "--jinja"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start llama-server: {err}"))?;
    Ok(Running {
        child,
        program: program.to_owned(),
        model: model.to_owned(),
        base: format!("http://127.0.0.1:{port}"),
        users: 0,
        last_used: Instant::now(),
    })
}

fn close_when_idle() {
    loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut slot = running();
        match slot.as_ref() {
            None => return,
            Some(server) if server.users == 0 && server.last_used.elapsed() > IDLE => {
                *slot = None;
                return;
            }
            Some(_) => {}
        }
    }
}

/// Stops only the copy that this program started.
pub fn stop() {
    *running() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_pieces_are_explained_and_nothing_starts() {
        let glossary = Glossary::default();
        let ask = |program: &str, model: &str| {
            translate(program, model, "Some text.", &glossary).unwrap_err()
        };
        assert!(ask("", "").contains("Choose a model file"));
        assert!(ask("", "/nowhere/small.gguf").contains("small is not there"));
        let model = tempfile::NamedTempFile::new().unwrap();
        let path = model.path().to_str().unwrap();
        assert!(ask("/nowhere/llama-server", path).contains("llama-server was not found"));
    }

    #[test]
    fn code_stays_and_each_paragraph_gets_only_its_terms() {
        let glossary = Glossary::parse("container = کانتینر\nthread = ترد");
        let mut asked = Vec::new();
        let page = "The container is restarted.\n\n$ kubectl get pods\n\n57";
        let output = translate_with(page, &glossary, |prompt| {
            asked.push(prompt);
            Ok("کانتینر دوباره شروع می‌شود.".into())
        })
        .unwrap();
        assert_eq!(
            output,
            "کانتینر دوباره شروع می‌شود.\n\n$ kubectl get pods\n\n57"
        );
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("container -> کانتینر") && !asked[0].contains("thread"));
        assert!(asked[0].ends_with("\n\nThe container is restarted."));
    }

    #[test]
    fn a_model_that_repeats_itself_is_refused() {
        let error = translate_with("Name a fruit.", &Glossary::default(), |_| {
            Ok("نارنگی ".repeat(100))
        })
        .unwrap_err();
        assert!(error.contains("repeats itself"));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_stops_at_once_gives_a_clear_message() {
        let model = tempfile::NamedTempFile::new().unwrap();
        let program = crate::tts::find_tool("false").unwrap();
        let error = translate(
            program.to_str().unwrap(),
            model.path().to_str().unwrap(),
            "Some text.",
            &Glossary::default(),
        )
        .unwrap_err();
        assert!(error.contains("could not open this model"), "{error}");
        assert!(running().is_none());
    }
}

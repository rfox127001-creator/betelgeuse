//! A small translation model on this computer, without an AI program to set up.
//! Everything here is optional: the reader chooses a model file, and `llama-server`
//! from llama.cpp runs it only while pages are translated.
use serde_json::json;
use std::collections::HashMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::ai_server;
use crate::glossary::Glossary;
use crate::libre::{parts, Part};
use crate::live::LivePage;

pub const PROGRAM_PAGE: &str = "https://github.com/ggml-org/llama.cpp/releases";
/// The model needs one to two gigabytes of memory, so it does not stay after the work.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Opening a model from a slow disk can take minutes.
const START_LIMIT: Duration = Duration::from_secs(180);
// About 300 tokens for the source, 400 for the glossary, 100 for the request and 700 for
// the Persian answer. A cut answer is an error, so unusual text cannot lose its end silently.
const CONTEXT: usize = 2048;
/// Whole paragraphs translate better than parts: the model sees what `it` stands for.
const MAX_CHARS: usize = 1_200;
const TERM_BYTES: usize = 900;
const KEPT_ANSWERS: usize = 2_000;
const REQUEST: &str = "Translate the following text into Persian. Note that you must ONLY output the translated result without any additional explanation:\n\n";

fn slots(cpus: usize) -> usize {
    match cpus {
        0..=3 => 1,
        4..=7 => 2,
        // Eight paragraphs read the model from memory together. On four cores that took
        // less time and less processor work than three.
        _ => 8,
    }
}

/// Where the model runs, and how many paragraphs it translates at once.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    device: String,
    slots: usize,
}

impl Plan {
    fn processor() -> Self {
        Self {
            device: "none".into(),
            slots: slots(cpus()),
        }
    }
}

/// Memory in MiB for one paragraph, and for the work of the model itself.
/// Measured with a 1.8B model; if another model needs more, the processor takes over.
const SLOT_MEMORY: u64 = 130;
const WORK_MEMORY: u64 = 150;

/// Chooses a separate graphics card that has room for the whole model.
/// Graphics inside the processor share its memory and were slower than the processor.
fn graphics_plan(devices: &str, model_bytes: u64) -> Option<Plan> {
    devices
        .lines()
        .filter_map(|line| {
            // `  Vulkan1: NVIDIA GeForce MX330 (2294 MiB, 2226 MiB free)`
            let (device, rest) = line.trim().split_once(": ")?;
            let (name, memory) = rest.rsplit_once(" (")?;
            let name = name.to_lowercase();
            let shared = [
                "intel",
                "radeon graphics",
                "radeon(tm) graphics",
                "llvmpipe",
            ];
            if device.contains(' ') || shared.iter().any(|part| name.contains(part)) {
                return None;
            }
            let free: u64 = memory.split_once(", ")?.1.split(' ').next()?.parse().ok()?;
            let left = free.checked_sub(model_bytes.div_ceil(1 << 20) + WORK_MEMORY)?;
            let slots = (left / SLOT_MEMORY).min(4) as usize;
            (slots > 0).then(|| {
                (
                    free,
                    Plan {
                        device: device.to_owned(),
                        slots,
                    },
                )
            })
        })
        .max_by_key(|(free, _)| *free)
        .map(|(_, plan)| plan)
}

fn choose_plan(program: &Path, model: &Path, graphics: bool) -> Plan {
    if !graphics {
        return Plan::processor();
    }
    // Asking takes a moment and only matters while no server runs.
    let output = crate::process::command(program)
        .arg("--list-devices")
        .stdin(Stdio::null())
        .output();
    let size = std::fs::metadata(model).map_or(u64::MAX, |file| file.len());
    output
        .ok()
        .and_then(|output| {
            let text = [output.stdout, output.stderr].concat();
            graphics_plan(&String::from_utf8_lossy(&text), size)
        })
        .unwrap_or_else(Plan::processor)
}

fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

struct Running {
    child: Child,
    program: PathBuf,
    model: PathBuf,
    base: String,
    users: usize,
    owner: Option<std::thread::ThreadId>,
    stopping: bool,
    last_used: Instant,
    plan: Plan,
    graphics: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static REAPER_RUNNING: AtomicBool = AtomicBool::new(false);
/// One failure is enough: later pages go straight to the processor.
static CARD_FAILED: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// Never held while waiting, so closing the program is never blocked.
fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|err| err.into_inner())
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Folders where people and other AI programs keep models and llama.cpp.
const MODEL_FOLDERS: &[&str] = &[
    "models",
    "Models",
    "Downloads",
    ".cache/huggingface/hub",
    ".lmstudio/models",
    ".cache/lm-studio/models",
    ".unsloth",
];
const PROGRAM_FOLDERS: &[&str] = &[
    ".unsloth/llama.cpp",
    "llama.cpp",
    "llama.cpp/build/bin",
    "Downloads",
    "Applications",
];

/// Collects files below a folder, without following links to folders.
/// `left` limits the work, because a home folder can be enormous.
fn files(
    folder: &Path,
    depth: usize,
    left: &mut usize,
    wanted: &dyn Fn(&str) -> bool,
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if depth > 0 {
                files(&path, depth - 1, left, wanted, out);
            }
        } else if wanted(&entry.file_name().to_string_lossy()) && path.is_file() {
            out.push(path);
        }
    }
}

/// Entries read in one place where models may be.
const SEARCH_LIMIT: usize = 5_000;

/// What the search found. A program is only offered: a file from a download folder
/// must never start without the reader's choice.
pub struct Found {
    /// Sizes and paths.
    pub models: Vec<(u64, PathBuf)>,
    pub program: Option<PathBuf>,
}

pub type Search = std::sync::Arc<OnceLock<Found>>;

/// Looks for models and `llama-server` without holding up the window.
pub fn search(ctx: &eframe::egui::Context) -> Search {
    let (search, ctx) = (Search::default(), ctx.clone());
    let result = search.clone();
    std::thread::spawn(move || {
        let home = home();
        let _ = result.set(Found {
            models: home.as_deref().map_or_else(Vec::new, find_models_in),
            program: home.as_deref().and_then(find_program_in),
        });
        ctx.request_repaint();
    });
    search
}

/// The most exact model first. Files above four gigabytes are left out,
/// because they are too slow for an ordinary computer.
fn find_models_in(home: &Path) -> Vec<(u64, PathBuf)> {
    let wanted = |name: &str| {
        let name = name.to_lowercase();
        name.starts_with("hy-mt") && name.ends_with(".gguf")
    };
    let mut found = Vec::new();
    for folder in MODEL_FOLDERS {
        let mut left = SEARCH_LIMIT;
        files(&home.join(folder), 4, &mut left, &wanted, &mut found);
    }
    let mut found: Vec<(u64, PathBuf)> = found
        .into_iter()
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.len(), path)))
        .filter(|(size, _)| *size <= 4 << 30)
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    // `models` and `Models` are one folder on Windows and macOS.
    found.dedup_by_key(|(_, path)| path.to_string_lossy().to_lowercase());
    found
}

fn find_program_in(home: &Path) -> Option<PathBuf> {
    let program = format!("llama-server{}", std::env::consts::EXE_SUFFIX);
    let mut found = Vec::new();
    for folder in PROGRAM_FOLDERS {
        let mut left = SEARCH_LIMIT;
        files(
            &home.join(folder),
            2,
            &mut left,
            &|name| name == program,
            &mut found,
        );
    }
    found.into_iter().find(|path| crate::tts::executable(path))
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
            "The model file {} is not there any more, so choose it again in AI Setup.",
            name(&model)
        ));
    }
    let program = find_program(program)
        .ok_or("The program llama-server was not found, so choose its location in AI Setup.")?;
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
    graphics: bool,
    text: &str,
    glossary: &Glossary,
    cancelled: &(dyn Fn() -> bool + Sync),
    live: Option<&LivePage>,
) -> Result<String, String> {
    let (program, model) = check(program, model)?;
    // Code-only pages never open the model. All workers share one idle lease.
    let server = OnceLock::new();
    let owner = std::thread::current().id();
    // The server queues what does not fit, so the graphics card may have fewer places.
    let workers = slots(cpus()).max(4);
    let source = model.to_string_lossy().into_owned();
    translate_parts(
        text,
        glossary,
        workers,
        cancelled,
        live,
        remembered(source, |messages| {
            let server = server
                .get_or_init(|| InUse::start(&program, &model, graphics, owner, cancelled))
                .as_ref()
                .map_err(Clone::clone)?;
            ai_server::chat(&server.0, "", "offline", messages)
        }),
    )
}

/// The same work with a translation model that runs on a server of the reader.
pub fn translate_on_server(
    text: &str,
    glossary: &Glossary,
    cancelled: &(dyn Fn() -> bool + Sync),
    live: Option<&LivePage>,
    (address, model): (&str, &str),
    ask: impl Fn(serde_json::Value) -> Result<String, String> + Sync,
) -> Result<String, String> {
    let source = format!("{address} {model}");
    translate_parts(text, glossary, 4, cancelled, live, remembered(source, ask))
}

/// `source` is the model, because another model gives another answer.
fn remembered(
    source: String,
    ask: impl Fn(serde_json::Value) -> Result<String, String> + Sync,
) -> impl Fn(String) -> Result<String, String> + Sync {
    move |prompt| {
        let key = (source.clone(), prompt);
        if let Some(answer) = answers().get(&key) {
            return Ok(answer.clone());
        }
        let answer = ask(json!([{ "role": "user", "content": key.1 }]))?;
        // A useless answer must not come back when the reader tries again.
        let piece = key.1.rsplit_once(REQUEST).map_or("", |(_, piece)| piece);
        if answer.trim().is_empty() || endless(piece, &answer) {
            return Ok(answer);
        }
        let mut answers = answers();
        if answers.len() >= KEPT_ANSWERS {
            answers.clear();
        }
        answers.insert(key, answer.clone());
        Ok(answer)
    }
}

fn endless(piece: &str, answer: &str) -> bool {
    answer.chars().count() > piece.chars().count() * 4 + 200
}

/// A test of the engine must really ask it.
pub fn forget_answers() {
    answers().clear();
}

type Answers = HashMap<(String, String), String>;

/// Turning a page stops its translation. The paragraphs that were ready are kept,
/// so coming back continues the work. This is at most a few megabytes.
fn answers() -> MutexGuard<'static, Answers> {
    static ANSWERS: OnceLock<Mutex<Answers>> = OnceLock::new();
    ANSWERS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|err| err.into_inner())
}

/// Small translation models follow one short request better than many rules.
fn prompt(text: &str, terms: &[String]) -> String {
    let mut request = String::new();
    let mut budget = TERM_BYTES;
    for line in terms {
        let Some((en, fa)) = line.split_once(" = ") else {
            continue;
        };
        let entry = format!("{en} translates to {fa}\n");
        if entry.len() > budget {
            continue;
        }
        budget -= entry.len();
        if request.is_empty() {
            request.push_str("Reference the following translations:\n");
        }
        request.push_str(&entry);
    }
    if !request.is_empty() {
        request.push('\n');
    }
    request.push_str(REQUEST);
    request.push_str(text);
    request
}

fn translate_piece(
    text: &str,
    terms: &[String],
    cancelled: &dyn Fn() -> bool,
    ask: &impl Fn(String) -> Result<String, String>,
) -> Result<String, String> {
    let request = prompt(text, terms);
    let first = ask(request.clone())?;
    let score = crate::inspect::problems(text, &first, terms);
    if score.retry() && !cancelled() {
        let hint = if score.serious > 0 {
            "Keep every sentence, number and code symbol intact."
        } else {
            "Use the exact terminology listed below."
        };
        let second = ask(format!("{hint}\n{request}"))?;
        if crate::inspect::problems(text, &second, terms) < score {
            return Ok(second);
        }
    }
    Ok(first)
}

/// Cuts a long paragraph between sentences. Only a single endless sentence is cut inside.
fn pieces(prose: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sentence in crate::built_in::sentences(prose) {
        for part in crate::translator::chapter_chunks(sentence, MAX_CHARS) {
            match out.last_mut() {
                Some(open) if open.chars().count() + part.chars().count() < MAX_CHARS => {
                    open.push(' ');
                    open.push_str(part);
                }
                _ => out.push(part.to_owned()),
            }
        }
    }
    out
}

fn translate_parts(
    text: &str,
    glossary: &Glossary,
    workers: usize,
    cancelled: &(dyn Fn() -> bool + Sync),
    live: Option<&LivePage>,
    ask: impl Fn(String) -> Result<String, String> + Sync,
) -> Result<String, String> {
    let mut out = Vec::new();
    let mut jobs = Vec::new();
    for part in parts(text) {
        match part {
            Part::Blank => {}
            Part::Prose(prose) if prose.chars().any(char::is_alphabetic) => {
                for (index, piece) in pieces(&prose).into_iter().enumerate() {
                    if index > 0 {
                        out.push(" ".to_owned());
                    }
                    jobs.push((out.len(), 0, piece));
                    out.push(String::new());
                }
            }
            Part::Code(line) | Part::Prose(line) => out.push(line),
        }
        out.push("\n".to_owned());
    }

    // Paragraphs are numbered as the window numbers them: by the pairs of line ends between them.
    // Each knows where it starts in `out` and how many of its pieces are missing.
    let mut paragraphs = vec![(0, 0)];
    let mut waiting = jobs.iter_mut().peekable();
    let mut ends = 0;
    for (index, text) in out.iter().enumerate() {
        if text == "\n" {
            ends += 1;
            if ends == 2 {
                paragraphs.push((index + 1, 0));
                ends = 0;
            }
            continue;
        }
        ends = 0;
        if let Some(job) = waiting.next_if(|job| job.0 == index) {
            job.1 = paragraphs.len() - 1;
            paragraphs[job.1].1 += 1;
        }
    }

    if let Some(live) = live {
        live.set_total(paragraphs.len());
    }

    // Take work in order, but only lock the queue to claim a piece or save its answer.
    let count = workers.min(jobs.len());
    let queue = Mutex::new((jobs, &mut out, None, paragraphs));
    std::thread::scope(|scope| {
        for _ in 0..count {
            scope.spawn(|| loop {
                let (index, paragraph, piece) = {
                    let mut state = queue.lock().unwrap();
                    if cancelled() || state.2.is_some() { return; }
                    if state.0.is_empty() { return; }
                    let next = live.map_or(0, |live| live.next(state.0.iter().map(|job| job.1)));
                    state.0.remove(next)
                };
                let result = translate_piece(&piece, &glossary.lines_for(&piece), cancelled, &ask);
                let mut state = queue.lock().unwrap();
                let error = match result {
                    Ok(answer) if !endless(&piece, &answer) => {
                        // One paragraph stays one line, so blank lines keep separating paragraphs.
                        let line = answer.split_whitespace().collect::<Vec<_>>().join(" ");
                        // The original says more than an empty place, and keeps the others in order.
                        state.1[index] = if line.is_empty() { piece } else { line };
                        let state = &mut *state;
                        state.3[paragraph].1 -= 1;
                        if let (Some(live), (start, 0)) = (live, state.3[paragraph]) {
                            let end = state.3.get(paragraph + 1).map_or(state.1.len(), |next| next.0);
                            let text = state.1[start..end].concat();
                            live.ready(paragraph, &crate::translator::polish_persian_output(&text));
                        }
                        continue;
                    }
                    Ok(_) => "This model repeats itself instead of translating. Choose a translation model.".into(),
                    Err(error) => error,
                };
                state.2.get_or_insert(error);
                return;
            });
        }
    });
    if let Some(error) = queue.into_inner().unwrap().2 {
        return Err(error);
    }
    if cancelled() {
        return Ok(String::new());
    }
    Ok(out.concat().trim().to_owned())
}

/// Keeps the server open while a page is translated.
struct InUse(String);

impl InUse {
    fn start(
        program: &Path,
        model: &Path,
        graphics: bool,
        owner: std::thread::ThreadId,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let first = Self::start_once(program, model, graphics, owner, cancelled)?;
        let on_card = running().as_ref().is_some_and(|server| {
            server.base == first.0 && server.plan.device != Plan::processor().device
        });
        match first.wait_until_ready() {
            Ok(()) => Ok(first),
            // The card may be too full or its driver too old. The processor always works.
            Err(_) if on_card && !cancelled() && !CLOSED.load(Ordering::Relaxed) => {
                drop(first);
                CARD_FAILED.store(true, Ordering::Relaxed);
                let second = Self::start_once(program, model, graphics, owner, cancelled)?;
                second.wait_until_ready()?;
                Ok(second)
            }
            Err(error) => Err(error),
        }
    }

    fn start_once(
        program: &Path,
        model: &Path,
        graphics: bool,
        owner: std::thread::ThreadId,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let base = {
            let mut slot = running();
            if CLOSED.load(Ordering::Relaxed) || cancelled() {
                return Err("The offline model was closed.".into());
            }
            let usable = slot.as_mut().is_some_and(|server| {
                !server.stopping
                    && server.program == program
                    && server.model == model
                    && server.graphics == graphics
                    && matches!(server.child.try_wait(), Ok(None))
            });
            if !usable {
                // Closes the server of another model first, so that both never fill the memory.
                *slot = None;
                *slot = Some(spawn(program, model, graphics)?);
                if !REAPER_RUNNING.swap(true, Ordering::Relaxed) {
                    std::thread::spawn(close_when_idle);
                }
            }
            let server = slot.as_mut().unwrap();
            // A shared server must never be killed on behalf of just one page.
            server.owner = (server.users == 0).then_some(owner);
            server.users += 1;
            server.base.clone()
        };
        Ok(Self(base))
    }

    fn wait_until_ready(&self) -> Result<(), String> {
        let deadline = Instant::now() + START_LIMIT;
        let check = ai_server::agent(2, 5);
        while Instant::now() < deadline {
            let ready = check.get(&format!("{}/health", self.0)).call().is_ok();
            let mut slot = running();
            match slot.as_mut().filter(|server| server.base == self.0) {
                None => return Err("The offline model was closed.".into()),
                Some(server) => {
                    if let Ok(Some(_)) = server.child.try_wait() {
                        *slot = None;
                        return Err("llama-server could not open this model because the file may be incomplete, memory may be low, or llama.cpp may need updating.".into());
                    }
                }
            }
            if ready {
                return Ok(());
            }
            drop(slot);
            std::thread::sleep(Duration::from_millis(300));
        }
        let mut slot = running();
        if slot.as_ref().is_some_and(|server| server.base == self.0) {
            *slot = None;
        }
        Err("The model took too long to open.".into())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut slot = running();
        if let Some(server) = slot.as_mut().filter(|server| server.base == self.0) {
            server.users -= 1;
            server.last_used = Instant::now();
            if server.stopping || matches!(server.child.try_wait(), Ok(Some(_))) {
                *slot = None;
            }
        }
    }
}

fn spawn(program: &Path, model: &Path, graphics: bool) -> Result<Running, String> {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .map_err(|err| format!("Could not find a free port: {err}"))?
        .port();
    // 127.0.0.1: no other computer can reach the model.
    let plan = choose_plan(
        program,
        model,
        graphics && !CARD_FAILED.load(Ordering::Relaxed),
    );
    let child = crate::process::command(program)
        .arg("-m")
        .arg(model)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .args(["-dev", &plan.device, "--prio", "-1", "--jinja"])
        // The plan has already counted the memory. Left alone, the server keeps a gigabyte
        // of the card free and moves a part of the model back to the processor.
        .args(if plan.device == "none" {
            &[][..]
        } else {
            &["-ngl", "99"][..]
        })
        .args(["-t", &(cpus() / 2).max(1).to_string()])
        .args([
            "-c",
            &(CONTEXT * plan.slots).to_string(),
            "-np",
            &plan.slots.to_string(),
        ])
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
        owner: None,
        stopping: false,
        last_used: Instant::now(),
        plan,
        graphics,
    })
}

fn close_when_idle() {
    loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut slot = running();
        match slot.as_ref() {
            Some(server) if server.users > 0 || server.last_used.elapsed() <= IDLE => continue,
            _ => {
                *slot = None;
                REAPER_RUNNING.store(false, Ordering::Relaxed);
                return;
            }
        }
    }
}

/// Interrupt a pending HTTP read only for the cancelled job's own server.
pub fn cancel(owner: std::thread::ThreadId) {
    let mut slot = running();
    if let Some(server) = slot.as_mut().filter(|server| server.owner == Some(owner)) {
        // The request thread reaps the child when the socket closes.
        if server.users > 0 {
            server.stopping = true;
            let _ = server.child.kill();
        } else {
            *slot = None;
        }
    }
}

/// Stops only the copy that this program started.
pub fn stop() {
    CLOSED.store(true, Ordering::Relaxed);
    *running() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_are_cut_only_between_sentences() {
        let short = "The keys belong to the map; it needs to ensure that they don’t change.";
        assert_eq!(pieces(short), [short]);
        let long = vec![short; 40].join(" ");
        let cut = pieces(&long);
        assert!(cut.len() > 1 && cut.iter().all(|piece| piece.ends_with("change.")));
        assert_eq!(cut.join(" "), long);
        assert!(pieces(&"word ".repeat(600)).len() > 1);
    }

    #[test]
    fn a_separate_card_is_used_only_when_the_model_fits() {
        let devices = "Available devices:
  Vulkan0: Intel(R) Iris(R) Xe Graphics (TGL GT2) (14759 MiB, 6250 MiB free)
  Vulkan1: NVIDIA GeForce MX330 (2294 MiB, 2226 MiB free)";
        let plan = |mib: u64| graphics_plan(devices, mib << 20);
        let card = |slots| {
            Some(Plan {
                device: "Vulkan1".into(),
                slots,
            })
        };
        assert_eq!(plan(1407), card(4));
        assert_eq!(plan(1821), card(1));
        assert_eq!(plan(2100), None);
        assert_eq!(graphics_plan("", 1), None);
        assert_eq!(graphics_plan("Vulkan0: odd (", 1), None);
        let big = "CUDA0: NVIDIA GeForce RTX 4070 Ti (12281 MiB, 11000 MiB free)";
        assert_eq!(graphics_plan(big, 1).unwrap().device, "CUDA0");
        assert_eq!(
            graphics_plan(
                "Vulkan0: AMD Radeon Graphics (RADV) (8000 MiB, 8000 MiB free)",
                1
            ),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_card_falls_back_to_the_processor() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = SERVER_TEST.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (program, log) = (dir.path().join("server"), dir.path().join("log"));
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --list-devices ]; then echo '  Vulkan1: Card (9000 MiB, 9000 MiB free)'; else echo \"$@\" >> {}; exit 1; fi\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = program.to_str().unwrap();
        assert!(translate(
            path,
            path,
            true,
            "Hello.",
            &Glossary::default(),
            &|| false,
            None
        )
        .is_err());
        CARD_FAILED.store(false, Ordering::Relaxed);
        let log = std::fs::read_to_string(log).unwrap();
        let used: Vec<_> = log
            .lines()
            .map(|line| {
                line.split("-dev ")
                    .nth(1)
                    .unwrap()
                    .split(' ')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(used, ["Vulkan1", "none"]);
    }

    #[test]
    fn missing_pieces_are_explained_and_nothing_starts() {
        let glossary = Glossary::default();
        let ask = |program: &str, model: &str| {
            translate(
                program,
                model,
                true,
                "Some text.",
                &glossary,
                &|| false,
                None,
            )
            .unwrap_err()
        };
        assert!(ask("", "").contains("Choose a model file"));
        assert!(ask("", "/nowhere/small.gguf").contains("small is not there"));
        let model = tempfile::NamedTempFile::new().unwrap();
        let path = model.path().to_str().unwrap();
        assert!(ask("/nowhere/llama-server", path).contains("llama-server was not found"));
    }

    fn translate_with(
        text: &str,
        glossary: &Glossary,
        workers: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
        ask: impl Fn(String) -> Result<String, String> + Sync,
    ) -> Result<String, String> {
        translate_parts(text, glossary, workers, cancelled, None, ask)
    }

    #[cfg(unix)]
    #[test]
    fn models_and_the_program_are_found_where_people_keep_them() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let write = |path: &str, size: usize| {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![0; size]).unwrap();
            path
        };
        let small = write("Downloads/Hy-MT3-1.8B-Q4_0.gguf", 1);
        let exact = write(
            ".cache/huggingface/hub/models--x/snapshots/1/Hy-MT3-1.8B-Q8_0.gguf",
            2,
        );
        write("models/chat-7B.gguf", 3);
        write("Downloads/Hy-MT3-1.8B-Q8_0.gguf.part", 3);
        assert_eq!(find_models_in(home.path()), [(2, exact), (1, small)]);

        write("Downloads/llama-server", 1);
        assert_eq!(find_program_in(home.path()), None);
        let program = write("Downloads/llama-b9/bin/llama-server", 1);
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program_in(home.path()), Some(program));
    }

    #[test]
    fn paragraphs_are_shown_when_ready_and_the_open_one_is_first() {
        let shown = crate::live::Live::default();
        let live = shown.begin(crate::live::Job::Page(1), "book", 1, &Default::default());
        shown.set_reading(1, 3);
        let asked = Mutex::new(Vec::new());
        let text = "First.\n\n\n\n$ ls -la /tmp\n\nThird.\n\nFourth.";
        let glossary = Glossary::default();
        let output = translate_parts(text, &glossary, 1, &|| false, Some(&live), |request| {
            let mut asked = asked.lock().unwrap();
            assert_eq!(live.paragraphs().len(), asked.len());
            asked.push(request.rsplit("\n\n").next().unwrap().to_owned());
            Ok(["سوم", "چهارم", "اول"][asked.len() - 1].into())
        })
        .unwrap();
        assert_eq!(asked.into_inner().unwrap(), ["Third.", "Fourth.", "First."]);
        let expected = [(0, "اول"), (3, "سوم"), (4, "چهارم")];
        assert_eq!(
            live.paragraphs(),
            expected.map(|(i, t)| (i, t.to_owned())).into()
        );
        let saved: Vec<_> = output.split("\n\n").collect();
        assert_eq!((saved[0], saved[3], saved[4]), ("اول", "سوم", "چهارم"));
    }

    #[test]
    fn code_stays_and_each_paragraph_gets_only_its_terms() {
        let glossary = Glossary::parse("container = کانتینر\nthread = ترد");
        let asked = Mutex::new(Vec::new());
        let page = "The container is restarted.\n\n$ kubectl get pods\n\n57";
        let output = translate_with(page, &glossary, 3, &|| false, |prompt| {
            asked.lock().unwrap().push(prompt);
            Ok("کانتینر دوباره شروع می‌شود.".into())
        })
        .unwrap();
        assert_eq!(
            output,
            "کانتینر دوباره شروع می‌شود.\n\n$ kubectl get pods\n\n57"
        );
        let asked = asked.into_inner().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(
            asked[0].contains("container translates to کانتینر") && !asked[0].contains("thread")
        );
        assert!(asked[0].ends_with("\n\nThe container is restarted."));
    }

    #[test]
    fn official_prompt_and_budget() {
        let request = "Translate the following text into Persian. Note that you must ONLY output the translated result without any additional explanation:\n\nText";
        assert_eq!(prompt("Text", &[]), request);
        assert_eq!(prompt("Text",&["one = یک".into(),"two = دو".into()]),format!("Reference the following translations:\none translates to یک\ntwo translates to دو\n\n{request}"));
        let terms = vec!["one = یک".to_owned(); 100];
        assert!(
            prompt("Text", &terms).len()
                <= request.len() + "Reference the following translations:\n\n".len() + TERM_BYTES
        );
    }

    #[test]
    fn retry_is_local_changed_bounded_and_cancellable() {
        let calls = Mutex::new(Vec::new());
        let result = translate_with(
            "First.\n\nRead 12.",
            &Glossary::default(),
            1,
            &|| false,
            |request| {
                let mut log = calls.lock().unwrap();
                log.push(request);
                Ok(["اول", "بخوان", "۱۲ بخوان"][log.len() - 1].into())
            },
        )
        .unwrap();
        assert_eq!(result, "اول\n\n۱۲ بخوان");
        let calls = calls.into_inner().unwrap();
        assert_ne!(calls[1], calls[2]);
        assert!(calls[1..].iter().all(|r| r.ends_with("Read 12.")));
        for (cancel, expected) in [(true, 1), (false, 2)] {
            let count = std::cell::Cell::new(0);
            let result = translate_piece("Read 12.", &[], &|| cancel, &|_| {
                count.set(count.get() + 1);
                Ok(if count.get() == 1 {
                    "بخوان"
                } else {
                    "⁇"
                }
                .into())
            })
            .unwrap();
            assert_eq!(result, "بخوان");
            assert_eq!(count.get(), expected);
        }
    }

    #[test]
    fn a_finished_paragraph_is_not_asked_again() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let page = "Only this test sends this sentence.";
        let ask = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok("یک جمله.".to_owned())
        };
        let endless = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok("یک ".repeat(500))
        };
        for expected in [1, 2] {
            let server = ("test-server", "endless");
            let glossary = Glossary::default();
            let error = translate_on_server(page, &glossary, &|| false, None, server, endless);
            assert!(error.is_err() && calls.load(Ordering::Relaxed) >= expected);
        }
        calls.store(0, Ordering::Relaxed);
        for (model, expected) in [("small", 1), ("small", 1), ("large", 2)] {
            let server = ("test-server", model);
            let glossary = Glossary::default();
            let text = translate_on_server(page, &glossary, &|| false, None, server, ask).unwrap();
            assert_eq!(
                (text.as_str(), calls.load(Ordering::Relaxed)),
                ("یک جمله.", expected)
            );
        }
    }

    #[test]
    fn a_model_that_repeats_itself_is_refused() {
        let error = translate_with("Name a fruit.", &Glossary::default(), 1, &|| false, |_| {
            Ok("نارنگی ".repeat(100))
        })
        .unwrap_err();
        assert!(error.contains("repeats itself"));
    }

    #[test]
    fn parallel_answers_keep_page_order() {
        assert_eq!([1, 2, 3, 4, 7, 8].map(slots), [1, 1, 1, 2, 2, 8]);
        let barrier = std::sync::Barrier::new(2);
        let result = translate_with(
            "First.\n\nSecond.",
            &Glossary::default(),
            2,
            &|| false,
            |request| {
                barrier.wait();
                if request.ends_with("First.") {
                    std::thread::sleep(Duration::from_millis(10));
                    Ok("یک".into())
                } else {
                    Ok("دو".into())
                }
            },
        )
        .unwrap();
        assert_eq!(result, "یک\n\nدو");
    }

    #[test]
    fn workers_stop_on_error_or_cancellation() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let page = "First.\n\nSecond.\n\nThird.";
        let calls = AtomicUsize::new(0);
        let result = translate_with(page, &Glossary::default(), 2, &|| false, |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Err("failed".into())
        });
        assert_eq!(result.unwrap_err(), "failed");
        assert!(calls.load(Ordering::Relaxed) <= 2);
        assert_eq!(
            translate_with(page, &Glossary::default(), 2, &|| true, |_| unreachable!()).unwrap(),
            ""
        );
    }

    #[cfg(unix)]
    static SERVER_TEST: Mutex<()> = Mutex::new(());

    #[cfg(unix)]
    #[test]
    fn cancelling_a_slow_start_closes_only_its_own_server() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = SERVER_TEST.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("slow");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 10\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let worker = std::thread::spawn(move || {
            translate(
                program.to_str().unwrap(),
                program.to_str().unwrap(),
                false,
                "Hello.",
                &Glossary::default(),
                &|| false,
                None,
            )
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while running().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        cancel(std::thread::current().id());
        assert!(running().is_some());
        cancel(worker.thread().id());
        assert!(worker.join().unwrap().is_err());
        assert!(running().is_none());
        assert!(Instant::now() < deadline);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_stops_at_once_gives_a_clear_message() {
        let _guard = SERVER_TEST.lock().unwrap();
        let model = tempfile::NamedTempFile::new().unwrap();
        let program = crate::tts::find_tool("false").unwrap();
        let error = translate(
            program.to_str().unwrap(),
            model.path().to_str().unwrap(),
            true,
            "Some text.",
            &Glossary::default(),
            &|| false,
            None,
        )
        .unwrap_err();
        assert!(error.contains("could not open this model"), "{error}");
        assert!(running().is_none());
    }
}

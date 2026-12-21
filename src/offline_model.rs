//! A small translation model on this computer, without an AI program to set up.
//! Everything here is optional: the reader chooses a model file, and `llama-server`
//! from llama.cpp runs it only while pages are translated.
use serde_json::json;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::ai_server;
use crate::glossary::Glossary;
use crate::libre::{parts, Part};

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
) -> Result<String, String> {
    let (program, model) = check(program, model)?;
    // Code-only pages never open the model. All workers share one idle lease.
    let server = OnceLock::new();
    let owner = std::thread::current().id();
    // The server queues what does not fit, so the graphics card may have fewer places.
    translate_with(text, glossary, slots(cpus()).max(4), cancelled, |prompt| {
        let server = server
            .get_or_init(|| InUse::start(&program, &model, graphics, owner, cancelled))
            .as_ref()
            .map_err(Clone::clone)?;
        ai_server::chat(
            &server.0,
            "",
            "offline",
            json!([{ "role": "user", "content": prompt }]),
        )
    })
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
    request.push_str("Translate the following text into Persian. Note that you must ONLY output the translated result without any additional explanation:\n\n");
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

fn translate_with(
    text: &str,
    glossary: &Glossary,
    workers: usize,
    cancelled: &(dyn Fn() -> bool + Sync),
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
                    jobs.push((out.len(), piece));
                    out.push(String::new());
                }
            }
            Part::Code(line) | Part::Prose(line) => out.push(line),
        }
        out.push("\n".to_owned());
    }

    // Take work in order, but only lock the queue to claim a piece or save its answer.
    let count = workers.min(jobs.len());
    let queue = Mutex::new((jobs.into_iter(), &mut out, None));
    std::thread::scope(|scope| {
        for _ in 0..count {
            scope.spawn(|| loop {
                let (index, piece) = {
                    let mut state = queue.lock().unwrap();
                    if cancelled() || state.2.is_some() { return; }
                    let Some(job) = state.0.next() else { return };
                    job
                };
                let result = translate_piece(&piece, &glossary.lines_for(&piece), cancelled, &ask);
                let mut state = queue.lock().unwrap();
                let error = match result {
                    Ok(answer) if answer.chars().count() <= piece.chars().count() * 4 + 200 => {
                        // One paragraph stays one line, so blank lines keep separating paragraphs.
                        state.1[index] = answer.split_whitespace().collect::<Vec<_>>().join(" ");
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
        assert!(translate(path, path, true, "Hello.", &Glossary::default(), &|| false).is_err());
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
            translate(program, model, true, "Some text.", &glossary, &|| false).unwrap_err()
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
        )
        .unwrap_err();
        assert!(error.contains("could not open this model"), "{error}");
        assert!(running().is_none());
    }
}

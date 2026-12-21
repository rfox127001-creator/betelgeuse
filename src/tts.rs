use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::piper::Playlist;

pub const INSTALL_HINT: &str = "Install espeak-ng or speech-dispatcher for Read Aloud";

#[cfg(unix)]
pub fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn executable(path: &Path) -> bool {
    path.is_file()
}

pub fn find_tool(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
            .find(|candidate| executable(candidate))
    })
}

#[derive(Clone)]
enum Voice {
    Espeak(PathBuf),
    Dispatcher(PathBuf),
    /// The speech built into Windows, reached through PowerShell.
    Windows(PathBuf),
}

fn select_voice(tool: impl Fn(&str) -> Option<PathBuf>) -> Option<Voice> {
    tool("espeak-ng")
        .map(Voice::Espeak)
        .or_else(|| tool("spd-say").map(Voice::Dispatcher))
        .or_else(|| {
            cfg!(windows)
                .then(|| tool("powershell").map(Voice::Windows))
                .flatten()
        })
}

fn clean_text(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Leaves out what is tiring to hear: code lines, page numbers and English in parentheses
/// that repeats the Persian word before it.
fn spoken_text(text: &str) -> String {
    let persian = text.chars().any(crate::persian_bidi::is_persian_arabic);
    let mut out = String::new();
    for line in text.lines() {
        if !line.chars().any(char::is_alphabetic) || crate::libre::looks_like_code(line) {
            continue;
        }
        let mut rest = line;
        while let Some((before, after)) = rest.split_once('(') {
            let Some((inside, next)) = after.split_once(')') else {
                break;
            };
            let repeats = persian && inside.is_ascii() && inside.chars().any(char::is_alphabetic);
            out.push_str(if repeats {
                before.trim_end()
            } else {
                &rest[..before.len() + inside.len() + 2]
            });
            rest = next;
        }
        out.push_str(rest);
        out.push('\n');
    }
    out.retain(|c| !matches!(c, '`' | '*' | '#' | '•' | '\u{f0a1}' | '\u{f0a7}'));
    out
}

fn dispatcher_command(program: &Path) -> Command {
    let mut command = crate::process::command(program);
    command.args([
        "--application-name",
        "betelgeuse",
        "--connection-name",
        "read-aloud",
    ]);
    command
}

fn speech_command(voice: &Voice, speed: f32, persian: bool, text: &str) -> Command {
    let speed = if speed.is_finite() {
        speed.clamp(0.8, 1.5)
    } else {
        1.0
    };
    let language = if persian { "fa" } else { "en" };
    match voice {
        Voice::Espeak(program) => {
            let mut command = crate::process::command(program);
            let rate = (175.0 * speed).round() as u32;
            command.args(["--stdin", "-v", language, "-s", &rate.to_string()]);
            command
        }
        Voice::Dispatcher(program) => {
            let mut command = dispatcher_command(program);
            let rate = ((speed - 1.0) * 100.0).round() as i32;
            command.args([
                "--wait",
                "--language",
                language,
                "--rate",
                &rate.to_string(),
                "--",
                text,
            ]);
            command
        }
        Voice::Windows(program) => {
            let mut command = crate::process::command(program);
            let rate = ((speed - 1.0) * 10.0).round() as i32;
            command.args(["-NoProfile", "-NonInteractive", "-Command"]);
            command.arg(windows_speech_script(rate, ""));
            command
        }
    }
}

/// The book text arrives on standard input, so it is never part of the script.
fn windows_speech_script(rate: i32, setup: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Speech; \
         $in=New-Object IO.StreamReader([Console]::OpenStandardInput(),[Text.Encoding]::UTF8); \
         $voice=New-Object System.Speech.Synthesis.SpeechSynthesizer; {setup} \
         $voice.Rate={rate}; $voice.Speak($in.ReadToEnd())"
    )
}

struct Speech {
    voice: Voice,
    child: Child,
    remaining: VecDeque<String>,
    speed: f32,
    persian: bool,
}

#[derive(Default)]
pub struct ReadAloud {
    speech: Option<Speech>,
    playlist: Option<Playlist>,
}

impl ReadAloud {
    pub fn is_running(&self) -> bool {
        self.speech.is_some() || self.playlist.is_some()
    }

    pub fn start(&mut self, text: &str, speed: f32) -> Result<(), String> {
        self.stop();
        let persian = text.chars().any(crate::persian_bidi::is_persian_arabic);
        if let Some(voice) = crate::piper::find(persian) {
            let mut playlist = Playlist::new(voice, &spoken_text(text), speed.clamp(0.8, 1.5));
            if !playlist.poll()? {
                return Err("This page has no text to read aloud.".to_owned());
            }
            self.playlist = Some(playlist);
            return Ok(());
        }
        let voice = select_voice(find_tool).ok_or(INSTALL_HINT)?;
        let text = clean_text(&spoken_text(text));
        if text.is_empty() {
            return Err("Select text or open a page with readable text.".to_owned());
        }
        if persian && matches!(voice, Voice::Windows(_)) {
            return Err(
                "Windows has no Persian voice. Install espeak-ng to hear Persian.".to_owned(),
            );
        }
        let mut remaining = if matches!(voice, Voice::Dispatcher(_)) {
            // Reserve space under Linux's per-argument limit and keep every chunk playable.
            crate::translator::chapter_chunks(&text, 15_000)
                .into_iter()
                .map(str::to_owned)
                .collect()
        } else {
            VecDeque::from([text])
        };
        let first = remaining.pop_front().unwrap_or_default();
        let child = spawn_speech(&voice, speed, persian, first)?;
        self.speech = Some(Speech {
            voice,
            child,
            remaining,
            speed,
            persian,
        });
        Ok(())
    }

    pub fn poll(&mut self) -> Result<(), String> {
        if let Some(playlist) = &mut self.playlist {
            if !playlist.poll()? {
                self.playlist = None;
            }
            return Ok(());
        }
        let Some(speech) = &mut self.speech else {
            return Ok(());
        };
        let status = speech
            .child
            .try_wait()
            .map_err(|err| format!("Read Aloud: {err}"))?;
        let Some(status) = status else { return Ok(()) };
        if !status.success() {
            self.speech = None;
            return Err(format!(
                "Read Aloud exited with {status}. Check the local speech and audio setup."
            ));
        }
        if let Some(next) = speech.remaining.pop_front() {
            speech.child = spawn_speech(&speech.voice, speech.speed, speech.persian, next)?;
        } else {
            self.speech = None;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        self.playlist = None;
        if let Some(mut speech) = self.speech.take() {
            let was_speaking = matches!(speech.child.try_wait(), Ok(None));
            let _ = speech.child.kill();
            let _ = speech.child.wait();
            if let Voice::Dispatcher(program) = speech.voice {
                if was_speaking {
                    // The daemon can outlive its client. Send an explicit stop as well.
                    if let Ok(mut stop) = dispatcher_command(&program)
                        .arg("--stop")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        std::thread::spawn(move || {
                            let _ = stop.wait();
                        });
                    }
                }
            }
        }
    }
}

impl Drop for ReadAloud {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_speech(voice: &Voice, speed: f32, persian: bool, text: String) -> Result<Child, String> {
    let uses_stdin = !matches!(voice, Voice::Dispatcher(_));
    let mut command = speech_command(voice, speed, persian, &text);
    let mut child = command
        .stdin(if uses_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Read Aloud: {err}"))?;
    if let Some(mut input) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = input.write_all(text.as_bytes());
            let _ = input.write_all(b"\n");
        });
    }
    Ok(child)
}

use eframe::egui;
use std::time::Duration;

/// Persian listening that continues from page to page.
pub struct Listening {
    /// The next page to read.
    page: usize,
    requested: Option<usize>,
}

impl super::SmartPdfReaderApp {
    pub(super) fn stop_read_aloud(&mut self) {
        self.listening = None;
        if self.read_aloud.is_running() {
            self.read_aloud.stop();
            if self.status_msg == "Reading aloud…" {
                self.status_msg.clear();
            }
        }
    }

    fn saved_translation(&self, page: usize) -> Option<&String> {
        let key = self.current_key_str()?;
        self.state.books.get(&key)?.translations.get(&page)
    }

    pub(super) fn listen_persian(&mut self, ctx: &egui::Context) {
        self.read_aloud.stop();
        self.listening = Some(Listening {
            page: self.tabs[self.active_tab].page,
            requested: None,
        });
        self.advance_listening(ctx);
    }

    /// Moves Persian listening one step: translate a page, wait for it, or read it.
    pub(super) fn advance_listening(&mut self, ctx: &egui::Context) {
        let Some(mut listening) = self.listening.take() else {
            return;
        };
        let count = self.tabs[self.active_tab].page_count;
        loop {
            let page = listening.page;
            if page > count {
                self.status_msg = "The book is finished.".to_owned();
                return;
            }
            if let Some(text) = self.saved_translation(page).cloned() {
                listening.page += 1;
                if spoken_text(&text).trim().is_empty() {
                    continue;
                }
                if page != self.tabs[self.active_tab].page {
                    self.change_location(page, true, true);
                }
                self.status_msg = match self.read_aloud.start(&text, self.state.tts_speed) {
                    Ok(()) => "Reading aloud…".to_owned(),
                    Err(error) => error,
                };
                if self.read_aloud.is_running() {
                    self.listening = Some(listening);
                }
                return;
            }
            if self.translation_queue.is_some() {
                self.status_msg = format!("Translating page {page} to read it aloud…");
                self.listening = Some(listening);
                return;
            }
            if listening.requested == Some(page) {
                if self.translation_failed {
                    // The reason is already in the status line.
                    return;
                }
                listening.page += 1; // An empty page has nothing to translate.
                continue;
            }
            self.request_listening_page(ctx, &mut listening, count);
        }
    }

    /// Translates the next page while this one is being read. The queue of this page can still
    /// be closing when reading starts, so this runs until the request is accepted.
    pub(super) fn prepare_next_page(&mut self, ctx: &egui::Context) {
        let Some(mut listening) = self.listening.take() else {
            return;
        };
        if listening.requested != Some(listening.page) {
            let count = self.tabs[self.active_tab].page_count;
            self.request_listening_page(ctx, &mut listening, count);
        }
        self.listening = Some(listening);
    }

    fn request_listening_page(
        &mut self,
        ctx: &egui::Context,
        listening: &mut Listening,
        count: usize,
    ) {
        let page = listening.page;
        if page <= count
            && self.translation_queue.is_none()
            && self.saved_translation(page).is_none()
        {
            listening.requested = Some(page);
            self.start_translation_queue(ctx, vec![page]);
        }
    }

    /// The one toolbar button for hearing the book in Persian.
    pub(super) fn draw_listen_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        accent: egui::Color32,
    ) {
        if self.read_aloud.is_running() || self.listening.is_some() {
            if ui
                .add(super::main_button("Stop", true, accent))
                .on_hover_text("Stop Read Aloud")
                .clicked()
            {
                self.stop_read_aloud();
            }
            return;
        }
        if let Some(progress) = &self.installing_voice {
            let label = format!("Stop download ({}%)", progress.percent());
            if ui
                .add(super::main_button(&label, true, accent))
                .on_hover_text("Getting the Persian voice. You can continue later.")
                .clicked()
            {
                progress.cancel();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        if ui
            .add(super::main_button("Listen", false, accent))
            .on_hover_text(
                "Read in Persian from this page on. Pages without a translation are translated first.",
            )
            .clicked()
        {
            let voice_ready = *self
                .persian_voice
                .get_or_insert_with(|| crate::piper::find(true).is_some());
            if voice_ready || !crate::piper::can_install() {
                self.listen_persian(ctx);
            } else {
                self.ask_for_voice = true;
            }
        }
    }

    pub(super) fn draw_voice_question(&mut self, ctx: &egui::Context) {
        if !self.ask_for_voice {
            return;
        }
        egui::Window::new("Persian voice")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Listening needs a Persian voice.");
                ui.label("It is downloaded once (about 90 MB) and then works offline.");
                ui.label("You can stop it at any time and continue later.");
                ui.horizontal(|ui| {
                    if ui.button("Download").clicked() {
                        self.ask_for_voice = false;
                        let progress = std::sync::Arc::new(crate::download::Progress::default());
                        self.installing_voice = Some(progress.clone());
                        self.status_msg = "Getting the Persian voice…".to_owned();
                        let (tx, ctx) = (self.bg_tx.clone(), ctx.clone());
                        std::thread::spawn(move || {
                            let _ = tx.send(super::BgEvent::VoiceInstalled(crate::piper::install(
                                &progress,
                            )));
                            ctx.request_repaint();
                        });
                    }
                    if ui.button("Not now").clicked() {
                        self.ask_for_voice = false;
                    }
                });
            });
    }

    pub(super) fn apply_voice_install(&mut self, result: Result<(), String>) {
        self.installing_voice = None;
        self.persian_voice = None;
        self.status_msg = match result {
            Ok(()) => "The Persian voice is ready. Press Listen.".to_owned(),
            Err(error) => error,
        };
    }

    pub(super) fn draw_listen_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.read_aloud.is_running() {
            if ui.button("Stop").on_hover_text("Stop Read Aloud").clicked() {
                self.stop_read_aloud();
            }
        } else if ui
            .button("Listen to original")
            .on_hover_text("Read the selected text or this page in its own language")
            .clicked()
        {
            let tab = &self.tabs[self.active_tab];
            let text = if tab.selected_text.is_empty() {
                &tab.page_text
            } else {
                &tab.selected_text
            };
            self.status_msg = match self.read_aloud.start(text, self.state.tts_speed) {
                Ok(()) => "Reading aloud…".to_owned(),
                Err(error) => error,
            };
            ctx.request_repaint();
        }
        if ui
            .add(
                egui::DragValue::new(&mut self.state.tts_speed)
                    .range(0.8..=1.5)
                    .speed(0.02)
                    .fixed_decimals(2)
                    .suffix("x"),
            )
            .on_hover_text("Speed for the next Read Aloud playback")
            .changed()
        {
            self.save_state();
        }
    }

    pub(super) fn poll_read_aloud(&mut self, ctx: &egui::Context) {
        if let Err(error) = self.read_aloud.poll() {
            self.stop_read_aloud();
            self.status_msg = error;
        } else if self.listening.is_some() {
            if self.read_aloud.is_running() {
                self.prepare_next_page(ctx);
            } else {
                self.advance_listening(ctx);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        } else if !self.read_aloud.is_running() && self.status_msg == "Reading aloud…" {
            self.status_msg.clear();
        }
        if self.read_aloud.is_running() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[cfg(windows)]
    #[test]
    fn windows_speech_reads_standard_input() {
        let mut child = crate::process::command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(windows_speech_script(2, "$voice.SetOutputToNull();"))
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"Hello.").unwrap();
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn chooses_an_available_local_engine() {
        let tool = |name: &str| Some(PathBuf::from(name));
        assert!(matches!(select_voice(tool), Some(Voice::Espeak(_))));
        assert!(matches!(
            select_voice(|name| (name == "spd-say").then(|| name.into())),
            Some(Voice::Dispatcher(_))
        ));
        assert!(select_voice(|_| None).is_none());
    }

    #[cfg(target_os = "linux")]
    #[cfg(unix)]
    #[test]
    fn changing_pages_kills_and_reaps_the_speech_child() {
        let scratch = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::SmartPdfReaderApp::with_state(
            &ctx,
            crate::AppState::default(),
            scratch.path().join("state.json"),
        );
        app.tabs[0].page_count = 2;
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let process = PathBuf::from(format!("/proc/{}", child.id()));
        app.read_aloud.speech = Some(Speech {
            voice: Voice::Espeak("espeak-ng".into()),
            child,
            remaining: VecDeque::new(),
            speed: 1.0,
            persian: false,
        });
        assert!(process.exists());
        app.change_location(2, false, true);
        assert!(!process.exists());
        assert!(!app.read_aloud.is_running());
    }

    #[test]
    fn code_and_repeated_english_are_not_read() {
        let page = "۵۷\nنشت حافظه (`memory leak`) در Kubernetes (مهم) است.\nkind: Pod\nپایان";
        assert_eq!(
            spoken_text(page),
            "نشت حافظه در Kubernetes (مهم) است.\nپایان\n"
        );
        assert_eq!(
            spoken_text("A leak (memory) here"),
            "A leak (memory) here\n"
        );
    }

    #[test]
    fn treats_document_text_as_data_and_clamps_speech_speed() {
        let text = clean_text("--stop\nمتن\0\t\u{1b} end");
        assert_eq!(text, "--stop متن end");
        let command = speech_command(&Voice::Espeak("espeak-ng".into()), 10.0, true, &text);
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(args, ["--stdin", "-v", "fa", "-s", "263"]);
        let command = speech_command(&Voice::Dispatcher("spd-say".into()), 0.5, false, &text);
        let args = command.get_args().collect::<Vec<_>>();
        assert!(args.ends_with(&[OsStr::new("-20"), OsStr::new("--"), OsStr::new(&text)]));
    }
}

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub const INSTALL_HINT: &str = "Install espeak-ng or speech-dispatcher for Read Aloud";

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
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
    Piper {
        program: PathBuf,
        model: PathBuf,
        player: PathBuf,
    },
    Espeak(PathBuf),
    Dispatcher(PathBuf),
    /// The speech built into Windows, reached through PowerShell.
    Windows(PathBuf),
}

fn select_voice(tool: impl Fn(&str) -> Option<PathBuf>, model: Option<PathBuf>) -> Option<Voice> {
    if let (Some(program), Some(model), Some(player)) = (tool("piper"), model, tool("aplay")) {
        return Some(Voice::Piper {
            program,
            model,
            player,
        });
    }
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

fn speech_command(
    voice: &Voice,
    speed: f32,
    persian: bool,
    wav: Option<&Path>,
    text: &str,
) -> Command {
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
        Voice::Piper { program, model, .. } => {
            let mut command = crate::process::command(program);
            command
                .arg("-m")
                .arg(model)
                .arg("-f")
                .arg(wav.expect("Piper uses a private WAV file"))
                .args(["--length_scale", &format!("{:.3}", 1.0 / speed)]);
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
    wav: Option<tempfile::NamedTempFile>,
    playing_wav: bool,
    remaining: VecDeque<String>,
    speed: f32,
    persian: bool,
}

#[derive(Default)]
pub struct ReadAloud {
    speech: Option<Speech>,
}

impl ReadAloud {
    pub fn is_running(&self) -> bool {
        self.speech.is_some()
    }

    pub fn start(&mut self, text: &str, speed: f32) -> Result<(), String> {
        self.stop();
        let model = std::env::var_os("SMART_PDF_PIPER_MODEL")
            .map(PathBuf::from)
            .filter(|path| path.is_file());
        let voice = select_voice(find_tool, model).ok_or(INSTALL_HINT)?;
        let text = clean_text(text);
        if text.is_empty() {
            return Err("Select text or open a page with readable text.".to_owned());
        }
        let persian = text.chars().any(crate::persian_bidi::is_persian_arabic);
        if persian && matches!(voice, Voice::Windows(_)) {
            return Err(
                "Windows has no Persian voice. Install espeak-ng to hear Persian.".to_owned(),
            );
        }
        let wav = if matches!(voice, Voice::Piper { .. }) {
            Some(
                tempfile::Builder::new()
                    .suffix(".wav")
                    .tempfile()
                    .map_err(|err| format!("Could not prepare Piper audio: {err}"))?,
            )
        } else {
            None
        };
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
        let child = spawn_speech(
            &voice,
            speed,
            persian,
            wav.as_ref().map(|file| file.path()),
            first,
        )?;
        self.speech = Some(Speech {
            voice,
            child,
            wav,
            playing_wav: false,
            remaining,
            speed,
            persian,
        });
        Ok(())
    }

    pub fn poll(&mut self) -> Result<(), String> {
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
        if let Voice::Piper { player, .. } = &speech.voice {
            if !speech.playing_wav {
                let wav = speech.wav.as_ref().expect("Piper audio file");
                speech.child = crate::process::command(player)
                    .arg("-q")
                    .arg(wav.path())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|err| format!("Could not play Piper audio: {err}"))?;
                speech.playing_wav = true;
                return Ok(());
            }
        }
        if let Some(next) = speech.remaining.pop_front() {
            speech.child = spawn_speech(&speech.voice, speech.speed, speech.persian, None, next)?;
        } else {
            self.speech = None;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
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

fn spawn_speech(
    voice: &Voice,
    speed: f32,
    persian: bool,
    wav: Option<&Path>,
    text: String,
) -> Result<Child, String> {
    let uses_stdin = !matches!(voice, Voice::Dispatcher(_));
    let mut command = speech_command(voice, speed, persian, wav, &text);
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

impl super::SmartPdfReaderApp {
    pub(super) fn stop_read_aloud(&mut self) {
        if self.read_aloud.is_running() {
            self.read_aloud.stop();
            if self.status_msg == "Reading aloud…" {
                self.status_msg.clear();
            }
        }
    }

    pub(super) fn draw_listen_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.read_aloud.is_running() {
            if ui.button("Stop").on_hover_text("Stop Read Aloud").clicked() {
                self.stop_read_aloud();
            }
        } else if ui
            .button("Listen")
            .on_hover_text("Read selection or page aloud")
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
            self.read_aloud.stop();
            self.status_msg = error;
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
    fn chooses_a_configured_piper_or_an_available_local_engine() {
        let tool = |name: &str| Some(PathBuf::from(name));
        assert!(matches!(
            select_voice(tool, Some("voice.onnx".into())),
            Some(Voice::Piper { .. })
        ));
        assert!(matches!(select_voice(tool, None), Some(Voice::Espeak(_))));
        assert!(matches!(
            select_voice(|name| (name == "spd-say").then(|| name.into()), None),
            Some(Voice::Dispatcher(_))
        ));
        assert!(select_voice(|_| None, None).is_none());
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
            wav: None,
            playing_wav: false,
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
    fn treats_document_text_as_data_and_clamps_speech_speed() {
        let text = clean_text("--stop\nمتن\0\t\u{1b} end");
        assert_eq!(text, "--stop متن end");
        let command = speech_command(&Voice::Espeak("espeak-ng".into()), 10.0, true, None, &text);
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(args, ["--stdin", "-v", "fa", "-s", "263"]);
        let command = speech_command(
            &Voice::Dispatcher("spd-say".into()),
            0.5,
            false,
            None,
            &text,
        );
        let args = command.get_args().collect::<Vec<_>>();
        assert!(args.ends_with(&[OsStr::new("-20"), OsStr::new("--"), OsStr::new(&text)]));
    }
}

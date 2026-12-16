//! Natural local speech with Piper. The program and the Persian voice are downloaded
//! once on request, so they do not make the installer larger.
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::process::command;
use crate::tts::find_tool;

const VOICE_URL: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/main/fa/fa_IR/reza_ibrahim/medium/";
const VOICE: &str = "fa_IR-reza_ibrahim-medium.onnx";
const VOICE_SHA256: &str = "99f0c31464a2120831ca87d079e10a9a2b3e426cc1ee662d80ff9042df15cd3c";
const VOICE_CONFIG_SHA256: &str =
    "e9866c88c16245f8b8f4d0eaeaa6eab4f2e193db69a2ab4683d83fe78a30b6ca";
const PROGRAM_URL: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/";

/// Archive name and checksum for this computer.
const fn archive() -> Option<(&'static str, &'static str)> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some((
            "piper_linux_x86_64.tar.gz",
            "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
        ))
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some((
            "piper_windows_amd64.zip",
            "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
        ))
    } else {
        None
    }
}

/// What is needed to speak one language.
#[derive(Clone)]
pub struct PiperVoice {
    program: PathBuf,
    model: PathBuf,
    player: PathBuf,
}

fn data_dir() -> PathBuf {
    crate::storage::state_file_path().with_file_name("")
}

pub fn find(persian: bool) -> Option<PiperVoice> {
    let chosen = std::env::var_os("SMART_PDF_PIPER_MODEL")
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    find_in(&data_dir(), persian, chosen)
}

fn find_in(dir: &Path, persian: bool, chosen: Option<PathBuf>) -> Option<PiperVoice> {
    let own = dir
        .join("piper")
        .join(format!("piper{}", std::env::consts::EXE_SUFFIX));
    let program = if own.is_file() {
        own
    } else {
        find_tool("piper")?
    };
    let language = if persian { "fa_" } else { "en_" };
    let model = chosen.or_else(|| {
        let mut voices: Vec<PathBuf> = fs::read_dir(dir.join("voices"))
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|end| end == "onnx"))
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(language))
            })
            .collect();
        voices.sort();
        voices.into_iter().next()
    })?;
    let player = ["aplay", "pw-play", "paplay", "afplay"]
        .into_iter()
        .chain(cfg!(windows).then_some("powershell"))
        .find_map(find_tool)?;
    Some(PiperVoice {
        program,
        model,
        player,
    })
}

impl PiperVoice {
    fn synthesis(&self, speed: f32, wav: &Path) -> Command {
        let mut piper = command(&self.program);
        piper
            .arg("-m")
            .arg(&self.model)
            .arg("-f")
            .arg(wav)
            .args(["--length_scale", &format!("{:.3}", 1.0 / speed)]);
        piper
    }

    fn playback(&self, wav: &Path) -> Command {
        let mut player = command(&self.player);
        if self
            .player
            .file_stem()
            .is_some_and(|name| name.eq_ignore_ascii_case("powershell"))
        {
            // The path travels outside the script, so its characters need no quoting.
            player.env("BETELGEUSE_WAV", wav).args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$ErrorActionPreference='Stop'; (New-Object System.Media.SoundPlayer $env:BETELGEUSE_WAV).PlaySync()",
            ]);
        } else {
            player.arg(wav);
        }
        player
    }
}

/// Prepares the next part while the current one plays, so there is no pause between them.
pub struct Playlist {
    voice: PiperVoice,
    speed: f32,
    waiting: VecDeque<String>,
    making: Option<(Child, tempfile::TempPath)>,
    ready: Option<tempfile::TempPath>,
    playing: Option<(Child, tempfile::TempPath)>,
}

impl Playlist {
    pub fn new(voice: PiperVoice, text: &str, speed: f32) -> Self {
        Self {
            voice,
            speed,
            waiting: portions(text).into(),
            making: None,
            ready: None,
            playing: None,
        }
    }

    /// Returns false after the last part was played.
    pub fn poll(&mut self) -> Result<bool, String> {
        if finished(&mut self.making, "Piper")? {
            self.ready = self.making.take().map(|(_, wav)| wav);
        }
        if finished(&mut self.playing, "The audio player")? {
            self.playing = None;
        }
        if self.playing.is_none() {
            if let Some(wav) = self.ready.take() {
                let child = quiet(&mut self.voice.playback(&wav), Stdio::null())
                    .map_err(|err| format!("Could not play the audio: {err}"))?;
                self.playing = Some((child, wav));
            }
        }
        if self.making.is_none() && self.ready.is_none() {
            if let Some(text) = self.waiting.pop_front() {
                self.making = Some(make(&self.voice, self.speed, text)?);
            }
        }
        Ok(self.making.is_some() || self.ready.is_some() || self.playing.is_some())
    }
}

impl Drop for Playlist {
    fn drop(&mut self) {
        for (child, _) in [&mut self.making, &mut self.playing].into_iter().flatten() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn quiet(command: &mut Command, input: Stdio) -> std::io::Result<Child> {
    command
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn make(
    voice: &PiperVoice,
    speed: f32,
    text: String,
) -> Result<(Child, tempfile::TempPath), String> {
    let wav = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile()
        .map_err(|err| format!("Could not prepare the audio: {err}"))?
        .into_temp_path();
    let mut child = quiet(&mut voice.synthesis(speed, &wav), Stdio::piped())
        .map_err(|err| format!("Could not start Piper: {err}"))?;
    if let Some(mut input) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = input.write_all(text.as_bytes());
            let _ = input.write_all(b"\n");
        });
    }
    Ok((child, wav))
}

fn finished(slot: &mut Option<(Child, tempfile::TempPath)>, name: &str) -> Result<bool, String> {
    let Some((child, _)) = slot else {
        return Ok(false);
    };
    match child.try_wait().map_err(|err| format!("{name}: {err}"))? {
        Some(status) if !status.success() => Err(format!("{name} stopped with {status}.")),
        status => Ok(status.is_some()),
    }
}

/// Whole sentences, about 20 seconds of speech each, on one line for Piper.
fn portions(text: &str) -> Vec<String> {
    const ENOUGH: usize = 280;
    let mut out = Vec::new();
    let mut part = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        part.push(if c == '\n' { ' ' } else { c });
        let sentence = matches!(c, '.' | '؟' | '?' | '!' | '؛')
            && chars.peek().is_none_or(|next| next.is_whitespace());
        let length = part.chars().count();
        if (length >= ENOUGH && (sentence || c == '\n')) || (length >= 4 * ENOUGH && c == ' ') {
            out.push(std::mem::take(&mut part));
        }
    }
    out.push(part);
    out.into_iter()
        .map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|part| part.chars().any(char::is_alphanumeric))
        .collect()
}

pub fn can_install() -> bool {
    archive().is_some()
}

/// Downloads Piper and the Persian voice into the program's own data folder.
pub fn install() -> Result<(), String> {
    install_in(&data_dir())
}

fn install_in(dir: &Path) -> Result<(), String> {
    let (archive, checksum) = archive().ok_or("Install Piper yourself on this system.")?;
    let failed = |err: std::io::Error| format!("Could not save the voice: {err}");
    fs::create_dir_all(dir).map_err(failed)?;
    let work = tempfile::Builder::new()
        .prefix("voice-")
        .tempdir_in(dir)
        .map_err(failed)?;
    if !dir
        .join("piper")
        .join(format!("piper{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        let packed = work.path().join(archive);
        download(&format!("{PROGRAM_URL}{archive}"), checksum, &packed)?;
        // Windows 10 and later include `tar`, which also opens ZIP files.
        let tar = if cfg!(windows) {
            std::env::var_os("SystemRoot").map_or("tar".into(), |root| {
                PathBuf::from(root).join("System32/tar.exe")
            })
        } else {
            PathBuf::from("tar")
        };
        let status = command(tar)
            .arg("-xf")
            .arg(&packed)
            .arg("-C")
            .arg(work.path())
            .status()
            .map_err(failed)?;
        if !status.success() {
            return Err("Could not unpack Piper.".to_owned());
        }
        fs::rename(work.path().join("piper"), dir.join("piper")).map_err(failed)?;
    }
    let voices = dir.join("voices");
    fs::create_dir_all(&voices).map_err(failed)?;
    let config = format!("{VOICE}.json");
    // The model is last: its presence means that the voice is complete.
    for (name, checksum) in [
        (config.as_str(), VOICE_CONFIG_SHA256),
        (VOICE, VOICE_SHA256),
    ] {
        let file = work.path().join(name);
        download(&format!("{VOICE_URL}{name}"), checksum, &file)?;
        fs::rename(file, voices.join(name)).map_err(failed)?;
    }
    Ok(())
}

fn download(url: &str, checksum: &str, to: &Path) -> Result<(), String> {
    let failed = |err: String| format!("Could not download the voice: {err}");
    let answer = crate::ai_server::agent(20, 60)
        .get(url)
        .call()
        .map_err(|err| failed(err.to_string()))?;
    let mut input = answer.into_reader();
    let mut file = fs::File::create(to).map_err(|err| failed(err.to_string()))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let size = input
            .read(&mut buffer)
            .map_err(|err| failed(err.to_string()))?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
        file.write_all(&buffer[..size])
            .map_err(|err| failed(err.to_string()))?;
    }
    let found: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if found != checksum {
        return Err(failed("the file is damaged or was changed".to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_split_after_whole_sentences() {
        let sentence = "این یک جملهٔ نمونه برای خواندن کتاب با صدای بلند است. ";
        let parts = portions(&sentence.repeat(20));
        assert!(parts.len() > 2);
        assert!(parts
            .iter()
            .all(|part| part.ends_with('.') && !part.contains('\n')));
        assert_eq!(parts.join(" "), sentence.repeat(20).trim());
        assert_eq!(portions("version 2.5 is\nnew"), ["version 2.5 is new"]);
        assert!(portions("\n --- \n").is_empty());
    }

    #[test]
    fn a_voice_is_used_only_for_its_language() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("voices")).unwrap();
        fs::create_dir_all(dir.path().join("piper")).unwrap();
        let program = format!("piper/piper{}", std::env::consts::EXE_SUFFIX);
        fs::write(dir.path().join(program), "").unwrap();
        fs::write(dir.path().join("voices").join(VOICE), "").unwrap();
        assert!(find_in(dir.path(), false, None).is_none());
        // A computer without any audio player has no usable voice.
        if let Some(voice) = find_in(dir.path(), true, None) {
            assert!(voice.model.ends_with(VOICE));
        }
    }

    #[test]
    fn a_changed_download_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let (base, _seen) =
            crate::ai_server::tests::fake_server(vec![(200, "abc".into()), (200, "abc".into())]);
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        download(&base, abc, &file).unwrap();
        assert!(download(&base, VOICE_SHA256, &file)
            .unwrap_err()
            .contains("damaged"));
    }

    #[cfg(unix)]
    #[test]
    fn parts_play_in_order_and_failures_are_reported() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let log = dir.path().join("log");
        let voice = PiperVoice {
            program: script("piper", "cat > \"$4\""),
            model: "voice.onnx".into(),
            player: script("player", &format!("cat \"$1\" >> '{}'", log.display())),
        };
        let run = |voice: PiperVoice, text: &str| {
            let mut list = Playlist::new(voice, text, 1.0);
            loop {
                match list.poll() {
                    Ok(true) => std::thread::sleep(std::time::Duration::from_millis(5)),
                    other => break other,
                }
            }
        };
        let text = "One sentence that is long enough to count. ".repeat(20);
        assert_eq!(run(voice.clone(), &text), Ok(false));
        let played = fs::read_to_string(&log).unwrap().replace('\n', " ");
        assert_eq!(played.trim(), text.trim());
        let broken = PiperVoice {
            program: script("broken", "cat > /dev/null; exit 3"),
            ..voice
        };
        assert!(run(broken, "Hello.").unwrap_err().contains("Piper"));
    }

    /// Runs in the release workflow on Linux and Windows.
    #[test]
    #[ignore = "downloads about 90 MB"]
    fn installs_the_persian_voice_and_speaks() {
        let dir = tempfile::tempdir().unwrap();
        install_in(dir.path()).unwrap();
        let voice = PiperVoice {
            program: dir
                .path()
                .join("piper")
                .join(format!("piper{}", std::env::consts::EXE_SUFFIX)),
            model: dir.path().join("voices").join(VOICE),
            player: PathBuf::new(),
        };
        let (mut child, wav) = make(&voice, 1.0, "سلام، این یک آزمایش است.".to_owned()).unwrap();
        assert!(child.wait().unwrap().success());
        assert!(fs::metadata(&wav).unwrap().len() > 40_000);
    }
}

//! Gets the English-Persian model of the built-in translator: from the internet once,
//! or from a file on a memory stick for a computer without internet.
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::download::{fetch, Progress, MAX_FILE};

const URL: &str = "https://argos-net.com/v1/translate-en_fa-1_5.argosmodel";
const SHA256: &str = "9960466e7c3ea1732ef8a2260e8f25581498e9b4c3319b442ee1ea8ba0264466";
pub const SIZE: u64 = 124_013_736;
/// What the translator reads, and the credits of the people who made the model.
const NEEDED: [&str; 3] = [
    "model/shared_vocabulary.txt",
    "sentencepiece.model",
    "model/model.bin",
];
const CREDITS: &str = "README.md";

/// The folder in Betelgeuse's own data, where the built-in translator looks first.
pub fn folder() -> PathBuf {
    crate::storage::state_file_path().with_file_name("translation")
}

pub fn install(progress: &Progress) -> Result<(), String> {
    install_from(URL, SHA256, &folder(), progress)
}

fn install_from(url: &str, sha: &str, folder: &Path, progress: &Progress) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(save_error)?;
    let part = folder.join("en_fa.part");
    fetch(url, sha, &part, progress)?;
    unpack(&part, folder)?;
    let _ = fs::remove_file(&part);
    Ok(())
}

/// Installs a package the reader already has. The `.argosmodel` file is a ZIP file.
pub fn install_file(file: &Path) -> Result<(), String> {
    unpack(file, &folder())
}

fn save_error(err: std::io::Error) -> String {
    format!("Could not save the model: {err}")
}

fn unpack(package: &Path, folder: &Path) -> Result<(), String> {
    let wrong = |_| "This file is not a complete English-Persian model package.".to_owned();
    let file = fs::File::open(package).map_err(|err| format!("Could not open the file: {err}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(wrong)?;
    let mut about = String::new();
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    let find = |name: &str| {
        names
            .iter()
            .find(|entry| entry.split_once('/').is_some_and(|(_, rest)| rest == name))
    };
    if let Some(entry) = find("metadata.json") {
        let entry = zip.by_name(entry).map_err(wrong)?;
        let _ = entry.take(100_000).read_to_string(&mut about);
    }
    let about: serde_json::Value = serde_json::from_str(&about).unwrap_or_default();
    if about["from_code"] != "en" || about["to_code"] != "fa" {
        return Err("This file is not an English-Persian model package.".into());
    }
    fs::create_dir_all(folder).map_err(save_error)?;
    let work = tempfile::Builder::new()
        .prefix("model-")
        .tempdir_in(folder)
        .map_err(save_error)?;
    let new = work.path().join("en_fa");
    fs::create_dir_all(new.join("model")).map_err(save_error)?;
    for name in NEEDED.into_iter().chain([CREDITS]) {
        let Some(entry) = find(name) else {
            if name == CREDITS {
                continue;
            }
            return Err("This model package is incomplete.".into());
        };
        let mut entry = zip.by_name(entry).map_err(wrong)?.take(MAX_FILE);
        let mut out = fs::File::create(new.join(name)).map_err(save_error)?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("Could not unpack the model: {err}"))?;
    }
    let place = folder.join("en_fa");
    if place.exists() {
        fs::rename(&place, work.path().join("old")).map_err(save_error)?;
    }
    fs::rename(&new, &place).map_err(save_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{checksum, tests::weak_server};
    use std::io::Write;

    fn package(to: &str, names: &[&str]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("package/metadata.json", options).unwrap();
        write!(zip, r#"{{"from_code":"en","to_code":"{to}"}}"#).unwrap();
        for name in names {
            zip.start_file(format!("package/{name}"), options).unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_lost_connection_is_continued_and_the_model_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let names = [NEEDED[0], NEEDED[1], NEEDED[2], CREDITS];
        let body = package("fa", &names);
        let copy = dir.path().join("copy");
        fs::write(&copy, &body).unwrap();
        let sha = checksum(&copy).unwrap();
        let folder = dir.path().join("translation");
        let url = weak_server(body.clone(), 50);
        install_from(&url, &sha, &folder, &Progress::default()).unwrap();
        for name in names {
            assert_eq!(
                fs::read_to_string(folder.join("en_fa").join(name)).unwrap(),
                name
            );
        }
        // Installing again replaces the files and leaves nothing else behind.
        install_from(&weak_server(body, 50), &sha, &folder, &Progress::default()).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn other_files_are_refused_and_keep_the_installed_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let folder = dir.path().join("translation");
        fs::create_dir_all(folder.join("en_fa")).unwrap();
        for bytes in [
            b"no zip".to_vec(),
            package("de", &NEEDED),
            package("fa", &NEEDED[..2]),
        ] {
            fs::write(&file, bytes).unwrap();
            assert!(unpack(&file, &folder).is_err());
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        }
    }

    /// Runs in the workflows on every system: the real download and a real translation.
    #[cfg(feature = "built-in-translator")]
    #[test]
    #[ignore = "downloads about 124 MB"]
    fn downloads_the_model_and_translates() {
        if crate::built_in::find_model().is_none() {
            match std::env::var_os("MODEL_PACKAGE") {
                Some(file) => install_file(Path::new(&file)).unwrap(),
                None => install(&Progress::default()).unwrap(),
            }
        }
        let text =
            crate::built_in::translate("The book is on the table.", &Default::default(), None);
        assert!(text.unwrap().contains("کتاب"));
    }
}

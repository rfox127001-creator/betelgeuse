use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use crate::eye_care::{AutoSchedule, EyeTone, Sharpness};
use crate::notebook::{self, Notebook};
use crate::translator::TranslatorConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HighlightColor {
    #[default]
    Yellow,
    Green,
    Cyan,
    Rose,
}

impl HighlightColor {
    pub const ALL: [HighlightColor; 4] = [
        HighlightColor::Yellow,
        HighlightColor::Green,
        HighlightColor::Cyan,
        HighlightColor::Rose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Yellow => "Core idea",
            Self::Green => "Formula / rule",
            Self::Cyan => "Re-read",
            Self::Rose => "Question / hard",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordSpan {
    pub start_idx: usize,
    pub end_idx: usize,
}

impl WordSpan {
    pub fn new(first: usize, last: usize) -> Self {
        Self {
            start_idx: first.min(last),
            end_idx: first.max(last),
        }
    }

    pub fn get<T>(self, words: &[T]) -> Option<&[T]> {
        words.get(self.start_idx..=self.end_idx)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookNote {
    pub page: usize,
    pub quote: String,
    pub note: String,
    pub color: HighlightColor,
    #[serde(default)]
    pub span: Option<WordSpan>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BookState {
    pub last_page: usize,
    pub furthest_page: usize,
    pub page_count: usize,
    pub title: String,
    pub reading_seconds: u64,
    pub pace_seconds: u64,
    pub pace_pages: u64,
    pub epub_scroll: f32,
    pub epub_words_read: usize,
    pub epub_word_count: usize,
    pub bookmarks: Vec<usize>,
    pub notes: Vec<BookNote>,
    pub notebook: Notebook,
    pub translations: HashMap<usize, String>,
    /// Engine that wrote each translation; missing for pages saved by older versions.
    pub translated_by: HashMap<usize, String>,
    pub ocr_pages: HashMap<usize, String>,
    pub zoom_percent: Option<u32>,
    pub fit_width: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn default_contrast() -> i8 {
    0
}

fn default_ink_weight() -> u8 {
    100
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct VocabEntry {
    pub term: String,
    pub meaning_fa: String,
    pub context_sentence: String,
    pub book_title: String,
    pub page: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    #[serde(default)]
    pub eye_tone: EyeTone,
    pub brightness_pct: u8,
    #[serde(default)]
    pub warmth_pct: u8,
    #[serde(default)]
    pub dimmer_pct: u8,
    #[serde(default = "default_contrast")]
    pub contrast_pct: i8,
    #[serde(default = "default_ink_weight")]
    pub ink_weight_pct: u8,
    #[serde(default)]
    pub sharpness: Sharpness,
    #[serde(default = "default_true")]
    pub preserve_dark_colors: bool,
    #[serde(default)]
    pub auto_levels: bool,
    #[serde(default = "default_true")]
    pub supersample_lanczos: bool,
    #[serde(default = "default_true")]
    pub calm_colors: bool,
    #[serde(default)]
    pub auto_crop_margins: bool,
    #[serde(default)]
    pub focus_mask: bool,
    #[serde(default)]
    pub reading_ruler: bool,
    #[serde(default)]
    pub eye_rest_20_20: bool,
    #[serde(default = "default_true")]
    pub continuous_scroll: bool,
    pub two_page: bool,
    pub persian_left: bool,
    pub auto_schedule: AutoSchedule,
    pub epub_font_size: f32,
    pub epub_line_spacing: f32,
    pub persian_font_size: f32,
    pub persian_line_spacing: f32,
    pub tts_speed: f32,
    pub vocabulary: Vec<VocabEntry>,
    pub notebook_width: Option<f32>,
    #[serde(default = "default_true")]
    pub toc_open: bool,
    pub zoom_percent: u32,
    pub fit_width: bool,
    pub recent_files: Vec<String>,
    pub open_tabs: Vec<String>,
    pub active_tab_index: usize,
    pub translator: TranslatorConfig,
    pub books: HashMap<String, BookState>,
    /// What went wrong while loading, to tell the reader once.
    #[serde(skip)]
    pub load_error: Option<String>,
    /// The saved file can neither be read nor copied, so it is never overwritten.
    #[serde(skip)]
    pub keep_file: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            eye_tone: EyeTone::SepiaBook,
            brightness_pct: crate::eye_care::DEFAULT_BRIGHTNESS,
            warmth_pct: 0,
            dimmer_pct: 0,
            contrast_pct: default_contrast(),
            ink_weight_pct: default_ink_weight(),
            sharpness: Sharpness::Off,
            preserve_dark_colors: true,
            auto_levels: false,
            supersample_lanczos: true,
            calm_colors: true,
            auto_crop_margins: false,
            focus_mask: false,
            reading_ruler: false,
            eye_rest_20_20: false,
            continuous_scroll: true,
            two_page: false,
            persian_left: false,
            auto_schedule: AutoSchedule::default(),
            epub_font_size: 19.0,
            epub_line_spacing: 1.45,
            persian_font_size: 17.0,
            persian_line_spacing: 1.55,
            tts_speed: 1.0,
            vocabulary: Vec::new(),
            notebook_width: None,
            toc_open: true,
            zoom_percent: 120,
            fit_width: true,
            recent_files: Vec::new(),
            open_tabs: Vec::new(),
            active_tab_index: 0,
            translator: TranslatorConfig::default(),
            books: HashMap::new(),
            load_error: None,
            keep_file: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_preferences_and_translations_survive_new_defaults() {
        let state: AppState = serde_json::from_str(
            r#"{
            "future_option": 17, "eye_tone": "WarmSepia", "continuous_scroll": false,
            "zoom_percent": 150, "fit_width": false,
            "books": {"test.pdf": {"last_page": 2, "bookmarks": [2],
                "notes": [], "translations": {"2": "ترجمه"}}}
        }"#,
        )
        .unwrap();
        assert_eq!(state.eye_tone, EyeTone::SepiaBook);
        assert_eq!(state.brightness_pct, 100);
        assert!(!state.continuous_scroll);
        assert!(!state.two_page);
        assert_eq!(state.zoom_percent, 150);
        assert_eq!(state.books["test.pdf"].translations[&2], "ترجمه");
        assert!(!state.auto_schedule.enabled);
        assert_eq!(state.auto_schedule.day_start_hour, 7);
        assert_eq!(state.auto_schedule.night_start_hour, 19);
    }

    #[test]
    fn unreadable_state_is_kept_and_backups_have_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, "{broken").unwrap();
        let state = load_state_from(&path);
        assert!(state.books.is_empty());
        assert!(state.load_error.is_some());
        assert!(!state.keep_file);
        let kept = dir.path().join("state.unreadable.json");
        assert_eq!(fs::read_to_string(kept).unwrap(), "{broken");

        let mut state = AppState::default();
        state.translator.openai_api_key = "secret-key".into();
        let backup = dir.path().join("backup.json");
        export_study_backup(&state, &backup).unwrap();
        assert!(!fs::read_to_string(backup).unwrap().contains("secret-key"));
    }

    #[cfg(unix)]
    #[test]
    fn read_only_folder_keeps_the_last_translation() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let original = r#"{"books":{"book":{"translations":{"1":"saved"}}}}"#;
        fs::write(&path, original).unwrap();
        let mut saved = Saved {
            revision: revision(&path).unwrap(),
            ..Saved::default()
        };
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        // Privileged test runners may still be able to create files there.
        if tempfile::tempfile_in(dir.path()).is_err() {
            assert!(write_state(&path, &mut AppState::default(), &mut saved).is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), original);
        }
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn two_windows_keep_the_work_of_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let save = |state: &AppState, writer: &StateWriter| writer.save(state, Some(1));
        let (tx, rx) = mpsc::channel();
        let writer = || {
            let tx = tx.clone();
            StateWriter::new(path.clone(), move |_, result| tx.send(result).unwrap())
        };
        let (first, second) = (writer(), writer());
        let with = |page: usize| {
            let mut state = AppState::default();
            let book = state.books.entry("book".into()).or_default();
            book.translations.insert(page, format!("page {page}"));
            book.bookmarks.push(page);
            state
        };
        let (mut ours, theirs) = (with(1), with(2));
        let pages = || {
            let book = load_state_from(&path).books.remove("book").unwrap();
            let mut pages: Vec<_> = book.translations.into_keys().collect();
            pages.sort_unstable();
            (pages, book.bookmarks)
        };
        save(&ours, &first);
        rx.recv().unwrap().unwrap();
        save(&theirs, &second);
        rx.recv().unwrap().unwrap();
        assert_eq!(pages(), (vec![1, 2], vec![1, 2]));
        // A second save of the same window must not lose the other's page again.
        ours.books
            .get_mut("book")
            .unwrap()
            .translations
            .insert(3, "page 3".into());
        for _ in 0..2 {
            save(&ours, &first);
            rx.recv().unwrap().unwrap();
        }
        assert_eq!(pages(), (vec![1, 2, 3], vec![1, 2]));
        // What this window deletes stays deleted.
        ours.books.get_mut("book").unwrap().bookmarks.clear();
        save(&ours, &first);
        rx.recv().unwrap().unwrap();
        assert_eq!(pages().1, [2]);
    }

    #[test]
    fn failed_preference_saves_report_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        fs::write(&path, "x").unwrap();
        let (tx, rx) = mpsc::channel();
        let blocked = StateWriter::new(path.join("state.json"), move |_, result| {
            tx.send(result).unwrap()
        });
        blocked.save(&AppState::default(), None);
        drop(blocked);
        assert!(rx.try_recv().unwrap().is_err());
    }

    #[test]
    fn legacy_notes_and_time_keep_additive_defaults() {
        let book: BookState = serde_json::from_str(
            r#"{"last_page":4,"notes":[
            {"page":4,"quote":"a pointer","note":"Review","color":"Yellow"}]}"#,
        )
        .unwrap();
        assert_eq!(book.last_page, 4);
        assert_eq!(book.notes[0].note, "Review");
        assert_eq!(book.notes[0].span, None);
        assert_eq!(book.furthest_page, 0);
        assert_eq!(book.reading_seconds, 0);
        assert_eq!(book.epub_scroll, 0.0);
        assert_eq!(book.notebook, Notebook::default());
    }

    #[test]
    fn ocr_and_reader_preferences_round_trip_without_changing_legacy_books() {
        let mut state: AppState =
            serde_json::from_str(r#"{"books":{"scan.pdf":{"last_page":3}}}"#).unwrap();
        assert!(state.books["scan.pdf"].ocr_pages.is_empty());
        assert!(state.vocabulary.is_empty());
        assert_eq!(state.persian_font_size, 17.0);
        state
            .books
            .get_mut("scan.pdf")
            .unwrap()
            .ocr_pages
            .insert(3, "متن اسکن".into());
        let restored: AppState =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(restored.books["scan.pdf"].ocr_pages[&3], "متن اسکن");
        assert_eq!(restored.books["scan.pdf"].last_page, 3);
    }

    #[test]
    fn new_layout_and_partial_schedule_round_trip() {
        let state: AppState = serde_json::from_str(
            r#"{"two_page":true,"brightness_pct":65,"auto_schedule":{"enabled":true,"night_start_hour":21}}"#,
        )
        .unwrap();
        let restored: AppState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(restored.brightness_pct, 65);
        assert!(restored.two_page);
        assert_eq!(restored.auto_schedule, state.auto_schedule);
        assert_eq!(restored.auto_schedule.day_start_hour, 7);
        assert_eq!(restored.auto_schedule.night_start_hour, 21);
    }

    #[test]
    fn study_backup_export_and_import_round_trip() {
        let mut state = AppState {
            eye_tone: EyeTone::GruvboxDark,
            open_tabs: vec!["/books/c23.pdf".into()],
            notebook_width: Some(356.0),
            ..AppState::default()
        };
        let notebook = &mut state.books.entry("/books/c23.pdf".into()).or_default().notebook;
        notebook.earlier_offered = true;
        notebook.blocks.push(notebook::Block::new(notebook::Source::Text, "# یادداشت\nLinux ۱۴۰۳".into()));
        notebook.blocks[0].direction = notebook::Direction::Rtl;
        state.vocabulary.push(VocabEntry {
            term: "mutex".into(),
            meaning_fa: "قفل انحصاری".into(),
            context_sentence: "Use a mutex.".into(),
            book_title: "C23".into(),
            page: 12,
        });
        let path =
            std::env::temp_dir().join(format!("smart-pdf-backup-test-{}.json", std::process::id()));
        export_study_backup(&state, &path).unwrap();
        let restored = import_study_backup(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(restored.eye_tone, EyeTone::GruvboxDark);
        assert_eq!(restored.open_tabs, vec!["/books/c23.pdf"]);
        assert_eq!(restored.vocabulary.len(), 1);
        assert_eq!(restored.vocabulary[0].term, "mutex");
        assert_eq!(restored.books["/books/c23.pdf"].notebook, state.books["/books/c23.pdf"].notebook);
        assert_eq!(restored.notebook_width, Some(356.0));
    }

    #[test]
    fn concurrent_writers_preserve_notebook_additions_edits_and_removals() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut a = AppState::default();
        let blocks = &mut a.books.entry("book".into()).or_default().notebook.blocks;
        blocks.push(notebook::Block::new(notebook::Source::Text, "original".into()));
        blocks.push(notebook::Block::new(notebook::Source::Text, "remove".into()));
        StateWriter::new(path.clone(), |_, r| r.unwrap()).save(&a, Some(1));
        let mut b = load_state_from(&path);
        let (tx, rx) = mpsc::channel();
        let writer = || {
            let tx = tx.clone();
            StateWriter::new(path.clone(), move |_, result| tx.send(result).unwrap())
        };
        let (first, second) = (writer(), writer());
        let blocks = |s: &mut AppState| -> Vec<notebook::Block> {
            s.books.get_mut("book").unwrap().notebook.blocks.clone()
        };
        a.books.get_mut("book").unwrap().notebook.blocks[0].text = "ویرایش".into();
        a.books.get_mut("book").unwrap().notebook.blocks.remove(1);
        b.books.get_mut("book").unwrap().notebook.blocks[0].text = "Linux".into();
        b.books.get_mut("book").unwrap().notebook.blocks.push(notebook::Block::new(notebook::Source::Text, "new".into()));
        for (state, writer) in [(&a, &first), (&b, &second), (&a, &first), (&b, &second)] {
            writer.save(state, Some(1));
            rx.recv().unwrap().unwrap();
        }
        let mut texts: Vec<_> = blocks(&mut load_state_from(&path)).into_iter().map(|b| b.text).collect();
        texts.sort();
        assert_eq!(texts, ["Linux", "new", "ویرایش"]);
    }
}

pub fn state_file_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("betelgeuse").join("state.json")
}

pub fn load_state() -> AppState {
    let path = state_file_path();
    let first_start = !path.exists();
    let mut state = load_state_from(&path);
    if first_start && cfg!(feature = "built-in-translator") {
        // Nothing to install or start; people with saved settings keep their engine.
        state.translator.backend = crate::translator::TranslatorBackend::BuiltIn;
    }
    state
}

fn load_state_from(path: &Path) -> AppState {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return AppState::default(),
        Err(_) => {
            return AppState {
                load_error: Some(
                    "The saved data cannot be read, so changes are not saved to protect it.".into(),
                ),
                keep_file: true,
                ..AppState::default()
            }
        }
    };
    serde_json::from_slice(&raw).unwrap_or_else(|_| {
        // The next save replaces the file, so the damaged one is kept under a free name.
        let copy = (0..100)
            .map(|n| match n {
                0 => path.with_extension("unreadable.json"),
                n => path.with_extension(format!("unreadable-{n}.json")),
            })
            .find(|copy| !copy.exists())
            .filter(|copy| fs::copy(path, copy).is_ok());
        AppState {
            keep_file: copy.is_none(),
            load_error: Some(match copy {
                Some(copy) => format!(
                    "The saved data was damaged. Betelgeuse started fresh and kept the old file as {}.",
                    copy.file_name().unwrap_or_default().to_string_lossy()
                ),
                None => "The saved data is damaged and could not be copied, so changes are not saved to protect it.".into(),
            }),
            ..AppState::default()
        }
    })
}

/// What another window saved and this one does not have.
/// Only additions are kept, so something deleted here later stays deleted.
#[derive(Default)]
struct FromOtherWindow {
    books: HashMap<String, BookState>,
    vocabulary: Vec<VocabEntry>,
}

impl FromOtherWindow {
    fn find(ours: &AppState, mut saved: AppState) -> Self {
        for (path, book) in &mut saved.books {
            let Some(own) = ours.books.get(path) else {
                continue;
            };
            book.bookmarks.retain(|page| !own.bookmarks.contains(page));
            book.notes.retain(|note| !own.notes.contains(note));
            book.translations
                .retain(|page, _| !own.translations.contains_key(page));
            let new = &book.translations;
            book.translated_by.retain(|page, _| new.contains_key(page));
            book.ocr_pages
                .retain(|page, _| !own.ocr_pages.contains_key(page));
        }
        saved
            .vocabulary
            .retain(|entry| !ours.vocabulary.contains(entry));
        Self {
            books: saved.books,
            vocabulary: saved.vocabulary,
        }
    }

    fn add_to(&self, state: &mut AppState) {
        for (path, extra) in &self.books {
            let Some(book) = state.books.get_mut(path) else {
                state.books.insert(path.clone(), extra.clone());
                continue;
            };
            for page in &extra.bookmarks {
                if !book.bookmarks.contains(page) {
                    book.bookmarks.push(*page);
                }
            }
            book.bookmarks.sort_unstable();
            for note in &extra.notes {
                if !book.notes.contains(note) {
                    book.notes.push(note.clone());
                }
            }
            for (page, text) in &extra.translations {
                if !book.translations.contains_key(page) {
                    book.translations.insert(*page, text.clone());
                    if let Some(engine) = extra.translated_by.get(page) {
                        book.translated_by.insert(*page, engine.clone());
                    }
                }
            }
            for (page, text) in &extra.ocr_pages {
                book.ocr_pages.entry(*page).or_insert_with(|| text.clone());
            }
            book.furthest_page = book.furthest_page.max(extra.furthest_page);
            book.reading_seconds = book.reading_seconds.max(extra.reading_seconds);
        }
        for entry in &self.vocabulary {
            if !state.vocabulary.contains(entry) {
                state.vocabulary.push(entry.clone());
            }
        }
    }
}

#[derive(Default)]
struct Saved {
    revision: Option<Revision>,
    other: FromOtherWindow,
    local_notebooks: HashMap<String, Notebook>,
    disk_notebooks: HashMap<String, Notebook>,
}

fn notebooks(state: &AppState) -> HashMap<String, Notebook> {
    state.books.iter().filter(|(_, b)| b.notebook != Notebook::default())
        .map(|(key, b)| (key.clone(), b.notebook.clone())).collect()
}

// Atomic replacement changes the inode even when two writes share a timestamp.
#[derive(PartialEq)]
struct Revision {
    modified: std::time::SystemTime,
    size: u64,
    #[cfg(unix)]
    inode: u64,
}

fn revision(path: &Path) -> io::Result<Option<Revision>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(Revision {
            modified: meta.modified()?,
            size: meta.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&meta),
        })),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

struct SaveRequest {
    state: AppState,
    queue_page: Option<usize>,
}

pub struct StateWriter {
    sender: Option<mpsc::Sender<SaveRequest>>,
    worker: Option<JoinHandle<()>>,
}

impl StateWriter {
    pub fn new(
        path: PathBuf,
        page_saved: impl Fn(Option<usize>, io::Result<()>) + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::channel::<SaveRequest>();
        let mut saved = revision(&path).map(|revision| {
            let disk = if revision.is_some() {
                fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok())
                    .map_or_else(HashMap::new, |state| notebooks(&state))
            } else { HashMap::new() };
            Saved { revision, local_notebooks: disk.clone(), disk_notebooks: disk,
                ..Saved::default() }
        });
        let worker = thread::spawn(move || {
            let mut next = receiver.recv().ok();
            while let Some(mut request) = next.take() {
                // Coalesce consecutive preference saves while preserving every queue checkpoint.
                if request.queue_page.is_none() {
                    while let Ok(newer) = receiver.try_recv() {
                        if newer.queue_page.is_some() {
                            next = Some(newer);
                            break;
                        }
                        request = newer;
                    }
                }
                let result = match &mut saved {
                    Ok(saved) => write_state(&path, &mut request.state, saved),
                    Err(err) => Err(io::Error::new(err.kind(), err.to_string())),
                };
                if request.queue_page.is_some() || result.is_err() {
                    page_saved(request.queue_page, result);
                }
                if next.is_none() {
                    next = receiver.recv().ok();
                }
            }
        });
        Self {
            sender: Some(sender),
            worker: Some(worker),
        }
    }

    pub fn save(&self, state: &AppState, queue_page: Option<usize>) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(SaveRequest {
                state: state.clone(),
                queue_page,
            });
        }
    }
}

impl Drop for StateWriter {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn write_state(path: &Path, state: &mut AppState, saved: &mut Saved) -> io::Result<()> {
    if state.keep_file {
        return Err(io::Error::other(
            "the saved data on the disk is damaged and is left as it is",
        ));
    }
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    // Lock the directory, since the file itself is replaced by rename.
    // Where locks do not exist, as on some network folders, saving still works.
    #[cfg(unix)]
    let _lock = fs::File::open(folder).inspect(|dir| {
        let _ = dir.lock();
    });
    if revision(path)? != saved.revision {
        // Another window saved in the meantime. If the file is damaged, ours replaces it.
        if let Ok(other) = serde_json::from_slice(&fs::read(path).unwrap_or_default()) {
            saved.disk_notebooks = notebooks(&other);
            saved.other = FromOtherWindow::find(state, other);
        }
    }
    let local_notebooks = notebooks(state);
    saved.other.add_to(state);
    let empty = Notebook::default();
    for (key, book) in &mut state.books {
        book.notebook = notebook::merge(
            saved.local_notebooks.get(key).unwrap_or(&empty),
            local_notebooks.get(key).unwrap_or(&empty),
            saved.disk_notebooks.get(key).unwrap_or(&empty),
        );
    }
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("{}-{serial}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&temp)?;
    let result = (|| {
        let mut file = io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut file, state)?;
        file.flush()?;
        file.get_ref().sync_data()?;
        drop(file);
        let next = revision(&temp)?;
        fs::rename(&temp, path)?;
        saved.revision = next;
        saved.local_notebooks = local_notebooks;
        saved.disk_notebooks = notebooks(state);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn export_book_markdown(
    title: &str,
    book_state: &BookState,
    dest: &Path,
) -> Result<(), String> {
    let mut md = format!("# {title} — Reading Notes & Translations\n\n");
    if !book_state.bookmarks.is_empty() {
        let pages = book_state
            .bookmarks
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        md.push_str(&format!("**Bookmarked pages:** {pages}\n\n"));
    }
    if !book_state.notes.is_empty() {
        md.push_str("## Highlights & Notes\n\n");
        for item in &book_state.notes {
            md.push_str(&format!(
                "- **Page {} ({})**: \"{}\"\n",
                item.page,
                item.color.label(),
                item.quote.replace('\n', " ")
            ));
            if !item.note.trim().is_empty() {
                md.push_str(&format!("  - Note: {}\n", item.note.trim()));
            }
        }
        md.push('\n');
    }
    if !book_state.translations.is_empty() {
        md.push_str("## Saved Persian Translations\n\n");
        let mut pages: Vec<usize> = book_state.translations.keys().copied().collect();
        pages.sort_unstable();
        for p in pages {
            if let Some(tr) = book_state.translations.get(&p) {
                md.push_str(&format!("### Page {p}\n\n{tr}\n\n"));
            }
        }
    }
    fs::write(dest, md).map_err(|e| format!("Failed to write Markdown export: {e}"))
}

/// Exports all study data (bookmarks, highlights, notes, saved Persian translations,
/// OCR pages, vocabulary deck, and reading preferences) into a single JSON backup file.
pub fn export_study_backup(state: &AppState, dest: &Path) -> Result<(), String> {
    let mut state = state.clone();
    // Backups are shared and copied; the API key stays on this computer.
    state.translator.openai_api_key.clear();
    let json = serde_json::to_string_pretty(&state)
        .map_err(|e| format!("Failed to serialize backup: {e}"))?;
    fs::write(dest, json).map_err(|e| format!("Failed to write backup file: {e}"))
}

/// Restores a previously exported study backup JSON file.
pub fn import_study_backup(src: &Path) -> Result<AppState, String> {
    let raw = fs::read_to_string(src).map_err(|e| format!("Failed to read backup file: {e}"))?;
    serde_json::from_str::<AppState>(&raw).map_err(|e| format!("Invalid backup JSON: {e}"))
}

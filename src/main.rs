#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai_server;
mod ai_setup;
mod bilingual;
mod book_tabs;
mod bookshelf;
mod built_in;
mod dictionary;
mod download;
mod epub;
mod epub_view;
mod eye_care;
mod glossary;
mod highlights;
mod inspect;
mod libre;
mod live;
mod notebook;
mod notebook_editor;
mod notebook_export;
mod notebook_panel;
mod model_files;
mod ocr;
mod offline_model;
mod pdf_engine;
mod pdf_figures;
mod pdf_references;
mod persian_bidi;
mod persian_text;
mod piper;
mod process;
mod reader_canvas;
mod reading_progress;
mod senses;
mod storage;
mod titles;
mod translation_queue;
mod translator;
mod tts;
mod vocabulary;

#[cfg(test)]
mod reader_tests;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use book_tabs::BookTab;
use bookshelf::{progress_line, Cover};
use epub::EpubBook;
use epub_view::EpubView;
use eye_care::{
    apply_egui_theme, apply_eye_care_buffer, display_palette, local_hour, EyeCareProfile, EyeTone,
    PresetChoice, Sharpness, ThemePalette, SENSITIVE_PRESETS,
};
use live::Job;
use pdf_engine::{
    extract_page_text, extract_page_words, extract_toc, inspect_pdf, render_pdf_page_raw,
    render_pdf_thumbnail, search_pdf_pages, CropBounds, PdfMetadata, RawRenderedPage, TocEntry,
    WordBox,
};
use reader_canvas::{spread_start, CanvasGeometry, PageLayout};
use reading_progress::{
    chapter_eta_seconds, chapter_last_page, read_fraction, short_duration, JumpHistory,
    ReadingClock,
};
use storage::{load_state, AppState, HighlightColor, StateWriter};
use translation_queue::QueueUpdate;
use translator::{translate_chapter, translate_or_explain, TranslatorBackend, TranslatorConfig};

const MAX_RAW_CACHE: usize = 16;
const MAX_CONCURRENT_RENDERS: usize = 3;
const THUMBNAIL_JOBS: usize = 2;
const ZOOM_MIN: f32 = 60.0;
const ZOOM_MAX: f32 = 260.0;
const ZOOM_BASE_WIDTH: f32 = 740.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideTab {
    Translate,
    Notes,
    Notebook,
    EyeCare,
    Settings,
    Vocab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Toc,
    Bookmarks,
    Thumbnails,
}

struct TranslationTarget {
    document_id: u64,
    path: PathBuf,
    page: usize,
    cache_page: bool,
    engine: String,
}

enum BgEvent {
    PageRendered {
        document_id: u64,
        raster_generation: u64,
        page: usize,
        dpi: u32,
        result: Result<RawRenderedPage, String>,
    },
    PageTextReady {
        document_id: u64,
        page: usize,
        text: String,
    },
    PageWordsReady {
        document_id: u64,
        page: usize,
        words: Vec<WordBox>,
    },
    PageLinksReady {
        document_id: u64,
        page: usize,
        links: Vec<pdf_references::AnnotatedLink>,
    },
    TocReady {
        document_id: u64,
        entries: Vec<TocEntry>,
    },
    ThumbnailReady {
        document_id: u64,
        page: usize,
        result: Result<RawRenderedPage, String>,
    },
    Translated(TranslationTarget, Result<String, String>),
    PopupTranslated {
        document_id: u64,
        popup_id: u64,
        result: Result<String, String>,
    },
    OcrReady {
        path: PathBuf,
        page: usize,
        result: Result<String, String>,
    },
    Queue(QueueUpdate),
    Prepared {
        page: usize,
        engine: String,
        previous: Option<String>,
        result: Result<Option<String>, String>,
    },
    AiSetup(ai_setup::AiSetupEvent),
    VoiceInstalled(Result<(), String>),
    SaveFailed(String),
    NotebookPictureReady((String, String), Option<egui::ColorImage>),
    QueuePageSaved(usize, std::io::Result<()>),
    SearchDone {
        document_id: u64,
        request_id: u64,
        query: String,
        result: Result<Vec<usize>, String>,
    },
    CoverReady {
        key: String,
        cover: Cover,
    },
}

impl BookTab {
    fn translation_config(&self, settings: &TranslatorConfig) -> TranslatorConfig {
        let mut cfg = settings.clone();
        let filename = self
            .current_book
            .as_deref()
            .and_then(std::path::Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        cfg.math_book = glossary::for_book("[math]", &self.title, filename).is_some();
        if let Some(entries) = glossary::for_book(&cfg.glossary, &self.title, filename) {
            cfg.glossary = entries;
        }
        cfg
    }
}

fn translate_page(
    cfg: &TranslatorConfig,
    path: &std::path::Path,
    epub: Option<&EpubBook>,
    pdf_text: Option<&str>,
    page: usize,
    cancelled: &AtomicBool,
    background: bool,
) -> Result<Option<String>, String> {
    let stopped = || cancelled.load(Ordering::Relaxed);
    if let Some(book) = epub {
        return match book.chapter(page) {
            Some(chapter) => translate_chapter(cfg, chapter, stopped, background),
            None => Ok(None),
        };
    }
    let text = match pdf_text {
        Some(text) => std::borrow::Cow::Borrowed(text),
        None => {
            let original = extract_page_text(path, page)?;
            if stopped() {
                return Ok(None);
            }
            std::borrow::Cow::Owned(if !background && !original.is_empty() {
                pdf_engine::reading_text(original, &extract_page_words(path, page))
            } else {
                original
            })
        }
    };
    if text.trim().is_empty() || stopped() {
        return Ok(None);
    }
    let output = if !background && cfg.backend == TranslatorBackend::BuiltIn {
        translate_or_explain(cfg, &text, false)?
    } else {
        translator::translate_cancellable(cfg, &text, false, Some(&stopped))?
    };
    if stopped() {
        return Ok(None);
    }
    if output.trim().is_empty() {
        return Err("The translation service returned empty text.".to_string());
    }
    Ok(Some(output))
}

struct TranslationQueue {
    key: String,
    engine: String,
    started: Instant,
    cancelled: Arc<AtomicBool>,
    done: usize,
    saved: usize,
    total: usize,
    save_error: Option<String>,
    pending_saves: usize,
    finished: Option<(bool, Option<String>)>,
}

struct SelectionPopup {
    id: u64,
    anchor: Pos2,
    page: usize,
    definition: String,
    text: String,
    result: Option<Result<String, String>>,
    is_explanation: bool,
    pending: bool,
}

struct Thumbnail {
    raw: RawRenderedPage,
    texture: Option<(EyeCareProfile, egui::TextureHandle)>,
}

#[derive(Debug, Clone, Copy)]
struct TextSelection {
    page: usize,
    start_idx: usize,
    end_idx: usize,
}

struct SmartPdfReaderApp {
    state: AppState,
    tabs: Vec<BookTab>,
    active_tab: usize,
    next_document_id: u64,
    read_aloud: tts::ReadAloud,
    listening: Option<tts::Listening>,
    translation_failed: bool,
    installing_voice: Option<Arc<download::Progress>>,
    ask_for_voice: bool,
    persian_voice: Option<bool>,
    ocr_tool: Option<PathBuf>,
    ocr_jobs: HashSet<(PathBuf, usize)>,
    render_jobs: usize,
    vocab_filter: String,
    state_writer: StateWriter,
    applied_eye_profile: Option<EyeCareProfile>,
    applied_schedule_preset: Option<PresetChoice>,
    theme_transition: Option<(EyeCareProfile, Instant)>,
    schedule_hour: Option<u8>,
    next_schedule_check: Option<Instant>,
    reading_clock: ReadingClock,
    next_reading_save: Instant,
    reading_dirty: bool,
    shelf_filter: String,
    covers_dir: PathBuf,
    covers: HashMap<String, Option<Thumbnail>>,
    cover_jobs: HashSet<String>,

    translation_queue: Option<TranslationQueue>,
    prepare_pages: Vec<usize>,
    preparing: Option<Arc<AtomicBool>>,
    live: live::Live,
    preparation_thread: Option<std::thread::ThreadId>,
    ai_setup: ai_setup::AiSetup,
    status_msg: String,
    notebook_ui: notebook_panel::NotebookUi,
    side_open: bool,
    side_tab: SideTab,
    eye_bar_open: bool,

    // 20-20-20 Eye-Rest timer
    eye_rest_due: bool,

    // Background worker channel
    bg_tx: mpsc::Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
}

/// The outlined style of the two main actions in the toolbar.
fn main_button(label: &str, selected: bool, accent: Color32) -> egui::Button<'_> {
    egui::Button::new(label)
        .selected(selected)
        .stroke(Stroke::new(1.5_f32, accent))
}

impl SmartPdfReaderApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_books: Vec<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        let mut app = Self::initialize(ctx, load_state, storage::state_file_path());
        if !initial_books.is_empty() {
            for path in initial_books {
                app.open_book(path);
            }
        } else if !app.state.open_tabs.is_empty() {
            // Instant session restore: reopen previously open book tabs & active tab
            let saved_tabs = app.state.open_tabs.clone();
            let saved_active = app.state.active_tab_index;
            let mut restored = 0usize;
            for path_str in saved_tabs {
                let p = PathBuf::from(&path_str);
                if p.exists() {
                    app.open_book(p);
                    restored += 1;
                }
            }
            if restored > 0 {
                let idx = saved_active.min(app.tabs.len().saturating_sub(1));
                app.activate_tab(idx);
                app.status_msg = format!("Restored {restored} book tab(s) from your last session.");
            }
        }
        if let Some(error) = &app.state.load_error {
            app.status_msg.clone_from(error);
        }
        app
    }

    #[cfg(test)]
    fn with_state(ctx: &egui::Context, state: AppState, state_path: PathBuf) -> Self {
        Self::initialize(ctx, || state, state_path)
    }

    fn initialize(
        ctx: &egui::Context,
        load: impl FnOnce() -> AppState,
        state_path: PathBuf,
    ) -> Self {
        install_ui_and_persian_fonts(ctx);
        configure_comfortable_style(ctx);
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let (bg_tx, bg_rx) = mpsc::channel();
        let covers_dir = state_path.with_file_name("covers");
        let state_writer = StateWriter::new(state_path, {
            let (tx, ctx) = (bg_tx.clone(), ctx.clone());
            move |page, result| {
                let event = match (page, result) {
                    (Some(page), result) => BgEvent::QueuePageSaved(page, result),
                    (None, Err(err)) => {
                        BgEvent::SaveFailed(format!("Could not save changes: {err}"))
                    }
                    (None, Ok(())) => return,
                };
                let _ = tx.send(event);
                ctx.request_repaint();
            }
        });
        // Snapshot the revision before reading, so a concurrent save during startup is detected.
        let mut state = load();
        state.zoom_percent = state.zoom_percent.clamp(ZOOM_MIN as u32, ZOOM_MAX as u32);
        let mut app = Self {
            applied_eye_profile: None,
            applied_schedule_preset: None,
            theme_transition: None,
            schedule_hour: None,
            next_schedule_check: None,
            tabs: vec![BookTab::new(0, &state)],
            active_tab: 0,
            next_document_id: 0,
            read_aloud: tts::ReadAloud::default(),
            listening: None,
            translation_failed: false,
            installing_voice: None,
            ask_for_voice: false,
            persian_voice: None,
            ocr_tool: tts::find_tool("tesseract"),
            ocr_jobs: HashSet::new(),
            render_jobs: 0,
            vocab_filter: String::new(),
            state,
            state_writer,
            reading_clock: ReadingClock::new(Instant::now()),
            next_reading_save: Instant::now() + Duration::from_secs(15),
            reading_dirty: false,
            shelf_filter: String::new(),
            covers_dir,
            covers: HashMap::new(),
            cover_jobs: HashSet::new(),
            translation_queue: None,
            prepare_pages: Vec::new(),
            preparing: None,
            live: live::Live::default(),
            preparation_thread: None,
            ai_setup: ai_setup::AiSetup::default(),
            status_msg: String::new(),
            notebook_ui: notebook_panel::NotebookUi::default(),
            side_open: false,
            side_tab: SideTab::Translate,
            eye_bar_open: false,
            eye_rest_due: false,
            bg_tx,
            bg_rx,
        };
        app.update_eye_schedule(ctx);
        app.sync_eye_visuals(ctx);
        app
    }

    fn save_state(&mut self) {
        self.notebook_ui.save_at = None;
        self.state.open_tabs = self
            .tabs
            .iter()
            .filter_map(|tab| tab.current_book.as_ref())
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        self.state.active_tab_index = self.active_tab;
        self.state_writer.save(&self.state, None);
    }

    fn current_key_str(&self) -> Option<String> {
        self.tabs[self.active_tab]
            .current_book
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
    }

    fn current_eye_profile(&self) -> EyeCareProfile {
        let mut profile = EyeCareProfile {
            tone: self.state.eye_tone,
            brightness_pct: self.state.brightness_pct,
            warmth_pct: self.state.warmth_pct,
            dimmer_pct: self.state.dimmer_pct,
            contrast_pct: self.state.contrast_pct,
            ink_weight_pct: self.state.ink_weight_pct,
            sharpness: self.state.sharpness,
            preserve_dark_colors: self.state.preserve_dark_colors,
            auto_levels: self.state.auto_levels,
            calm_colors: self.state.calm_colors,
        };
        if let Some(choice) = self.scheduled_preset() {
            let preset = choice.preset();
            profile.tone = preset.tone;
            profile.warmth_pct = preset.warmth_pct;
            profile.dimmer_pct = preset.dimmer_pct;
            profile.contrast_pct = preset.contrast_pct;
            profile.ink_weight_pct = preset.ink_weight_pct;
            profile.sharpness = preset.sharpness;
            profile.calm_colors = preset.calm_colors;
            profile.auto_levels = true;
        }
        profile
    }

    fn update_eye_schedule(&mut self, ctx: &egui::Context) {
        if !self.state.auto_schedule.enabled {
            self.next_schedule_check = None;
            return;
        }
        let now = Instant::now();
        if self.next_schedule_check.is_none_or(|next| now >= next) {
            self.schedule_hour = local_hour().or(self.schedule_hour);
            self.next_schedule_check = Some(now + Duration::from_secs(60));
        }
        if let Some(next) = self.next_schedule_check {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn scheduled_preset(&self) -> Option<PresetChoice> {
        if self.state.eye_tone == EyeTone::OriginalColors {
            return None;
        }
        self.schedule_hour
            .and_then(|hour| self.state.auto_schedule.preset_at(hour))
    }

    fn theme_blend(&self) -> Option<(EyeCareProfile, f32)> {
        self.theme_transition.map(|(previous, started)| {
            let fraction = (started.elapsed().as_secs_f32() / 0.32).clamp(0.0, 1.0);
            (previous, fraction * fraction * (3.0 - 2.0 * fraction))
        })
    }

    fn sync_eye_visuals(&mut self, ctx: &egui::Context) {
        let profile = self.current_eye_profile();
        let preset = self.scheduled_preset();
        let changed = self.applied_eye_profile != Some(profile);
        if changed && preset != self.applied_schedule_preset {
            self.theme_transition = self.applied_eye_profile.map(|old| (old, Instant::now()));
        }
        self.applied_eye_profile = Some(profile);
        self.applied_schedule_preset = preset;
        let blend = self.theme_blend();
        if changed || blend.is_some() {
            apply_egui_theme(ctx, display_palette(profile, blend));
        }
        if let Some((_, fraction)) = blend {
            if fraction < 1.0 {
                ctx.request_repaint();
            } else {
                self.theme_transition = None;
            }
        }
    }

    fn page_layout(&self) -> PageLayout {
        self.tabs[self.active_tab].layout
    }

    fn select_layout(&mut self, layout: PageLayout) {
        if layout != self.page_layout() {
            self.tabs[self.active_tab].layout = layout;
            self.state.two_page = layout == PageLayout::TwoPage;
            self.state.continuous_scroll = layout == PageLayout::Continuous;
            self.tabs[self.active_tab].pending_scroll_to_page =
                Some(self.tabs[self.active_tab].page);
            self.clear_selection();
            self.save_state();
        }
    }

    fn navigate(&mut self, forward: bool) {
        if self.tabs[self.active_tab].current_book.is_none() {
            return;
        }
        let next = if self.tabs[self.active_tab].epub.is_none()
            && self.page_layout() == PageLayout::TwoPage
        {
            let first = spread_start(self.tabs[self.active_tab].page);
            if forward && first.saturating_add(2) > self.tabs[self.active_tab].page_count {
                return;
            }
            if forward {
                first + 2
            } else {
                first.saturating_sub(2)
            }
        } else if forward {
            self.tabs[self.active_tab].page.saturating_add(1)
        } else {
            self.tabs[self.active_tab].page.saturating_sub(1)
        };
        self.change_location(next, true, true);
    }

    fn jump_to(&mut self, page: usize) {
        if self.tabs[self.active_tab].current_book.is_none() {
            return;
        }
        let target = page.clamp(1, self.tabs[self.active_tab].page_count);
        let tab = &mut self.tabs[self.active_tab];
        tab.jump_history.jump(tab.page, target);
        self.go_to_page(target, true);
    }

    fn step_history(&mut self, forward: bool) {
        let tab = &mut self.tabs[self.active_tab];
        if let Some(page) = tab.jump_history.step(tab.page, forward) {
            self.go_to_page(page, true);
        }
    }

    fn pick_book(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Books", &["pdf", "epub"])
            .pick_files()
        {
            for path in paths {
                self.open_book(path);
            }
        }
    }

    fn save_zoom_preference(&mut self) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let tab = &self.tabs[self.active_tab];
        let book = self.state.books.entry(key).or_default();
        book.zoom_percent = Some(tab.zoom_percent.round() as u32);
        book.fit_width = Some(tab.fit_width);
    }

    fn zoom_by(&mut self, factor: f32, fit_page_width: f32) {
        let from = if self.tabs[self.active_tab].fit_width {
            fit_page_width * 100.0 / ZOOM_BASE_WIDTH
        } else {
            self.tabs[self.active_tab].zoom_percent
        };
        self.state.fit_width = false;
        self.tabs[self.active_tab].fit_width = false;
        self.tabs[self.active_tab].zoom_percent =
            (from.clamp(ZOOM_MIN, ZOOM_MAX) * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.state.zoom_percent = self.tabs[self.active_tab].zoom_percent.round() as u32;
        self.save_zoom_preference();
        self.tabs[self.active_tab].selection_popup = None;
        self.tabs[self.active_tab].pending_zoom_save =
            Some(Instant::now() + Duration::from_millis(220));
    }

    fn set_fit_width(&mut self, fit: bool) {
        self.state.fit_width = fit;
        self.tabs[self.active_tab].fit_width = fit;
        self.save_zoom_preference();
        self.tabs[self.active_tab].selection_popup = None;
        self.save_state();
    }

    fn compute_render_width_px(page_w_pts: f32, pixels_per_point: f32) -> u32 {
        // Round up in 16-pixel steps so resize caching does not undersample the displayed page.
        let exact = (page_w_pts * pixels_per_point).ceil() as u32;
        exact.clamp(480, 2400).div_ceil(16) * 16
    }

    fn open_book(&mut self, path: PathBuf) {
        let legacy_key = path.to_string_lossy().into_owned();
        // The desktop entry supplies an absolute path. Resolve relative CLI paths
        // so both entry points use the same reading position and translations.
        let path = if path.is_relative() {
            path.canonicalize().unwrap_or(path)
        } else {
            path
        };
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.current_book.as_ref() == Some(&path))
        {
            self.activate_tab(index);
            return;
        }
        let loaded = if epub::is_epub(&path) {
            epub::open(&path).map(|book| {
                let meta = PdfMetadata {
                    title: book.title.clone(),
                    page_count: book.chapters.len(),
                    page_aspect_ratio: 1.294,
                };
                (meta, Some(Arc::new(book)))
            })
        } else {
            inspect_pdf(&path).map(|meta| (meta, None))
        };
        let (meta, epub) = match loaded {
            Ok(book) => book,
            Err(error) => {
                self.status_msg = error;
                return;
            }
        };

        let key = path.to_string_lossy().into_owned();
        self.state
            .recent_files
            .retain(|p| p != &key && p != &legacy_key);
        self.state.recent_files.insert(0, key.clone());
        self.state.recent_files.truncate(12);
        self.covers
            .retain(|cached, _| cached != &key && self.state.recent_files.contains(cached));
        if key != legacy_key && !self.state.books.contains_key(&key) {
            if let Some(book) = self.state.books.remove(&legacy_key) {
                self.state.books.insert(key.clone(), book);
            }
        }
        self.next_document_id += 1;
        let document_id = self.next_document_id;
        self.tabs.push(BookTab::new(document_id, &self.state));
        self.activate_tab(self.tabs.len() - 1);
        let book = self.state.books.entry(key).or_default();
        let tab = &mut self.tabs[self.active_tab];
        tab.zoom_percent = book.zoom_percent.map_or(tab.zoom_percent, |value| {
            (value as f32).clamp(ZOOM_MIN, ZOOM_MAX)
        });
        tab.fit_width = book.fit_width.unwrap_or(tab.fit_width);
        let restored_page = book.last_page.clamp(1, meta.page_count);
        book.last_page = restored_page;
        book.furthest_page = book.furthest_page.max(restored_page);
        book.page_count = meta.page_count;
        book.epub_word_count = epub.as_ref().map_or(0, |ebook| ebook.total_words);
        book.title = meta.title.clone();
        tab.translation_output = book
            .translations
            .get(&restored_page)
            .cloned()
            .unwrap_or_default();
        tab.epub_view.pending_fraction = Some(book.epub_scroll);
        self.tabs[self.active_tab].current_book = Some(path.clone());
        self.tabs[self.active_tab].epub = epub;
        self.tabs[self.active_tab].title = meta.title;
        self.tabs[self.active_tab].page_count = meta.page_count;
        self.tabs[self.active_tab].page_aspect_ratio = meta.page_aspect_ratio;
        self.tabs[self.active_tab].page = restored_page;
        self.tabs[self.active_tab].page_input = restored_page.to_string();
        self.tabs[self.active_tab].pending_scroll_to_page = Some(restored_page);
        self.reading_clock.switch_book(Instant::now());
        self.reading_dirty = false;
        self.status_msg = format!(
            "Opened {} ({} {})",
            self.tabs[self.active_tab].title,
            self.tabs[self.active_tab].page_count,
            if self.tabs[self.active_tab].epub.is_some() {
                "chapters"
            } else {
                "pages"
            }
        );
        self.save_state();

        let tab = &mut self.tabs[self.active_tab];
        if let Some(book) = &tab.epub {
            tab.toc_entries.clone_from(&book.toc);
        } else {
            tab.toc_loading = true;
            let tx = self.bg_tx.clone();
            std::thread::spawn(move || {
                let entries = extract_toc(&path);
                let _ = tx.send(BgEvent::TocReady {
                    document_id,
                    entries,
                });
            });
        }
        self.request_page_text(restored_page);
    }

    fn go_to_page(&mut self, next: usize, scroll_canvas: bool) {
        self.change_location(next, scroll_canvas, false);
    }

    fn change_location(&mut self, next: usize, scroll_canvas: bool, sequential: bool) {
        let clamped = next.clamp(1, self.tabs[self.active_tab].page_count);
        if scroll_canvas {
            self.tabs[self.active_tab].notebook_jump = None;
        }
        let previous = self.tabs[self.active_tab].page;
        if clamped != previous {
            self.stop_read_aloud();
            self.tabs[self.active_tab].ocr_consent_page = None;
        }
        let spread_step = sequential
            && self.tabs[self.active_tab].epub.is_none()
            && self.page_layout() == PageLayout::TwoPage;
        let measured = if spread_step && clamped == previous.saturating_add(2) {
            self.reading_clock
                .turn(previous, previous.saturating_add(1), true)
        } else {
            self.reading_clock.turn(previous, clamped, sequential)
        };
        let measured_pages = if let Some(epub) = &self.tabs[self.active_tab].epub {
            epub.chapter(previous)
                .map_or(1, |chapter| chapter.word_count.div_ceil(300).max(1)) as u64
        } else {
            clamped.saturating_sub(previous) as u64
        };
        self.tabs[self.active_tab].page = clamped;
        self.tabs[self.active_tab].page_input = clamped.to_string();
        if scroll_canvas {
            self.tabs[self.active_tab].pending_scroll_to_page = Some(clamped);
            self.clear_selection();
        }
        if self.tabs[self.active_tab].epub.is_some() && (clamped != previous || scroll_canvas) {
            self.tabs[self.active_tab].epub_view.pending_fraction = Some(0.0);
        }
        if let Some(key) = self.current_key_str() {
            let book = self.state.books.entry(key).or_default();
            book.last_page = clamped;
            book.furthest_page = book.furthest_page.max(clamped);
            if self.tabs[self.active_tab].epub.is_some() && (clamped != previous || scroll_canvas) {
                book.epub_scroll = 0.0;
            }
            if let Some(seconds) = measured {
                book.pace_seconds = book.pace_seconds.saturating_add(seconds);
                book.pace_pages = book.pace_pages.saturating_add(measured_pages);
            }
            self.tabs[self.active_tab].translation_output =
                book.translations.get(&clamped).cloned().unwrap_or_default();
            self.save_state();
        }
        if clamped != previous {
            if self.tabs[self.active_tab].bilingual_split {
                self.prepare_from(clamped);
            } else {
                self.stop_preparing();
            }
        }
        self.request_page_text(clamped);
    }

    fn request_page_text(&mut self, page: usize) {
        let tab = &mut self.tabs[self.active_tab];
        let Some(path) = tab.current_book.clone() else {
            return;
        };
        if tab.page_text_for_page == page {
            return;
        }
        tab.page_text_for_page = page;
        tab.extracted_text_ready = false;
        tab.page_text.clear();
        if tab.selected_text.is_empty() {
            tab.selection_text.clear();
        }
        if let Some(cached) = self
            .state
            .books
            .get(path.to_string_lossy().as_ref())
            .and_then(|book| book.ocr_pages.get(&page))
        {
            tab.apply_page_text(cached.clone());
        } else if let Some(book) = &tab.epub {
            if let Some(chapter) = book.chapter(page) {
                tab.apply_page_text(chapter.text.clone());
            }
        } else {
            let tx = self.bg_tx.clone();
            let document_id = tab.document_id;
            std::thread::spawn(move || {
                let text = extract_page_text(&path, page).unwrap_or_default();
                let _ = tx.send(BgEvent::PageTextReady {
                    document_id,
                    page,
                    text,
                });
            });
        }
    }

    fn request_page_words(&mut self, ctx: &egui::Context, page: usize) {
        let Some(path) = self.tabs[self.active_tab].current_book.clone() else {
            return;
        };
        if page < 1
            || page > self.tabs[self.active_tab].page_count
            || self.tabs[self.active_tab].word_cache.contains_key(&page)
            || self.tabs[self.active_tab].in_flight_words.contains(&page)
        {
            return;
        }
        self.tabs[self.active_tab].in_flight_words.insert(page);
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        let document_id = self.tabs[self.active_tab].document_id;
        let count = self.tabs[self.active_tab].page_count;
        std::thread::spawn(move || {
            let words = extract_page_words(&path, page);
            let _ = tx.send(BgEvent::PageWordsReady {
                document_id,
                page,
                words,
            });
            ctx.request_repaint();
            let links = pdf_references::extract_annotations(&path, page, count);
            let _ = tx.send(BgEvent::PageLinksReady {
                document_id,
                page,
                links,
            });
            ctx.request_repaint();
        });
    }

    fn request_page_render(&mut self, page: usize, dpi: u32) {
        let Some(path) = self.tabs[self.active_tab].current_book.clone() else {
            return;
        };
        if self.render_jobs >= MAX_CONCURRENT_RENDERS {
            return;
        }
        if page < 1 || page > self.tabs[self.active_tab].page_count {
            return;
        }
        if (self.tabs[self.active_tab].pending_zoom_save.is_some()
            && self.tabs[self.active_tab]
                .raw_cache
                .keys()
                .any(|(p, _)| *p == page))
            || self.tabs[self.active_tab]
                .raw_cache
                .contains_key(&(page, dpi))
            || self.tabs[self.active_tab]
                .in_flight_renders
                .contains(&(page, dpi))
            || self.tabs[self.active_tab].in_flight_renders.len() >= MAX_CONCURRENT_RENDERS
        {
            return;
        }
        self.tabs[self.active_tab]
            .in_flight_renders
            .insert((page, dpi));
        self.render_jobs += 1;
        let tx = self.bg_tx.clone();
        let raster_generation = self.tabs[self.active_tab].raster_generation;
        let document_id = self.tabs[self.active_tab].document_id;
        let supersample = self.state.supersample_lanczos;
        let crop_margins = self.state.auto_crop_margins;
        std::thread::spawn(move || {
            let result = render_pdf_page_raw(&path, page, dpi, supersample, crop_margins);
            let _ = tx.send(BgEvent::PageRendered {
                document_id,
                raster_generation,
                page,
                dpi,
                result,
            });
        });
    }

    fn get_or_build_texture(
        &mut self,
        ctx: &egui::Context,
        page: usize,
        width_px: u32,
        profile: EyeCareProfile,
    ) -> Option<(egui::TextureId, CropBounds)> {
        // Keep drawing the closest loaded raster while Poppler renders the new zoom level.
        let width_px = self.tabs[self.active_tab]
            .raw_cache
            .keys()
            .filter(|(p, _)| *p == page)
            .map(|&(_, w)| w)
            .min_by_key(|w| w.abs_diff(width_px))?;
        let tex_key = (page, width_px, profile);
        let raw = self.tabs[self.active_tab]
            .raw_cache
            .get(&(page, width_px))?;
        let (rw, rh, crop) = (raw.width, raw.height, raw.crop);
        if let Some(handle) = self.tabs[self.active_tab].tex_cache.get(&tex_key) {
            return Some((handle.id(), crop));
        }
        let mut tinted = raw.rgba.clone();
        apply_eye_care_buffer(&mut tinted, rw, rh, profile);
        let page_is_dark =
            profile.tone != EyeTone::OriginalColors && profile.tone.palette().is_dark;
        if let (Some(key), Some(words)) = (
            self.current_key_str(),
            self.tabs[self.active_tab].word_cache.get(&page),
        ) {
            if let Some(book) = self.state.books.get(&key) {
                if book
                    .notes
                    .iter()
                    .any(|n| n.page == page && n.span.is_some())
                {
                    highlights::bake_page_highlights(
                        &mut tinted,
                        rw,
                        rh,
                        crop,
                        page_is_dark,
                        words,
                        &book.notes,
                        page,
                    );
                }
            }
        }
        let color_img = egui::ColorImage::from_rgba_unmultiplied([rw, rh], &tinted);
        // Full HiDPI texture with GPU trilinear mipmapping for Okular/Chrome-grade crispness at any zoom
        let handle = ctx.load_texture(
            format!(
                "pdf-p{}-{}-{:?}-{}-{}-{}-{}-{}-{:?}-{}-{}-{}",
                page,
                width_px,
                profile.tone,
                profile.brightness_pct,
                profile.warmth_pct,
                profile.dimmer_pct,
                profile.contrast_pct,
                profile.ink_weight_pct,
                profile.sharpness,
                profile.preserve_dark_colors,
                profile.auto_levels,
                profile.calm_colors
            ),
            color_img,
            egui::TextureOptions {
                magnification: egui::TextureFilter::Linear,
                minification: egui::TextureFilter::Linear,
                wrap_mode: egui::TextureWrapMode::ClampToEdge,
                mipmap_mode: Some(egui::TextureFilter::Linear),
            },
        );
        let id = handle.id();
        self.tabs[self.active_tab].tex_cache.insert(tex_key, handle);
        self.evict_distant_caches();
        Some((id, crop))
    }

    fn evict_distant_caches(&mut self) {
        let cur = self.tabs[self.active_tab].page;
        let width = self.tabs[self.active_tab].desired_render_width;
        if self.tabs[self.active_tab].raw_cache.len() > MAX_RAW_CACHE {
            let mut keys: Vec<(usize, u32)> = self.tabs[self.active_tab]
                .raw_cache
                .keys()
                .copied()
                .collect();
            keys.sort_by_key(|(p, w)| (p.abs_diff(cur), w.abs_diff(width)));
            for old in keys.into_iter().skip(MAX_RAW_CACHE) {
                self.tabs[self.active_tab].raw_cache.remove(&old);
            }
        }
        if self.tabs[self.active_tab].tex_cache.len() > MAX_RAW_CACHE {
            let cur_profile = self.current_eye_profile();
            let previous = self.theme_transition.map(|(previous, _)| previous);
            self.tabs[self.active_tab]
                .tex_cache
                .retain(|&(_, _, profile), _| profile == cur_profile || Some(profile) == previous);
            if self.tabs[self.active_tab].tex_cache.len() > MAX_RAW_CACHE {
                let mut keys: Vec<_> = self.tabs[self.active_tab]
                    .tex_cache
                    .keys()
                    .copied()
                    .collect();
                keys.sort_by_key(|(p, w, _)| (p.abs_diff(cur), w.abs_diff(width)));
                for old in keys.into_iter().skip(MAX_RAW_CACHE) {
                    self.tabs[self.active_tab].tex_cache.remove(&old);
                }
            }
        }
    }

    fn invalidate_rasters(&mut self) {
        self.tabs[self.active_tab].raster_generation =
            self.tabs[self.active_tab].raster_generation.wrapping_add(1);
        self.tabs[self.active_tab].in_flight_renders.clear();
        self.tabs[self.active_tab].raw_cache.clear();
        self.tabs[self.active_tab].tex_cache.clear();
        self.tabs[self.active_tab].page_aspects.clear();
        self.tabs[self.active_tab].page_metrics_dirty = true;
    }

    fn invalidate_eye_textures(&mut self) {
        self.tabs[self.active_tab].tex_cache.clear();
    }

    fn stop_preparing(&mut self) {
        self.live.end(Job::Background, None);
        self.prepare_pages.clear();
        if let Some(cancel) = &self.preparing {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(owner) = self.preparation_thread.take() {
            offline_model::cancel(owner);
        }
    }

    fn prepare_from(&mut self, page: usize) {
        self.stop_preparing();
        if self.state.translator.can_improve() {
            let last = self.tabs[self.active_tab]
                .page_count
                .min(page.saturating_add(2));
            self.prepare_pages.extend(page..=last);
        }
    }

    fn prepare_next_translation(&mut self, ctx: &egui::Context) {
        let tab = &self.tabs[self.active_tab];
        if self.prepare_pages.is_empty()
            || self.preparing.is_some()
            || self.translation_queue.is_some()
            || tab.translating
        {
            return;
        }
        let Some(path) = tab.current_book.clone() else {
            return;
        };
        let book = self
            .state
            .books
            .entry(path.to_string_lossy().into_owned())
            .or_default();
        let Some((page, backend)) = translation_queue::next_background(book, &self.prepare_pages)
        else {
            self.prepare_pages.clear();
            return;
        };
        let mut cfg = tab.translation_config(&self.state.translator);
        if !cfg.can_improve() {
            self.prepare_pages.clear();
            return;
        }
        cfg.backend = backend;
        if backend == TranslatorBackend::OfflineModel {
            cfg.live = Some(
                self.live
                    .begin(Job::Background, &path.to_string_lossy(), page, ctx),
            );
        }
        let previous = book.translations.get(&page).cloned();
        let pdf_text = book
            .ocr_pages
            .get(&page)
            .cloned()
            .or_else(|| tab.ready_pdf_text(page).map(str::to_owned));
        let epub = tab.epub.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.preparing = Some(cancelled.clone());
        let (tx, ctx) = (self.bg_tx.clone(), ctx.clone());
        let worker = std::thread::spawn(move || {
            let result = translate_page(
                &cfg,
                &path,
                epub.as_deref(),
                pdf_text.as_deref(),
                page,
                &cancelled,
                true,
            );
            let _ = tx.send(BgEvent::Prepared {
                page,
                engine: cfg.engine_label(),
                previous,
                result,
            });
            ctx.request_repaint();
        });
        if backend == TranslatorBackend::OfflineModel {
            self.preparation_thread = Some(worker.thread().id());
        }
    }

    fn apply_prepared(
        &mut self,
        page: usize,
        engine: String,
        previous: Option<String>,
        result: Result<Option<String>, String>,
    ) {
        self.preparation_thread = None;
        self.live.end(Job::Background, Some(page));
        // Keep the worker slot until even a cancelled job has finished.
        let Some(cancelled) = self.preparing.take() else {
            return;
        };
        if cancelled.load(Ordering::Relaxed) || !self.state.translator.can_improve() {
            return;
        }
        let output = match result {
            Ok(Some(text)) => text,
            Ok(None) => {
                self.prepare_pages.retain(|&p| p != page);
                return;
            }
            Err(error) => {
                self.status_msg = format!("Page {page}: {error}");
                self.prepare_pages.clear();
                return;
            }
        };
        let Some(key) = self.current_key_str() else {
            return;
        };
        let Some(book) = self.state.books.get_mut(&key) else {
            return;
        };
        // A reader edit or another engine may have won while the model was busy.
        if book.translations.get(&page) != previous.as_ref()
            || (previous.is_some()
                && !book
                    .translated_by
                    .get(&page)
                    .is_some_and(|label| label == translator::BUILT_IN))
        {
            self.prepare_pages.retain(|&p| p != page);
            return;
        }
        let tab = &mut self.tabs[self.active_tab];
        if tab.page == page && tab.translation_output == previous.as_deref().unwrap_or_default() {
            tab.translation_output.clone_from(&output);
        }
        book.translations.insert(page, output);
        book.translated_by.insert(page, engine);
        self.save_state();
    }

    fn trigger_translation(&mut self, ctx: &egui::Context, explain: bool) {
        self.translate_text(ctx, explain, false);
    }

    fn translate_text(&mut self, ctx: &egui::Context, explain: bool, whole_page: bool) {
        let tab = &mut self.tabs[self.active_tab];
        let Some(path) = tab.current_book.clone() else {
            return;
        };
        if tab.translating {
            return;
        }
        let text = if whole_page || tab.selection_text.trim().is_empty() {
            tab.page_text.clone()
        } else {
            tab.selection_text.clone()
        };
        if text.trim().is_empty() {
            self.status_msg = "No text available to translate.".to_owned();
            return;
        }
        let target = TranslationTarget {
            document_id: tab.document_id,
            path,
            page: if whole_page {
                tab.page
            } else {
                tab.text_selection
                    .map_or(tab.page, |selection| selection.page)
            },
            cache_page: !explain
                && (whole_page || (tab.selected_text.is_empty() && text == tab.page_text)),
            engine: self.state.translator.engine_label(),
        };
        if target.cache_page && self.state.translator.backend == TranslatorBackend::BuiltIn {
            let key = target.path.to_string_lossy();
            if let Some(saved) = self
                .state
                .books
                .get(key.as_ref())
                .and_then(|book| book.translations.get(&target.page))
            {
                tab.translation_output.clone_from(saved);
                self.prepare_from(target.page);
                return;
            }
            if self.translation_queue.is_some() {
                return;
            }
        }
        let epub = tab.epub.clone().filter(|_| target.cache_page);
        tab.translating = true;
        if target.cache_page {
            self.prepare_from(target.page);
        }
        self.status_msg = if explain {
            "Explaining in simple Persian…".to_string()
        } else {
            "Translating to Persian…".to_string()
        };
        let mut cfg = self.tabs[self.active_tab].translation_config(&self.state.translator);
        if target.cache_page && cfg.by_paragraph() {
            let book = target.path.to_string_lossy();
            cfg.live =
                Some(
                    self.live
                        .begin(Job::Page(target.document_id), &book, target.page, ctx),
                );
        }
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res =
                if let Some(chapter) = epub.as_ref().and_then(|book| book.chapter(target.page)) {
                    translate_chapter(&cfg, chapter, || false, false).and_then(|output| {
                        output.ok_or_else(|| "No translatable chapter content.".to_owned())
                    })
                } else {
                    translate_or_explain(&cfg, &text, explain)
                };
            let _ = tx.send(BgEvent::Translated(target, res));
            ctx.request_repaint();
        });
    }

    /// Translates the open page unless its translation is saved or on the way.
    pub(crate) fn translate_open_page(&mut self, ctx: &egui::Context) {
        let tab = &self.tabs[self.active_tab];
        let page = tab.page;
        let saved = self
            .current_key_str()
            .and_then(|key| self.state.books.get(&key))
            .is_some_and(|book| book.translations.contains_key(&page));
        if !saved && !tab.translating && self.translation_queue.is_none() {
            self.start_translation_queue(ctx, vec![page]);
        } else if saved {
            self.prepare_from(page);
        }
    }

    fn start_translation_queue(&mut self, ctx: &egui::Context, pages: Vec<usize>) {
        let Some(path) = self.tabs[self.active_tab].current_book.clone() else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        let epub = self.tabs[self.active_tab].epub.clone();
        let book = self.state.books.entry(key.clone()).or_default();
        if pages.is_empty() {
            self.status_msg = "These pages are already translated.".to_owned();
            return;
        }
        let ocr_pages = book.ocr_pages.clone();
        let tab = &self.tabs[self.active_tab];
        let shown_page = tab.page;
        let shown_text = tab.ready_pdf_text(shown_page).map(str::to_owned);
        self.prepare_from(pages[0]);
        if !self.prepare_pages.is_empty() && pages.len() > 1 {
            self.prepare_pages.clone_from(&pages);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.translation_queue = Some(TranslationQueue {
            key,
            engine: self.state.translator.engine_label(),
            started: Instant::now(),
            cancelled: cancelled.clone(),
            done: 0,
            saved: 0,
            total: pages.len(),
            save_error: None,
            pending_saves: 0,
            finished: None,
        });
        let mut cfg = self.tabs[self.active_tab].translation_config(&self.state.translator);
        let tx = self.bg_tx.clone();
        let live = self.live.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            translation_queue::run(
                pages,
                &cancelled,
                |page| {
                    if cfg.by_paragraph() {
                        cfg.live =
                            Some(live.begin(Job::Queue, &path.to_string_lossy(), page, &ctx));
                    }
                    translate_page(
                        &cfg,
                        &path,
                        epub.as_deref(),
                        ocr_pages
                            .get(&page)
                            .map(String::as_str)
                            .or(if page == shown_page {
                                shown_text.as_deref()
                            } else {
                                None
                            }),
                        page,
                        &cancelled,
                        false,
                    )
                },
                |update| {
                    let _ = tx.send(BgEvent::Queue(update));
                    ctx.request_repaint();
                },
            );
        });
    }

    fn update_translation_queue(&mut self, update: QueueUpdate) {
        let Some(queue) = &mut self.translation_queue else {
            return;
        };
        match update {
            QueueUpdate::Page(page, result) => {
                self.live.end(Job::Queue, Some(page));
                queue.done += 1;
                if let Some(output) = result {
                    let book = self.state.books.entry(queue.key.clone()).or_default();
                    // A translation made by hand meanwhile with the same engine wins.
                    if !book.translations.contains_key(&page)
                        || (queue.engine != translator::BUILT_IN
                            && book.translated_by.get(&page) != Some(&queue.engine))
                    {
                        book.translations.insert(page, output.clone());
                        book.translated_by.insert(page, queue.engine.clone());
                        self.state_writer.save(&self.state, Some(page));
                        queue.pending_saves += 1;
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| {
                            tab.page == page
                                && tab
                                    .current_book
                                    .as_ref()
                                    .is_some_and(|path| path.to_string_lossy() == queue.key)
                        }) {
                            tab.translation_output = output;
                        }
                    }
                }
            }
            QueueUpdate::Failed(_) => queue.done += 1,
            QueueUpdate::Finished { cancelled, error } => {
                self.live.end(Job::Queue, None);
                queue.finished = Some((cancelled, error));
            }
        }
    }

    fn finish_translation_queue(&mut self) {
        let complete = self
            .translation_queue
            .as_ref()
            .is_some_and(|queue| queue.finished.is_some() && queue.pending_saves == 0);
        if complete {
            let queue = self.translation_queue.take().unwrap();
            let (cancelled, error) = queue.finished.unwrap();
            self.translation_failed = cancelled || error.is_some() || queue.save_error.is_some();
            if self.translation_failed {
                self.prepare_pages.clear();
            }
            self.status_msg = if let Some(error) = queue.save_error.or(error) {
                format!(
                    "Saved {} translation(s), but some pages failed. {error}",
                    queue.saved
                )
            } else if cancelled {
                format!("Translation stopped. Saved {} translation(s).", queue.saved)
            } else {
                format!(
                    "Translation finished. Saved {} translation(s).",
                    queue.saved
                )
            };
        }
    }

    fn request_thumbnail(&mut self, ctx: &egui::Context, page: usize) {
        if self.tabs[self.active_tab].thumbnails.contains_key(&page)
            || self.tabs[self.active_tab].in_flight_thumbnails.len() >= THUMBNAIL_JOBS
        {
            return;
        }
        let Some(path) = self.tabs[self.active_tab].current_book.clone() else {
            return;
        };
        let document_id = self.tabs[self.active_tab].document_id;
        if !self.tabs[self.active_tab]
            .in_flight_thumbnails
            .insert((document_id, page))
        {
            return;
        }
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = render_pdf_thumbnail(&path, page);
            let _ = tx.send(BgEvent::ThumbnailReady {
                document_id,
                page,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn trigger_search(&mut self, ctx: &egui::Context) {
        let Some(path) = self.tabs[self.active_tab].current_book.clone() else {
            return;
        };
        let tab_index = self.active_tab;
        self.tabs[tab_index].search_id = self.tabs[tab_index].search_id.wrapping_add(1);
        self.tabs[tab_index].pending_search_jump = None;
        let ocr_pages = self
            .state
            .books
            .get(path.to_string_lossy().as_ref())
            .map(|book| book.ocr_pages.clone())
            .unwrap_or_default();
        let query = self.tabs[self.active_tab].search_query.trim().to_owned();
        if query.is_empty() {
            self.tabs[self.active_tab].search_hits.clear();
            return;
        }
        let epub = self.tabs[self.active_tab].epub.clone();
        let document_id = self.tabs[self.active_tab].document_id;
        let request_id = self.tabs[self.active_tab].search_id;
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        self.status_msg = format!("Searching for {query:?}…");
        std::thread::spawn(move || {
            let result = match epub {
                Some(book) => Ok(book.search(&query)),
                None => ocr::merge_search_hits(search_pdf_pages(&path, &query), &ocr_pages, &query),
            };
            let _ = tx.send(BgEvent::SearchDone {
                document_id,
                request_id,
                query,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        let mut received_any = false;
        while let Ok(ev) = self.bg_rx.try_recv() {
            received_any = true;
            match ev {
                BgEvent::PageRendered {
                    document_id,
                    raster_generation,
                    page,
                    dpi,
                    result,
                } => {
                    self.render_jobs = self.render_jobs.saturating_sub(1);
                    let Some(index) = self.book_index(document_id) else {
                        continue;
                    };
                    let tab = &mut self.tabs[index];
                    if tab.raster_generation != raster_generation {
                        continue;
                    }
                    tab.in_flight_renders.remove(&(page, dpi));
                    match result {
                        Ok(raw) => {
                            if raw.width > 0 && raw.height > 0 {
                                let aspect = raw.height as f32 / raw.width as f32;
                                if tab.page_aspects.insert(page, aspect) != Some(aspect) {
                                    tab.page_metrics_dirty = true;
                                }
                            }
                            tab.raw_cache.insert((page, dpi), raw);
                            if index == self.active_tab {
                                self.evict_distant_caches();
                            }
                        }
                        Err(error) if index == self.active_tab => self.status_msg = error,
                        Err(_) => {}
                    }
                }
                BgEvent::PageTextReady {
                    document_id,
                    page,
                    text,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        let tab = &mut self.tabs[index];
                        if tab.page != page {
                            continue;
                        }
                        let ocr = tab
                            .current_book
                            .as_ref()
                            .and_then(|path| self.state.books.get(path.to_string_lossy().as_ref()))
                            .and_then(|book| book.ocr_pages.get(&page));
                        let text = if let Some(saved) = ocr {
                            saved.clone()
                        } else if let Some(words) = tab.word_cache.get(&page) {
                            pdf_engine::reading_text(text, words)
                        } else {
                            text
                        };
                        tab.apply_page_text(text);
                    }
                }
                BgEvent::PageWordsReady {
                    document_id,
                    page,
                    words,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        let tab = &mut self.tabs[index];
                        tab.in_flight_words.remove(&page);
                        if tab.page == page
                            && tab.extracted_text_ready
                            && !words.is_empty()
                            && !tab
                                .current_book
                                .as_ref()
                                .and_then(|p| self.state.books.get(p.to_string_lossy().as_ref()))
                                .is_some_and(|b| b.ocr_pages.contains_key(&page))
                        {
                            if let Some(text) = pdf_engine::reordered_text(&tab.page_text, &words) {
                                tab.apply_page_text(text);
                            }
                        }
                        tab.word_cache.insert(page, words);
                        tab.tex_cache.retain(|&(p, _, _), _| p != page);
                    }
                }
                BgEvent::PageLinksReady {
                    document_id,
                    page,
                    links,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        if !links.is_empty() {
                            self.tabs[index].annotated_links.insert(page, links);
                        }
                    }
                }
                BgEvent::TocReady {
                    document_id,
                    entries,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        let tab = &mut self.tabs[index];
                        tab.toc_loading = false;
                        tab.toc_entries = entries;
                        tab.toc_expanded.clear();
                        tab.page_references.clear();
                    }
                }
                BgEvent::ThumbnailReady {
                    document_id,
                    page,
                    result,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        let tab = &mut self.tabs[index];
                        tab.in_flight_thumbnails.remove(&(document_id, page));
                        tab.thumbnails.insert(
                            page,
                            result.ok().map(|raw| Thumbnail { raw, texture: None }),
                        );
                    }
                }
                BgEvent::Translated(target, result) => self.apply_translation(target, result),
                BgEvent::PopupTranslated {
                    document_id,
                    popup_id,
                    result,
                } => {
                    if let Some(index) = self.book_index(document_id) {
                        if let Some(popup) = self.tabs[index]
                            .selection_popup
                            .as_mut()
                            .filter(|popup| popup.id == popup_id)
                        {
                            popup.pending = false;
                            popup.result = Some(result);
                        }
                    }
                }
                BgEvent::OcrReady { path, page, result } => self.apply_ocr(path, page, result),
                BgEvent::Prepared {
                    page,
                    engine,
                    previous,
                    result,
                } => self.apply_prepared(page, engine, previous, result),
                BgEvent::Queue(update) => self.update_translation_queue(update),
                BgEvent::VoiceInstalled(result) => self.apply_voice_install(result),
                BgEvent::AiSetup(event) => self.apply_ai_setup(event),
                BgEvent::SaveFailed(error) => self.status_msg = error,
                BgEvent::NotebookPictureReady(key, image) => {
                    self.notebook_picture_ready(ctx, key, image);
                }
                BgEvent::QueuePageSaved(page, result) => {
                    if let Some(queue) = &mut self.translation_queue {
                        queue.pending_saves -= 1;
                        match result {
                            Ok(()) => queue.saved += 1,
                            Err(error) => {
                                queue.save_error =
                                    Some(format!("Could not save page {page}: {error}"));
                                queue.cancelled.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
                BgEvent::CoverReady { key, cover } => self.apply_cover(key, cover),
                BgEvent::SearchDone {
                    document_id,
                    request_id,
                    query,
                    result,
                } => {
                    let Some(index) = self.book_index(document_id) else {
                        continue;
                    };
                    let tab = &mut self.tabs[index];
                    if request_id != tab.search_id {
                        continue;
                    }
                    match result {
                        Ok(hits) => {
                            let unit = if tab.epub.is_some() {
                                "chapters"
                            } else {
                                "pages"
                            };
                            let first = hits.first().copied();
                            let count = hits.len();
                            tab.search_hits = hits;
                            if index == self.active_tab {
                                self.status_msg =
                                    format!("Found {count} matching {unit} for {query:?}.");
                                if let Some(page) = first {
                                    self.jump_to(page);
                                }
                            } else {
                                tab.pending_search_jump = first;
                            }
                        }
                        Err(error) if index == self.active_tab => self.status_msg = error,
                        Err(_) => {}
                    }
                }
            }
        }
        self.finish_translation_queue();
        self.prepare_next_translation(ctx);
        if received_any || self.render_jobs != 0 || self.tabs[self.active_tab].translating {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    fn apply_translation(&mut self, target: TranslationTarget, result: Result<String, String>) {
        let index = self.book_index(target.document_id);
        if target.cache_page {
            self.live
                .end(Job::Page(target.document_id), Some(target.page));
        }
        if let Some(index) = index {
            self.tabs[index].translating = false;
        }
        let visible = index == Some(self.active_tab);
        if target.cache_page && target.engine == translator::BUILT_IN {
            if self
                .state
                .books
                .get(target.path.to_string_lossy().as_ref())
                .is_some_and(|book| book.translations.contains_key(&target.page))
            {
                return;
            }
            if visible && result.is_err() {
                self.prepare_pages.clear();
            }
        }
        match result {
            Ok(text) => {
                if let Some(index) = index {
                    if self.tabs[index].page == target.page {
                        self.tabs[index].translation_output.clone_from(&text);
                    }
                }
                if visible {
                    self.status_msg = "Persian result ready.".to_owned();
                }
                if target.cache_page && !text.trim().is_empty() {
                    let book = self
                        .state
                        .books
                        .entry(target.path.to_string_lossy().into_owned())
                        .or_default();
                    if index.is_some() || !book.translations.contains_key(&target.page) {
                        book.translations.insert(target.page, text);
                        book.translated_by.insert(target.page, target.engine);
                        self.save_state();
                    }
                    if visible {
                        let unit = if epub::is_epub(&target.path) {
                            "chapter"
                        } else {
                            "page"
                        };
                        self.status_msg = format!("Translation saved for {unit} {}.", target.page);
                    }
                }
            }
            Err(error) if visible => self.status_msg = error,
            Err(_) => {}
        }
    }

    fn update_reading_clock(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let (focused, activity) = ctx.input(|input| (input.focused, !input.events.is_empty()));
        let active = focused && self.tabs[self.active_tab].current_book.is_some();
        let elapsed = self.reading_clock.tick(now, active, activity);
        if elapsed > 0 {
            if let Some(key) = self.current_key_str() {
                let book = self.state.books.entry(key).or_default();
                book.reading_seconds = book.reading_seconds.saturating_add(elapsed);
                self.reading_dirty = true;
            }
        }
        if self.reading_dirty && now >= self.next_reading_save {
            self.next_reading_save = now + Duration::from_secs(15);
            self.reading_dirty = false;
            self.save_state();
        }
        if active {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        self.eye_rest_due = self.state.eye_rest_20_20
            && self.reading_clock.eye_rest >= Duration::from_secs(20 * 60);
    }

    fn reading_overview(&self) -> Option<(f32, u64, u64)> {
        let book = self.state.books.get(&self.current_key_str()?)?;
        let chapter_depth = self.tabs[self.active_tab]
            .toc_entries
            .iter()
            .map(|entry| entry.depth)
            .min();
        let chapters = self.tabs[self.active_tab]
            .toc_entries
            .iter()
            .filter(|entry| Some(entry.depth) == chapter_depth)
            .map(|entry| entry.page);
        let last_in_chapter = chapter_last_page(
            self.tabs[self.active_tab].page,
            self.tabs[self.active_tab].page_count,
            chapters,
        );
        let spread_end = if self.tabs[self.active_tab].epub.is_none()
            && self.page_layout() == PageLayout::TwoPage
        {
            spread_start(self.tabs[self.active_tab].page)
                .saturating_add(1)
                .min(self.tabs[self.active_tab].page_count)
        } else {
            self.tabs[self.active_tab].page
        };
        let (fraction, remaining) = if let Some(epub) = &self.tabs[self.active_tab].epub {
            let total_words = epub.total_words;
            let chapter_words = epub
                .chapter(self.tabs[self.active_tab].page)
                .map_or(0, |ch| ch.word_count);
            let scroll = book.epub_scroll.clamp(0.0, 1.0);
            (
                read_fraction(book.epub_words_read, total_words),
                chapter_words as f64 / 300.0 * f64::from(1.0 - scroll),
            )
        } else {
            (
                read_fraction(
                    book.furthest_page.max(spread_end),
                    self.tabs[self.active_tab].page_count,
                ),
                last_in_chapter.saturating_sub(spread_end) as f64,
            )
        };
        let eta = chapter_eta_seconds(remaining, book.pace_seconds, book.pace_pages);
        Some((fraction, eta, book.reading_seconds))
    }

    fn toggle_bookmark(&mut self) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let book = self.state.books.entry(key).or_default();
        if let Some(pos) = book
            .bookmarks
            .iter()
            .position(|&p| p == self.tabs[self.active_tab].page)
        {
            book.bookmarks.remove(pos);
            self.status_msg = format!(
                "Removed bookmark on page {}.",
                self.tabs[self.active_tab].page
            );
        } else {
            book.bookmarks.push(self.tabs[self.active_tab].page);
            book.bookmarks.sort_unstable();
            self.status_msg = format!("Bookmarked page {}.", self.tabs[self.active_tab].page);
        }
        self.save_state();
    }

    fn is_current_page_bookmarked(&self) -> bool {
        self.current_key_str()
            .and_then(|k| self.state.books.get(&k))
            .map(|b| b.bookmarks.contains(&self.tabs[self.active_tab].page))
            .unwrap_or(false)
    }

    fn set_eye_tone(&mut self, ctx: &egui::Context, tone: EyeTone) {
        if self.state.eye_tone != tone {
            self.state.eye_tone = tone;
            ctx.request_repaint();
            self.save_state();
        }
    }

    fn draw_theme_swatches(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for tone in EyeTone::ALL {
                let pal = tone.palette();
                let selected = self.current_eye_profile().tone == tone;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(108.0, 26.0), Sense::click());
                let stroke = if selected {
                    Stroke::new(2.0_f32, pal.accent)
                } else {
                    Stroke::new(1.0_f32, pal.border)
                };
                ui.painter()
                    .rect(rect, Rounding::same(6.0), pal.panel_bg, stroke);
                // Color preview dot
                let dot_center = Pos2::new(rect.min.x + 13.0, rect.center().y);
                ui.painter().circle(
                    dot_center,
                    6.5,
                    pal.swatch,
                    Stroke::new(1.0_f32, pal.accent),
                );
                ui.painter().text(
                    Pos2::new(rect.min.x + 25.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    tone.short_name(),
                    egui::FontId::proportional(12.0),
                    pal.text,
                );
                if resp.on_hover_text(tone.label()).clicked() {
                    self.set_eye_tone(ctx, tone);
                }
            }
        });
    }

    fn draw_eye_care_controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut changed = ui
                .add(
                    egui::Slider::new(&mut self.state.brightness_pct, eye_care::BRIGHTNESS_RANGE)
                        .suffix("%")
                        .text("Brightness"),
                )
                .on_hover_text("Adjust the reader’s brightness. 100% uses the theme’s default.")
                .changed();
            if ui
                .small_button("Reset")
                .on_hover_text("Reset brightness to 100%")
                .clicked()
            {
                self.state.brightness_pct = eye_care::DEFAULT_BRIGHTNESS;
                changed = true;
            }
            if changed {
                self.invalidate_eye_textures();
                self.save_state();
                ctx.request_repaint();
            }
        });
        ui.add_space(8.0);

        ui.strong("Reading themes");
        self.draw_theme_swatches(ctx, ui);
        ui.add_space(8.0);

        ui.strong("Presets");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for preset in SENSITIVE_PRESETS {
                if ui.button(preset.name).on_hover_text(preset.hint).clicked() {
                    self.state.eye_tone = preset.tone;
                    self.state.warmth_pct = preset.warmth_pct;
                    self.state.dimmer_pct = preset.dimmer_pct;
                    self.state.contrast_pct = preset.contrast_pct;
                    self.state.ink_weight_pct = preset.ink_weight_pct;
                    self.state.sharpness = preset.sharpness;
                    self.state.calm_colors = preset.calm_colors;
                    self.state.auto_levels = false;
                    if !self.state.supersample_lanczos {
                        self.state.supersample_lanczos = true;
                        self.invalidate_rasters();
                    }
                    ctx.request_repaint();
                    self.save_state();
                    self.status_msg = format!("Applied preset: {}", preset.name);
                }
            }
            if ui
                .button("Auto Best View")
                .on_hover_text(
                    "Detects laptop backlight brightness, local time of day, and whether this PDF is a clean vector book or faded scan",
                )
                .clicked()
            {
                self.apply_auto_best_eye_view(ctx);
            }
        });
        ui.add_space(8.0);
        let is_pdf = self.tabs[self.active_tab].current_book.is_some()
            && self.tabs[self.active_tab].epub.is_none();
        if is_pdf {
            ui.strong("PDF display");
            ui.horizontal_wrapped(|ui| {
                let mut changed = ui
                    .checkbox(&mut self.state.supersample_lanczos, "HiDPI supersampling")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.state.auto_crop_margins, "Crop PDF margins")
                    .changed();
                if changed {
                    self.invalidate_rasters();
                    self.save_state();
                }
            });
            ui.add_space(8.0);
        }

        if self.current_eye_profile().tone == EyeTone::OriginalColors {
            ui.small("Choose a reading theme to adjust color filters.");
        } else {
            self.draw_eye_filters(ui);
            self.draw_eye_schedule_controls(ctx, ui);
        }
        ui.add_space(8.0);

        ui.strong("Reading aids");
        ui.horizontal_wrapped(|ui| {
            let mut changed = ui
                .checkbox(&mut self.state.reading_ruler, "Reading ruler")
                .changed();
            changed |= ui
                .checkbox(&mut self.state.focus_mask, "Focus spotlight")
                .changed();
            if ui
                .checkbox(&mut self.state.eye_rest_20_20, "20-20-20 eye-rest timer")
                .changed()
            {
                self.reading_clock.eye_rest = Duration::ZERO;
                self.eye_rest_due = false;
                changed = true;
            }
            if changed {
                self.save_state();
            }
        });
    }

    fn draw_eye_schedule_controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let previous = self.state.auto_schedule;
        let schedule = &mut self.state.auto_schedule;
        ui.checkbox(&mut schedule.enabled, "Automatic day/night themes");
        if schedule.enabled {
            ui.horizontal_wrapped(|ui| {
                ui.label("Day starts");
                ui.add(
                    egui::DragValue::new(&mut schedule.day_start_hour)
                        .range(0..=23)
                        .suffix(":00"),
                );
                preset_picker(ui, "Day preset", &mut schedule.day_preset);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Night starts");
                ui.add(
                    egui::DragValue::new(&mut schedule.night_start_hour)
                        .range(0..=23)
                        .suffix(":00"),
                );
                preset_picker(ui, "Night preset", &mut schedule.night_preset);
            });
            ui.small(
                "Uses local time. Scheduled presets take precedence over manual color settings.",
            );
        }
        if previous != *schedule {
            if !previous.enabled {
                self.next_schedule_check = None;
            }
            self.save_state();
            ctx.request_repaint();
        }
    }

    fn draw_eye_filters(&mut self, ui: &mut egui::Ui) {
        ui.strong("Color filters");
        let mut changed = false;
        for (label, slider) in [
            (
                "Text contrast",
                egui::Slider::new(&mut self.state.contrast_pct, -20..=50),
            ),
            (
                "Ink boldness",
                egui::Slider::new(&mut self.state.ink_weight_pct, 75..=160),
            ),
            (
                "Blue-light warmth",
                egui::Slider::new(&mut self.state.warmth_pct, 0..=75),
            ),
            (
                "Dark-room dimmer",
                egui::Slider::new(&mut self.state.dimmer_pct, 0..=45),
            ),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = 88.0;
                ui.label(label);
                changed |= ui.add(slider.suffix("%")).changed();
            });
        }

        ui.label("Text sharpness");
        ui.horizontal_wrapped(|ui| {
            for sharpness in Sharpness::ALL {
                changed |= ui
                    .selectable_value(&mut self.state.sharpness, sharpness, sharpness.label())
                    .changed();
            }
        });
        changed |= ui
            .checkbox(&mut self.state.auto_levels, "Auto-levels for scans")
            .changed();
        changed |= ui
            .checkbox(&mut self.state.calm_colors, "Tone down vivid colors")
            .changed();
        changed |= ui
            .checkbox(
                &mut self.state.preserve_dark_colors,
                "Preserve diagram and code colors in dark mode",
            )
            .changed();

        if ui.small_button("Reset to Book Print Defaults").clicked() {
            self.state.contrast_pct = 0;
            self.state.ink_weight_pct = 100;
            self.state.sharpness = Sharpness::Off;
            self.state.preserve_dark_colors = true;
            self.state.auto_levels = false;
            if !self.state.supersample_lanczos {
                self.state.supersample_lanczos = true;
                self.invalidate_rasters();
            }
            self.state.calm_colors = true;
            self.state.warmth_pct = 0;
            self.state.dimmer_pct = 0;
            changed = true;
        }
        if changed {
            self.invalidate_eye_textures();
            self.save_state();
        }
        ui.add_space(8.0);
    }

    fn active_toc_index(&self) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (idx, item) in self.tabs[self.active_tab].toc_entries.iter().enumerate() {
            if item.page <= self.tabs[self.active_tab].page {
                best = Some(idx);
            } else {
                break;
            }
        }
        best
    }

    fn handle_reading_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        let (close, cycle, backwards) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::CTRL, Key::W),
                input.consume_key(egui::Modifiers::CTRL, Key::Tab),
                input.modifiers.shift,
            )
        });
        if close {
            self.close_tab(self.active_tab);
            return;
        }
        if cycle {
            self.cycle_tabs(backwards);
            return;
        }
        let key_pressed = |key| ctx.input(|input| input.key_pressed(key));
        let (back, forward) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::ALT, Key::ArrowLeft),
                input.consume_key(egui::Modifiers::ALT, Key::ArrowRight),
            )
        });
        if back || forward {
            self.step_history(forward);
            return;
        }
        if self.tabs[self.active_tab].selection_popup.is_some() && key_pressed(Key::Escape) {
            self.clear_selection();
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let (ctrl, shift) = ctx.input(|input| (input.modifiers.ctrl, input.modifiers.shift));
        if self.tabs[self.active_tab].epub.is_some() && !ctrl {
            use epub_view::KeyboardScroll;
            let scroll = if key_pressed(Key::PageDown) || (!shift && key_pressed(Key::Space)) {
                Some(KeyboardScroll::Viewport(0.88))
            } else if key_pressed(Key::PageUp) || (shift && key_pressed(Key::Space)) {
                Some(KeyboardScroll::Viewport(-0.88))
            } else if key_pressed(Key::ArrowDown) || key_pressed(Key::J) {
                Some(KeyboardScroll::Points(115.0))
            } else if key_pressed(Key::ArrowUp) || key_pressed(Key::K) {
                Some(KeyboardScroll::Points(-115.0))
            } else {
                None
            };
            if let Some(scroll) = scroll {
                self.tabs[self.active_tab].epub_view.keyboard_scroll = Some(scroll);
                return;
            }
        }
        if key_pressed(Key::ArrowRight) || key_pressed(Key::PageDown) {
            self.navigate(true);
        } else if key_pressed(Key::ArrowLeft) || key_pressed(Key::PageUp) {
            self.navigate(false);
        } else if !ctrl && key_pressed(Key::J) {
            self.vi_scroll(115.0, true);
        } else if !ctrl && key_pressed(Key::K) {
            self.vi_scroll(-115.0, false);
        } else if !ctrl && key_pressed(Key::Space) {
            if shift {
                self.vi_scroll(-520.0, false);
            } else {
                self.vi_scroll(520.0, true);
            }
        } else if !ctrl && key_pressed(Key::G) {
            let target = if shift {
                self.tabs[self.active_tab].page_count.max(1)
            } else {
                1
            };
            self.jump_to(target);
        } else if !ctrl && key_pressed(Key::Slash) {
            self.tabs[self.active_tab].search_open = true;
        } else if !ctrl && key_pressed(Key::D) {
            self.toggle_day_night(ctx);
        } else if !ctrl && key_pressed(Key::F) {
            let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        } else if !ctrl && key_pressed(Key::Z) {
            self.toggle_zen();
        } else if key_pressed(Key::Escape) {
            self.clear_selection();
        } else if ctrl && key_pressed(Key::F) {
            self.tabs[self.active_tab].search_open = !self.tabs[self.active_tab].search_open;
        } else if ctrl && key_pressed(Key::B) {
            self.state.toc_open = !self.state.toc_open;
            self.save_state();
        } else if ctx.input(|input| {
            (input.modifiers.ctrl && input.key_pressed(Key::C))
                || input.events.contains(&egui::Event::Copy)
        }) {
            let selected = &self.tabs[self.active_tab].selected_text;
            let copy = if selected.is_empty() {
                self.cached_ocr_text()
            } else {
                Some(selected.as_str())
            };
            if let Some(text) = copy {
                ctx.copy_text(text.to_owned());
                self.status_msg = if selected.is_empty() {
                    "Copied OCR text."
                } else {
                    "Copied selection."
                }
                .to_owned();
            }
        }
    }

    fn vi_scroll(&mut self, delta_y: f32, forward: bool) {
        if self.tabs[self.active_tab].current_book.is_none() {
            return;
        }
        if self.tabs[self.active_tab].epub.is_none() && self.page_layout() == PageLayout::Continuous
        {
            let tab = &mut self.tabs[self.active_tab];
            tab.canvas_offset.y = (tab.canvas_offset.y + delta_y).max(0.0);
        } else {
            self.navigate(forward);
        }
    }

    fn apply_auto_best_eye_view(&mut self, ctx: &egui::Context) {
        let hour = eye_care::local_hour();
        let backlight = eye_care::read_backlight_percent();
        let tab = &self.tabs[self.active_tab];
        let page_analysis = tab
            .raw_cache
            .iter()
            .find(|((p, _), _)| *p == tab.page)
            .map(|(_, raw)| eye_care::analyze_page_rgba(&raw.rgba, raw.width, raw.height));

        let rec = eye_care::recommend_best_eye_view(hour, backlight, page_analysis);
        let crop_changed = self.state.auto_crop_margins != rec.recommend_crop_margins;
        self.state.auto_schedule.enabled = false;
        self.state.eye_tone = rec.tone;
        self.state.warmth_pct = rec.warmth_pct;
        self.state.dimmer_pct = rec.dimmer_pct;
        self.state.contrast_pct = rec.contrast_pct;
        self.state.ink_weight_pct = rec.ink_weight_pct;
        self.state.sharpness = rec.sharpness;
        self.state.auto_levels = rec.auto_levels;
        self.state.calm_colors = rec.calm_colors;
        self.state.supersample_lanczos = true;
        if page_analysis.is_some() && crop_changed {
            self.state.auto_crop_margins = rec.recommend_crop_margins;
            self.invalidate_rasters();
        }
        self.sync_eye_visuals(ctx);
        self.invalidate_eye_textures();
        self.save_state();
        ctx.request_repaint();
        self.status_msg = rec.reason;
    }

    fn toggle_day_night(&mut self, ctx: &egui::Context) {
        let is_currently_dark = self.current_eye_profile().tone.palette().is_dark;
        let choice = if is_currently_dark {
            self.state.auto_schedule.day_preset
        } else {
            self.state.auto_schedule.night_preset
        };
        let preset = choice.preset();
        self.state.auto_schedule.enabled = false;
        self.state.eye_tone = preset.tone;
        self.state.warmth_pct = preset.warmth_pct;
        self.state.dimmer_pct = preset.dimmer_pct;
        self.state.contrast_pct = preset.contrast_pct;
        self.state.ink_weight_pct = preset.ink_weight_pct;
        self.state.sharpness = preset.sharpness;
        self.state.calm_colors = preset.calm_colors;
        self.sync_eye_visuals(ctx);
        self.invalidate_eye_textures();
        self.save_state();
        self.status_msg = format!("Switched to {} (press D to toggle Day/Night).", preset.name);
    }

    fn toggle_zen(&mut self) {
        let entering_zen = self.state.toc_open || self.side_open;
        self.state.toc_open = !entering_zen;
        self.side_open = !entering_zen;
        self.save_state();
    }
}

fn toc_has_children(entries: &[TocEntry], index: usize) -> bool {
    entries
        .get(index + 1)
        .is_some_and(|next| next.depth > entries[index].depth)
}

fn draw_persian(ui: &mut egui::Ui, text: &str) {
    let max_chars = (ui.available_width() / 8.2).floor() as usize;
    for (rtl, line) in persian_bidi::format_persian_for_egui(text, max_chars) {
        if line.is_empty() {
            ui.add_space(8.0);
        } else {
            let align = if rtl {
                egui::Align::Max
            } else {
                egui::Align::Min
            };
            ui.with_layout(egui::Layout::top_down(align), |ui| {
                ui.label(RichText::new(line).size(if rtl { 16.0 } else { 14.5 }));
            });
        }
    }
}

fn preset_picker(ui: &mut egui::Ui, id: &str, selected: &mut PresetChoice) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected.preset().name)
        .show_ui(ui, |ui| {
            for choice in PresetChoice::ALL {
                ui.selectable_value(selected, choice, choice.preset().name);
            }
        });
}

impl eframe::App for SmartPdfReaderApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let profile = self.current_eye_profile();
        display_palette(profile, self.theme_blend())
            .canvas_bg
            .to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw_frame(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_read_aloud();
        if let Some(queue) = &self.translation_queue {
            queue.cancelled.store(true, Ordering::Relaxed);
        }
        self.stop_preparing();
        libre::stop();
        offline_model::stop();
        self.save_state();
    }
}

impl SmartPdfReaderApp {
    fn draw_frame(&mut self, ctx: &egui::Context) {
        self.poll_read_aloud(ctx);
        self.update_eye_schedule(ctx);
        self.sync_eye_visuals(ctx);
        self.poll_notebook_save(ctx);
        if let Some(deadline) = self.tabs[self.active_tab].pending_zoom_save {
            let delay = deadline.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                self.tabs[self.active_tab].pending_zoom_save = None;
                self.save_state();
            } else {
                ctx.request_repaint_after(delay);
            }
        }

        self.update_reading_clock(ctx);
        self.poll_background(ctx);

        let ctrl = egui::Modifiers::CTRL;
        let (fit_key, zoom_in, zoom_out) = ctx.input_mut(|input| {
            (
                input.consume_key(ctrl, egui::Key::Num0),
                input.consume_key(ctrl, egui::Key::Equals)
                    || input.consume_key(ctrl, egui::Key::Plus),
                input.consume_key(ctrl, egui::Key::Minus),
            )
        });
        if self.tabs[self.active_tab].epub.is_none()
            && self.tabs[self.active_tab].current_book.is_some()
        {
            if fit_key {
                self.set_fit_width(true);
            } else if zoom_in || zoom_out {
                let current_width = self.tabs[self.active_tab]
                    .canvas_geometry
                    .map_or(ZOOM_BASE_WIDTH, |g| g.page_width);
                self.zoom_by(if zoom_in { 1.12 } else { 1.0 / 1.12 }, current_width);
            }
        }

        self.handle_reading_shortcuts(ctx);

        let profile = self.current_eye_profile();
        let palette = display_palette(profile, self.theme_blend());

        // Minimal GNOME Document Viewer-style header bar.
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::symmetric(10.0, 5.0)),
            )
            .show(ctx, |ui| {
                self.draw_reader_toolbar(ctx, ui);

                // Quick collapsible Eye-Protection palette strip (matching Academy Reading Comfort)
                if self.tabs[self.active_tab].current_book.is_some() && self.eye_bar_open {
                    ui.separator();
                    self.draw_eye_care_controls(ctx, ui);
                }

                // 20-20-20 Eye-Rest reminder banner
                if self.tabs[self.active_tab].current_book.is_some() && self.eye_rest_due {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.colored_label(
                        palette.accent,
                        "20-20-20 Eye Rest: Look at something 20 feet (6m) away for 20 seconds.",
                    );
                        if ui.small_button("Done — Reset 20m Timer").clicked() {
                            self.reading_clock.eye_rest = Duration::ZERO;
                            self.eye_rest_due = false;
                        }
                    });
                }

                if self.tabs[self.active_tab].search_open {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Find in Book");
                        let r =
                            ui.text_edit_singleline(&mut self.tabs[self.active_tab].search_query);
                        if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || ui.button("Search").clicked()
                        {
                            self.trigger_search(ctx);
                        }
                        if !self.tabs[self.active_tab].search_hits.is_empty() {
                            ui.label(format!(
                                "Matches ({})",
                                self.tabs[self.active_tab].search_hits.len()
                            ));
                            let mut jump_to = None;
                            for &hit_page in self.tabs[self.active_tab].search_hits.iter().take(12)
                            {
                                if ui.small_button(format!("{hit_page}")).clicked() {
                                    jump_to = Some(hit_page);
                                }
                            }
                            if let Some(hit_page) = jump_to {
                                self.jump_to(hit_page);
                            }
                        }
                    });
                }
            });

        self.draw_tab_bar(ctx);

        // Paint the three-point progress track flush with the bottom edge.
        let reading = self.reading_overview();
        if let Some((fraction, _, _)) = reading {
            egui::TopBottomPanel::bottom("reading-progress")
                .exact_height(3.0)
                .frame(egui::Frame::none().fill(palette.canvas_bg))
                .show(ctx, |ui| {
                    progress_line(ui, ui.max_rect(), fraction, palette)
                });
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some((fraction, eta, total)) = reading {
                    ui.label(persian_bidi::reorder_line_for_egui(
                        &self.tabs[self.active_tab].title,
                    ))
                    .on_hover_text(format!(
                        "{} · Warmth {}% · Dimmer {}%",
                        profile.tone.short_name(),
                        profile.warmth_pct,
                        profile.dimmer_pct
                    ));
                    ui.separator();
                    let eta_label = if self.tabs[self.active_tab].toc_entries.is_empty() {
                        "left in book"
                    } else {
                        "left in chapter"
                    };
                    ui.label(format!(
                        "{:.0}% read · ~{} {eta_label} · Session {}",
                        fraction * 100.0,
                        short_duration(eta, true),
                        short_duration(self.reading_clock.session.as_secs(), false)
                    ))
                    .on_hover_text(format!(
                        "Reading time for this book · {}",
                        short_duration(total, false)
                    ));
                    if self.state.eye_rest_20_20 {
                        let remaining =
                            (20_u64 * 60).saturating_sub(self.reading_clock.eye_rest.as_secs());
                        let label = if remaining == 0 {
                            "Eye rest due".to_owned()
                        } else {
                            format!("Eye rest in {:02}:{:02}", remaining / 60, remaining % 60)
                        };
                        ui.separator();
                        ui.label(label);
                    }
                }
                if let Some(queue) = &self.translation_queue {
                    ui.separator();
                    ui.label(ai_setup::queue_label(queue));
                }
                if !self.status_msg.is_empty() {
                    if reading.is_some() {
                        ui.separator();
                    }
                    ui.label(&self.status_msg);
                }
            });
        });

        let document_id = self.tabs[self.active_tab].document_id;
        // Left Collapsible Table of Contents & Bookmarks Sidebar (GNOME Papers layout with bottom switcher)
        let notebook_open = self.side_open && self.side_tab == SideTab::Notebook;
        if self.state.toc_open && self.tabs[self.active_tab].current_book.is_some()
            && !(notebook_open && ctx.screen_rect().width() < 760.0) {
            egui::SidePanel::left("toc_panel")
                .resizable(true)
                .default_width(250.0)
                .min_width(180.0)
                .max_width(420.0)
                .frame(
                    egui::Frame::side_top_panel(&ctx.style())
                        .fill(palette.panel_bg)
                        .inner_margin(egui::Margin::symmetric(8.0, 8.0)),
                )
                .show(ctx, |ui| {
                    // Bottom segmented switcher (Thumbnails | Contents | Bookmarks) like GNOME Document Viewer
                    egui::TopBottomPanel::bottom(egui::Id::new(("toc-switcher", document_id)))
                        .frame(
                            egui::Frame::none()
                                .fill(palette.panel_bg)
                                .inner_margin(egui::Margin::symmetric(2.0, 4.0)),
                        )
                        .show_inside(ui, |ui| {
                            ui.separator();
                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                if self.tabs[self.active_tab].epub.is_none()
                                    && ui
                                        .selectable_value(
                                            &mut self.tabs[self.active_tab].left_tab,
                                            LeftTab::Thumbnails,
                                            "Thumbnails",
                                        )
                                        .changed()
                                {
                                    self.tabs[self.active_tab].thumbnail_jump = true;
                                }
                                ui.selectable_value(
                                    &mut self.tabs[self.active_tab].left_tab,
                                    LeftTab::Toc,
                                    "Contents",
                                );
                                ui.selectable_value(
                                    &mut self.tabs[self.active_tab].left_tab,
                                    LeftTab::Bookmarks,
                                    "Bookmarks",
                                );
                            });
                        });

                    match self.tabs[self.active_tab].left_tab {
                        LeftTab::Thumbnails => self.draw_thumbnails(ctx, ui, profile),
                        LeftTab::Toc => self.draw_contents(ui, palette),
                        LeftTab::Bookmarks => {
                            let bookmarks: Vec<usize> = self
                                .current_key_str()
                                .and_then(|k| self.state.books.get(&k))
                                .map(|b| b.bookmarks.clone())
                                .unwrap_or_default();

                            if bookmarks.is_empty() {
                                ui.colored_label(
                                    palette.muted,
                                    "No bookmarks yet.\nOpen Tools → Bookmark to save this location.",
                                );
                            } else {
                                let mut jump_to = None;
                                let mut remove_bm = None;
                                egui::ScrollArea::vertical()
                                    .id_salt(("bm-scroll", document_id))
                                    .show(ui, |ui| {
                                        for p in bookmarks {
                                            ui.horizontal(|ui| {
                                                let is_cur = p == self.tabs[self.active_tab].page;
                                                if ui
                                                    .selectable_label(is_cur, format!("{} {p}", if self.tabs[self.active_tab].epub.is_some() { "Chapter" } else { "Page" }))
                                                    .clicked()
                                                {
                                                    jump_to = Some(p);
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui.small_button("Remove").clicked() {
                                                            remove_bm = Some(p);
                                                        }
                                                    },
                                                );
                                            });
                                        }
                                    });
                                if let Some(p) = jump_to {
                                    self.jump_to(p);
                                }
                                if let Some(p) = remove_bm {
                                    if let Some(key) = self.current_key_str() {
                                        if let Some(book) = self.state.books.get_mut(&key) {
                                            book.bookmarks.retain(|&x| x != p);
                                            self.save_state();
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
        }

        // Right Study / Translation / Notes / Eye-Care / Settings Panel
        if self.side_open
            && self.tabs[self.active_tab].current_book.is_some()
            && (!self.tabs[self.active_tab].bilingual_split || notebook_open)
        {
            let max_width = (ctx.available_rect().width() * 0.51).clamp(145.0, 540.0);
            let min_width = 200.0_f32.min(max_width);
            let panel = if notebook_open {
                let width = self.state.notebook_width.unwrap_or(350.0).clamp(min_width, max_width);
                egui::SidePanel::right("notebook_panel").resizable(false).exact_width(width)
            } else {
                egui::SidePanel::right("study_panel").resizable(true)
                    .default_width(370.0).min_width(270.0).max_width(440.0)
            };
            let panel = panel.show(ctx, |panel| {
                    // Keep content at the chosen panel width even when a widget needs more room.
                    let bounds = panel.available_rect_before_wrap();
                    panel.allocate_rect(bounds, Sense::hover());
                    let mut content = panel.new_child(egui::UiBuilder::new().max_rect(bounds));
                    content.set_clip_rect(panel.clip_rect().intersect(bounds));
                    let ui = &mut content;
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.side_tab, SideTab::Translate, "Translate");
                        ui.selectable_value(&mut self.side_tab, SideTab::EyeCare, "Eye Care");
                        ui.selectable_value(&mut self.side_tab, SideTab::Notes, "Notes");
                        ui.selectable_value(&mut self.side_tab, SideTab::Notebook, "Notebook");
                        ui.selectable_value(&mut self.side_tab, SideTab::Vocab, "Vocab");
                        ui.selectable_value(&mut self.side_tab, SideTab::Settings, "AI Setup");
                    });
                    ui.separator();

                    if notebook_open && self.side_tab != SideTab::Notebook {
                        self.tabs[self.active_tab].bilingual_split = false;
                    }
                    match self.side_tab {
                        SideTab::Translate => {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(!self.tabs[self.active_tab].translating, egui::Button::new(if self.tabs[self.active_tab].epub.is_some() { "Translate Chapter" } else { "Translate Page" }))
                                    .clicked()
                                {
                                    self.trigger_translation(ctx, false);
                                }
                                if ui
                                    .add_enabled(!self.tabs[self.active_tab].translating, egui::Button::new("Explain Simply"))
                                    .clicked()
                                {
                                    self.trigger_translation(ctx, true);
                                }
                            });

                            self.draw_queue_controls(ctx, ui);
                            if self.page_is_scanned() {
                                self.draw_ocr_controls(ctx, ui);
                            }

                            ui.collapsing("More", |ui| {
                                self.draw_dictionary(ui);
                                ui.separator();
                                self.draw_next_pages(ctx, ui);
                                if !self.page_is_scanned() {
                                    self.draw_ocr_controls(ctx, ui);
                                }
                                ui.separator();
                                ui.label("Text to translate (you can shorten it)");
                                egui::ScrollArea::vertical()
                                    .id_salt(("src-text-scroll", document_id))
                                    .max_height(130.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(&mut self.tabs[self.active_tab].selection_text)
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(5),
                                        );
                                    });
                            });

                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.label(if self.tabs[self.active_tab].translating {
                                    "Persian Translation (working…):"
                                } else {
                                    "Persian output:"
                                });
                                if !self.tabs[self.active_tab].translation_output.trim().is_empty()
                                    && ui.small_button("Copy Persian").clicked()
                                {
                                    ctx.copy_text(self.tabs[self.active_tab].translation_output.clone());
                                    self.status_msg = "Copied Persian translation to clipboard.".to_string();
                                }
                                self.notebook_paragraph_menu(ui, self.tabs[self.active_tab].page);
                            });
                            ui.add_space(4.0);

                            egui::Frame::group(ui.style())
                                .fill(palette.widget_bg)
                                .stroke(Stroke::new(1.0_f32, palette.border))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::same(10.0))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(("tr-out-scroll", document_id))
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if self.tabs[self.active_tab].translation_output.trim().is_empty() {
                                                ui.colored_label(
                                                    palette.muted,
                                                    "Select text on the PDF or press Translate to see the Persian here.",
                                                );
                                            } else {
                                                draw_persian(ui, &self.tabs[self.active_tab].translation_output);
                                            }
                                        });
                                });
                        }
                        SideTab::EyeCare => {
                            egui::ScrollArea::vertical()
                                .id_salt("eyecare-tab-scroll")
                                .show(ui, |ui| self.draw_eye_care_controls(ctx, ui));
                        }
                        SideTab::Notes => self.draw_notes(ui, palette),
                        SideTab::Notebook => self.draw_notebook(ui, palette),
                        SideTab::Vocab => self.draw_vocabulary(ui),
                        SideTab::Settings => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings-tab-scroll")
                                .show(ui, |ui| self.draw_settings(ctx, ui));
                        }
                    }
                });
            if notebook_open {
                self.resize_notebook(ctx, panel.response.rect, min_width, max_width, palette);
            }
        }

        let canvas_bg = palette.canvas_bg;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(canvas_bg))
            .show(ctx, |ui| {
                if self.tabs[self.active_tab].current_book.is_none() {
                    self.draw_bookshelf(ctx, ui, palette);
                } else if self.tabs[self.active_tab].bilingual_split {
                    self.draw_bilingual(ctx, ui, palette);
                } else {
                    self.draw_document(ctx, ui, palette);
                }
            });
        self.draw_selection_popup(ctx);
        self.draw_voice_question(ctx);
    }

    fn draw_contents(&mut self, ui: &mut egui::Ui, palette: ThemePalette) {
        let active = self.active_toc_index();
        let tab = &mut self.tabs[self.active_tab];
        let filter_width = (ui.available_width() - 4.0).max(120.0);
        ui.add(
            egui::TextEdit::singleline(&mut tab.toc_filter)
                .hint_text("Filter chapters…")
                .desired_width(filter_width),
        );
        if tab.toc_loading {
            ui.label("Loading Table of Contents…");
            return;
        }
        if tab.toc_entries.is_empty() {
            ui.colored_label(palette.muted, "This book has no Table of Contents.");
            return;
        }

        let needle = tab.toc_filter.trim().to_lowercase();
        let filtering = !needle.is_empty();
        let mut collapsed = None;
        let mut visible = Vec::new();
        for (index, entry) in tab.toc_entries.iter().enumerate() {
            if filtering {
                if entry.title.to_lowercase().contains(&needle) {
                    visible.push(index);
                }
                continue;
            }
            if collapsed.is_some_and(|depth| entry.depth > depth) {
                continue;
            }
            visible.push(index);
            collapsed = (toc_has_children(&tab.toc_entries, index)
                && !tab.toc_expanded.contains(&index))
            .then_some(entry.depth);
        }
        let active = if filtering {
            active
        } else {
            active.and_then(|active| {
                visible
                    .iter()
                    .rev()
                    .find(|&&index| index <= active)
                    .copied()
            })
        };

        let mut jump = None;
        egui::ScrollArea::vertical()
            .id_salt(("toc-scroll", tab.document_id))
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 22.0;
                ui.spacing_mut().button_padding = Vec2::new(5.0, 3.0);
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                for index in visible {
                    let entry = &tab.toc_entries[index];
                    let selected = active == Some(index);
                    let row_frame = egui::Frame::none()
                        .fill(if selected {
                            palette.widget_hover
                        } else {
                            Color32::TRANSPARENT
                        })
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(4.0, 2.0));
                    ui.push_id(index, |ui| {
                        row_frame.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(entry.depth.min(4) as f32 * 12.0);
                                if !filtering && toc_has_children(&tab.toc_entries, index) {
                                    let expanded = tab.toc_expanded.contains(&index);
                                    if ui
                                        .add_sized(
                                            [16.0, 20.0],
                                            egui::Button::new(
                                                RichText::new(if expanded { "−" } else { "+" })
                                                    .size(12.0)
                                                    .color(palette.muted),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text(if expanded {
                                            "Collapse chapter"
                                        } else {
                                            "Expand chapter"
                                        })
                                        .clicked()
                                    {
                                        if expanded {
                                            tab.toc_expanded.remove(&index);
                                        } else {
                                            tab.toc_expanded.insert(index);
                                        }
                                        ui.ctx().request_repaint();
                                    }
                                } else {
                                    ui.add_space(16.0);
                                }
                                let mut text = RichText::new(persian_bidi::reorder_line_for_egui(
                                    &entry.title,
                                ))
                                .size(13.0);
                                if selected || entry.depth == 0 {
                                    text = text.strong();
                                }
                                if selected {
                                    text = text.color(palette.text);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.colored_label(
                                            palette.muted,
                                            RichText::new(entry.page.to_string()).size(12.0),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.style_mut().wrap_mode =
                                                    Some(egui::TextWrapMode::Truncate);
                                                if ui
                                                    .add(egui::Button::new(text).frame(false))
                                                    .on_hover_text(&entry.title)
                                                    .clicked()
                                                {
                                                    jump = Some(entry.page);
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                        });
                    });
                }
            });
        if let Some(page) = jump {
            self.jump_to(page);
        }
    }

    fn draw_reader_toolbar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let tab = &self.tabs[self.active_tab];
        if tab.current_book.is_none() {
            return;
        }
        let is_epub = tab.epub.is_some();
        let compact = ui.available_width() < 700.0;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 5.0;
            }
            if ui
                .selectable_label(self.state.toc_open, "Contents")
                .on_hover_text("Toggle Table of Contents & Bookmarks (Ctrl+B)")
                .clicked()
            {
                self.state.toc_open = !self.state.toc_open;
                self.save_state();
            }
            if !compact {
                ui.separator();
            }
            if ui
                .button("<")
                .on_hover_text("Previous page or chapter")
                .clicked()
            {
                self.navigate(false);
            }
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.tabs[self.active_tab].page_input)
                    .desired_width(36.0)
                    .horizontal_align(egui::Align::Center),
            );
            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                if let Ok(page) = self.tabs[self.active_tab].page_input.trim().parse() {
                    self.jump_to(page);
                }
            }
            ui.label(format!("/ {}", self.tabs[self.active_tab].page_count));
            if ui
                .button(">")
                .on_hover_text("Next page or chapter")
                .clicked()
            {
                self.navigate(true);
            }
            if !compact {
                self.draw_find_toggle(ui);
            }
            if !is_epub && !compact {
                ui.separator();
                self.draw_pdf_zoom(ui);
            }
            ui.menu_button("View", |ui| self.draw_view_menu(ctx, ui, is_epub, compact));
            if !compact {
                ui.separator();
            }
            let accent = self.current_eye_profile().tone.palette().accent;
            let split = self.tabs[self.active_tab].bilingual_split;
            if ui
                .add(main_button("Translate", split, accent))
                .on_hover_text("Show this page in Persian beside the original")
                .clicked()
            {
                self.tabs[self.active_tab].bilingual_split = !split;
                if !split {
                    self.translate_open_page(ctx);
                }
            }
            self.draw_listen_button(ui, ctx, accent);
            if !compact {
                ui.separator();
            }
            if !compact {
                self.draw_study_toggle(ui);
            }
            ui.menu_button("Tools", |ui| self.draw_reader_tools(ctx, ui, compact));
        });
    }

    fn draw_floating_pdf_pills(
        &mut self,
        ctx: &egui::Context,
        canvas_rect: Rect,
        palette: ThemePalette,
    ) {
        if canvas_rect.width() < 420.0 || canvas_rect.height() < 240.0 {
            return;
        }
        let tab = &self.tabs[self.active_tab];
        let current_width = tab
            .canvas_geometry
            .map_or(ZOOM_BASE_WIDTH, |g| g.page_width);
        let document_id = tab.document_id;
        let anchor = Pos2::new(canvas_rect.max.x - 48.0, canvas_rect.max.y - 128.0);
        egui::Area::new(egui::Id::new(("floating-pdf-pills", document_id)))
            .fixed_pos(anchor)
            .interactable(true)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 8.0);
                let pill_btn = |ui: &mut egui::Ui, label: &str, tip: &str| {
                    ui.add_sized(
                        [34.0, 34.0],
                        egui::Button::new(RichText::new(label).size(15.0).color(palette.text))
                            .fill(palette.panel_bg.linear_multiply(0.96))
                            .stroke(Stroke::new(0.8_f32, palette.border))
                            .rounding(Rounding::same(17.0)),
                    )
                    .on_hover_text(tip)
                };
                if pill_btn(ui, "+", "Zoom in (Ctrl+=)").clicked() {
                    self.zoom_by(1.12, current_width);
                }
                if pill_btn(ui, "-", "Zoom out (Ctrl+-)").clicked() {
                    self.zoom_by(1.0 / 1.12, current_width);
                }
                let notes_tip = if self.tabs[self.active_tab].text_selection.is_some() {
                    "Add note for selection"
                } else {
                    "Open Highlights & Notes"
                };
                if pill_btn(ui, "N", notes_tip).clicked() {
                    if self.tabs[self.active_tab].text_selection.is_some() {
                        self.start_selection_note();
                    } else {
                        self.tabs[self.active_tab].bilingual_split = false;
                        self.side_open = true;
                        self.side_tab = SideTab::Notes;
                    }
                }
            });
    }

    fn draw_pdf_zoom(&mut self, ui: &mut egui::Ui) {
        let tab = &self.tabs[self.active_tab];
        let current_width = tab
            .canvas_geometry
            .map_or(ZOOM_BASE_WIDTH, |g| g.page_width);
        if ui.button("-").on_hover_text("Zoom out (Ctrl+-)").clicked() {
            self.zoom_by(1.0 / 1.12, current_width);
        }
        let tab = &self.tabs[self.active_tab];
        if tab.fit_width {
            ui.label("Fit").on_hover_text("Fit Width (Ctrl+0)");
        } else {
            ui.label(format!("{:.0}%", tab.zoom_percent));
        }
        if ui.button("+").on_hover_text("Zoom in (Ctrl+=)").clicked() {
            self.zoom_by(1.12, current_width);
        }
    }

    fn draw_view_menu(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        is_epub: bool,
        compact: bool,
    ) {
        if is_epub {
            ui.horizontal_wrapped(|ui| self.epub_view_controls(ui));
        } else {
            for (layout, label) in [
                (PageLayout::Continuous, "Continuous"),
                (PageLayout::Single, "Single Page"),
                (PageLayout::TwoPage, "Two-Page"),
            ] {
                if ui
                    .selectable_label(self.page_layout() == layout, label)
                    .clicked()
                {
                    self.select_layout(layout);
                    ui.close_menu();
                }
            }
            if compact {
                ui.horizontal(|ui| self.draw_pdf_zoom(ui));
            }
            if ui
                .selectable_label(self.tabs[self.active_tab].fit_width, "Fit Width")
                .on_hover_text("Ctrl+0")
                .clicked()
            {
                self.set_fit_width(!self.tabs[self.active_tab].fit_width);
                ui.close_menu();
            }
            if ui
                .selectable_label(self.state.auto_crop_margins, "Crop Margins")
                .clicked()
            {
                self.state.auto_crop_margins = !self.state.auto_crop_margins;
                self.invalidate_rasters();
                self.save_state();
                ui.close_menu();
            }
            if ui
                .selectable_label(
                    self.state.eye_tone == EyeTone::OriginalColors,
                    "Original Colors",
                )
                .on_hover_text("Display the PDF’s original colors on a dark background")
                .clicked()
            {
                self.set_eye_tone(ctx, EyeTone::OriginalColors);
                ui.close_menu();
            }
        }
        ui.separator();
        if ui.button("Auto View").on_hover_text(
            "Choose an eye-care view using screen brightness, the time and PDF page characteristics",
        ).clicked() {
            self.apply_auto_best_eye_view(ctx);
            ui.close_menu();
        }
        let theme = self.current_eye_profile().tone.short_name();
        if ui
            .selectable_label(self.eye_bar_open, format!("Eye Care: {theme}"))
            .clicked()
        {
            self.eye_bar_open = !self.eye_bar_open;
            ui.close_menu();
        }
        if ui
            .selectable_label(!self.state.toc_open && !self.side_open, "Zen")
            .on_hover_text("Z")
            .clicked()
        {
            self.toggle_zen();
            ui.close_menu();
        }
        let is_fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
        if ui
            .selectable_label(is_fullscreen, "Fullscreen")
            .on_hover_text("F")
            .clicked()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_fullscreen));
            ui.close_menu();
        }
    }

    fn draw_study_toggle(&mut self, ui: &mut egui::Ui) {
        if ui
            .selectable_label(
                self.side_open && (!self.tabs[self.active_tab].bilingual_split || self.side_tab == SideTab::Notebook),
                "Study",
            )
            .on_hover_text("Open study tools and notebook")
            .clicked()
        {
            if self.tabs[self.active_tab].bilingual_split && self.side_tab != SideTab::Notebook {
                self.tabs[self.active_tab].bilingual_split = false;
                self.side_open = true;
            } else {
                self.side_open = !self.side_open;
            }
        }
    }

    fn draw_find_toggle(&mut self, ui: &mut egui::Ui) {
        if ui
            .selectable_label(self.tabs[self.active_tab].search_open, "Find")
            .on_hover_text("Find in book (Ctrl+F)")
            .clicked()
        {
            self.tabs[self.active_tab].search_open = !self.tabs[self.active_tab].search_open;
        }
    }

    fn draw_reader_tools(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, compact: bool) {
        if compact {
            self.draw_study_toggle(ui);
            self.draw_find_toggle(ui);
        }
        self.notebook_pdf_figure_menu(ui);
        for (forward, label, shortcut) in
            [(false, "Back", "Alt+Left"), (true, "Forward", "Alt+Right")]
        {
            let history = &self.tabs[self.active_tab].jump_history;
            let available = if forward {
                !history.forward_stack.is_empty()
            } else {
                !history.back_stack.is_empty()
            };
            if ui
                .add_enabled(available, egui::Button::new(label).shortcut_text(shortcut))
                .clicked()
            {
                self.step_history(forward);
                ui.close_menu();
            }
        }
        ui.separator();
        let bookmarked = self.is_current_page_bookmarked();
        if ui
            .selectable_label(
                bookmarked,
                if bookmarked { "Bookmarked" } else { "Bookmark" },
            )
            .clicked()
        {
            self.toggle_bookmark();
            ui.close_menu();
        }
        ui.horizontal(|ui| self.draw_listen_controls(ui, ctx));
    }

    fn draw_document(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, palette: ThemePalette) {
        let canvas_rect = ui.max_rect();
        if self.tabs[self.active_tab].epub.is_some() {
            self.draw_epub(ctx, ui, palette);
        } else {
            self.draw_canvas(ctx, ui, palette);
            self.draw_floating_pdf_pills(ctx, canvas_rect, palette);
        }

        // Academy Reading Ruler & Focus Spotlight Mask (reduces surrounding page glare)
        if self.state.reading_ruler || self.state.focus_mask {
            if let Some(pointer) = ctx.pointer_hover_pos() {
                if canvas_rect.contains(pointer) {
                    let painter = ui.painter();
                    if self.state.focus_mask {
                        let half_h = 54.0;
                        let top_y = (pointer.y - half_h).max(canvas_rect.min.y);
                        let bot_y = (pointer.y + half_h).min(canvas_rect.max.y);
                        let veil = Color32::from_black_alpha(if palette.is_dark { 90 } else { 52 });
                        if top_y > canvas_rect.min.y {
                            painter.rect_filled(
                                Rect::from_min_max(
                                    canvas_rect.min,
                                    Pos2::new(canvas_rect.max.x, top_y),
                                ),
                                Rounding::ZERO,
                                veil,
                            );
                        }
                        if bot_y < canvas_rect.max.y {
                            painter.rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(canvas_rect.min.x, bot_y),
                                    canvas_rect.max,
                                ),
                                Rounding::ZERO,
                                veil,
                            );
                        }
                    }
                    if self.state.reading_ruler {
                        let band = Rect::from_min_max(
                            Pos2::new(canvas_rect.min.x, (pointer.y - 20.0).max(canvas_rect.min.y)),
                            Pos2::new(canvas_rect.max.x, (pointer.y + 20.0).min(canvas_rect.max.y)),
                        );
                        painter.rect_filled(
                            band,
                            Rounding::ZERO,
                            palette.accent.linear_multiply(0.10),
                        );
                        let line_stroke =
                            Stroke::new(1.0_f32, palette.accent.linear_multiply(0.42));
                        painter.line_segment(
                            [
                                Pos2::new(band.min.x, band.min.y),
                                Pos2::new(band.max.x, band.min.y),
                            ],
                            line_stroke,
                        );
                        painter.line_segment(
                            [
                                Pos2::new(band.min.x, band.max.y),
                                Pos2::new(band.max.x, band.max.y),
                            ],
                            line_stroke,
                        );
                    }
                    ctx.request_repaint();
                }
            }
        }
    }
}

fn configure_comfortable_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(9.0, 5.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(14.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(13.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(20.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(12.0, egui::FontFamily::Proportional),
    );
    ctx.set_style(style);
}

fn install_ui_and_persian_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    fonts.font_data.insert(
        "NotoSans".to_owned(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")),
    );
    fonts.font_data.insert(
        "Vazirmatn".to_owned(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/Vazirmatn-Regular.ttf")),
    );
    let mut code_fonts = fonts.families[&egui::FontFamily::Monospace].clone();
    code_fonts.extend(["NotoSans".to_owned(), "Vazirmatn".to_owned()]);
    fonts
        .families
        .insert(epub_view::code_font_family(), code_fonts);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .splice(0..0, ["NotoSans".to_owned(), "Vazirmatn".to_owned()]);
    }

    ctx.set_fonts(fonts);
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/betelgeuse.png");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let initial_books = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 880.0])
        .with_title("Betelgeuse");
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Betelgeuse",
        options,
        Box::new(|cc| Ok(Box::new(SmartPdfReaderApp::new(cc, initial_books)))),
    )
}

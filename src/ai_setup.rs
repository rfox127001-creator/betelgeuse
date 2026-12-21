//! The "AI Setup" tab and the buttons that translate many pages.
use eframe::egui::{self, RichText};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use crate::ai_server::{self, PROVIDERS};
use crate::download::Progress;
use crate::model_files;
use crate::reading_progress::short_duration;
use crate::translation_queue::{book_pages, upcoming_pages};
use crate::translator::{translate_or_explain, PersianTermStyle, TranslatorBackend};
use crate::{built_in, glossary, offline_model, storage, BgEvent, SmartPdfReaderApp};

const SAMPLE: &str =
    "The container has a memory leak, so Kubernetes restarts it when the liveness probe fails.";

/// What the setup tab shows but never saves.
#[derive(Default)]
pub struct AiSetup {
    /// Translation models found on this computer; `None` until AI Setup needs them.
    found: Option<offline_model::Search>,
    pub models: Vec<String>,
    pub note: String,
    pub busy: bool,
    confirm_book: bool,
    pub redo_other_engines: bool,
    download: Option<Arc<Progress>>,
}

pub enum AiSetupEvent {
    Models(Result<Vec<String>, String>),
    Found(Option<(String, Vec<String>)>),
    Tested(Result<(String, f32), String>),
    ModelInstalled(Result<(), String>),
}

impl SmartPdfReaderApp {
    fn ai_job(&mut self, ctx: &egui::Context, job: impl FnOnce() -> AiSetupEvent + Send + 'static) {
        self.ai_setup.busy = true;
        self.ai_setup.note = "Please wait…".to_owned();
        let (tx, ctx) = (self.bg_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(BgEvent::AiSetup(job()));
            ctx.request_repaint();
        });
    }

    pub(super) fn apply_ai_setup(&mut self, event: AiSetupEvent) {
        self.ai_setup.busy = false;
        let note = match event {
            AiSetupEvent::Models(Ok(models)) => {
                let note = format!("Found {} model(s). Choose one from the list.", models.len());
                self.ai_setup.models = models;
                note
            }
            AiSetupEvent::Found(Some((url, models))) => {
                let note = format!("Found a running AI at {url}. Choose a model from the list.");
                let translator = &mut self.state.translator;
                translator.backend = TranslatorBackend::OpenAiCompatible;
                if ai_server::normalize_base(&translator.openai_base_url) != url {
                    translator.openai_api_key.clear();
                }
                translator.openai_base_url = url;
                translator.openai_model = models[0].clone();
                self.ai_setup.models = models;
                self.save_state();
                note
            }
            AiSetupEvent::Found(None) => {
                "No AI program is running on this computer. Start Ollama or LM Studio, or type an address.".to_owned()
            }
            AiSetupEvent::Tested(Ok((text, seconds))) => {
                self.tabs[self.active_tab].translation_output = text;
                format!("It works ({seconds:.1} s). The sample is in the Translate tab.")
            }
            AiSetupEvent::ModelInstalled(result) => {
                self.ai_setup.download = None;
                match result {
                    Ok(()) => "The built-in translator is ready.".to_owned(),
                    Err(error) => error,
                }
            }
            AiSetupEvent::Models(Err(error)) | AiSetupEvent::Tested(Err(error)) => error,
        };
        self.ai_setup.note = note;
    }

    pub(super) fn draw_settings(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.label(RichText::new("Translation Engine").strong());
        let backend = &mut self.state.translator.backend;
        changed |= ui
            .radio_value(
                backend,
                TranslatorBackend::OpenAiCompatible,
                "AI model (best for books)",
            )
            .changed();
        changed |= ui
            .radio_value(
                backend,
                TranslatorBackend::BuiltIn,
                "Built-in (offline, nothing to start)",
            )
            .changed();
        changed |= ui
            .radio_value(
                backend,
                TranslatorBackend::LibreTranslate,
                "LibreTranslate (fast, offline, simpler)",
            )
            .changed();
        changed |= ui
            .radio_value(
                backend,
                TranslatorBackend::OfflineModel,
                "Small AI model (offline, from a file)",
            )
            .changed();
        ui.separator();
        match self.state.translator.backend {
            TranslatorBackend::OpenAiCompatible => changed |= self.draw_ai_server(ctx, ui),
            TranslatorBackend::BuiltIn => {
                ui.small("Translates inside Betelgeuse. No server or internet is needed.");
                self.draw_built_in_model(ctx, ui);
                changed |= ui.checkbox(&mut self.state.translator.improve_in_background,
                    "Use the small offline model to improve this page and the next two in the background.").changed();
                changed |= self.draw_offline_model(ui);
                let cfg = &self.state.translator;
                ui.label(if offline_model::check(&cfg.offline_program, &cfg.offline_model).is_ok() {
                    "The better model is ready."
                } else {
                    "The better model is not ready. Built-in translation still works on its own."
                });
            }
            TranslatorBackend::OfflineModel => changed |= self.draw_offline_model(ui),
            TranslatorBackend::LibreTranslate => {
                ui.label("LibreTranslate URL:");
                changed |= ui
                    .text_edit_singleline(&mut self.state.translator.libretranslate_url)
                    .changed();
                ui.small("If it is installed on this computer, it starts by itself.");
            }
        }
        if ui
            .add_enabled(!self.ai_setup.busy, egui::Button::new("Test Translation"))
            .clicked()
        {
            let cfg = self.state.translator.clone();
            self.ai_job(ctx, move || {
                offline_model::forget_answers();
                let started = Instant::now();
                AiSetupEvent::Tested(
                    translate_or_explain(&cfg, SAMPLE, false)
                        .map(|text| (text, started.elapsed().as_secs_f32())),
                )
            });
        }
        if !self.ai_setup.note.is_empty() {
            ui.label(&self.ai_setup.note);
        }
        if let Some(host) = self.state.translator.internet_host() {
            ui.small(format!(
                "The text you translate is sent over the internet to {host}."
            ));
        }

        ui.separator();
        ui.collapsing("Technical words (Persian or English)", |ui| {
            for style in PersianTermStyle::ALL {
                changed |= ui
                    .radio_value(&mut self.state.translator.term_style, style, style.label())
                    .changed();
            }
        });
        ui.collapsing("Glossary (fixed translations)", |ui| {
            ui.small("One per line: english word = Persian word");
            ui.small("A line like [rust] limits the entries below it to that topic until the next section.");
            changed |= ui
                .add(
                    egui::TextEdit::multiline(&mut self.state.translator.glossary)
                        .desired_width(f32::INFINITY)
                        .desired_rows(8),
                )
                .changed();
            if ui.small_button("Restore the built-in glossary").clicked() {
                self.state.translator.glossary = glossary::DEFAULT.to_owned();
                changed = true;
            }
        });

        ui.collapsing("Backup and restore", |ui| self.draw_backup(ctx, ui));
        if changed {
            self.stop_preparing();
            self.save_state();
        }
    }

    fn draw_ai_server(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let base = ai_server::normalize_base(&self.state.translator.openai_base_url);
        let current = PROVIDERS
            .iter()
            .find(|provider| provider.url == base)
            .map_or("Other server", |provider| provider.name);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("ai-provider")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for provider in PROVIDERS {
                        if ui
                            .selectable_label(provider.name == current, provider.name)
                            .clicked()
                            && provider.url != base
                        {
                            let translator = &mut self.state.translator;
                            translator.openai_base_url = provider.url.to_owned();
                            // A key belongs to one service and must not reach another.
                            translator.openai_api_key.clear();
                            translator.openai_model.clear();
                            self.ai_setup.models.clear();
                            self.ai_setup.note.clear();
                            changed = true;
                        }
                    }
                });
            if ui
                .add_enabled(
                    !self.ai_setup.busy,
                    egui::Button::new("Find AI on this computer"),
                )
                .clicked()
            {
                self.ai_job(ctx, || {
                    AiSetupEvent::Found(ai_server::find_on_this_computer())
                });
            }
        });
        let translator = &mut self.state.translator;
        // A server without a ready address or key cannot work, so its fields start open.
        let needs_details = current == "Other server"
            || (translator.internet_host().is_some() && translator.openai_api_key.is_empty());
        egui::CollapsingHeader::new("Address, key and model")
            .id_salt(("ai-details", current))
            .default_open(needs_details)
            .show(ui, |ui| {
                ui.label("Server address:");
                changed |= ui
                    .text_edit_singleline(&mut translator.openai_base_url)
                    .changed();
                ui.label("API key (empty for your own computer):");
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut translator.openai_api_key).password(true))
                    .changed();
                ui.label("Model (empty: the first one of the server):");
                changed |= ui
                    .text_edit_singleline(&mut translator.openai_model)
                    .changed();
            });
        if ui
            .add_enabled(!self.ai_setup.busy, egui::Button::new("Load Models"))
            .clicked()
        {
            let (base, key) = (
                translator.openai_base_url.clone(),
                translator.openai_api_key.clone(),
            );
            self.ai_job(ctx, move || {
                AiSetupEvent::Models(ai_server::list_models(&base, &key))
            });
        }
        let translator = &mut self.state.translator;
        if !self.ai_setup.models.is_empty() {
            egui::ComboBox::from_id_salt("ai-model")
                .selected_text(if translator.openai_model.is_empty() {
                    "Choose a model"
                } else {
                    translator.openai_model.as_str()
                })
                .show_ui(ui, |ui| {
                    for model in &self.ai_setup.models {
                        changed |= ui
                            .selectable_value(&mut translator.openai_model, model.clone(), model)
                            .changed();
                    }
                });
        }
        changed
    }

    /// Offers the model files only while they are missing.
    fn draw_built_in_model(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        if !cfg!(feature = "built-in-translator") {
            ui.label("This copy of Betelgeuse was built without the built-in translator.");
            return;
        }
        if let Some(progress) = self.ai_setup.download.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Downloading: {}%", progress.percent()));
                if ui.button("Stop").clicked() {
                    progress.cancel();
                }
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        if built_in::find_model().is_some() {
            return;
        }
        ui.label("It needs its English-Persian model once.");
        ui.horizontal_wrapped(|ui| {
            let free = !self.ai_setup.busy;
            let size = model_files::SIZE / 1_000_000;
            let download = egui::Button::new(format!("Download the model ({size} MB)"));
            if ui.add_enabled(free, download).clicked() {
                let progress = Arc::new(Progress::default());
                self.ai_setup.download = Some(progress.clone());
                self.ai_job(ctx, move || {
                    AiSetupEvent::ModelInstalled(model_files::install(&progress))
                });
            }
            let choose = egui::Button::new("Choose a downloaded file…");
            if ui.add_enabled(free, choose).clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Model package", &["argosmodel", "zip"])
                    .pick_file()
                {
                    self.ai_job(ctx, move || {
                        AiSetupEvent::ModelInstalled(model_files::install_file(&file))
                    });
                }
            }
        });
        ui.small("A stopped download continues where it was. The model comes from Argos Translate, and its credits are saved beside it.");
    }

    fn draw_offline_model(&mut self, ui: &mut egui::Ui) -> bool {
        // Looked up when this part opens, and again only when the reader asks.
        let search = self
            .ai_setup
            .found
            .get_or_insert_with(|| offline_model::search(ui.ctx()));
        let translator = &mut self.state.translator;
        let mut changed = false;
        ui.small("Runs a translation model on this computer, without internet. It starts by itself and closes 5 minutes after the last page.");
        ui.horizontal_wrapped(|ui| {
            let model = Path::new(translator.offline_model.trim());
            ui.label(if translator.offline_model.trim().is_empty() {
                "1. Model: none chosen".to_owned()
            } else if model.is_file() {
                format!("1. Model: {}", offline_model::name(model))
            } else {
                format!("1. Model: {} (file not found)", offline_model::name(model))
            });
            if ui.button("Choose model…").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("GGUF model", &["gguf"])
                    .pick_file()
                {
                    translator.offline_model = file.display().to_string();
                    changed = true;
                }
            }
        });
        let models = search.get().map(|found| &found.models);
        if models.is_none() {
            ui.small("Looking for models on this computer…");
        } else if models.is_some_and(Vec::is_empty) {
            if ui.small_button("Look for models again").clicked() {
                *search = offline_model::search(ui.ctx());
            }
        } else if let Some(models) = models {
            ui.horizontal_wrapped(|ui| {
                ui.label("Found on this computer:");
                for (size, file) in models {
                    let path = file.display().to_string();
                    let selected = translator.offline_model == path;
                    let label = format!(
                        "{} ({:.1} GB)",
                        offline_model::name(file),
                        *size as f64 / 1e9
                    );
                    if ui.selectable_label(selected, label).clicked() && !selected {
                        translator.offline_model = path;
                        changed = true;
                    }
                }
            });
            ui.small("A larger file translates more exactly. A smaller one is faster and fits on more graphics cards.");
        }
        let found = offline_model::find_program(&translator.offline_program).is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(if found {
                "2. llama-server: found"
            } else {
                "2. llama-server: not found"
            });
            if ui.button("Choose program…").clicked() {
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    translator.offline_program = file.display().to_string();
                    changed = true;
                }
            }
        });
        if let Some(program) = search
            .get()
            .and_then(|search| search.program.as_ref())
            .filter(|_| !found)
        {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("There is one at {}", program.display()));
                if ui.button("Use it").clicked() {
                    translator.offline_program = program.display().to_string();
                    changed = true;
                }
            });
        }
        changed |= ui
            .checkbox(
                &mut translator.use_graphics_card,
                "Use a separate graphics card when the model fits in its memory",
            )
            .changed();
        if !found {
            ui.small("It is a free program, part of llama.cpp. Download it for your system, unpack it, and choose the file llama-server.");
            ui.hyperlink_to("Download llama.cpp", offline_model::PROGRAM_PAGE);
        }
        ui.small("Any translation model in the GGUF format that knows English and Persian works. Example: Hy-MT3-1.8B (about 2 GB of free memory). Check the license of the model. The glossary below keeps technical words right.");
        changed
    }

    fn draw_backup(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.small(
            "Save or restore all bookmarks, highlights, notes, Persian translations, OCR pages, and vocabulary in one file. The API key is not included.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Backup Study Data…").clicked() {
                if let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("betelgeuse-backup.json")
                    .add_filter("JSON Backup", &["json"])
                    .save_file()
                {
                    self.save_state();
                    self.status_msg = match storage::export_study_backup(&self.state, &dest) {
                        Ok(()) => format!(
                            "Backed up {} book(s) & {} vocab word(s) to {}",
                            self.state.books.len(),
                            self.state.vocabulary.len(),
                            dest.display()
                        ),
                        Err(err) => err,
                    };
                }
            }
            if ui.button("Restore Backup…").clicked() {
                if let Some(src) = rfd::FileDialog::new()
                    .add_filter("JSON Backup", &["json"])
                    .pick_file()
                {
                    match storage::import_study_backup(&src) {
                        Ok(mut restored) => {
                            let (books_n, vocab_n) =
                                (restored.books.len(), restored.vocabulary.len());
                            let (old, new) = (&self.state.translator, &mut restored.translator);
                            if old.openai_base_url == new.openai_base_url
                                && new.openai_api_key.is_empty()
                            {
                                new.openai_api_key.clone_from(&old.openai_api_key);
                            }
                            self.state = restored;
                            self.sync_eye_visuals(ctx);
                            self.invalidate_eye_textures();
                            self.save_state();
                            self.status_msg = format!(
                                "Restored backup ({books_n} book(s), {vocab_n} vocab word(s))."
                            );
                        }
                        Err(err) => self.status_msg = err,
                    }
                }
            }
        });
    }

    /// Pages of the open book that still need this engine.
    pub(super) fn pages_to_translate(&self, whole_book: bool) -> Vec<usize> {
        let tab = &self.tabs[self.active_tab];
        let book = self
            .current_key_str()
            .and_then(|key| self.state.books.get(&key));
        let engine = self.state.translator.engine_label();
        let done = |page: usize| {
            book.is_some_and(|book| {
                book.translations.contains_key(&page)
                    && !(whole_book
                        && self.state.translator.backend != TranslatorBackend::BuiltIn
                        && self.ai_setup.redo_other_engines
                        && book.translated_by.get(&page) != Some(&engine))
            })
        };
        if whole_book {
            book_pages(tab.page, tab.page_count, done)
        } else {
            upcoming_pages(tab.page, tab.page_count, done)
        }
    }

    pub(super) fn draw_next_pages(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let unit = if self.tabs[self.active_tab].epub.is_some() {
            "chapters"
        } else {
            "pages"
        };
        if ui
            .add_enabled(
                self.translation_queue.is_none(),
                egui::Button::new(format!("Translate next 5 {unit}")),
            )
            .clicked()
        {
            let pages = self.pages_to_translate(false);
            self.start_translation_queue(ctx, pages);
        }
    }

    pub(super) fn draw_queue_controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        if let Some(queue) = &self.translation_queue {
            ui.horizontal_wrapped(|ui| {
                ui.label(queue_label(queue));
                if ui
                    .add_enabled(
                        !queue.cancelled.load(Ordering::Relaxed),
                        egui::Button::new("Stop"),
                    )
                    .on_hover_text("Finished pages stay saved. You can continue later.")
                    .clicked()
                {
                    queue.cancelled.store(true, Ordering::Relaxed);
                    self.live.end(crate::live::Job::Queue, None);
                }
            });
            return;
        }
        let unit = if self.tabs[self.active_tab].epub.is_some() {
            "chapters"
        } else {
            "pages"
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Translate whole book").clicked() {
                self.ai_setup.confirm_book = !self.ai_setup.confirm_book;
            }
        });
        if !self.ai_setup.confirm_book {
            return;
        }
        ui.group(|ui| {
            let count = self.pages_to_translate(true).len();
            let engine = self.state.translator.engine_label();
            ui.label(format!("{count} {unit} with {engine}."));
            if let Some(host) = self.state.translator.internet_host() {
                ui.label(format!(
                    "The text goes over the internet to {host} and can cost money."
                ));
            }
            ui.small(
                "Keep Betelgeuse open and the computer awake. Finished pages are saved one by one.",
            );
            if self.state.translator.backend != TranslatorBackend::BuiltIn {
                ui.checkbox(
                    &mut self.ai_setup.redo_other_engines,
                    "Replace translations made by another engine",
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(count > 0, egui::Button::new("Start"))
                    .clicked()
                {
                    let pages = self.pages_to_translate(true);
                    self.ai_setup.confirm_book = false;
                    self.start_translation_queue(ctx, pages);
                }
                if ui.button("Not now").clicked() {
                    self.ai_setup.confirm_book = false;
                }
            });
        });
    }
}

pub fn queue_label(queue: &crate::TranslationQueue) -> String {
    if queue.cancelled.load(Ordering::Relaxed) {
        return "Stopping after this page…".to_owned();
    }
    let mut label = format!("Translating {}/{}", queue.done, queue.total);
    if queue.done > 0 && queue.done < queue.total {
        let left = queue.started.elapsed().as_secs() * (queue.total - queue.done) as u64
            / queue.done as u64;
        label.push_str(&format!(" · about {} left", short_duration(left, true)));
    }
    label
}

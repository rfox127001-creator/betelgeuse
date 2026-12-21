use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use eframe::egui::{self, Rect, RichText, Sense, Ui, UiBuilder};
use image::{ImageEncoder, RgbaImage};

use crate::{
    notebook::{Block, Direction, Notebook, Source},
    notebook_editor::Editor,
    notebook_export::{self, Format},
    storage::{BookNote, WordSpan},
    BgEvent, SideTab, SmartPdfReaderApp, ThemePalette,
};

#[derive(Default)]
pub struct NotebookUi {
    pub save_at: Option<Instant>,
    books: HashMap<String, BookUi>,
    pending_pictures: HashSet<(String, String)>,
}

#[derive(Default)]
struct BookUi {
    editors: HashMap<String, Editor>,
    textures: HashMap<String, Option<egui::TextureHandle>>,
    visible: Vec<String>,
    removed: Vec<(usize, Block)>,
    source: Option<String>,
    preview: Option<String>,
    reveal: Option<String>,
}

enum Action {
    Up(usize),
    Down(usize),
    Remove(usize),
    Jump(usize, Option<WordSpan>),
}

fn encode_picture(pixels: RgbaImage) -> Option<Arc<str>> {
    let (w, h) = pixels.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let pixels = if w.max(h) > 1600 {
        image::DynamicImage::ImageRgba8(pixels)
            .thumbnail(1600, 1600)
            .into_rgba8()
    } else {
        pixels
    };
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &pixels,
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(Arc::from(STANDARD.encode(png)))
}

fn picture_preview(png: &str) -> Option<egui::ColorImage> {
    let bytes = notebook_export::decode_png(png)?;
    let pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .ok()?
        .thumbnail(480, 240)
        .into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        &pixels,
    ))
}

fn crop_picture(raw: &crate::RawRenderedPage, uv: Rect) -> Option<RgbaImage> {
    let bound = |p: f32, size, ceil| {
        let x = p.clamp(0.0, 1.0) * size as f32;
        if ceil {
            x.ceil() as usize
        } else {
            x.floor() as usize
        }
    };
    let (x, right) = (
        bound(uv.left(), raw.width, false),
        bound(uv.right(), raw.width, true),
    );
    let (y, bottom) = (
        bound(uv.top(), raw.height, false),
        bound(uv.bottom(), raw.height, true),
    );
    let (w, h) = (right.checked_sub(x)?, bottom.checked_sub(y)?);
    if w == 0 || h == 0 || raw.rgba.len() != raw.width.checked_mul(raw.height)?.checked_mul(4)? {
        return None;
    }
    let mut data = Vec::with_capacity(w * h * 4);
    for j in y..bottom {
        let start = (j * raw.width + x) * 4;
        data.extend_from_slice(&raw.rgba[start..start + w * 4]);
    }
    RgbaImage::from_raw(w as u32, h as u32, data)
}

fn same_quote(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.split_whitespace().eq(b.split_whitespace())
}

impl SmartPdfReaderApp {
    pub(super) fn notebook_picture_ready(
        &mut self,
        ctx: &egui::Context,
        key: (String, String),
        image: Option<egui::ColorImage>,
    ) {
        self.notebook_ui.pending_pictures.remove(&key);
        let (book, id) = key;
        if let Some(view) = self
            .notebook_ui
            .books
            .get_mut(&book)
            .filter(|v| v.visible.contains(&id))
        {
            let texture = image.map(|image| {
                ctx.load_texture("notebook picture", image, egui::TextureOptions::LINEAR)
            });
            view.textures.insert(id, texture);
        }
    }

    pub(super) fn resize_notebook(
        &mut self,
        ctx: &egui::Context,
        panel: Rect,
        min: f32,
        max: f32,
        palette: ThemePalette,
    ) {
        // Keep the handle above the reader's selection/scroll surface.
        let handle = egui::Area::new(egui::Id::new("notebook-resize"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(panel.left_top() - egui::vec2(4.0, 0.0))
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(8.0, panel.height()), Sense::drag());
                if response.hovered() || response.dragged() {
                    ui.painter().vline(
                        rect.center().x,
                        rect.y_range(),
                        egui::Stroke::new(2.0_f32, palette.accent),
                    );
                }
                response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            })
            .inner;
        if let Some(pos) = handle.interact_pointer_pos().filter(|_| handle.dragged()) {
            let width = (panel.right() - pos.x).clamp(min, max);
            if (panel.width() - width).abs() > 0.5 {
                self.state.notebook_width = Some(width);
                self.schedule_notebook_save(ctx);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn schedule_notebook_save(&mut self, ctx: &egui::Context) {
        let delay = Duration::from_millis(450);
        self.notebook_ui.save_at = Some(Instant::now() + delay);
        ctx.request_repaint_after(delay);
    }

    pub(super) fn poll_notebook_save(&mut self, ctx: &egui::Context) {
        if let Some(at) = self.notebook_ui.save_at {
            let wait = at.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                self.save_state();
            } else {
                ctx.request_repaint_after(wait);
            }
        }
    }

    pub(super) fn notebook_translation(&self, page: usize, quote: &str) -> String {
        let tab = &self.tabs[self.active_tab];
        if let Some(text) = tab
            .selection_popup
            .as_ref()
            .filter(|p| p.page == page && !p.is_explanation && same_quote(quote, &p.text))
            .and_then(|p| p.result.as_ref()?.as_ref().ok())
        {
            return text.clone();
        }
        self.notebook_paragraphs(page)
            .into_iter()
            .find(|(source, _)| same_quote(quote, source))
            .map_or_else(String::new, |(_, translation)| translation.to_owned())
    }

    fn notebook_paragraphs(&self, page: usize) -> Vec<(&str, &str)> {
        let tab = &self.tabs[self.active_tab];
        let Some(key) = tab.current_book.as_ref() else {
            return Vec::new();
        };
        let Some(book) = self.state.books.get(key.to_string_lossy().as_ref()) else {
            return Vec::new();
        };
        let Some(saved) = book.translations.get(&page) else {
            return Vec::new();
        };
        if let Some(chapter) = tab.epub.as_ref().and_then(|book| book.chapter(page)) {
            if let Some(aligned) = chapter.translations(saved) {
                return chapter
                    .blocks
                    .iter()
                    .zip(aligned)
                    .filter_map(|(source, persian)| persian.map(|p| (source.text.as_str(), p)))
                    .collect();
            }
        } else if tab.page == page {
            let source = tab.page_text.split("\n\n");
            let persian = saved.split("\n\n");
            if source.clone().count() == persian.clone().count() {
                return source.zip(persian).collect();
            }
        }
        saved.split("\n\n").map(|persian| ("", persian)).collect()
    }

    pub(super) fn notebook_paragraph_menu(&mut self, ui: &mut Ui, page: usize) {
        let mut selected = None;
        let key = self.current_key_str();
        let text_saved = key.as_ref().is_some_and(|key| {
            self.state
                .books
                .get(key)
                .is_some_and(|book| book.translations.contains_key(&page))
        });
        let live = key.as_ref().and_then(|key| self.live.page(key, page));
        if text_saved || live.is_some() {
            ui.menu_button("Add to notebook", |ui| {
                ui.small("Translated paragraphs");
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        let ready = live.as_ref().map(|p| p.paragraphs()).unwrap_or_default();
                        let saved = self.notebook_paragraphs(page);
                        let tab = &self.tabs[self.active_tab];
                        let source: Vec<_> = if let Some(chapter) =
                            tab.epub.as_ref().and_then(|b| b.chapter(page))
                        {
                            crate::translator::written_blocks(chapter)
                                .map(|(_, b)| b.text.as_str())
                                .collect()
                        } else {
                            tab.page_text.split("\n\n").collect()
                        };
                        let mut paragraphs = saved;
                        if let Some(live) = &live {
                            if paragraphs.is_empty() || live.total() == paragraphs.len() {
                                paragraphs.resize(live.total(), ("", ""));
                                for (i, p) in &ready {
                                    if let Some(slot) = paragraphs.get_mut(*i) {
                                        *slot = (source.get(*i).copied().unwrap_or_default(), p);
                                    }
                                }
                            }
                        }
                        for (i, (quote, text)) in paragraphs.into_iter().enumerate() {
                            if text.trim().is_empty() {
                                continue;
                            }
                            let title = format!("{}. {}", i + 1, preview(text, 42));
                            if ui.button(title).clicked() {
                                selected = Some((quote.to_owned(), text.to_owned()));
                                ui.close_menu();
                            }
                        }
                    });
            })
            .response
            .on_hover_text("Add a translated paragraph");
        }
        if let Some((quote, persian)) = selected {
            self.add_notebook_quote(page, None, quote, persian);
        }
    }

    pub(super) fn add_notebook_quote(
        &mut self,
        page: usize,
        span: Option<WordSpan>,
        quote: String,
        persian: String,
    ) {
        self.add_notebook_source(Source::Quote {
            page,
            span,
            quote,
            persian,
            color: None,
        });
    }

    pub(super) fn add_notebook_picture(&mut self, page: usize, pixels: Option<RgbaImage>) {
        if let Some(png) = pixels.and_then(encode_picture) {
            self.add_notebook_source(Source::Figure { page, png });
        } else {
            self.status_msg = "Could not add picture.".into();
        }
    }

    pub(super) fn add_notebook_pdf_figure(&mut self, page: usize, uv: Rect) {
        let tab = &self.tabs[self.active_tab];
        let picture = tab
            .raw_cache
            .iter()
            .filter(|((p, _), _)| *p == page)
            .min_by_key(|((_, w), _)| w.abs_diff(tab.desired_render_width))
            .and_then(|(_, raw)| crop_picture(raw, uv));
        self.add_notebook_picture(page, picture);
    }

    pub(super) fn notebook_pdf_figure_menu(&mut self, ui: &mut Ui) {
        let tab = &self.tabs[self.active_tab];
        if tab.epub.is_some() || tab.current_book.is_none() {
            return;
        }
        let page = tab.page;
        let mut capture = None;
        ui.menu_button("Add figure to notebook", |ui| {
            let raster = tab
                .raw_cache
                .iter()
                .filter(|((p, _), _)| *p == page)
                .min_by_key(|((_, w), _)| w.abs_diff(tab.desired_render_width));
            let Some((_, raw)) = raster else {
                ui.small("Wait for the page to load.");
                return;
            };
            let Some(words) = tab.word_cache.get(&page) else {
                ui.small("Wait for the page text.");
                return;
            };
            // Figure detection reads the original raster and does not start translation.
            let mut figures = ui.data(|d| {
                d.get_temp::<Arc<Vec<Rect>>>(ui.id().with((
                    tab.document_id,
                    page,
                    raw.width,
                    raw.height,
                )))
            });
            if figures.is_none() {
                let math = tab.translation_config(&self.state.translator).math_book;
                let found = crate::pdf_figures::PdfFigures::new(
                    egui::TextureId::default(),
                    raw,
                    words,
                    &tab.page_text,
                    math,
                );
                let rects = Arc::new(found.picture_rects().collect::<Vec<_>>());
                ui.data_mut(|d| {
                    d.insert_temp(
                        ui.id().with((tab.document_id, page, raw.width, raw.height)),
                        rects.clone(),
                    )
                });
                figures = Some(rects);
            }
            let figures = figures.unwrap_or_default();
            if figures.is_empty() {
                ui.small("No figures found on this page.");
            }
            for (i, &uv) in figures.iter().enumerate() {
                if ui.button(format!("Figure {}", i + 1)).clicked() {
                    capture = Some(uv);
                    ui.close_menu();
                }
            }
        });
        if let Some(uv) = capture {
            self.add_notebook_pdf_figure(page, uv);
        }
    }

    fn add_notebook_source(&mut self, source: Source) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let block = Block::new(source, String::new());
        self.notebook_ui
            .books
            .entry(key.clone())
            .or_default()
            .reveal = Some(block.id.clone());
        self.state
            .books
            .entry(key)
            .or_default()
            .notebook
            .blocks
            .push(block);
        self.side_open = true;
        self.side_tab = SideTab::Notebook;
        self.status_msg = "Added to notebook.".into();
        self.save_state();
    }

    pub(super) fn draw_notebook(&mut self, ui: &mut Ui, palette: ThemePalette) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let tab = &self.tabs[self.active_tab];
        let unit = if tab.epub.is_some() {
            "Chapter"
        } else {
            "Page"
        };
        let mut edited = false;
        let mut export = None;
        let mut import = false;
        let mut action = None;
        let data = self.state.books.entry(key.clone()).or_default();
        let book = &mut data.notebook;
        let view = self.notebook_ui.books.entry(key.clone()).or_default();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("+ Text")
                .on_hover_text("# Heading, - List, **bold**")
                .clicked()
            {
                let block = Block::new(Source::Text, String::new());
                view.reveal = Some(block.id.clone());
                book.blocks.push(block);
                edited = true;
            }
            ui.menu_button("Export", |ui| {
                for (label, format) in [
                    ("HTML", Format::Html),
                    ("Markdown", Format::Markdown),
                    ("Word", Format::Word),
                ] {
                    if ui.button(label).clicked() {
                        export = Some(format);
                        ui.close_menu();
                    }
                }
            });
            if !view.removed.is_empty() && ui.button("Undo removal").clicked() {
                let (index, block) = view.removed.pop().unwrap();
                view.reveal = Some(block.id.clone());
                book.blocks.insert(index.min(book.blocks.len()), block);
                edited = true;
            }
        });
        edited |= ui
            .checkbox(&mut book.auto_highlights, "Add highlights automatically")
            .changed();
        if !book.earlier_offered {
            let n = book.missing(&data.notes).count();
            if n == 0 {
                book.earlier_offered = true;
                edited = true;
            } else {
                ui.horizontal_wrapped(|ui| {
                    import = ui
                        .button(format!(
                            "Add my {n} earlier highlight{}",
                            if n == 1 { "" } else { "s" }
                        ))
                        .clicked();
                    if import || ui.small_button("Not now").clicked() {
                        book.earlier_offered = true;
                        edited = true;
                    }
                });
            }
        }
        ui.separator();
        if book.blocks.is_empty() {
            ui.label(
                RichText::new("Your notebook is empty. Add text, a highlight, or a picture.")
                    .color(palette.muted),
            );
        }
        let mut tops = Vec::with_capacity(book.blocks.len() + 1);
        tops.push(0.0);
        for block in &book.blocks {
            let h = match block.source {
                Source::Text => 143.0,
                Source::Quote { .. } => 210.0,
                Source::Figure { .. } => 244.0,
            };
            tops.push(tops.last().unwrap() + h);
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("notebook-scroll", &key))
            .drag_to_scroll(false)
            .auto_shrink([false, false]);
        if let Some(id) = view.reveal.take() {
            if let Some(i) = book.blocks.iter().position(|b| b.id == id) {
                scroll = scroll.vertical_scroll_offset(tops[i]);
            }
        }
        let font_size = self.state.persian_font_size.clamp(14.0, 26.0);
        let mut drawn = Vec::new();
        let mut request_pictures = Vec::new();
        scroll.show_viewport(ui, |ui, viewport| {
            let width = (ui.available_width() - 11.0).max(32.0);
            let origin = ui.min_rect().min;
            ui.set_min_height(*tops.last().unwrap());
            let rows = visible_rows(&tops, viewport.top(), viewport.bottom());
            let len = book.blocks.len();
            for i in rows {
                let block = &mut book.blocks[i];
                drawn.push(block.id.clone());
                let rect = Rect::from_min_max(
                    origin + egui::vec2(0.0, tops[i]),
                    origin + egui::vec2(width, tops[i + 1] - 6.0),
                );
                let mut row = ui.new_child(UiBuilder::new().id_salt(&block.id).max_rect(rect));
                row.set_clip_rect(row.clip_rect().intersect(rect));
                egui::Frame::none()
                    .fill(palette.panel_bg)
                    .stroke(egui::Stroke::new(1.0_f32, palette.border))
                    .rounding(6.0)
                    .inner_margin(egui::Margin::same(6.0))
                    .show(&mut row, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if let Some(page) = block.source.page() {
                                if ui
                                    .small_button(format!("{unit} {page}"))
                                    .on_hover_text("Jump to source")
                                    .clicked()
                                {
                                    let span = if let Source::Quote { span, .. } = block.source {
                                        span
                                    } else {
                                        None
                                    };
                                    action = Some(Action::Jump(page, span));
                                }
                            } else {
                                ui.strong("Text");
                            }
                            ui.menu_button("•••", |ui| {
                                for (enabled, label, item) in [
                                    (i > 0, "Move up", Action::Up(i)),
                                    (i + 1 < len, "Move down", Action::Down(i)),
                                    (true, "Remove", Action::Remove(i)),
                                ] {
                                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                                        action = Some(item);
                                        ui.close_menu();
                                    }
                                }
                                if matches!(block.source, Source::Quote { .. })
                                    && ui.button("Read source").clicked()
                                {
                                    view.source = Some(block.id.clone());
                                    ui.close_menu();
                                }
                                if ui.button("Preview writing").clicked() {
                                    view.preview = Some(block.id.clone());
                                    ui.close_menu();
                                }
                            })
                            .response
                            .on_hover_text("Block actions");
                            let label = match block.direction {
                                Direction::Auto => "Auto",
                                Direction::Rtl => "RTL",
                                Direction::Ltr => "LTR",
                            };
                            if ui
                                .small_button(label)
                                .on_hover_text(
                                    "Writing direction: Auto / right to left / left to right",
                                )
                                .clicked()
                            {
                                block.direction = match block.direction {
                                    Direction::Auto => Direction::Rtl,
                                    Direction::Rtl => Direction::Ltr,
                                    Direction::Ltr => Direction::Auto,
                                };
                                edited = true;
                            }
                        });
                        match &block.source {
                            Source::Quote {
                                quote,
                                color,
                                persian,
                                ..
                            } => {
                                if let Some(color) = color {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 3.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        1.5,
                                        crate::highlights::wash(*color, palette.is_dark),
                                    );
                                }
                                let preview =
                                    preview(if quote.is_empty() { persian } else { quote }, 120);
                                ui.add(egui::Label::new(preview).truncate());
                                if !quote.is_empty() && !persian.is_empty() {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(
                                            ui.available_width(),
                                            ui.spacing().interact_size.y,
                                        ),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(self::preview(persian, 110))
                                                        .color(palette.muted),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                }
                            }
                            Source::Figure { png, .. } => {
                                let size = egui::vec2(ui.available_width(), 89.0);
                                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                match view.textures.get(&block.id) {
                                    Some(Some(texture)) => {
                                        let native = texture.size_vec2();
                                        let display = native
                                            * (size.x / native.x).min(size.y / native.y).min(1.0);
                                        ui.painter().image(
                                            texture.id(),
                                            Rect::from_min_size(rect.min, display),
                                            Rect::from_min_max(
                                                egui::Pos2::ZERO,
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                    }
                                    state => {
                                        if state.is_none() {
                                            request_pictures.push((block.id.clone(), png.clone()));
                                        }
                                        let label = if state.is_some() {
                                            "Picture unavailable."
                                        } else {
                                            "Loading picture…"
                                        };
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            label,
                                            egui::FontId::proportional(13.0),
                                            palette.muted,
                                        );
                                    }
                                }
                            }
                            Source::Text => {}
                        }
                        edited |= view.editors.entry(block.id.clone()).or_default().show(
                            ui,
                            &mut block.text,
                            block.direction,
                            font_size,
                        );
                    });
            }
        });
        for id in view.visible.drain(..).filter(|id| !drawn.contains(id)) {
            if let Some(editor) = view.editors.get_mut(&id) {
                editor.release_layout();
            }
            view.textures.remove(&id);
        }
        view.visible = drawn;
        for (id, png) in request_pictures {
            let pending = &mut self.notebook_ui.pending_pictures;
            if pending.len() >= 2 {
                break;
            }
            let job = (key.clone(), id);
            if pending.insert(job.clone()) {
                let (tx, ctx) = (self.bg_tx.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let _ = tx.send(BgEvent::NotebookPictureReady(job, picture_preview(&png)));
                    ctx.request_repaint();
                });
            }
        }
        if let Some(block) = view
            .source
            .as_ref()
            .and_then(|id| book.blocks.iter().find(|b| &b.id == id))
        {
            if let Source::Quote { quote, persian, .. } = &block.source {
                let mut open = true;
                egui::Window::new("Notebook source")
                    .id(egui::Id::new(("notebook-source", &key)))
                    .open(&mut open)
                    .default_width(420.0)
                    .show(ui.ctx(), |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            super::draw_persian(ui, quote);
                            if !quote.is_empty() && !persian.is_empty() {
                                ui.separator();
                            }
                            super::draw_persian(ui, persian);
                        });
                    });
                if !open {
                    view.source = None;
                }
            }
        }
        if let Some(block) = view
            .preview
            .as_ref()
            .and_then(|id| book.blocks.iter().find(|b| &b.id == id))
        {
            let mut open = true;
            egui::Window::new("Notebook preview")
                .id(egui::Id::new(("notebook-preview", &key)))
                .open(&mut open)
                .default_width(400.0)
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        crate::notebook_editor::show_preview(
                            ui,
                            &block.text,
                            block.direction,
                            font_size,
                        );
                    });
                });
            if !open {
                view.preview = None;
            }
        }
        match action {
            Some(Action::Up(i)) => {
                book.blocks.swap(i, i - 1);
                edited = true;
            }
            Some(Action::Down(i)) => {
                book.blocks.swap(i, i + 1);
                edited = true;
            }
            Some(Action::Remove(i)) => {
                let removed = book.blocks.remove(i);
                if view.removed.len() == 32 {
                    let (_, expired) = view.removed.remove(0);
                    view.editors.remove(&expired.id);
                }
                view.removed.push((i, removed));
                edited = true;
            }
            _ => {}
        }
        if import {
            let earlier: Vec<BookNote> = book.missing(&data.notes).cloned().collect();
            let blocks: Vec<_> = earlier
                .into_iter()
                .map(|note| {
                    let persian = self.notebook_translation(note.page, &note.quote);
                    Block::new(Source::highlight(&note, persian), note.note)
                })
                .collect();
            self.state
                .books
                .get_mut(&key)
                .unwrap()
                .notebook
                .blocks
                .extend(blocks);
        }
        if edited {
            self.schedule_notebook_save(ui.ctx());
        }
        if let Some(Action::Jump(page, span)) = action {
            self.jump_to(page);
            let tab = &mut self.tabs[self.active_tab];
            tab.notebook_jump = span
                .filter(|_| page == tab.page)
                .map(|span| (page, span.start_idx));
        }
        if let Some(format) = export {
            self.export_notebook(&key, format);
        }
    }

    fn export_notebook(&mut self, key: &str, format: Format) {
        let title = &self.tabs[self.active_tab].title;
        let name = notebook_export::filename(title, format);
        let Some(folder) = rfd::FileDialog::new()
            .set_title(format!("Choose a folder for {name}"))
            .pick_folder()
        else {
            return;
        };
        let dest = folder.join(&name);
        let book: &Notebook = &self.state.books[key].notebook;
        let mut result = notebook_export::write(title, book, format, &dest, false);
        if result
            .as_ref()
            .is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
        {
            if rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("Replace notebook export?")
                .set_description(format!("{name} already exists. Replace it?"))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
            {
                result = notebook_export::write(title, book, format, &dest, true);
            } else {
                return;
            }
        }
        self.status_msg = match result {
            Ok(()) => format!("Exported {}", dest.display()),
            Err(error) => format!("Could not export notebook: {error}"),
        };
    }
}

fn visible_rows(tops: &[f32], top: f32, bottom: f32) -> std::ops::Range<usize> {
    let len = tops.len() - 1;
    let first = tops
        .partition_point(|y| *y <= top)
        .saturating_sub(1)
        .min(len);
    let end = tops.partition_point(|y| *y < bottom).min(len);
    first..end
}

fn preview(text: &str, limit: usize) -> String {
    let mut head: String = text
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']))
        .take(limit + 1)
        .collect();
    if let Some((at, _)) = head.char_indices().nth(limit) {
        head.truncate(at);
        head.push('…');
    }
    crate::persian_bidi::reorder_line_for_egui(head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        eye_care::EyeTone,
        storage::{AppState, HighlightColor},
        BookTab, TextSelection,
    };

    fn fixture(ctx: &egui::Context, path: std::path::PathBuf) -> SmartPdfReaderApp {
        let mut app = SmartPdfReaderApp::with_state(ctx, AppState::default(), path);
        let mut tab = BookTab::new(1, &app.state);
        tab.current_book = Some("synthetic-notebook.pdf".into());
        tab.title = "Study fixture".into();
        tab.page = 1;
        tab.page_count = 12;
        app.tabs.push(tab);
        app.active_tab = 1;
        app
    }

    #[test]
    fn highlight_capture_uses_saved_translation_and_respects_switch() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut app = fixture(&ctx, path.clone());
        let key = app.current_key_str().unwrap();
        app.tabs[1].page_text = "Ready queue.\n\nA second paragraph.".into();
        app.state
            .books
            .entry(key.clone())
            .or_default()
            .translations
            .insert(1, "صف آماده.\n\nبند دوم.".into());
        let select = |app: &mut SmartPdfReaderApp, text: &str, start_idx| {
            app.tabs[1].selected_text = text.into();
            app.tabs[1].text_selection = Some(TextSelection {
                page: 1,
                start_idx,
                end_idx: start_idx + 1,
            });
        };
        select(&mut app, "Ready queue.", 2);
        app.save_selection_highlight(HighlightColor::Green);
        select(&mut app, "Ready queue.", 2);
        app.save_selection_highlight(HighlightColor::Cyan);
        assert_eq!(app.state.books[&key].notebook.blocks.len(), 1);
        let book = app.state.books.get_mut(&key).unwrap();
        assert!(matches!(&book.notebook.blocks[0].source,
            Source::Quote { page: 1, color: Some(HighlightColor::Cyan), persian, .. } if persian == "صف آماده."));
        book.notebook.auto_highlights = false;
        select(&mut app, "A second paragraph.", 10);
        app.save_selection_highlight(HighlightColor::Rose);
        let book = &app.state.books[&key];
        assert_eq!(book.notes.len(), 2);
        assert_eq!(book.notebook.missing(&book.notes).count(), 1);
        app.add_notebook_quote(1, None, "A second paragraph.".into(), "بند دوم.".into());
        assert_eq!(app.side_tab, SideTab::Notebook);
        app.add_notebook_picture(
            1,
            Some(RgbaImage::from_pixel(5, 8, image::Rgba([80, 100, 30, 255]))),
        );
        assert_eq!(app.state.books[&key].notebook.blocks.len(), 3);
        app.state.books.get_mut(&key).unwrap().notebook.blocks[0].text = "منطق\nLinux ۱۴۰۳".into();
        app.schedule_notebook_save(&ctx);
        assert!(app.notebook_ui.save_at.is_some());
        app.notebook_ui.save_at = Some(Instant::now());
        app.poll_notebook_save(&ctx);
        assert!(app.notebook_ui.save_at.is_none());
        app.state.books.get_mut(&key).unwrap().notebook.blocks[0]
            .text
            .push('!');
        app.schedule_notebook_save(&ctx);
        app.close_tab(1);
        assert!(app.notebook_ui.save_at.is_none());
        drop(app);
        let restored = crate::storage::import_study_backup(&path).unwrap();
        assert_eq!(
            restored.books[&key].notebook.blocks[0].text,
            "منطق\nLinux ۱۴۰۳!"
        );
        assert!(restored.open_tabs.is_empty());
        assert!(!restored.books[&key].notebook.auto_highlights);
    }

    #[test]
    fn panel_only_lays_out_visible_cards_across_themes_and_sizes() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = fixture(&ctx, dir.path().join("state.json"));
        let key = app.current_key_str().unwrap();
        let notebook = &mut app.state.books.entry(key.clone()).or_default().notebook;
        notebook.earlier_offered = true;
        for i in 0..500 {
            notebook
                .blocks
                .push(Block::new(Source::Text, format!("مطالعه {i} Linux ۱۴۰۳")));
        }
        for width in [1280.0, 640.0] {
            for theme in EyeTone::ALL {
                let palette = theme.palette();
                ctx.set_visuals(if palette.is_dark {
                    egui::Visuals::dark()
                } else {
                    egui::Visuals::light()
                });
                let reveal = app.state.books[&key].notebook.blocks[499].id.clone();
                app.notebook_ui.books.entry(key.clone()).or_default().reveal = Some(reveal.clone());
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::SidePanel::right("test-notebook")
                            .exact_width(width * 0.33)
                            .show(ctx, |ui| app.draw_notebook(ui, palette));
                    },
                );
                let view = &app.notebook_ui.books[&key];
                assert!(!view.visible.is_empty() && view.visible.len() <= 6);
                assert!(view.visible.contains(&reveal), "{theme:?} {width}");
                assert!(view.editors.len() <= 6);
            }
        }
        assert_eq!(
            visible_rows(&[0.0, 100.0, 300.0, 450.0], 100.0, 300.0),
            1..2
        );
    }

    #[test]
    fn panel_buttons_import_once_move_remove_undo_and_jump() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = fixture(&ctx, dir.path().join("state.json"));
        app.side_open = true;
        app.side_tab = SideTab::Notebook;
        let key = app.current_key_str().unwrap();
        let book = app.state.books.entry(key.clone()).or_default();
        book.notes.push(BookNote {
            page: 2,
            quote: "Earlier highlight".into(),
            note: "یادداشت قبلی".into(),
            color: HighlightColor::Cyan,
            span: Some(WordSpan::new(3, 6)),
        });
        book.notebook
            .blocks
            .push(Block::new(Source::Text, "First".into()));
        let mut time = 0.0;
        let mut frame = |app: &mut SmartPdfReaderApp, events| {
            time += 0.1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 720.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::right("actions-test")
                        .exact_width(385.0)
                        .show(ctx, |ui| {
                            app.draw_notebook(ui, EyeTone::SepiaBook.palette());
                        });
                },
            )
        };
        let mut click = |app: &mut SmartPdfReaderApp, label: &str| {
            let output = frame(app, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|drawn| {
                    let egui::Shape::Text(text) = &drawn.shape else {
                        return None;
                    };
                    let pos = text.pos + text.galley.size() * 0.5;
                    (text.galley.text() == label && drawn.clip_rect.contains(pos)).then_some(pos)
                })
                .unwrap_or_else(|| panic!("Missing control: {label}"));
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut app, "Add my 1 earlier highlight");
        assert!(app.state.books[&key].notebook.earlier_offered);
        assert_eq!(app.state.books[&key].notebook.blocks.len(), 2);
        click(&mut app, "•••");
        click(&mut app, "Move down");
        assert_eq!(
            app.state.books[&key].notebook.blocks[0].source.page(),
            Some(2)
        );
        click(&mut app, "Page 2");
        assert_eq!(app.tabs[1].page, 2);
        assert_eq!(app.tabs[1].notebook_jump, Some((2, 3)));
        assert_eq!(app.side_tab, SideTab::Notebook);
        click(&mut app, "•••");
        click(&mut app, "Remove");
        assert_eq!(app.state.books[&key].notebook.blocks.len(), 1);
        click(&mut app, "Undo removal");
        assert_eq!(
            app.state.books[&key].notebook.blocks[0].text,
            "یادداشت قبلی"
        );
        assert!(app.state.books[&key].notebook.earlier_offered);
    }

    #[test]
    fn actual_study_panel_saves_dragged_width_and_restores_it_after_narrow_window() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut app = fixture(&ctx, path.clone());
        app.state.toc_open = false;
        app.side_open = true;
        app.side_tab = SideTab::Notebook;
        let key = app.current_key_str().unwrap();
        let notebook = &mut app.state.books.entry(key.clone()).or_default().notebook;
        notebook.earlier_offered = true;
        let picture = encode_picture(RgbaImage::from_pixel(
            1600,
            1600,
            image::Rgba([6, 90, 70, 255]),
        ))
        .unwrap();
        for i in 0..500 {
            let source = if i % 17 == 0 {
                Source::Figure {
                    page: 1,
                    png: picture.clone(),
                }
            } else {
                Source::Text
            };
            notebook
                .blocks
                .push(Block::new(source, format!("بند {i}: Linux ۱۴۰۳، ۱۲٫۵")));
        }
        let tab = &mut app.tabs[1];
        tab.in_flight_renders.extend([(10, 0), (11, 0), (12, 0)]);
        tab.page_text_for_page = 1;
        for page in [1, 2] {
            tab.word_cache.insert(page, vec![]);
            tab.raw_cache.insert(
                (page, 640),
                crate::RawRenderedPage {
                    width: 8,
                    height: 10,
                    rgba: vec![255; 8 * 10 * 4],
                    crop: crate::CropBounds::default(),
                },
            );
        }
        let mut time = 0.0;
        let mut draw = |app: &mut SmartPdfReaderApp, width, events| {
            time += 0.1;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 720.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw_frame(ctx),
            );
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("notebook_panel"))
                .unwrap()
                .rect
        };
        let started = Instant::now();
        let original = draw(&mut app, 1280.0, vec![]);
        let cold = started.elapsed();
        let start = egui::pos2(original.left() + 1.0, 360.0);
        let end = start - egui::vec2(70.0, 0.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut app, 1280.0, vec![egui::Event::PointerMoved(start)]);
        draw(
            &mut app,
            1280.0,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        let moving = draw(&mut app, 1280.0, vec![egui::Event::PointerMoved(end)]);
        assert!(ctx.dragged_id().is_some(), "{moving:?}");
        let mid = draw(&mut app, 1280.0, vec![]);
        let resized = draw(&mut app, 1280.0, vec![button(end, false)]).width();
        assert!(
            (resized - original.width() - 70.0).abs() < 2.0,
            "{moving:?} {mid:?} {resized}"
        );
        assert_eq!(app.state.notebook_width, Some(resized));
        assert!(draw(&mut app, 640.0, vec![]).width() < resized);
        app.jump_to(2);
        assert_eq!(draw(&mut app, 1280.0, vec![]).width(), resized);
        assert_eq!(app.side_tab, SideTab::Notebook);
        let mut worst = Duration::ZERO;
        let mut visited = HashSet::new();
        for _ in 0..100 {
            let point = egui::pos2(1140.0, 402.0);
            let start = Instant::now();
            draw(
                &mut app,
                1280.0,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -600.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            worst = worst.max(start.elapsed());
            let view = &app.notebook_ui.books[&key];
            assert!(view.visible.len() <= 6);
            assert!(view.textures.len() <= view.visible.len());
            assert!(app.notebook_ui.pending_pictures.len() <= 2);
            visited.extend(view.visible.iter().cloned());
        }
        assert!(visited.len() >= 200, "visited {} rows", visited.len());
        eprintln!("500 mixed blocks: cold {cold:.2?}; worst of 100 scroll UI frames {worst:.2?}; {} rows visited", visited.len());
        app.save_state();
        drop(app);
        assert_eq!(
            crate::storage::import_study_backup(&path)
                .unwrap()
                .notebook_width,
            Some(resized)
        );
    }

    #[test]
    fn pdf_picture_crops_original_pixels() {
        let raw = crate::RawRenderedPage {
            width: 2,
            height: 2,
            crop: crate::CropBounds::default(),
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255],
        };
        let uv = Rect::from_min_max(egui::pos2(0.5, 0.0), egui::pos2(1.0, 1.0));
        let figure = crop_picture(&raw, uv).unwrap();
        assert_eq!(figure.dimensions(), (1, 2));
        assert_eq!(figure.into_raw(), [4, 5, 6, 255, 10, 11, 12, 255]);
    }
}

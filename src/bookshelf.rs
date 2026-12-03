use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Vec2};
use image::{ImageReader, Limits, RgbaImage};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use crate::epub;
use crate::pdf_engine::{inspect_pdf, render_pdf_cover, CropBounds, RawRenderedPage};
use crate::reading_progress::read_fraction;

use super::{
    apply_eye_care_buffer, BgEvent, EyeCareProfile, SmartPdfReaderApp, ThemePalette, Thumbnail,
};

pub struct Cover {
    pub preview: Option<RawRenderedPage>,
    pub metadata: Option<(String, usize)>,
}

pub fn load_cover(path: &Path, directory: &Path, needs_metadata: bool) -> Cover {
    let cache_key = || {
        let metadata = fs::metadata(path).ok()?;
        let mut hash = DefaultHasher::new();
        path.hash(&mut hash);
        metadata.len().hash(&mut hash);
        metadata.modified().ok()?.hash(&mut hash);
        Some(directory.join(format!("{:016x}.png", hash.finish())))
    };
    let cache_path = cache_key();
    let metadata = if needs_metadata && !epub::is_epub(path) {
        inspect_pdf(path)
            .ok()
            .map(|info| (info.title, info.page_count))
    } else {
        None
    };
    let cached = cache_path
        .as_ref()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| decode_cover(&bytes));
    let preview = cached.or_else(|| {
        cache_path.as_ref()?;
        let raw = if epub::is_epub(path) {
            decode_cover(&epub::cover_bytes(path).ok()??)
        } else {
            render_pdf_cover(path).ok()
        }?;
        let Some(path) = cache_path else {
            return Some(raw);
        };
        if fs::create_dir_all(directory).is_ok() {
            if let Some(image) =
                RgbaImage::from_raw(raw.width as u32, raw.height as u32, raw.rgba.clone())
            {
                // The file is disposable. Rename only once the PNG is complete.
                let temp = path.with_extension(format!("{}.png", std::process::id()));
                if image
                    .save_with_format(&temp, image::ImageFormat::Png)
                    .is_ok()
                {
                    let _ = fs::rename(&temp, path);
                } else {
                    let _ = fs::remove_file(temp);
                }
            }
        }
        Some(raw)
    });
    Cover { preview, metadata }
}

fn decode_cover(bytes: &[u8]) -> Option<RawRenderedPage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(80 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let image = if image.width() > 220 || image.height() > 340 {
        image.thumbnail(220, 340)
    } else {
        image
    };
    let image = image.to_rgba8();
    Some(RawRenderedPage {
        width: image.width() as usize,
        height: image.height() as usize,
        rgba: image.into_raw(),
        crop: CropBounds::default(),
    })
}

pub fn progress_line(ui: &egui::Ui, rect: Rect, fraction: f32, palette: ThemePalette) {
    ui.painter()
        .rect_filled(rect, 1.0, palette.border.gamma_multiply(0.50));
    if fraction > 0.0 {
        let filled =
            Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction, rect.height()));
        ui.painter()
            .rect_filled(filled, 1.0, palette.accent.gamma_multiply(0.66));
    }
}

impl SmartPdfReaderApp {
    fn request_cover(&mut self, ctx: &egui::Context, key: &str) {
        if self.covers.contains_key(key)
            || self.cover_jobs.len() >= 2
            || !self.cover_jobs.insert(key.to_owned())
        {
            return;
        }
        let needs_metadata = self
            .state
            .books
            .get(key)
            .is_none_or(|book| book.page_count == 0 || book.title.is_empty());
        let directory = self.covers_dir.clone();
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        let key = key.to_owned();
        std::thread::spawn(move || {
            let cover = load_cover(Path::new(&key), &directory, needs_metadata);
            let _ = tx.send(BgEvent::CoverReady { key, cover });
            ctx.request_repaint();
        });
    }

    pub(super) fn apply_cover(&mut self, key: String, cover: Cover) {
        self.cover_jobs.remove(&key);
        if !self.state.recent_files.contains(&key) {
            return;
        }
        if let Some((title, page_count)) = cover.metadata {
            let book = self.state.books.entry(key.clone()).or_default();
            if book.title.is_empty() {
                book.title = title;
            }
            if book.page_count == 0 {
                book.page_count = page_count;
            }
            self.save_state();
        }
        self.covers.insert(
            key,
            cover.preview.map(|raw| Thumbnail { raw, texture: None }),
        );
    }

    pub(super) fn draw_bookshelf(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        palette: ThemePalette,
    ) {
        let profile = self.current_eye_profile();
        let frame = egui::Frame::none().inner_margin(22.0);
        frame.show(ui, |ui| {
            ui.heading("Library");
            ui.add(
                egui::TextEdit::singleline(&mut self.shelf_filter)
                    .hint_text("Filter recent books")
                    .desired_width(280.0),
            );
            ui.add_space(12.0);
            if self.state.recent_files.is_empty() {
                ui.label("Open a PDF or EPUB to add it to your recent books.");
                if ui.button("Open Book").clicked() {
                    self.pick_book();
                }
                return;
            }
            let filter = self.shelf_filter.trim().to_lowercase();
            let books: Vec<_> = self
                .state
                .recent_files
                .iter()
                .filter(|key| {
                    key.to_lowercase().contains(&filter)
                        || self
                            .state
                            .books
                            .get(*key)
                            .is_some_and(|book| book.title.to_lowercase().contains(&filter))
                })
                .cloned()
                .collect();
            if books.is_empty() {
                ui.label("No recent books match the filter.");
                return;
            }
            let gap = 12.0;
            let grid_width =
                (ui.available_width() - ui.spacing().scroll.allocated_width()).max(1.0);
            let columns = ((grid_width + gap) / (188.0 + gap)).floor().max(1.0) as usize;
            let width = ((grid_width + gap) / columns as f32 - gap).min(260.0);
            let row_height = 280.0;
            let mut open = None;
            let mut remove = None;
            egui::ScrollArea::vertical()
                .id_salt("library-grid")
                .show_rows(ui, row_height, books.len().div_ceil(columns), |ui, rows| {
                    for row in rows {
                        ui.horizontal_top(|ui| {
                            ui.set_min_height(row_height);
                            ui.spacing_mut().item_spacing.x = gap;
                            for key in books.iter().skip(row * columns).take(columns) {
                                let card = ui
                                    .allocate_ui_with_layout(
                                        Vec2::new(width, row_height),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            self.draw_book_card(
                                                ctx, ui, key, width, profile, palette,
                                            )
                                        },
                                    )
                                    .inner;
                                if card.0 {
                                    open = Some(key.clone());
                                }
                                if card.1 {
                                    remove = Some(key.clone());
                                }
                            }
                        });
                    }
                });
            if let Some(key) = remove {
                self.state.recent_files.retain(|entry| entry != &key);
                self.covers.remove(&key);
                self.save_state();
            }
            if let Some(key) = open {
                self.open_book(PathBuf::from(key));
            }
        });
    }

    fn draw_book_card(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        key: &str,
        width: f32,
        profile: EyeCareProfile,
        palette: ThemePalette,
    ) -> (bool, bool) {
        self.request_cover(ctx, key);
        let state = self.state.books.get(key);
        let title = state
            .map(|book| book.title.as_str())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| {
                Path::new(key)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(key)
            });
        let page = state.map_or(0, |book| book.last_page);
        let is_epub = epub::is_epub(Path::new(key));
        let fraction = state.map_or(0.0, |book| {
            if is_epub {
                read_fraction(book.epub_words_read, book.epub_word_count)
            } else {
                read_fraction(book.furthest_page.max(page), book.page_count)
            }
        });
        let kind = if is_epub { "Chapter" } else { "Page" };
        egui::Frame::none()
            .fill(palette.panel_bg)
            .rounding(6.0)
            .inner_margin(8.0)
            .stroke(egui::Stroke::new(1.0_f32, palette.border))
            .show(ui, |ui| {
                ui.set_width((width - 18.0).max(1.0));
                let (rect, cover_response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 165.0), Sense::click());
                ui.painter().rect_filled(rect, 3.0, palette.widget_bg);
                if let Some(Some(cover)) = self.covers.get_mut(key) {
                    paint_cover(ctx, ui, rect.shrink(3.0), cover, profile, is_epub);
                } else {
                    let label = if self.cover_jobs.contains(key) {
                        "Loading cover…"
                    } else if is_epub {
                        "EPUB"
                    } else {
                        "PDF"
                    };
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(16.0),
                        palette.muted,
                    );
                }
                let title = crate::persian_bidi::reorder_line_for_egui(title);
                let title_response =
                    ui.add(egui::Button::new(RichText::new(&title).strong()).truncate());
                let open = cover_response.on_hover_text(&title).clicked()
                    || title_response.on_hover_text(&title).clicked();
                let (line, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
                progress_line(ui, line, fraction, palette);
                ui.small(format!(
                    "{:.0}% read · {kind} {}",
                    fraction * 100.0,
                    page.max(1)
                ));
                (open, ui.small_button("Remove from recent").clicked())
            })
            .inner
    }
}

fn paint_cover(
    ctx: &egui::Context,
    ui: &egui::Ui,
    rect: Rect,
    cover: &mut Thumbnail,
    profile: EyeCareProfile,
    is_epub: bool,
) {
    if cover
        .texture
        .as_ref()
        .is_none_or(|(old, _)| !is_epub && *old != profile)
    {
        let raw = &cover.raw;
        let mut pixels = raw.rgba.clone();
        if !is_epub {
            apply_eye_care_buffer(&mut pixels, raw.width, raw.height, profile);
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([raw.width, raw.height], &pixels);
        cover.texture = Some((
            profile,
            ctx.load_texture("book-cover", image, egui::TextureOptions::LINEAR),
        ));
    }
    let (_, texture) = cover.texture.as_ref().unwrap();
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    ui.painter().image(
        texture.id(),
        Rect::from_center_size(rect.center(), size * scale),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{AppState, BookState};

    #[test]
    fn cards_stack_content_without_clipping_at_desktop_and_narrow_widths() {
        for width in [1920.0, 350.0] {
            let ctx = egui::Context::default();
            let pdf = "api.pdf".to_owned();
            let epub = "systems.epub".to_owned();
            let state = AppState {
                recent_files: vec![pdf.clone(), epub.clone()],
                books: [
                    (
                        pdf.clone(),
                        BookState {
                            title: "API Design Patterns".to_owned(),
                            last_page: 38,
                            page_count: 100,
                            ..BookState::default()
                        },
                    ),
                    (
                        epub.clone(),
                        BookState {
                            title: "Systems Reading".to_owned(),
                            last_page: 2,
                            epub_words_read: 400,
                            epub_word_count: 1000,
                            ..BookState::default()
                        },
                    ),
                ]
                .into(),
                ..AppState::default()
            };
            let mut app = SmartPdfReaderApp::with_state(
                &ctx,
                state,
                std::env::temp_dir().join("book-card-layout.json"),
            );
            // Use the fallback cover labels to locate the cover area in egui's output.
            app.covers.extend([(pdf, None), (epub, None)]);
            let palette = app.current_eye_profile().tone.palette();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 740.0))),
                    ..egui::RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.draw_bookshelf(ctx, ui, palette));
                },
            );
            let text: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|clipped| {
                    if let egui::Shape::Text(shape) = &clipped.shape {
                        Some((
                            shape.galley.text(),
                            Rect::from_min_size(shape.pos, shape.galley.size()),
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            let rect = |label: &str| {
                text.iter()
                    .find(|(value, _)| *value == label)
                    .unwrap_or_else(|| panic!("Missing complete label: {label}"))
                    .1
            };
            let mut covers = Vec::new();
            for (cover_label, title_label, details_label) in [
                ("PDF", "API Design Patterns", "38% read · Page 38"),
                ("EPUB", "Systems Reading", "40% read · Chapter 2"),
            ] {
                let cover = rect(cover_label);
                let title = rect(title_label);
                let details = rect(details_label);
                let remove = text
                    .iter()
                    .find(|(label, button)| {
                        *label == "Remove from recent"
                            && (button.left() - details.left()).abs() < 15.0
                            && button.top() >= details.bottom()
                            && button.top() - details.bottom() < 24.0
                    })
                    .expect("Remove button below the reading details")
                    .1;
                assert!(cover.bottom() < title.top() && title.bottom() < details.top());
                assert!(title.right().max(details.right()).max(remove.right()) < width);
                assert!(output.shapes.iter().any(|clipped| {
                    matches!(&clipped.shape, egui::Shape::Rect(bar) if
                        (bar.rect.height() - 3.0).abs() < 0.1
                            && bar.rect.top() >= title.bottom() && bar.rect.bottom() <= details.top()
                            && bar.rect.left() <= details.left() && bar.rect.right() >= details.right())
                }), "Expected a full-width progress track between title and reading details");
                covers.push(cover);
            }
            if width > 1000.0 {
                assert!((covers[0].top() - covers[1].top()).abs() < 1.0);
                assert!(covers[0].right() < covers[1].left());
            } else {
                assert!(covers[0].bottom() < covers[1].top());
            }
        }
    }
}

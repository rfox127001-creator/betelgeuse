use eframe::egui::{self, Pos2, Rect, RichText, Sense, UiBuilder};

use super::{persian_bidi, SmartPdfReaderApp, ThemePalette};

const DIVIDER: f32 = 8.0;

fn split_rects(area: Rect, fraction: f32) -> (Rect, Rect, Rect) {
    let width = (area.width() - DIVIDER).max(0.0);
    let left_edge = area.left() + width * fraction.clamp(0.25, 0.75);
    let right_edge = (left_edge + DIVIDER).min(area.right());
    (
        Rect::from_min_max(area.min, Pos2::new(left_edge, area.bottom())),
        Rect::from_min_max(Pos2::new(right_edge, area.top()), area.max),
        Rect::from_min_max(
            Pos2::new(left_edge, area.top()),
            Pos2::new(right_edge, area.bottom()),
        ),
    )
}

pub(super) struct PdfFigures {
    texture: egui::TextureId,
    reflowed: String,
    pub(super) strips: Vec<(usize, Rect)>,
}

// Use Poppler's crop-box word positions and the same raster as the canvas.
// Keep full-width strips: diagram labels and vector strokes often extend beyond
// the embedded bitmap. The index is the paragraph following the strip.
fn pdf_strips(
    raw: &crate::RawRenderedPage,
    words: &[crate::WordBox],
    source: &str,
) -> Vec<(usize, Rect)> {
    if words.is_empty() || source.trim().is_empty() {
        return vec![];
    }
    let crop = raw.crop;
    let y = |v: f32| ((v - crop.y0) / (crop.y1 - crop.y0)).clamp(0.0, 1.0);
    let mut sorted: Vec<_> = words.iter().collect();
    sorted.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut rows: Vec<Vec<&crate::WordBox>> = Vec::new();
    for word in sorted {
        if let Some(line) = rows
            .last_mut()
            .filter(|l| word.y0 < (l[0].y0 + l[0].y1) * 0.5)
        {
            line.push(word);
        } else {
            rows.push(vec![word]);
        }
    }
    let paragraphs: Vec<_> = source.split("\n\n").collect();
    let mut barriers = vec![(0.0, 0.0, None)];
    let mut columns = 0;
    for line in &mut rows {
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let separated = line.windows(2).any(|p| p[1].x0 - p[0].x1 > 0.09);
        if separated {
            columns += 1;
        }
        let caption = line.len() > 1
            && matches!(line[0].text.as_str(), "Figure" | "Fig.")
            && line[1].text.starts_with(|c: char| c.is_ascii_digit());
        if caption || (!separated && line.len() >= 7) {
            let top = y(line[0].y0);
            let bottom = y(line.iter().map(|w| w.y1).fold(0.0, f32::max));
            let prefix = line
                .iter()
                .take(if caption { 2 } else { 3 })
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let index = paragraphs
                .iter()
                .position(|p| p.lines().any(|l| l.trim_start().starts_with(&prefix)));
            barriers.push((top, bottom, index.map(|i| (i, caption))));
        }
    }
    let full = vec![(0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)))];
    if columns >= 4 && !barriers.iter().any(|b| matches!(b.2, Some((_, true)))) {
        return full;
    }
    barriers.push((1.0, 1.0, None));
    let mut strips = vec![];
    for pair in barriers.windows(2) {
        let top = pair[0].1;
        let bottom = pair[1].0;
        if bottom - top < 0.045 {
            continue;
        }
        let start = (top * raw.height as f32).ceil() as usize;
        let end = (bottom * raw.height as f32) as usize;
        // Ignore white margins and short lines. Ink on rows without any
        // selectable words also catches drawings with no caption.
        let mut ink = 0;
        for row in start..end {
            let fraction = row as f32 / raw.height as f32;
            if words
                .iter()
                .any(|w| fraction >= y(w.y0) - 0.002 && fraction <= y(w.y1) + 0.002)
            {
                continue;
            }
            if raw.rgba[row * raw.width * 4..(row + 1) * raw.width * 4]
                .chunks_exact(4)
                .any(|p| p[..3].iter().any(|c| *c < 210))
            {
                ink += 1;
                if ink >= 5 {
                    break;
                }
            }
        }
        if ink < 5 {
            continue;
        }
        let index = match (pair[0].2, pair[1].2) {
            (_, Some((i, true))) => i,
            (Some((i, true)), _) => i + 1,
            (_, Some((i, false))) => i,
            _ if bottom == 1.0 => paragraphs.len(),
            _ => return full,
        };
        strips.push((
            index,
            Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(1.0, bottom)),
        ));
    }
    if strips.windows(2).any(|p| p[0].0 > p[1].0) {
        return full;
    }
    strips
}

impl SmartPdfReaderApp {
    pub(super) fn draw_bilingual(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        palette: ThemePalette,
    ) {
        let area = ui.available_rect_before_wrap();
        let tab = &mut self.tabs[self.active_tab];
        let clip = ui.clip_rect();
        let (_, _, handle) = split_rects(area, tab.bilingual_fraction);
        let response = ui.interact(
            handle,
            ui.id().with(("bilingual-divider", tab.document_id)),
            Sense::click_and_drag(),
        );
        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if response.dragged() {
            tab.bilingual_fraction = (tab.bilingual_fraction
                + response.drag_delta().x / (area.width() - DIVIDER).max(1.0))
            .clamp(0.25, 0.75);
        }
        if response.double_clicked() {
            tab.bilingual_fraction = 0.5;
        }
        let (left, right, handle) = split_rects(area, tab.bilingual_fraction);
        let id = tab.document_id;
        ui.allocate_rect(area, Sense::hover());
        let color = if response.hovered() || response.dragged() {
            palette.accent
        } else {
            palette.border
        };
        ui.painter().vline(
            handle.center().x,
            handle.y_range(),
            egui::Stroke::new(1.0_f32, color),
        );
        let (left, right) = if self.state.persian_left {
            (right, left)
        } else {
            (left, right)
        };
        let paired = tab
            .epub
            .as_ref()
            .and_then(|book| book.chapter(tab.page))
            .is_some_and(|chapter| {
                tab.current_book
                    .as_ref()
                    .and_then(|path| self.state.books.get(path.to_string_lossy().as_ref()))
                    .and_then(|book| book.translations.get(&tab.page))
                    .is_none_or(|text| tab.epub_view.can_pair(tab.page, chapter, text))
            });
        if paired {
            let mut spread = ui.new_child(UiBuilder::new().id_salt(("spread", id)).max_rect(area));
            spread.horizontal(|ui| {
                ui.menu_button("Persian", |ui| self.translation_controls(ctx, ui));
                self.swap_button(ui);
            });
            self.draw_columns(ctx, &mut spread, palette, Some((left, right)));
            return;
        }
        let mut original = ui.new_child(
            UiBuilder::new()
                .id_salt(("split-original", id))
                .max_rect(left),
        );
        original.set_clip_rect(clip.intersect(left));
        self.draw_document(ctx, &mut original, palette);

        let mut translation = ui.new_child(
            UiBuilder::new()
                .id_salt(("split-persian", id))
                .max_rect(right),
        );
        translation.set_clip_rect(clip.intersect(right));
        ui.painter().rect_filled(right, 0.0, palette.panel_bg);
        egui::Frame::none()
            .inner_margin(12.0)
            .show(&mut translation, |ui| {
                self.draw_persian_pane(ctx, ui, palette);
            });
    }

    fn swap_button(&mut self, ui: &mut egui::Ui) {
        if ui.small_button("Swap sides").clicked() {
            self.state.persian_left = !self.state.persian_left;
            self.save_state();
        }
    }

    fn translation_controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let tab = &self.tabs[self.active_tab];
        let page = tab.page;
        let chapter = tab.epub.is_some();
        let key = self.current_key_str();
        let cached = key
            .as_ref()
            .and_then(|key| self.state.books.get(key))
            .and_then(|book| book.translations.get(&page))
            .cloned();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Persian");
            let unit = if chapter { "Chapter" } else { "Page" };
            ui.small(format!("{unit} {page}"));
        });
        let mut translate = false;
        ui.horizontal_wrapped(|ui| {
            translate = ui
                .add_enabled(
                    !tab.translating && !tab.page_text.trim().is_empty(),
                    egui::Button::new(if chapter {
                        "Translate This Chapter"
                    } else {
                        "Translate This Page"
                    }),
                )
                .clicked();
        });
        if translate {
            self.translate_text(ctx, false, true);
        }
        self.draw_queue_controls(ctx, ui);
        if self.page_is_scanned() {
            self.draw_ocr_controls(ctx, ui);
        }
        ui.collapsing("More", |ui| {
            if let Some(text) = cached {
                if ui.button("Copy Persian").clicked() {
                    ctx.copy_text(text);
                }
            }
            self.draw_next_pages(ctx, ui);
            if !self.page_is_scanned() {
                self.draw_ocr_controls(ctx, ui);
            }
            ui.horizontal_wrapped(|ui| {
                let size_label = ui.label("Text size");
                let size_changed = ui
                    .add(
                        egui::DragValue::new(&mut self.state.persian_font_size)
                            .range(14.0..=26.0)
                            .speed(0.25)
                            .suffix(" pt")
                            .fixed_decimals(0),
                    )
                    .labelled_by(size_label.id)
                    .changed();
                let spacing_label = ui.label("Line spacing");
                let spacing_changed = ui
                    .add(
                        egui::DragValue::new(&mut self.state.persian_line_spacing)
                            .range(1.2..=2.1)
                            .speed(0.02)
                            .suffix("x")
                            .fixed_decimals(2),
                    )
                    .labelled_by(spacing_label.id)
                    .changed();
                if size_changed || spacing_changed {
                    self.save_state();
                }
            });
        });
        ui.separator();
    }

    fn draw_persian_pane(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, palette: ThemePalette) {
        self.swap_button(ui);
        self.translation_controls(ctx, ui);
        let tab = &self.tabs[self.active_tab];
        let page = tab.page;
        let width = tab.desired_render_width;
        let pdf = if tab.epub.is_none() && !self.page_is_scanned() && !tab.page_text.is_empty() {
            let profile = self.current_eye_profile();
            self.get_or_build_texture(ctx, page, width, profile)
                .and_then(|(id, _)| {
                    let tab = &mut self.tabs[self.active_tab];
                    let (_, raw) = tab
                        .raw_cache
                        .iter()
                        .filter(|((p, _), _)| *p == page)
                        .min_by_key(|((_, w), _)| w.abs_diff(width))?;
                    if tab.pdf_figures.as_ref().is_none_or(|f| f.texture != id) {
                        let strips = pdf_strips(raw, tab.word_cache.get(&page)?, &tab.page_text);
                        tab.pdf_figures = Some(PdfFigures {
                            texture: id,
                            reflowed: crate::libre::reflow(&tab.page_text),
                            strips,
                        });
                    }
                    Some((id, raw.height as f32 / raw.width as f32))
                })
        } else {
            None
        };
        let tab = &self.tabs[self.active_tab];
        let (page, document_id) = (tab.page, tab.document_id);
        let key = self.current_key_str();
        let cached = key
            .as_ref()
            .and_then(|key| self.state.books.get(key))
            .and_then(|book| book.translations.get(&page));
        if let Some(text) = cached.or_else(|| {
            pdf.as_ref()
                .and(tab.pdf_figures.as_ref())
                .map(|f| &f.reflowed)
        }) {
            let size = self.state.persian_font_size.clamp(14.0, 26.0);
            let spacing = self.state.persian_line_spacing.clamp(1.2, 2.1);
            egui::ScrollArea::vertical()
                .id_salt(("bilingual-page", document_id, page))
                .show(ui, |ui| {
                    let width = ui.available_width();
                    ui.set_min_width(width);
                    ui.spacing_mut().item_spacing.y = size * (spacing - 1.0);
                    let max_chars = (width / (size * 0.63)).floor() as usize;
                    let parts: Vec<_> = text.split("\n\n").collect();
                    let aligned = parts.len() == tab.page_text.split("\n\n").count();
                    for i in 0..=parts.len() {
                        if let (Some((id, aspect)), Some(figures)) = (&pdf, &tab.pdf_figures) {
                            for (index, uv) in &figures.strips {
                                if i == if aligned { *index } else { 0 } {
                                    let (area, _) = ui.allocate_exact_size(
                                        egui::vec2(width, width * aspect * uv.height()),
                                        Sense::hover(),
                                    );
                                    ui.painter().image(*id, area, *uv, egui::Color32::WHITE);
                                }
                            }
                        }
                        let Some(part) = parts.get(i) else { break };
                        if i > 0 {
                            ui.add_space(size * 0.55);
                        }
                        for (rtl, line) in persian_bidi::format_persian_for_egui(part, max_chars) {
                            let alignment = if rtl {
                                egui::Align::Max
                            } else {
                                egui::Align::Min
                            };
                            ui.with_layout(egui::Layout::top_down(alignment), |ui| {
                                let color = if cached.is_some() {
                                    palette.text
                                } else {
                                    palette.muted
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(line).size(size).color(color))
                                        .wrap(),
                                );
                            });
                        }
                    }
                });
        } else {
            let pending =
                self.tabs[self.active_tab].translating || self.translation_queue.is_some();
            ui.colored_label(
                palette.muted,
                if pending {
                    "Waiting for Persian translation…"
                } else if self.page_is_scanned() && tab.page_text.trim().is_empty() {
                    "This page has no selectable text, so run OCR before translating it."
                } else {
                    "This page is not translated yet. Press the translate button above."
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    #[test]
    fn pdf_preserves_ink_between_paragraphs_and_caption_in_crop_coordinates() {
        let mut raw = crate::RawRenderedPage {
            width: 100,
            height: 200,
            rgba: vec![255; 100 * 200 * 4],
            crop: crate::CropBounds {
                x0: 0.0,
                x1: 1.0,
                y0: 0.1,
                y1: 0.9,
            },
        };
        let mut words = Vec::new();
        for (y, line) in [
            (0.18, "A line of text with seven words"),
            (0.50, "Figure 2-1"),
            (0.54, "The last line also has seven words"),
        ] {
            for (i, word) in line.split_whitespace().enumerate() {
                let x = i as f32 * 0.1;
                words.push(crate::WordBox {
                    text: word.into(),
                    x0: x,
                    x1: x + 0.09,
                    y0: y,
                    y1: y + 0.04,
                    continuations: vec![],
                });
            }
        }
        let source =
            "A line of text with seven words\n\nFigure 2-1\n\nThe last line also has seven words";
        assert!(pdf_strips(&raw, &words, source).is_empty());
        for row in 45..90 {
            raw.rgba[row * 400 + 80] = 0;
        }
        let strips = pdf_strips(&raw, &words, source);
        assert_eq!(strips.len(), 1);
        assert_eq!(strips[0].0, 1);
        assert!((strips[0].1.top() - 0.15).abs() < 0.001);
        assert!((strips[0].1.bottom() - 0.5).abs() < 0.001);
        words.retain(|w| w.y0 != 0.50);
        assert_eq!(pdf_strips(&raw, &words, source)[0].0, 2);
    }

    #[test]
    fn pane_rectangles_share_the_available_space_and_clamp_the_divider() {
        let area = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(1000.0, 600.0));
        let (left, right, divider) = split_rects(area, 0.5);
        assert_eq!(left.width(), right.width());
        assert_eq!(left.right(), divider.left());
        assert_eq!(right.left(), divider.right());
        assert_eq!(left.width() + right.width() + divider.width(), area.width());
        assert_eq!(
            split_rects(area, 9.0).0.width(),
            (area.width() - DIVIDER) * 0.75
        );
    }

    #[test]
    fn drawn_persian_pane_tracks_the_visible_page_and_ignores_selection_output() {
        use crate::{reader_canvas::PageLayout, storage::AppState, BookTab};
        let ctx = egui::Context::default();
        let state = AppState::default();
        let mut app = SmartPdfReaderApp::with_state(
            &ctx,
            state,
            std::env::temp_dir().join("reader-bilingual-layout.json"),
        );
        let mut tab = BookTab::new(1, &app.state);
        tab.current_book = Some("fixture.pdf".into());
        tab.page_count = 2;
        tab.layout = PageLayout::Single;
        tab.in_flight_renders.extend([(10, 0), (11, 0), (12, 0)]);
        tab.translation_output = "نتیجه انتخاب".to_owned();
        app.tabs.push(tab);
        app.activate_tab(1);
        app.state
            .books
            .entry("fixture.pdf".into())
            .or_default()
            .translations = [(1, "صفحه نخست".to_owned()), (2, "صفحه دوم".to_owned())].into();
        let palette = app.current_eye_profile().tone.palette();
        for (page, expected) in [(1, "صفحه نخست"), (2, "صفحه دوم")] {
            app.tabs[1].page = page;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 720.0))),
                    ..egui::RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.draw_bilingual(ctx, ui, palette));
                },
            );
            let expected = persian_bidi::reorder_line_for_egui(expected);
            assert!(output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == expected && text.pos.x >= 600.0)
            }));
            let selection = persian_bidi::reorder_line_for_egui("نتیجه انتخاب");
            assert!(!output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == selection)
            }));
        }
    }
}

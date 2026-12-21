use eframe::egui::{self, Pos2, Rect, RichText, Sense, UiBuilder};

use super::{persian_bidi, SmartPdfReaderApp, ThemePalette};

const DIVIDER: f32 = 8.0;

/// The paragraph at the top of the Persian side, to keep it there when others change.
#[derive(Clone, Copy)]
pub(super) struct PersianAnchor {
    page: usize,
    revision: u64,
    paragraph: usize,
    top: f32,
}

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
// Keep the whole column, including vector strokes outside embedded bitmaps.
// The index is the paragraph following the strip.
fn pdf_strips(
    raw: &crate::RawRenderedPage,
    words: &[crate::WordBox],
    source: &str,
    math: bool,
) -> Vec<(usize, Rect)> {
    let full = vec![(0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)))];
    if words.is_empty() {
        return full;
    }
    if source.trim().is_empty() {
        return vec![];
    }
    let crop = raw.crop;
    let y = |v: f32| ((v - crop.y0) / (crop.y1 - crop.y0)).clamp(0., 1.);
    let x = |v: f32| ((v - crop.x0) / (crop.x1 - crop.x0)).clamp(0., 1.);
    let rows = crate::pdf_engine::word_rows(words);
    let mut layout = crate::pdf_engine::columns(&rows);
    let multiple = !layout.is_empty();
    if !multiple {
        layout.push(crate::pdf_engine::Column {
            bounds: [0., 0., 1., 1.],
            rows,
        });
    }
    let caption_height = layout
        .iter()
        .flat_map(|c| &c.rows)
        .find(|r| r.len() > 1 && r[0].text == "Figure" && r[1].text.ends_with(':'))
        .map(|r| r[0].y1 - r[0].y0);
    let paragraphs: Vec<_> = source.split("\n\n").collect();
    let mut strips = vec![];
    let mut cursor = 0;
    for region in layout {
        let [left, top, right, bottom] = region.bounds;
        let (left, right) = (x(left), x(right));
        if right <= left {
            continue;
        }
        let mut start = y(top);
        let mut anchor = cursor;
        for line in region.rows.iter().map(Some).chain([None]) {
            let mut caption = false;
            let mut index = None;
            let mut end = y(bottom);
            let mut next = end;
            if let Some(line) = line {
                let first = line[0];
                caption = line.len() > 1
                    && matches!(first.text.as_str(), "Figure" | "Fig.")
                    && line[1].text.starts_with(|c: char| c.is_ascii_digit())
                    && (line.len() == 2
                        || line[1].text.ends_with([':', '.'])
                        || !line[1].text.contains('-'));
                let letters = line
                    .iter()
                    .filter(|w| w.text.chars().filter(|c| c.is_alphabetic()).count() >= 3)
                    .count();
                // Labels in drawings can have many short words on one baseline.
                if !caption
                    && (caption_height.is_some_and(|h| first.y1 - first.y0 < h * 0.985)
                        || letters < if multiple { 4 } else { 5 }
                        || line.len() < if multiple { 5 } else { 7 }
                        || line.windows(2).any(|p| p[1].x0 - p[0].x1 > 0.065))
                {
                    continue;
                }
                end = y(first.y0);
                next = y(line.iter().map(|w| w.y1).fold(0., f32::max));
                let prefix = line
                    .iter()
                    .take(if caption { 2 } else { 3 })
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                index = paragraphs
                    .iter()
                    .enumerate()
                    .skip(cursor)
                    .find(|(_, p)| p.lines().any(|l| l.trim_start().starts_with(&prefix)))
                    .map(|(i, _)| i);
                if let Some(i) = index {
                    cursor = i;
                }
            }
            // On a captioned diagram even the strokes can be entirely inside
            // word boxes. Only require unexplained ink for unlabelled pictures.
            let height = end - start;
            if height > 0.045 {
                let a = (left * raw.width as f32) as usize;
                let b = (right * raw.width as f32) as usize;
                let has_ink = |r: usize| {
                    raw.rgba[(r * raw.width + a) * 4..(r * raw.width + b) * 4]
                        .chunks_exact(4)
                        .any(|p| p[..3].iter().any(|c| *c < 210))
                };
                let h = raw.height as f32;
                let range = (start * h).ceil() as usize..(end * h) as usize;
                let ink = range
                    .clone()
                    .filter(|&r| {
                        let v = r as f32 / h;
                        ((caption && height > 0.06)
                            || !words.iter().any(|w| {
                                w.x0 < region.bounds[2]
                                    && w.x1 > region.bounds[0]
                                    && v >= y(w.y0) - 0.002
                                    && v <= y(w.y1) + 0.002
                            }))
                            && has_ink(r)
                    })
                    .take(5)
                    .count();
                if ink >= 5 {
                    // Place the image before extracted labels, which can
                    // occupy several paragraphs.
                    let at = if !multiple && caption {
                        anchor.min(index.unwrap_or(paragraphs.len()))
                    } else {
                        index.unwrap_or(anchor)
                    };
                    strips.push((
                        at,
                        Rect::from_min_max(Pos2::new(left, start), Pos2::new(right, end)),
                    ));
                }
            }
            if let Some(i) = index {
                anchor = i + 1;
            }

            start = next;
        }
    }
    if math {
        for (index, bounds) in pdf_equations(words, &paragraphs) {
            let uv = Rect::from_min_max(
                Pos2::new(x(bounds[0]), y(bounds[1])),
                Pos2::new(x(bounds[2]), y(bounds[3])),
            );
            if uv.is_positive() && !strips.iter().any(|(_, strip)| strip.contains_rect(uv)) {
                strips.push((index, uv));
            }
        }
        strips.sort_by_key(|(index, _)| *index);
    }
    strips
}

// Find isolated bands of mathematical text bracketed by prose. Use the
// equation's own vertical bounds, not the surrounding strip of whitespace.
fn pdf_equations(words: &[crate::WordBox], paragraphs: &[&str]) -> Vec<(usize, [f32; 4])> {
    let rows = crate::pdf_engine::word_rows(words);
    let prose = |row: &[&crate::WordBox]| {
        row.iter()
            .filter(|w| w.text.chars().filter(|c| c.is_alphabetic()).count() >= 3)
            .count()
            >= 4
    };
    let bounds = |row: &[&crate::WordBox]| {
        row.iter().fold([1.0_f32, 1.0, 0.0, 0.0], |b, w| {
            [
                b[0].min(w.x0),
                b[1].min(w.y0),
                b[2].max(w.x1),
                b[3].max(w.y1),
            ]
        })
    };
    let left = rows
        .iter()
        .filter(|row| prose(row))
        .map(|r| r[0].x0)
        .min_by(f32::total_cmp)
        .unwrap_or(0.0);
    let mut cursor = 0;
    let mut displays: Vec<(usize, [f32; 4])> = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        if prose(&rows[index]) {
            let mut prefix = rows[index].iter().map(|w| w.text.as_str());
            let prefix = format!("{} {}", prefix.next().unwrap(), prefix.next().unwrap());
            if let Some((at, _)) = paragraphs
                .iter()
                .enumerate()
                .skip(cursor)
                .find(|(_, p)| p.lines().any(|line| line.trim_start().starts_with(&prefix)))
            {
                cursor = at;
            }
            index += 1;
            continue;
        }
        let first = index;
        let mut b = bounds(&rows[index]);
        index += 1;
        while index < rows.len() && !prose(&rows[index]) {
            let next = bounds(&rows[index]);
            if next[1] - b[3] > 0.004 {
                break;
            }
            b = [
                b[0].min(next[0]),
                b[1],
                b[2].max(next[2]),
                b[3].max(next[3]),
            ];
            index += 1;
        }
        let prev = first.checked_sub(1).map_or(0.0, |i| bounds(&rows[i])[3]);
        let next = rows.get(index).map_or(1.0, |r| bounds(r)[1]);
        let symbols = rows[first..index].iter().flatten().any(|w| {
            w.text.contains([
                '=', '∈', '⊂', '⊆', '∪', '∩', '≤', '≥', '∑', '∫', '√', '∀', '∃', '×', '⇒',
            ]) || w.text.matches(',').count() >= 3
        });
        if symbols && b[0] > left + 0.03 && b[1] - prev > 0.003 && next - b[3] > 0.003 {
            let at = (cursor + 1).min(paragraphs.len());
            let y0 = b[1] - 0.002;
            let y1 = b[3] + 0.002;
            // Consecutive displayed lines under one paragraph share one image.
            if let Some((_, last)) = displays
                .last_mut()
                .filter(|(i, last)| *i == at && y0 - last[3] < 0.012)
            {
                last[0] = last[0].min((b[0] - 0.025).max(0.0));
                last[2] = last[2].max((b[2] + 0.025).min(1.0));
                last[3] = y1;
            } else {
                displays.push((
                    at,
                    [(b[0] - 0.025).max(0.0), y0, (b[2] + 0.025).min(1.0), y1],
                ));
            }
        }
    }
    displays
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
                        let words = tab.word_cache.get(&page)?;
                        let math = crate::glossary::for_book(
                            "[math]",
                            &tab.title,
                            tab.current_book
                                .as_deref()
                                .and_then(std::path::Path::file_name)
                                .and_then(std::ffi::OsStr::to_str)
                                .unwrap_or_default(),
                        )
                        .is_some();
                        let strips = pdf_strips(raw, words, &tab.page_text, math);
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
        let live = key.as_ref().and_then(|key| self.live.page(key, page));
        let revision = live.as_ref().map_or(0, |live| live.revision());
        let total = live.as_ref().map_or(0, |live| live.total());
        let ready = live.map(|live| live.paragraphs()).unwrap_or_default();
        // A new paragraph above the open one must not move the text under the reader's eyes.
        let anchor = tab
            .persian_anchor
            .filter(|old| old.page == page && old.revision != revision);
        let mut next_anchor = None;
        let mut shift = 0.0;
        if let Some(text) = cached.or_else(|| {
            pdf.as_ref()
                .and(tab.pdf_figures.as_ref())
                .map(|f| &f.reflowed)
        }) {
            let size = self.state.persian_font_size.clamp(14.0, 26.0);
            let spacing = self.state.persian_line_spacing.clamp(1.2, 2.1);
            let mut output = egui::ScrollArea::vertical()
                .id_salt(("bilingual-page", document_id, page))
                .show(ui, |ui| {
                    let width = ui.available_width();
                    ui.set_min_width(width);
                    ui.spacing_mut().item_spacing.y = size * (spacing - 1.0);
                    let max_chars = (width / (size * 0.63)).floor() as usize;
                    let parts: Vec<_> = text.split("\n\n").collect();
                    let aligned = parts.len() == tab.page_text.split("\n\n").count();
                    // Places in the text itself, so the reader's own scrolling does not count.
                    let origin = ui.min_rect().top();
                    let mut tops = Vec::new();
                    for i in 0..=parts.len() {
                        if let (Some((id, aspect)), Some(figures)) = (&pdf, &tab.pdf_figures) {
                            for (index, uv) in &figures.strips {
                                if i == if aligned { *index } else { 0 } {
                                    let image_width = width * (uv.width() * 1.5).min(1.0);
                                    let (area, _) = ui.allocate_exact_size(
                                        egui::vec2(
                                            image_width,
                                            image_width * aspect * uv.height() / uv.width(),
                                        ),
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
                        tops.push(ui.cursor().top() - origin);
                        // With other paragraph counts a new paragraph has no certain place.
                        let new = ready.get(&i).filter(|_| total == parts.len());
                        let part = new.map_or(*part, String::as_str);
                        for (rtl, line) in persian_bidi::format_persian_for_egui(part, max_chars) {
                            let alignment = if rtl {
                                egui::Align::Max
                            } else {
                                egui::Align::Min
                            };
                            ui.with_layout(egui::Layout::top_down(alignment), |ui| {
                                let color = if cached.is_some() || new.is_some() {
                                    palette.text
                                } else {
                                    palette.muted
                                };
                                ui.add(
                                    egui::Label::new(
                                        if persian_bidi::needs_math_font(&line) {
                                            RichText::new(line).monospace()
                                        } else {
                                            RichText::new(line)
                                        }
                                        .size(size)
                                        .color(color),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    }
                    if let Some(old) = anchor {
                        shift = tops.get(old.paragraph).map_or(0.0, |top| top - old.top);
                    }
                    let paragraph = tops
                        .partition_point(|top| *top <= ui.clip_rect().top() - origin + shift)
                        .saturating_sub(1);
                    self.live.set_reading(page, paragraph);
                    next_anchor = Some(PersianAnchor {
                        page,
                        revision,
                        paragraph,
                        top: tops.get(paragraph).copied().unwrap_or(0.0),
                    });
                });
            if shift != 0.0 {
                output.state.offset.y = (output.state.offset.y + shift).max(0.0);
                output.state.store(ctx, output.id);
                ctx.request_discard("the page moved under the reader");
            }
            self.tabs[self.active_tab].persian_anchor = next_anchor;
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
    #[ignore = "set READER_BOOK and optionally READER_AUDIT_DIR or READER_FIGURE_PAGES"]
    fn live_pdf_layout() {
        use crate::pdf_engine::*;
        let path = std::path::PathBuf::from(std::env::var_os("READER_BOOK").unwrap());
        let dir = std::env::var_os("READER_AUDIT_DIR").map(std::path::PathBuf::from);
        let requested = std::env::var("READER_FIGURE_PAGES").unwrap_or_default();
        let meta = inspect_pdf(&path).unwrap();
        let math = crate::glossary::for_book(
            "[math]",
            &meta.title,
            path.file_name().unwrap().to_str().unwrap(),
        )
        .is_some();
        let mut changed = Vec::new();
        let mut counts = [0; 3];
        for page in 1..=meta.page_count {
            let old = extract_page_text(&path, page).unwrap();
            let words = extract_page_words(&path, page);
            let text = reading_text(old.clone(), &words);
            if old != text {
                changed.push(page);
                if let Some(dir) = &dir {
                    std::fs::write(dir.join(format!("{page}.before.txt")), &old).unwrap();
                    std::fs::write(dir.join(format!("{page}.after.txt")), &text).unwrap();
                }
            }
            let captioned = requested == "numbered"
                && old.lines().any(|line| {
                    line.starts_with("Figure ")
                        && line.split_whitespace().nth(1).is_some_and(|number| {
                            number.ends_with(':')
                                && number.starts_with(|c: char| c.is_ascii_digit())
                        })
                });
            if !captioned && !requested.split(',').any(|n| n.parse() == Ok(page)) {
                continue;
            }
            let raw = render_pdf_page_raw(&path, page, 960, false, false).unwrap();
            let strips = pdf_strips(&raw, &words, &text, math);
            let cropped = auto_crop_margins(&raw);
            let cropped_strips = pdf_strips(&cropped, &words, &text, math);
            let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            counts[if strips.is_empty() {
                0
            } else if strips.iter().any(|(_, r)| *r == full) {
                2
            } else {
                1
            }] += 1;
            println!("page {page}: {strips:?}; margin crop: {cropped_strips:?}");
            if let Some(dir) = &dir {
                let image =
                    image::RgbaImage::from_raw(raw.width as u32, raw.height as u32, raw.rgba)
                        .unwrap();
                image.save(dir.join(format!("{page}.png"))).unwrap();
                for (i, (_, uv)) in strips.iter().enumerate() {
                    let x = (uv.left() * image.width() as f32) as u32;
                    let y = (uv.top() * image.height() as f32) as u32;
                    let w = ((uv.right() * image.width() as f32) as u32).saturating_sub(x);
                    let h = ((uv.bottom() * image.height() as f32) as u32).saturating_sub(y);
                    if w > 0 && h > 0 {
                        image::imageops::crop_imm(&image, x, y, w, h)
                            .to_image()
                            .save(dir.join(format!("{page}-{i}.png")))
                            .unwrap();
                    }
                }
            }
        }
        println!(
            "{} pages; text changed on {changed:?}; none/strip/full = {counts:?}",
            meta.page_count
        );
    }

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
        assert!(pdf_strips(&raw, &words, source, false).is_empty());
        for row in 45..90 {
            raw.rgba[row * 400 + 80] = 0;
        }
        let strips = pdf_strips(&raw, &words, source, false);
        assert_eq!(strips.len(), 1);
        assert_eq!(strips[0].0, 1);
        assert!((strips[0].1.top() - 0.15).abs() < 0.001);
        assert!((strips[0].1.bottom() - 0.5).abs() < 0.001);
        words.retain(|w| w.y0 != 0.50);
        assert_eq!(pdf_strips(&raw, &words, source, false)[0].0, 2);
    }

    #[test]
    fn selectable_equations_need_no_unexplained_ink() {
        let mut raw = crate::RawRenderedPage {
            width: 10,
            height: 200,
            rgba: vec![255; 8000],
            crop: Default::default(),
        };
        let words = vec![crate::WordBox {
            text: "x∈A".into(),
            x0: 0.4,
            x1: 0.6,
            y0: 0.45,
            y1: 0.55,
            continuations: vec![],
        }];
        for row in 91..108 {
            raw.rgba[row * 40 + 20] = 0;
        }
        let strips = pdf_strips(&raw, &words, "x∈A", true);
        assert_eq!(strips.len(), 1);
        assert!(strips[0].1.top() < 0.45 && strips[0].1.bottom() > 0.55);
    }

    #[test]
    fn scan_keeps_the_complete_raster_after_ocr() {
        let raw = crate::RawRenderedPage {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
            crop: Default::default(),
        };
        let strips = pdf_strips(&raw, &[], "Recognized words", false);
        assert_eq!(
            strips,
            [(0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)))]
        );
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

    #[test]
    fn a_new_paragraph_above_does_not_move_the_text_being_read() {
        use crate::{reader_canvas::PageLayout, storage::AppState, BookTab};
        let ctx = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        let mut app = SmartPdfReaderApp::with_state(&ctx, AppState::default(), file);
        let mut tab = BookTab::new(1, &app.state);
        tab.current_book = Some("fixture.pdf".into());
        tab.page_count = 1;
        tab.layout = PageLayout::Single;
        tab.in_flight_renders.extend([(10, 0), (11, 0), (12, 0)]);
        app.tabs.push(tab);
        app.activate_tab(1);
        let page = |word: &str| {
            let lines: Vec<_> = (0..60).map(|i| format!("{word} {i}")).collect();
            lines.join("\n\n")
        };
        app.tabs[1].page = 1;
        app.tabs[1].page_text = page("Paragraph");
        app.tabs[1].page_text_for_page = 1;
        let book = app.state.books.entry("fixture.pdf".into()).or_default();
        book.translations.insert(1, page("بند"));
        let palette = app.current_eye_profile().tone.palette();
        let mut draw = |app: &mut SmartPdfReaderApp, wheel: f32| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 720.0))),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(Pos2::new(900.0, 500.0)));
            if wheel != 0.0 {
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, wheel),
                    modifiers: Default::default(),
                });
            }
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_bilingual(ctx, ui, palette));
            });
            let mut shown = Vec::new();
            for clipped in output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    if text.pos.x >= 600.0 && clipped.clip_rect.contains(text.pos) {
                        shown.push((text.galley.text().to_owned(), text.pos.y));
                    }
                }
            }
            shown
        };
        draw(&mut app, 0.0);
        draw(&mut app, -900.0);
        for _ in 0..40 {
            draw(&mut app, 0.0);
        }
        let before = draw(&mut app, 0.0);
        let first = persian_bidi::reorder_line_for_egui("بند 0");
        assert!(before.iter().all(|(text, _)| *text != first));
        let live = app
            .live
            .begin(crate::live::Job::Background, "fixture.pdf", 1, &ctx);
        live.set_total(60);
        live.ready(0, &"یک بند خیلی بلندتر از قبل ".repeat(30));
        let after = draw(&mut app, 0.0);
        let common: Vec<_> = before
            .iter()
            .filter_map(|(text, y)| Some((y, after.iter().find(|(new, _)| new == text)?.1)))
            .collect();
        assert!(common.len() > 5, "{before:?} {after:?}");
        for (old, new) in common {
            assert!((old - new).abs() < 1.5, "{old} moved to {new}");
        }
    }
}

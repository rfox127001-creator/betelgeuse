use eframe::egui::{self, Color32, Rect, RichText};

use crate::pdf_engine::{CropBounds, WordBox};
use crate::storage::{export_book_markdown, BookNote, HighlightColor, WordSpan};

use super::{SideTab, SmartPdfReaderApp, ThemePalette};

pub fn matching_span(note: &BookNote, words: &[WordBox]) -> Option<WordSpan> {
    let span = note.span?;
    let selected = span.get(words)?;
    let intact = note.quote.split_whitespace().eq(selected
        .iter()
        .flat_map(|word| word.text.split_whitespace()));
    intact.then_some(span)
}

/// UI swatch / badge color for a highlight category (used in the Notes sidebar & Highlight menu).
pub fn wash(color: HighlightColor, dark: bool) -> Color32 {
    if dark {
        match color {
            HighlightColor::Yellow => Color32::from_rgba_unmultiplied(235, 188, 72, 110),
            HighlightColor::Green => Color32::from_rgba_unmultiplied(72, 204, 148, 105),
            HighlightColor::Cyan => Color32::from_rgba_unmultiplied(76, 186, 238, 105),
            HighlightColor::Rose => Color32::from_rgba_unmultiplied(238, 122, 162, 105),
        }
    } else {
        match color {
            HighlightColor::Yellow => Color32::from_rgba_unmultiplied(254, 236, 116, 220),
            HighlightColor::Green => Color32::from_rgba_unmultiplied(178, 242, 192, 220),
            HighlightColor::Cyan => Color32::from_rgba_unmultiplied(174, 230, 255, 220),
            HighlightColor::Rose => Color32::from_rgba_unmultiplied(255, 194, 214, 220),
        }
    }
}

/// True multiply RGB multipliers for light paper: white paper becomes crisp luminous marker,
/// while pure black text (0, 0, 0) stays 100% jet-black (0, 0, 0) with zero washout!
fn light_multiply_rgb(color: HighlightColor) -> [f32; 3] {
    match color {
        HighlightColor::Yellow => [1.00, 0.94, 0.50],
        HighlightColor::Green => [0.73, 0.96, 0.78],
        HighlightColor::Cyan => [0.71, 0.91, 1.00],
        HighlightColor::Rose => [1.00, 0.78, 0.86],
    }
}

/// Rich jewel background tints for dark paper (applied only to dark background pixels so bright
/// text ink stays 100% sharp and readable).
fn dark_tint_rgb(color: HighlightColor) -> [f32; 3] {
    match color {
        HighlightColor::Yellow => [118.0, 94.0, 28.0],
        HighlightColor::Green => [26.0, 92.0, 64.0],
        HighlightColor::Cyan => [24.0, 82.0, 116.0],
        HighlightColor::Rose => [112.0, 40.0, 68.0],
    }
}

/// Bakes saved highlights directly into a rendered RGBA8 page buffer using true Multiply blending
/// on light paper (keeping black ink 100% jet-black!) and ink-preserving background tinting on
/// dark paper (keeping light ink 100% crisp!).
pub fn bake_page_highlights(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    crop: CropBounds,
    page_is_dark: bool,
    words: &[WordBox],
    notes: &[BookNote],
    page: usize,
) {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 || words.is_empty() {
        return;
    }
    let page_rect = Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::Vec2::new(width as f32, height as f32),
    );
    let pad_x = (width as f32 * 0.0025).clamp(2.0, 5.0);
    let pad_y = (height as f32 * 0.0018).clamp(1.5, 4.0);

    for note in notes {
        if note.page != page {
            continue;
        }
        let Some(span) = matching_span(note, words) else {
            continue;
        };
        let bands = crate::reader_canvas::merge_line_rects(
            crate::reader_canvas::span_screen_rects(words, span, page_rect, crop),
        );
        for band in bands {
            let expanded = band.expand2(egui::Vec2::new(pad_x, pad_y));
            let x0 = (expanded.min.x.floor() as isize).clamp(0, width as isize) as usize;
            let x1 = (expanded.max.x.ceil() as isize).clamp(0, width as isize) as usize;
            let y0 = (expanded.min.y.floor() as isize).clamp(0, height as isize) as usize;
            let y1 = (expanded.max.y.ceil() as isize).clamp(0, height as isize) as usize;
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            if !page_is_dark {
                let [mr, mg, mb] = light_multiply_rgb(note.color);
                for y in y0..y1 {
                    let row = y * width;
                    for x in x0..x1 {
                        let off = (row + x) * 4;
                        rgba[off] = (rgba[off] as f32 * mr).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 1] = (rgba[off + 1] as f32 * mg).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 2] = (rgba[off + 2] as f32 * mb).round().clamp(0.0, 255.0) as u8;
                    }
                }
            } else {
                let [tr, tg, tb] = dark_tint_rgb(note.color);
                for y in y0..y1 {
                    let row = y * width;
                    for x in x0..x1 {
                        let off = (row + x) * 4;
                        let r = rgba[off] as f32;
                        let g = rgba[off + 1] as f32;
                        let b = rgba[off + 2] as f32;
                        let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                        // Only tint dark background pixels; keep light ink pixels untouched
                        let bg_w = ((0.62 - lum) / 0.42).clamp(0.0, 1.0);
                        let mix = 0.72 * bg_w;
                        rgba[off] = (r + (tr - r) * mix).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 1] = (g + (tg - g) * mix).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 2] = (b + (tb - b) * mix).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// Ultra-clean GNOME Papers-style active text selection wash (soft neutral tint on light paper,
/// calm translucent accent on dark paper — never washes out underlying letters).
pub fn selection_fill(palette: ThemePalette, page_is_dark: bool) -> Color32 {
    if page_is_dark {
        let a = palette.accent;
        Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 60)
    } else {
        Color32::from_rgba_unmultiplied(70, 95, 130, 44)
    }
}

impl SmartPdfReaderApp {
    pub(super) fn save_selection_highlight(&mut self, color: HighlightColor) {
        if self.tabs[self.active_tab].text_selection.is_none() {
            return;
        }
        self.tabs[self.active_tab].note_color = color;
        self.add_note(String::new());
        self.status_msg = "Highlight saved.".to_owned();
        self.clear_selection();
    }

    fn add_note(&mut self, note: String) -> Option<usize> {
        let key = self.current_key_str()?;
        let selection = self.tabs[self.active_tab]
            .text_selection
            .filter(|_| !self.tabs[self.active_tab].selected_text.is_empty());
        let (page, quote, span) = if let Some(range) = selection {
            (
                range.page,
                self.tabs[self.active_tab].selected_text.clone(),
                Some(WordSpan::new(range.start_idx, range.end_idx)),
            )
        } else {
            let quote = self.tabs[self.active_tab]
                .selection_text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect();
            (self.tabs[self.active_tab].page, quote, None)
        };
        let persian = if span.is_some()
            && self.state.books.get(&key).is_none_or(|book| book.notebook.auto_highlights)
        {
            self.notebook_translation(page, &quote)
        } else {
            String::new()
        };
        let book = self.state.books.entry(key).or_default();
        if let Some(span) = span {
            if let Some((index, previous)) =
                book.notes.iter_mut().enumerate().find(|(_, previous)| {
                    previous.page == page && previous.span == Some(span) && previous.quote == quote
                })
            {
                previous.color = self.tabs[self.active_tab].note_color;
                if !note.is_empty() {
                    previous.note = note;
                }
                book.notebook.capture_highlight(previous, persian);
                self.save_state();
                self.invalidate_eye_textures();
                return Some(index);
            }
        }
        let index = book.notes.len();
        book.notes.push(BookNote {
            page,
            quote,
            note,
            color: self.tabs[self.active_tab].note_color,
            span,
        });
        if span.is_some() {
            book.notebook.capture_highlight(&book.notes[index], persian);
        }
        self.save_state();
        self.invalidate_eye_textures();
        Some(index)
    }

    pub(super) fn start_selection_note(&mut self) {
        self.tabs[self.active_tab].focused_note = None;
        self.tabs[self.active_tab].note_draft.clear();
        if let Some(selection) = self.tabs[self.active_tab].text_selection {
            if selection.page != self.tabs[self.active_tab].page {
                self.go_to_page(selection.page, false);
            }
        }
        self.side_open = true;
        self.side_tab = SideTab::Notes;
        self.tabs[self.active_tab].bilingual_split = false;
    }

    pub(super) fn focus_note(&mut self, index: usize) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let Some(note) = self
            .state
            .books
            .get(&key)
            .and_then(|book| book.notes.get(index))
        else {
            return;
        };
        self.tabs[self.active_tab].note_draft.clone_from(&note.note);
        self.tabs[self.active_tab].note_color = note.color;
        self.tabs[self.active_tab].focused_note = Some(index);
        self.side_open = true;
        self.side_tab = SideTab::Notes;
        self.tabs[self.active_tab].bilingual_split = false;
    }

    pub(super) fn draw_notes(&mut self, ui: &mut egui::Ui, palette: ThemePalette) {
        let Some(key) = self.current_key_str() else {
            return;
        };
        let unit = if self.tabs[self.active_tab].epub.is_some() {
            "Chapter"
        } else {
            "Page"
        };
        let editing = self.tabs[self.active_tab]
            .focused_note
            .and_then(|index| self.state.books.get(&key)?.notes.get(index));
        ui.heading(if editing.is_some() {
            "Edit Note or Highlight"
        } else {
            "Add Note"
        });
        if let Some(note) = editing {
            ui.small(format!("{unit} {}", note.page));
            if !note.quote.is_empty() {
                ui.add(egui::Label::new(&note.quote).truncate())
                    .on_hover_text(&note.quote);
            }
        } else {
            let source = self.tabs[self.active_tab]
                .text_selection
                .map_or(self.tabs[self.active_tab].page, |range| range.page);
            ui.small(format!("{unit} {source}"));
        }
        ui.horizontal_wrapped(|ui| {
            for color in HighlightColor::ALL {
                ui.selectable_value(
                    &mut self.tabs[self.active_tab].note_color,
                    color,
                    color.label(),
                );
            }
        });
        ui.add(
            egui::TextEdit::multiline(&mut self.tabs[self.active_tab].note_draft)
                .hint_text("Write a note or takeaway…")
                .desired_width(f32::INFINITY)
                .desired_rows(3),
        );
        ui.horizontal_wrapped(|ui| {
            if let Some(index) = self.tabs[self.active_tab].focused_note {
                if ui.button("Save Changes").clicked() {
                    if let Some(note) = self
                        .state
                        .books
                        .get_mut(&key)
                        .and_then(|book| book.notes.get_mut(index))
                    {
                        note.note = self.tabs[self.active_tab].note_draft.trim().to_owned();
                        note.color = self.tabs[self.active_tab].note_color;
                        self.save_state();
                        self.invalidate_eye_textures();
                        self.status_msg = "Note updated.".to_owned();
                    }
                }
                if ui.button("Delete").clicked() {
                    if let Some(book) = self.state.books.get_mut(&key) {
                        if index < book.notes.len() {
                            book.notes.remove(index);
                        }
                    }
                    self.tabs[self.active_tab].focused_note = None;
                    self.tabs[self.active_tab].note_draft.clear();
                    self.save_state();
                    self.invalidate_eye_textures();
                }
                if ui.button("New Note").clicked() {
                    self.tabs[self.active_tab].focused_note = None;
                    self.tabs[self.active_tab].note_draft.clear();
                }
            } else if ui
                .add_enabled(
                    !self.tabs[self.active_tab].note_draft.trim().is_empty(),
                    egui::Button::new("Save Note"),
                )
                .clicked()
            {
                self.tabs[self.active_tab].focused_note =
                    self.add_note(self.tabs[self.active_tab].note_draft.trim().to_owned());
            }
            if ui.button("Export Markdown…").clicked() {
                if let Some(book) = self.state.books.get(&key) {
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name("book-notes.md")
                        .add_filter("Markdown", &["md"])
                        .save_file()
                    {
                        self.status_msg = match export_book_markdown(
                            &self.tabs[self.active_tab].title,
                            book,
                            &dest,
                        ) {
                            Ok(()) => format!("Exported notes to {}", dest.display()),
                            Err(error) => error,
                        };
                    }
                }
            }
        });
        ui.separator();
        let mut requested = None;
        egui::ScrollArea::vertical()
            .id_salt("book-notes")
            .show(ui, |ui| {
                if let Some(book) = self.state.books.get(&key) {
                    for (index, note) in book.notes.iter().enumerate().rev() {
                        ui.horizontal(|ui| {
                            let color = wash(note.color, palette.is_dark);
                            let (rect, _) = ui
                                .allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 2.0, color);
                            if ui.small_button(format!("{unit} {}", note.page)).clicked() {
                                requested = Some((note.page, index, true));
                            }
                            let text = if note.note.is_empty() {
                                &note.quote
                            } else {
                                &note.note
                            };
                            let label: String = text.chars().take(56).collect();
                            if ui
                                .selectable_label(
                                    self.tabs[self.active_tab].focused_note == Some(index),
                                    RichText::new(crate::persian_bidi::reorder_line_for_egui(
                                        &label,
                                    )),
                                )
                                .on_hover_text(text)
                                .clicked()
                            {
                                requested = Some((note.page, index, false));
                            }
                        });
                    }
                }
            });
        if let Some((page, index, jump)) = requested {
            if jump {
                self.jump_to(page);
            }
            self.focus_note(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply_highlight_tints_white_paper_while_keeping_black_ink_pure_black() {
        // 4x2 image: left half white paper (255,255,255), right half jet-black text (0,0,0)
        let mut rgba = vec![
            255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255,
            255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255,
        ];
        let words = vec![WordBox {
            text: "Helm".into(),
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
            continuations: Vec::new(),
        }];
        let notes = vec![BookNote {
            page: 1,
            quote: "Helm".into(),
            note: String::new(),
            color: HighlightColor::Green,
            span: Some(WordSpan::new(0, 0)),
        }];
        bake_page_highlights(
            &mut rgba,
            4,
            2,
            CropBounds::default(),
            false,
            &words,
            &notes,
            1,
        );
        // White paper pixel became mint green
        assert!(rgba[1] > rgba[0] && rgba[1] > 235);
        // Black text pixel stayed 100% pure black (0, 0, 0) — zero pale-green washout!
        assert_eq!(&rgba[8..11], &[0, 0, 0]);
    }
}

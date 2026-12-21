use eframe::egui::{self, Pos2, Rect, RichText, Sense, UiBuilder};

use super::{
    pdf_figures::{paragraph, PdfFigures},
    persian_bidi, SmartPdfReaderApp, ThemePalette,
};

const DIVIDER: f32 = 8.0;

/// The paragraph at the top of the Persian side, to keep it there when others change.
#[derive(Clone, Copy)]
pub(super) struct PersianAnchor {
    page: usize,
    revision: u64,
    texture: Option<egui::TextureId>,
    paragraph: usize,
    top: f32,
}

fn anchor_shift(tops: &[(usize, f32)], old: PersianAnchor) -> f32 {
    tops.iter()
        .find(|(i, _)| *i >= old.paragraph)
        .map_or(0., |(_, top)| top - old.top)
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
        let can_translate = !tab.translating && !tab.page_text.trim().is_empty();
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
                    can_translate,
                    egui::Button::new(if chapter {
                        "Translate This Chapter"
                    } else {
                        "Translate This Page"
                    }),
                )
                .clicked();
            self.notebook_paragraph_menu(ui, page);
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
                        tab.pdf_figures =
                            Some(PdfFigures::new(id, raw, words, &tab.page_text, math));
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
        let texture = pdf.map(|(id, _)| id);
        let anchor = tab
            .persian_anchor
            .filter(|old| old.page == page && (old.revision != revision || old.texture != texture));
        let mut next_anchor = None;
        let mut shift = 0.0;
        let mut save_picture = None;
        let figures = pdf.and(tab.pdf_figures.as_ref());
        if let Some(text) = cached.or_else(|| figures.map(|f| &f.reflowed)) {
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
                    let mut draw_picture = |ui: &mut egui::Ui, uv: Rect| {
                        let Some((id, aspect)) = pdf else { return };
                        let image_width = width * (uv.width() * 1.5).min(1.0);
                        let (area, image) = ui.allocate_exact_size(
                            egui::vec2(
                                image_width,
                                image_width * aspect * uv.height() / uv.width(),
                            ),
                            Sense::click(),
                        );
                        ui.painter().image(id, area, uv, egui::Color32::WHITE);
                        image.context_menu(|ui| {
                            if ui.button("Add to notebook").clicked() {
                                save_picture = Some(uv);
                                ui.close_menu();
                            }
                        });
                    };
                    for i in 0..=parts.len() {
                        if let Some(figures) = figures {
                            for (index, uv) in &figures.strips {
                                if i == if aligned { *index } else { 0 } {
                                    draw_picture(ui, *uv);
                                }
                            }
                            if !aligned && i == 0 {
                                for &uv in &figures.fallback {
                                    draw_picture(ui, uv);
                                }
                            }
                        }
                        let Some(part) = parts.get(i) else { break };
                        let new = ready.get(&i).filter(|_| total == parts.len());
                        let part = new.map_or(*part, String::as_str);
                        let (before, image, after) = paragraph(figures, aligned, i, part);
                        if before.is_empty() && image.is_none() {
                            continue;
                        }
                        if !tops.is_empty() {
                            ui.add_space(size * 0.55);
                        }
                        tops.push((i, ui.cursor().top() - origin));
                        let draw_text = |ui: &mut egui::Ui, part: &str| {
                            if part.is_empty() {
                                return;
                            }
                            for (rtl, line) in
                                persian_bidi::format_persian_for_egui(part, max_chars)
                            {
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
                        };
                        draw_text(ui, &before);
                        if let Some(uv) = image {
                            draw_picture(ui, uv);
                            draw_text(ui, &after);
                        }
                    }
                    if let Some(old) = anchor {
                        shift = anchor_shift(&tops, old);
                    }
                    let index = tops
                        .partition_point(|(_, top)| *top <= ui.clip_rect().top() - origin + shift)
                        .saturating_sub(1);
                    let (paragraph, top) = tops.get(index).copied().unwrap_or_default();
                    self.live.set_reading(page, paragraph);
                    next_anchor = Some(PersianAnchor {
                        page,
                        revision,
                        texture,
                        paragraph,
                        top,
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
        if let Some(uv) = save_picture { self.add_notebook_pdf_figure(page, uv); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    use crate::pdf_figures::tests::{boxes, paper};

    fn drawn_text(ctx: &egui::Context, app: &mut SmartPdfReaderApp) -> Vec<String> {
        let palette = app.current_eye_profile().tone.palette();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.draw_persian_pane(ctx, ui, palette));
        });
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    }

    #[test]
    fn hidden_anchor_moves_to_the_next_drawn_paragraph() {
        let old = PersianAnchor {
            page: 1,
            revision: 0,
            texture: None,
            paragraph: 2,
            top: 150.,
        };
        assert_eq!(anchor_shift(&[(0, 0.), (4, 90.), (5, 130.)], old), -60.);
        assert_eq!(anchor_shift(&[(0, 0.), (2, 170.)], old), 20.);
        assert_eq!(anchor_shift(&[(0, 0.)], old), 0.);
    }

    #[test]
    fn only_math_pages_with_a_loose_closing_brace_hide_stand_ins() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            SmartPdfReaderApp::with_state(&ctx, Default::default(), dir.path().join("state.json"));
        let saved = "Start © middle ªª end\n©ª\nKeep© ªx\n\n¯ ¡ ¢\n\nFinish";
        for (name, source, hide) in [
            ("manual.pdf", "ª", false),
            ("math.pdf", "© ªª xª", false),
            ("mathematics.pdf", "© ª", true),
        ] {
            let tab = &mut app.tabs[0];
            tab.current_book = Some(name.into());
            tab.page = 1;
            tab.page_count = 1;
            tab.page_text = source.into();
            tab.page_text_for_page = 1;
            tab.pdf_figures = None;
            tab.word_cache.insert(1, boxes(&[(0.2, source)]));
            tab.raw_cache.insert((1, 200), paper());
            app.state
                .books
                .entry(name.into())
                .or_default()
                .translations
                .insert(1, saved.into());
            let shown = drawn_text(&ctx, &mut app);
            assert!(shown.iter().any(|line| line == "Keep© ªx"));
            assert_eq!(
                shown.iter().any(|line| line == "Start middle end"),
                hide,
                "{shown:?}"
            );
            assert_eq!(
                shown.iter().any(|line| line == "¯ ¡ ¢" || line == "©ª"),
                !hide
            );
            assert_eq!(app.state.books[name].translations[&1], saved);
        }
    }

    #[test]
    fn truth_table_starts_at_its_header_and_leaves_prose_letters_alone() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            SmartPdfReaderApp::with_state(&ctx, Default::default(), dir.path().join("state.json"));
        let tab = &mut app.tabs[0];
        tab.current_book = Some("math.pdf".into());
        tab.page = 1;
        tab.page_count = 1;
        tab.page_text = "Letters T and F occur in prose here.\nA\n\nB\n\nA ⇒B\n\nT\n\nT\n\nT\n\nF\n\nT\n\nT\n\nSome more words about the letter A.\n\nT".into();
        tab.page_text_for_page = 1;
        tab.word_cache.insert(
            1,
            boxes(&[
                (0.2, "Letters T and F occur in prose here."),
                (0.25, "A B A ⇒ B"),
                (0.28, "T T T"),
                (0.31, "F T T"),
                (0.36, "Some more words about the letter A."),
                (0.4, "T"),
            ]),
        );
        let mut raw = paper();
        for r in 125..155 {
            raw.rgba[r * 800 + 60] = 0;
        }
        tab.raw_cache.insert((1, 200), raw);
        app.state
            .books
            .entry("math.pdf".into())
            .or_default()
            .translations
            .insert(1, tab.page_text.clone());
        let shown = drawn_text(&ctx, &mut app);
        let strips = &app.tabs[0].pdf_figures.as_ref().unwrap().strips;
        assert_eq!(strips.len(), 1);
        assert_eq!(strips[0].0, 1);
        assert!(strips[0].1.bottom() >= 0.32);
        assert_eq!(shown.iter().filter(|s| *s == "T").count(), 1, "{shown:?}");
        assert!(!shown
            .iter()
            .any(|s| matches!(s.as_str(), "A" | "B" | "A ⇒B" | "F")));
        assert!(shown.iter().any(|s| s.contains("T and F")));
    }

    #[test]
    fn saved_and_live_labels_are_shown_only_in_the_picture() {
        use crate::{storage::AppState, BookTab};
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            SmartPdfReaderApp::with_state(&ctx, AppState::default(), dir.path().join("state.json"));
        let mut tab = BookTab::new(1, &app.state);
        tab.current_book = Some("fixture.pdf".into());
        tab.page = 1;
        tab.page_count = 1;
        tab.page_text =
            "Input Node\n\nFigure 2: Nodes\n\nThe last line also has seven words".into();
        tab.page_text_for_page = 1;
        tab.word_cache.insert(
            1,
            boxes(&[
                (0.2, "Input Node"),
                (0.35, "Figure 2: Nodes"),
                (0.4, "The last line also has seven words"),
            ]),
        );
        tab.raw_cache.insert(
            (1, 100),
            crate::RawRenderedPage {
                width: 100,
                height: 100,
                rgba: vec![0; 40000],
                crop: Default::default(),
            },
        );
        app.tabs.push(tab);
        app.activate_tab(1);
        app.state
            .books
            .entry("fixture.pdf".into())
            .or_default()
            .translations
            .insert(1, "Duplicate\n\nCaption\n\nOriginal".into());
        let draw = |app: &mut SmartPdfReaderApp| drawn_text(&ctx, app);
        let saved = draw(&mut app);
        assert!(
            saved.iter().any(|s| s == "Caption") && !saved.iter().any(|s| s == "Duplicate"),
            "{saved:?}"
        );
        for combined in [
            "Input Node Figure 2: Nodes",
            "ورودی شکل ۲",
            "این یک جمله است.",
        ] {
            app.state
                .books
                .get_mut("fixture.pdf")
                .unwrap()
                .translations
                .insert(1, format!("{combined}\n\nFirst\n\nSecond"));
            let shown = draw(&mut app);
            assert!(
                shown.contains(&persian_bidi::reorder_line_for_egui(combined)),
                "{shown:?}"
            );
        }
        let live = app
            .live
            .begin(crate::live::Job::Background, "fixture.pdf", 1, &ctx);
        live.set_total(3);
        live.ready(0, "Repeated");
        live.ready(2, "Updated");
        let shown = draw(&mut app);
        assert!(
            shown.iter().any(|s| s == "Updated") && !shown.iter().any(|s| s == "Repeated"),
            "{shown:?}"
        );
        app.state
            .books
            .get_mut("fixture.pdf")
            .unwrap()
            .translations
            .insert(1, "Unaligned".into());
        assert!(draw(&mut app).iter().any(|s| s == "Unaligned"));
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
        let draw = |app: &mut SmartPdfReaderApp, wheel: f32| {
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
        app.tabs[1].raw_cache.insert(
            (1, 200),
            crate::RawRenderedPage {
                rgba: vec![0; 400000],
                ..paper()
            },
        );
        app.tabs[1]
            .word_cache
            .insert(1, boxes(&[(0.2, "Paragraph 0"), (0.3, "Figure 2")]));
        let loaded = draw(&mut app, 0.);
        assert!(app.tabs[1].pdf_figures.is_some());
        assert!(
            loaded.iter().any(|(s, y)| s == &before.last().unwrap().0
                && (y - before.last().unwrap().1).abs() < 1.5),
            "{before:?} {loaded:?}"
        );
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

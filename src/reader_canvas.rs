use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::dictionary::lookup_en_fa;
use crate::highlights::{matching_span, wash};
use crate::storage::{HighlightColor, WordSpan};

use super::{
    apply_eye_care_buffer, draw_persian, translate_or_explain, BgEvent, CropBounds, EyeCareProfile,
    SelectionPopup, SmartPdfReaderApp, TextSelection, ThemePalette, WordBox, ZOOM_BASE_WIDTH,
};

const PAGE_GAP: f32 = 10.0;
const PAGE_GUTTER: f32 = 5.0;
const THUMBNAIL_CACHE_LIMIT: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PageLayout {
    Continuous,
    Single,
    TwoPage,
}

pub(super) fn spread_start(page: usize) -> usize {
    let index = page.saturating_sub(1);
    index - index % 2 + 1
}

pub(super) fn spread_pages(page: usize, count: usize) -> std::ops::RangeInclusive<usize> {
    let start = spread_start(page);
    start..=start.saturating_add(1).min(count)
}

#[derive(Clone, Copy)]
pub(super) struct CanvasGeometry {
    pub(super) page_width: f32,
    content_width: f32,
    left_inset: f32,
    layout: PageLayout,
}

impl SmartPdfReaderApp {
    fn sync_selected_text_from_words(&mut self) {
        let Some(sel) = self.tabs[self.active_tab].text_selection else {
            self.tabs[self.active_tab].selected_text.clear();
            return;
        };
        let Some(words) = self.tabs[self.active_tab].word_cache.get(&sel.page) else {
            return;
        };
        if words.is_empty() {
            return;
        }
        let a = sel.start_idx.min(sel.end_idx).min(words.len() - 1);
        let b = sel.start_idx.max(sel.end_idx).min(words.len() - 1);
        let joined = words[a..=b]
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self.tabs[self.active_tab].selected_text = joined.clone();
        self.tabs[self.active_tab].selection_text = joined;
    }

    pub(super) fn draw_thumbnails(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        profile: EyeCareProfile,
    ) {
        if self.tabs[self.active_tab].current_book.is_none() {
            ui.label("Open a PDF to see page thumbnails.");
            return;
        }
        let width = (ui.available_width() - 12.0).clamp(100.0, 180.0);
        let image_height = 224.0;
        let row_height = image_height + 24.0;
        let palette = profile.tone.palette();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("thumbnails", self.tabs[self.active_tab].document_id))
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.tabs[self.active_tab].thumbnail_jump) {
            scroll = scroll.vertical_scroll_offset(
                (self.tabs[self.active_tab].page - 1) as f32
                    * (row_height + ui.spacing().item_spacing.y),
            );
        }
        let mut jump = None;
        let mut center_page = self.tabs[self.active_tab].page;
        scroll.show_rows(
            ui,
            row_height,
            self.tabs[self.active_tab].page_count,
            |ui, rows| {
                center_page = rows.start + rows.len() / 2 + 1;
                ui.vertical_centered(|ui| {
                    for page in rows.map(|index| index + 1) {
                        self.request_thumbnail(ctx, page);
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(width, row_height), Sense::click());
                        if response.clicked() {
                            jump = Some(page);
                        }
                        let active = page == self.tabs[self.active_tab].page;
                        let painter = ui.painter();
                        painter.rect(
                            rect,
                            Rounding::same(4.0),
                            palette.widget_bg,
                            Stroke::new(
                                if active { 2.0_f32 } else { 1.0_f32 },
                                if active {
                                    palette.accent
                                } else {
                                    palette.border
                                },
                            ),
                        );
                        let image_rect = Rect::from_min_max(
                            rect.min + Vec2::splat(5.0),
                            Pos2::new(rect.right() - 5.0, rect.top() + image_height),
                        );
                        if let Some(Some(thumb)) =
                            self.tabs[self.active_tab].thumbnails.get_mut(&page)
                        {
                            if thumb
                                .texture
                                .as_ref()
                                .is_none_or(|(applied, _)| *applied != profile)
                            {
                                let raw = &thumb.raw;
                                let mut pixels = raw.rgba.clone();
                                apply_eye_care_buffer(&mut pixels, raw.width, raw.height, profile);
                                let image = egui::ColorImage::from_rgba_unmultiplied(
                                    [raw.width, raw.height],
                                    &pixels,
                                );
                                let tex = ctx.load_texture(
                                    format!("thumbnail-{page}"),
                                    image,
                                    egui::TextureOptions::LINEAR,
                                );
                                thumb.texture = Some((profile, tex));
                            }
                            if let Some((_, texture)) = &thumb.texture {
                                let size = texture.size_vec2();
                                let scale =
                                    (image_rect.width() / size.x).min(image_rect.height() / size.y);
                                painter.image(
                                    texture.id(),
                                    Rect::from_center_size(image_rect.center(), size * scale),
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }
                        } else {
                            let label = if self.tabs[self.active_tab].thumbnails.contains_key(&page)
                            {
                                "Preview unavailable"
                            } else {
                                "Loading…"
                            };
                            painter.text(
                                image_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                label,
                                egui::FontId::proportional(12.0),
                                palette.muted,
                            );
                        }
                        painter.text(
                            Pos2::new(rect.center().x, rect.bottom() - 11.0),
                            egui::Align2::CENTER_CENTER,
                            format!("Page {page}"),
                            egui::FontId::proportional(12.0),
                            if active { palette.accent } else { palette.text },
                        );
                    }
                });
            },
        );
        if self.tabs[self.active_tab].thumbnails.len() > THUMBNAIL_CACHE_LIMIT {
            let mut keys: Vec<_> = self.tabs[self.active_tab]
                .thumbnails
                .keys()
                .copied()
                .collect();
            keys.sort_by_key(|p| p.abs_diff(center_page));
            for page in keys.into_iter().skip(THUMBNAIL_CACHE_LIMIT) {
                self.tabs[self.active_tab].thumbnails.remove(&page);
            }
        }
        if let Some(page) = jump {
            self.jump_to(page);
        }
    }

    fn canvas_gestures(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        fit_width: f32,
    ) -> (Vec2, Option<Pos2>) {
        let canvas_rect = ui.max_rect();
        let hover = ctx.pointer_hover_pos().filter(|&pos| {
            canvas_rect.contains(pos) && ctx.layer_id_at(pos) == Some(ui.layer_id())
        });
        let (button, delta, scroll, zoom, ctrl_wheel, released) = ctx.input(|input| {
            let pointer = &input.pointer;
            let middle = egui::PointerButton::Middle;
            let left = egui::PointerButton::Primary;
            let button = if pointer.button_pressed(middle) {
                Some(middle)
            } else if pointer.button_pressed(left) && input.key_down(egui::Key::Space) {
                Some(left)
            } else {
                None
            };
            let ctrl_wheel = input.events.iter().any(|event| {
                matches!(event, egui::Event::MouseWheel { modifiers, delta, .. } if modifiers.ctrl && delta.y != 0.0)
            });
            (
                button, pointer.delta(), input.raw_scroll_delta, input.zoom_delta(), ctrl_wheel,
                self.tabs[self.active_tab].pan_button.is_some_and(|button| !pointer.button_down(button)),
            )
        });
        let mut pan = Vec2::ZERO;
        if self.tabs[self.active_tab].pan_button.is_some() && !released {
            pan = -delta;
        } else if self.tabs[self.active_tab].pan_button.is_none()
            && hover.is_some()
            && self.tabs[self.active_tab].selection_drag_page.is_none()
        {
            self.tabs[self.active_tab].pan_button = button;
        }
        if self.tabs[self.active_tab].pan_button.is_some() {
            self.tabs[self.active_tab].selection_popup = None;
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if hover.is_some() && scroll != Vec2::ZERO {
            self.tabs[self.active_tab].selection_popup = None;
        }

        if ctrl_wheel {
            self.tabs[self.active_tab].zoom_wheel_active = hover.is_some();
        } else if zoom == 1.0 {
            self.tabs[self.active_tab].zoom_wheel_active = false;
        }
        if self.tabs[self.active_tab].zoom_wheel_active && zoom != 1.0 {
            self.zoom_by(zoom, fit_width);
            ctx.request_repaint();
            // Use the point under the cursor as the zoom anchor.
            return (pan, hover);
        }
        (pan, None)
    }

    pub(super) fn draw_canvas(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        palette: ThemePalette,
    ) {
        let layout = self.page_layout();
        let columns = if layout == PageLayout::TwoPage {
            2.0
        } else {
            1.0
        };
        let rect = ui.max_rect();
        let fit_page_width =
            ((rect.width() - 2.0 * PAGE_GUTTER - (columns - 1.0) * PAGE_GAP) / columns).max(1.0);
        let (pan, zoom_anchor) = self.canvas_gestures(ctx, ui, fit_page_width);
        let page_width = if self.tabs[self.active_tab].fit_width {
            fit_page_width
        } else {
            ZOOM_BASE_WIDTH * self.tabs[self.active_tab].zoom_percent / 100.0
        };
        let spread_width = columns * page_width + (columns - 1.0) * PAGE_GAP;
        let content_width = rect.width().max(spread_width + 2.0 * PAGE_GUTTER);
        let left_inset = if self.state.toc_open {
            PAGE_GUTTER
        } else {
            (content_width - spread_width) * 0.5
        };
        let ppp = ctx.pixels_per_point();
        let render_width = Self::compute_render_width_px(page_width, ppp);
        self.tabs[self.active_tab].desired_render_width = render_width;
        let previous = self.tabs[self.active_tab]
            .canvas_geometry
            .filter(|geometry| geometry.layout == layout);
        let geometry_changed = previous.is_none_or(|g| {
            g.page_width != page_width
                || g.content_width != content_width
                || g.left_inset != left_inset
        });
        let target = self.tabs[self.active_tab].pending_scroll_to_page.take();
        let anchor = zoom_anchor.unwrap_or(rect.center()) - rect.min;
        let old_anchor_y =
            (self.tabs[self.active_tab].canvas_offset.y + anchor.y - PAGE_GUTTER).max(0.0);
        let mut offset = if target.is_some() || previous.is_none() {
            Some(Vec2::ZERO)
        } else if pan != Vec2::ZERO {
            Some(self.tabs[self.active_tab].canvas_offset + pan)
        } else {
            None
        };
        let mut track_scrolling = target.is_none() && !geometry_changed;
        let mut scroll = egui::ScrollArea::both()
            .id_salt((
                "pdf-canvas",
                self.tabs[self.active_tab].document_id,
                layout as u8,
            ))
            .drag_to_scroll(false)
            .auto_shrink([false, false]);

        if layout == PageLayout::Continuous {
            if geometry_changed || self.tabs[self.active_tab].page_metrics_dirty {
                let old_page =
                    slot_index(&self.tabs[self.active_tab].canvas_page_tops, old_anchor_y);
                let fraction = self.tabs[self.active_tab]
                    .canvas_page_tops
                    .get(old_page..old_page + 2)
                    .map(|slots| {
                        ((old_anchor_y - slots[0]) / (slots[1] - slots[0])).clamp(0.0, 1.0)
                    });
                self.tabs[self.active_tab].canvas_page_tops.clear();
                self.tabs[self.active_tab].canvas_page_tops.push(0.0);
                let mut top = 0.0;
                for page in 1..=self.tabs[self.active_tab].page_count {
                    top += self.page_height(page, page_width) + PAGE_GAP;
                    self.tabs[self.active_tab].canvas_page_tops.push(top);
                }
                self.tabs[self.active_tab].page_metrics_dirty = false;
                if offset.is_none() {
                    if let Some(fraction) = fraction {
                        let y = self.tabs[self.active_tab].canvas_page_tops[old_page]
                            + fraction
                                * (self.tabs[self.active_tab].canvas_page_tops[old_page + 1]
                                    - self.tabs[self.active_tab].canvas_page_tops[old_page]);
                        offset = Some(Vec2::new(
                            self.tabs[self.active_tab].canvas_offset.x,
                            y + PAGE_GUTTER - anchor.y,
                        ));
                    }
                }
            }
            if let Some(page) = target {
                offset = Some(Vec2::new(
                    0.0,
                    self.tabs[self.active_tab].canvas_page_tops[page - 1],
                ));
            }
        } else if geometry_changed && offset.is_none() {
            if let Some(old) = previous {
                let y = old_anchor_y * page_width / old.page_width + PAGE_GUTTER - anchor.y;
                offset = Some(Vec2::new(self.tabs[self.active_tab].canvas_offset.x, y));
            }
        }

        if target.is_none() && geometry_changed {
            if let Some(old) = previous {
                let old_width = columns * old.page_width + (columns - 1.0) * PAGE_GAP;
                let fraction = (self.tabs[self.active_tab].canvas_offset.x + anchor.x
                    - old.left_inset)
                    / old_width;
                let x = left_inset + fraction * spread_width - anchor.x;
                offset
                    .get_or_insert(self.tabs[self.active_tab].canvas_offset)
                    .x = x;
            }
        }
        let pages = if layout == PageLayout::TwoPage {
            spread_pages(
                self.tabs[self.active_tab].page,
                self.tabs[self.active_tab].page_count,
            )
        } else {
            self.tabs[self.active_tab].page..=self.tabs[self.active_tab].page
        };
        let content_height = if layout == PageLayout::Continuous {
            self.tabs[self.active_tab]
                .canvas_page_tops
                .last()
                .copied()
                .unwrap_or(0.0)
                + 2.0 * PAGE_GUTTER
                - PAGE_GAP
        } else {
            pages
                .clone()
                .map(|p| self.page_height(p, page_width))
                .fold(0.0, f32::max)
                + 2.0 * PAGE_GUTTER
        };
        if let Some((page, word)) = self.tabs[self.active_tab].notebook_jump {
            let tab = &self.tabs[self.active_tab];
            if let Some(words) = tab.word_cache.get(&page) {
                if let Some(word) = words.get(word) {
                    let crop = tab.raw_cache.iter().filter(|((p, _), _)| *p == page)
                        .min_by_key(|((_, w), _)| w.abs_diff(render_width))
                        .map_or_else(CropBounds::default, |(_, raw)| raw.crop);
                    let y = ((word.y0 - crop.y0) / (crop.y1 - crop.y0).max(0.01)).clamp(0.0, 1.0);
                    let top = if layout == PageLayout::Continuous { tab.canvas_page_tops[page - 1] } else { 0.0 };
                    offset = Some(Vec2::new(0.0, (top + y * self.page_height(page, page_width) - 20.0).max(0.0)));
                    track_scrolling = false;
                }
                self.tabs[self.active_tab].notebook_jump = None;
            }
        }
        if let Some(offset) = offset {
            scroll = scroll.scroll_offset(offset.clamp(
                Vec2::ZERO,
                Vec2::new(
                    (content_width - rect.width() + 16.0).max(0.0),
                    (content_height - rect.height() + 16.0).max(0.0),
                ),
            ));
        }

        let output = scroll.show_viewport(ui, |ui, viewport| {
            let (base, _) =
                ui.allocate_exact_size(Vec2::new(content_width, content_height), Sense::hover());
            let left = base.min.x + left_inset;
            if layout == PageLayout::Continuous {
                let first = slot_index(
                    &self.tabs[self.active_tab].canvas_page_tops,
                    (viewport.min.y - PAGE_GUTTER).max(0.0),
                ) + 1;
                let last = slot_index(
                    &self.tabs[self.active_tab].canvas_page_tops,
                    (viewport.max.y - PAGE_GUTTER).max(0.0),
                ) + 1;
                let visible = slot_index(
                    &self.tabs[self.active_tab].canvas_page_tops,
                    (viewport.center().y - PAGE_GUTTER).max(0.0),
                ) + 1;
                if track_scrolling
                    && (viewport.min.y - self.tabs[self.active_tab].drawn_offset_y).abs() > 0.5
                    && visible != self.tabs[self.active_tab].page
                {
                    self.change_location(visible, false, true);
                }
                self.tabs[self.active_tab].drawn_offset_y = viewport.min.y;
                for page in first..=last {
                    let top = base.min.y
                        + PAGE_GUTTER
                        + self.tabs[self.active_tab].canvas_page_tops[page - 1];
                    let page_rect = snapped_page_rect(
                        left,
                        top,
                        page_width,
                        self.page_height(page, page_width),
                        ppp,
                    );
                    self.draw_page(ctx, ui, page, page_rect, render_width, palette);
                }
                for page in [last + 1, first.saturating_sub(1), last + 2] {
                    self.request_page_render(page, render_width);
                }
            } else {
                let first = *pages.start();
                let last = *pages.end();
                for page in pages {
                    let x = left + (page - first) as f32 * (page_width + PAGE_GAP);
                    let page_rect = snapped_page_rect(
                        x,
                        base.min.y + PAGE_GUTTER,
                        page_width,
                        self.page_height(page, page_width),
                        ppp,
                    );
                    self.draw_page(ctx, ui, page, page_rect, render_width, palette);
                }
                self.request_page_render(last + 1, render_width);
            }
        });
        self.tabs[self.active_tab].canvas_geometry = Some(CanvasGeometry {
            page_width,
            content_width,
            left_inset,
            layout,
        });
        self.tabs[self.active_tab].canvas_offset = output.state.offset;
        if self.tabs[self.active_tab]
            .pan_button
            .is_some_and(|button| !ctx.input(|input| input.pointer.button_down(button)))
        {
            self.tabs[self.active_tab].pan_button = None;
        }
    }

    fn page_height(&self, page: usize, width: f32) -> f32 {
        width
            * self.tabs[self.active_tab]
                .page_aspects
                .get(&page)
                .copied()
                .unwrap_or(self.tabs[self.active_tab].page_aspect_ratio)
    }

    fn draw_page(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        page: usize,
        rect: Rect,
        render_width: u32,
        palette: ThemePalette,
    ) {
        self.request_page_render(page, render_width);
        let painter = ui.painter();
        painter.rect(
            rect.expand(1.0),
            Rounding::same(2.0),
            palette.panel_bg,
            Stroke::new(1.0_f32, palette.border),
        );
        let profile = self.current_eye_profile();
        if let Some((texture, crop)) = self.get_or_build_texture(ctx, page, render_width, profile) {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let mut opacity = 1.0;
            if let Some((previous, fraction)) = self.theme_blend() {
                if let Some((old_texture, _)) =
                    self.get_or_build_texture(ctx, page, render_width, previous)
                {
                    painter.image(old_texture, rect, uv, Color32::WHITE);
                    opacity = fraction;
                }
            }
            painter.image(texture, rect, uv, Color32::WHITE.gamma_multiply(opacity));
            self.handle_selection_overlay(ctx, ui, page, rect, crop, palette);
        } else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("Rendering page {page}…"),
                egui::FontId::proportional(15.0),
                palette.muted,
            );
        }
    }

    pub(super) fn clear_selection(&mut self) {
        let tab = &mut self.tabs[self.active_tab];
        if !tab.selected_text.is_empty() && tab.selection_text == tab.selected_text {
            tab.selection_text.clone_from(&tab.page_text);
        }
        tab.text_selection = None;
        tab.selection_drag_page = None;
        tab.selected_text.clear();
        tab.selection_popup = None;
    }

    fn open_selection_popup(&mut self, page: usize, anchor: Pos2) {
        if self.tabs[self.active_tab].selected_text.is_empty() {
            return;
        }
        // Keep page-based actions and the translation panel on the selected side of a spread.
        if self.page_layout() == PageLayout::TwoPage && page != self.tabs[self.active_tab].page {
            self.go_to_page(page, false);
        }
        if let Some(word) = single_word(&self.tabs[self.active_tab].selected_text) {
            self.tabs[self.active_tab].lookup_query = word.to_owned();
            self.tabs[self.active_tab].dictionary_meaning.clear();
        }
        self.tabs[self.active_tab].popup_id = self.tabs[self.active_tab].popup_id.wrapping_add(1);
        self.tabs[self.active_tab].selection_popup = Some(SelectionPopup {
            id: self.tabs[self.active_tab].popup_id,
            anchor,
            page,
            definition: String::new(),
            text: self.tabs[self.active_tab].selected_text.clone(),
            result: None,
            is_explanation: false,
            pending: false,
        });
    }

    pub(super) fn draw_selection_popup(&mut self, ctx: &egui::Context) {
        let document_id = self.tabs[self.active_tab].document_id;
        let mut save_word = None;
        let Some(popup) = &mut self.tabs[self.active_tab].selection_popup else {
            return;
        };
        let width = (ctx.screen_rect().width() - 38.0).clamp(160.0, 350.0);
        let mut close = false;
        let mut add_note = false;
        let mut add_to_notebook = false;
        let mut highlight = None;
        let mut clear = false;
        let mut action = None;
        egui::Window::new("PDF selection")
            .id(egui::Id::new(("pdf-selection-popup", document_id)))
            .fixed_pos(popup.anchor + Vec2::new(12.0, 12.0))
            .default_width(width)
            .min_width(width)
            .max_width(width)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.set_max_width(width);
                ui.add(
                    egui::Label::new(crate::persian_bidi::reorder_line_for_egui(&popup.text))
                        .truncate(),
                );
                if let Some(word) = crate::vocabulary::english_term(&popup.text) {
                    let meaning = if let Some((fa, note)) = lookup_en_fa(word) {
                        draw_persian(ui, &format!("{fa} ({note})"));
                        fa
                    } else {
                        ui.small("No offline entry. Translate or enter a Persian meaning.");
                        ui.add(
                            egui::TextEdit::singleline(&mut popup.definition)
                                .hint_text("Persian meaning"),
                        );
                        if !popup.definition.trim().is_empty() {
                            &popup.definition
                        } else {
                            popup
                                .result
                                .as_ref()
                                .and_then(|result| result.as_ref().ok())
                                .filter(|text| {
                                    text.chars().any(crate::persian_bidi::is_persian_arabic)
                                })
                                .map_or("", String::as_str)
                        }
                    };
                    if ui
                        .add_enabled(!meaning.trim().is_empty(), egui::Button::new("Save Word"))
                        .clicked()
                    {
                        save_word = Some((word.to_owned(), meaning.to_owned(), popup.page));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy").clicked() {
                        ctx.copy_text(popup.text.clone());
                        self.status_msg = "Copied PDF selection.".to_string();
                    }
                    add_to_notebook = ui.button("Add to notebook").clicked();
                    for (explain, label) in [(false, "Translate"), (true, "Explain Simply")] {
                        if ui
                            .add_enabled(!popup.pending, egui::Button::new(label))
                            .clicked()
                        {
                            action = Some(explain);
                        }
                    }
                    ui.menu_button("Highlight", |ui| {
                        for color in HighlightColor::ALL {
                            let label = egui::RichText::new(color.label())
                                .background_color(wash(color, ui.visuals().dark_mode));
                            if ui.button(label).clicked() {
                                highlight = Some(color);
                                ui.close_menu();
                            }
                        }
                    });
                    close = ui.button("Close").clicked();
                    ui.menu_button("More", |ui| {
                        add_note = ui.button("Add Note").clicked();
                        clear = ui.button("Clear Selection").clicked();
                        if add_note || clear {
                            ui.close_menu();
                        }
                    });
                });
                if popup.pending {
                    ui.small("Waiting for Persian output…");
                } else if let Some(result) = &popup.result {
                    ui.separator();
                    match result {
                        Ok(text) => {
                            egui::ScrollArea::vertical()
                                .id_salt(("popup-output", popup.id))
                                .max_height((ctx.screen_rect().height() * 0.35).min(200.0))
                                .show(ui, |ui| draw_persian(ui, text));
                            if ui.small_button("Copy Persian").clicked() {
                                ctx.copy_text(text.clone());
                            }
                        }
                        Err(error) => {
                            ui.label(error);
                        }
                    }
                }
            });
        if let Some(explain) = action {
            popup.pending = true;
            popup.result = None;
            popup.is_explanation = explain;
            let (popup_id, text) = (popup.id, popup.text.clone());
            let cfg = self.tabs[self.active_tab].translation_config(&self.state.translator);
            let tx = self.bg_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = translate_or_explain(&cfg, &text, explain);
                let _ = tx.send(BgEvent::PopupTranslated {
                    document_id,
                    popup_id,
                    result,
                });
                ctx.request_repaint();
            });
        }
        if let Some((term, meaning, page)) = save_word {
            self.save_word(&term, &meaning, page, true);
        }
        if add_to_notebook {
            let tab = &self.tabs[self.active_tab];
            if let Some(popup) = &tab.selection_popup {
                let (page, text) = (popup.page, popup.text.clone());
                let span = tab.text_selection.map(|s| WordSpan::new(s.start_idx, s.end_idx));
                let persian = self.notebook_translation(page, &text);
                self.add_notebook_quote(page, span, text, persian);
                self.clear_selection();
            }
            return;
        }
        if let Some(color) = highlight {
            self.save_selection_highlight(color);
            return;
        }
        if add_note {
            self.start_selection_note();
        }
        if clear {
            self.clear_selection();
        } else if close || add_note {
            self.tabs[self.active_tab].selection_popup = None;
        }
    }

    pub(super) fn handle_selection_overlay(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        page: usize,
        page_rect: Rect,
        crop: CropBounds,
        palette: ThemePalette,
    ) {
        if !ui.is_rect_visible(page_rect) {
            return;
        }
        if self.tabs[self.active_tab].epub.is_none() {
            self.request_page_words(ctx, page);
        }
        let resp = ui.interact(
            page_rect,
            ui.make_persistent_id(("pdf-page-select", page)),
            Sense::click_and_drag(),
        );
        let tab = &mut self.tabs[self.active_tab];
        let Some(words) = tab.word_cache.get(&page).filter(|words| !words.is_empty()) else {
            return;
        };
        let pointer = resp.hovered().then(|| ctx.pointer_hover_pos()).flatten();
        let over = |rect: Rect| pointer.is_some_and(|pos| rect.expand(1.0).contains(pos));
        let painter = ui.painter().with_clip_rect(page_rect);
        let mut hit_note = None;
        if let Some(book) = tab
            .current_book
            .as_ref()
            .and_then(|path| self.state.books.get(path.to_string_lossy().as_ref()))
        {
            for (index, note) in book
                .notes
                .iter()
                .enumerate()
                .filter(|(_, note)| note.page == page)
            {
                if let Some(span) = matching_span(note, words) {
                    for rect in merge_line_rects(span_screen_rects(words, span, page_rect, crop)) {
                        let band = rect.expand2(Vec2::new(2.0, 1.5));
                        if over(band) {
                            hit_note = Some(index);
                            painter.rect_stroke(
                                band,
                                Rounding::same(3.0),
                                Stroke::new(1.0_f32, palette.accent.linear_multiply(0.55)),
                            );
                        }
                    }
                }
            }
        }
        let mut hit_link = None;
        if tab.epub.is_none() {
            let links = tab.page_references.entry(page).or_insert_with(|| {
                crate::pdf_references::detect(words, &tab.toc_entries, page, tab.page_count)
            });
            for link in links {
                for rect in span_screen_rects(words, link.span, page_rect, crop) {
                    painter.line_segment(
                        [rect.left_bottom(), rect.right_bottom()],
                        Stroke::new(1.0_f32, palette.accent.gamma_multiply(0.65)),
                    );
                    if over(rect) {
                        hit_link = Some(link.target);
                    }
                }
            }
        }
        if let Some(links) = tab.annotated_links.get(&page) {
            for link in links {
                if let Some(rect) = word_screen_rect(link.bounds.primary_bounds(), page_rect, crop)
                {
                    painter.line_segment(
                        [rect.left_bottom(), rect.right_bottom()],
                        Stroke::new(1.0_f32, palette.accent.gamma_multiply(0.65)),
                    );
                    if over(rect) {
                        hit_link = Some(link.target);
                    }
                }
            }
        }
        let prefer_link = ctx.input(|input| input.modifiers.ctrl);
        if tab.pan_button.is_none() {
            if let Some(note) = hit_note.filter(|_| !prefer_link || hit_link.is_none()) {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                let hint = if hit_link.is_some() {
                    "Edit highlight · Ctrl+click to follow reference"
                } else {
                    "Edit highlight"
                };
                resp.clone().on_hover_text(hint);
                if resp.clicked_by(egui::PointerButton::Primary) {
                    self.clear_selection();
                    self.focus_note(note);
                    return;
                }
            } else if let Some(target) = hit_link {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                resp.clone().on_hover_text(format!("Go to page {target}"));
                if resp.clicked_by(egui::PointerButton::Primary) {
                    self.jump_to(target);
                    return;
                }
            }
        }
        let primary = egui::PointerButton::Primary;
        let mut finished = None;
        if tab.pan_button.is_none() {
            if hit_note.is_none()
                && hit_link.is_none()
                && resp.hovered()
                && ctx
                    .pointer_hover_pos()
                    .is_some_and(|pos| hit_word_index(words, pos, page_rect, crop, 6.0).is_some())
            {
                ctx.set_cursor_icon(egui::CursorIcon::Text);
            }
            if resp.double_clicked_by(primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    if let Some(idx) = hit_word_index(words, pos, page_rect, crop, 18.0) {
                        self.tabs[self.active_tab].text_selection = Some(TextSelection {
                            page,
                            start_idx: idx,
                            end_idx: idx,
                        });
                        self.sync_selected_text_from_words();
                        finished = Some(pos);
                    }
                }
            } else if resp.drag_started_by(primary) {
                let origin = ctx
                    .input(|input| input.pointer.press_origin())
                    .or(resp.interact_pointer_pos());
                if let Some(idx) =
                    origin.and_then(|pos| hit_word_index(words, pos, page_rect, crop, 36.0))
                {
                    self.clear_selection();
                    self.tabs[self.active_tab].selection_drag_page = Some(page);
                    self.tabs[self.active_tab].text_selection = Some(TextSelection {
                        page,
                        start_idx: idx,
                        end_idx: idx,
                    });
                    self.sync_selected_text_from_words();
                }
            } else if resp.clicked_by(primary) {
                self.clear_selection();
            }

            if self.tabs[self.active_tab].selection_drag_page == Some(page)
                && (resp.dragged_by(primary) || resp.drag_stopped_by(primary))
            {
                if let (Some(pos), Some(mut selection)) = (
                    resp.interact_pointer_pos(),
                    self.tabs[self.active_tab].text_selection,
                ) {
                    let words = &self.tabs[self.active_tab].word_cache[&page];
                    if let Some(idx) = hit_word_index(words, pos, page_rect, crop, 80.0) {
                        selection.end_idx = idx;
                        self.tabs[self.active_tab].text_selection = Some(selection);
                        self.sync_selected_text_from_words();
                    }
                    if resp.drag_stopped_by(primary) {
                        finished = Some(pos);
                    }
                }
                if resp.drag_stopped_by(primary) {
                    self.tabs[self.active_tab].selection_drag_page = None;
                }
            }
        }
        if let Some(anchor) = finished {
            self.open_selection_popup(page, anchor);
        }

        if let Some(selection) = self.tabs[self.active_tab]
            .text_selection
            .filter(|selection| selection.page == page)
        {
            let words = &self.tabs[self.active_tab].word_cache[&page];
            let span = WordSpan::new(selection.start_idx, selection.end_idx);
            let page_is_dark = self.current_eye_profile().tone
                != crate::eye_care::EyeTone::OriginalColors
                && palette.is_dark;
            let fill = crate::highlights::selection_fill(palette, page_is_dark);
            let painter = ui.painter();
            for rect in merge_line_rects(span_screen_rects(words, span, page_rect, crop)) {
                let band = rect.expand2(Vec2::new(2.5, 1.5));
                painter.rect_filled(band, Rounding::same(3.0), fill);
            }
        }
    }
}

pub(super) fn slot_index(tops: &[f32], y: f32) -> usize {
    tops.partition_point(|top| *top <= y)
        .saturating_sub(1)
        .min(tops.len().saturating_sub(2))
}

fn snapped_page_rect(x: f32, y: f32, width: f32, height: f32, pixels_per_point: f32) -> Rect {
    let snap = |point: f32| (point * pixels_per_point).round() / pixels_per_point;
    Rect::from_min_max(
        Pos2::new(snap(x), snap(y)),
        Pos2::new(snap(x + width), snap(y + height)),
    )
}

pub(super) fn single_word(text: &str) -> Option<&str> {
    let mut words = text.split_whitespace();
    let word = words
        .next()?
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
    (!word.is_empty() && words.next().is_none()).then_some(word)
}

pub(super) fn span_screen_rects(
    words: &[WordBox],
    span: WordSpan,
    rect: Rect,
    crop: CropBounds,
) -> impl Iterator<Item = Rect> + '_ {
    span.get(words)
        .unwrap_or_default()
        .iter()
        .flat_map(WordBox::bounds)
        .filter_map(move |bounds| word_screen_rect(bounds, rect, crop))
        .filter(|rect| rect.is_positive())
}

/// Merges adjacent word rectangles on the same visual line into smooth, continuous
/// uniform-height highlight bands (eliminating choppy per-word gaps and uneven heights).
pub(super) fn merge_line_rects(rects: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let mut merged: Vec<Rect> = Vec::new();
    for r in rects {
        if let Some(last) = merged.last_mut() {
            let line_h = last.height().max(r.height()).max(6.0);
            let vertical_overlap = last.max.y.min(r.max.y) - last.min.y.max(r.min.y);
            let same_line = vertical_overlap >= line_h * 0.35
                || (last.center().y - r.center().y).abs() <= line_h * 0.45;
            let horiz_gap = (r.min.x - last.max.x).max(last.min.x - r.max.x);
            if same_line && horiz_gap <= line_h * 2.8 {
                *last = last.union(r);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

fn word_screen_rect([x0, y0, x1, y1]: [f32; 4], page_rect: Rect, crop: CropBounds) -> Option<Rect> {
    let cw = (crop.x1 - crop.x0).max(0.01);
    let ch = (crop.y1 - crop.y0).max(0.01);
    let nx0 = (x0 - crop.x0) / cw;
    let ny0 = (y0 - crop.y0) / ch;
    let nx1 = (x1 - crop.x0) / cw;
    let ny1 = (y1 - crop.y0) / ch;
    if nx1 < 0.0 || nx0 > 1.0 || ny1 < 0.0 || ny0 > 1.0 {
        return None;
    }
    let min = Pos2::new(
        page_rect.min.x + nx0.clamp(0.0, 1.0) * page_rect.width(),
        page_rect.min.y + ny0.clamp(0.0, 1.0) * page_rect.height(),
    );
    let max = Pos2::new(
        page_rect.min.x + nx1.clamp(0.0, 1.0) * page_rect.width(),
        page_rect.min.y + ny1.clamp(0.0, 1.0) * page_rect.height(),
    );
    Some(Rect::from_min_max(min, max))
}

pub(super) fn hit_word_index(
    words: &[WordBox],
    pos: Pos2,
    page_rect: Rect,
    crop: CropBounds,
    max_dist: f32,
) -> Option<usize> {
    let mut best_idx = None;
    let mut best_d2 = max_dist * max_dist;
    let bounds = words
        .iter()
        .enumerate()
        .flat_map(|(index, word)| word.bounds().map(move |bounds| (index, bounds)));
    for (idx, bounds) in bounds {
        let Some(r) = word_screen_rect(bounds, page_rect, crop) else {
            continue;
        };
        if r.expand(2.0).contains(pos) {
            return Some(idx);
        }
        let dx = if pos.x < r.min.x {
            r.min.x - pos.x
        } else if pos.x > r.max.x {
            pos.x - r.max.x
        } else {
            0.0
        };
        let dy = if pos.y < r.min.y {
            r.min.y - pos.y
        } else if pos.y > r.max.y {
            pos.y - r.max.y
        } else {
            0.0
        };
        // Weight vertical distance slightly higher so dragging stays smoothly on the intended line
        let d2 = dx * dx + (dy * 1.6) * (dy * 1.6);
        if d2 < best_d2 {
            best_d2 = d2;
            best_idx = Some(idx);
        }
    }
    best_idx
}

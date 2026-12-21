use eframe::egui::{
    self,
    text::{CCursor, LayoutJob, TextFormat},
    Color32, FontId, Galley, Pos2, Rect, Sense, Stroke, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
type Textures = HashMap<String, Option<egui::TextureHandle>>;

use crate::epub::{BlockKind, Chapter, ListMarker};
use crate::pdf_engine::{CropBounds, WordBox};
use crate::persian_bidi::{
    is_persian_arabic, reorder_line_for_egui, reorder_runs, shape_persian_logical,
};

use super::{SmartPdfReaderApp, ThemePalette};

#[derive(Default)]
pub struct EpubView {
    layout: Option<ChapterLayout>,
    paired: Option<ChapterLayout>,
    saved: Option<String>,
    /// Which state of a running translation is in the layout; 0 without one.
    live: u64,
    offset: f32,
    pub(super) textures: Textures,
    pub pending_fraction: Option<f32>,
    pub(super) keyboard_scroll: Option<KeyboardScroll>,
}

pub(super) enum KeyboardScroll {
    Points(f32),
    Viewport(f32),
}

#[derive(Clone, Copy, PartialEq)]
struct LayoutKey {
    page: usize,
    width: f32,
    font_size: f32,
    line_spacing: f32,
    pixels_per_point: f32,
}

struct ChapterLayout {
    key: LayoutKey,
    starts: Vec<f32>,
    quiet: bool,
    lines: Vec<Line>,
    decorations: Vec<Decoration>,
    height: f32,
}

enum Decoration {
    Picture(usize, Rect),
    CodePanel(Rect),
    Divider(f32),
    Marker(Line),
}

struct Line {
    x: f32,
    y: f32,
    galley: Arc<Galley>,
}

struct Token {
    index: usize,
    prefix: String,
    text: String,
}

impl EpubView {
    pub(super) fn can_pair(&self, page: usize, chapter: &Chapter, text: &str) -> bool {
        (self
            .paired
            .as_ref()
            .is_some_and(|layout| layout.key.page == page)
            && self.saved.as_deref() == Some(text))
            || chapter.translations(text).is_some()
    }
}

pub(super) fn code_font_family() -> egui::FontFamily {
    egui::FontFamily::Name("EPUB code".into())
}

impl SmartPdfReaderApp {
    pub(super) fn epub_view_controls(&mut self, ui: &mut egui::Ui) {
        ui.label("Text size");
        let size = ui
            .add(
                egui::DragValue::new(&mut self.state.epub_font_size)
                    .range(12.0..=40.0)
                    .speed(0.25)
                    .suffix(" pt"),
            )
            .changed();
        ui.label("Line spacing");
        let spacing = ui
            .add(
                egui::DragValue::new(&mut self.state.epub_line_spacing)
                    .range(1.0..=2.4)
                    .speed(0.02)
                    .fixed_decimals(2),
            )
            .changed();
        if size || spacing {
            self.save_state();
        }
    }

    pub(super) fn draw_epub(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        palette: ThemePalette,
    ) {
        self.draw_columns(ctx, ui, palette, None);
    }

    pub(super) fn draw_columns(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        palette: ThemePalette,
        split: Option<(Rect, Rect)>,
    ) {
        let Some(book) = self.tabs[self.active_tab].epub.as_ref().cloned() else {
            return;
        };
        let page = self.tabs[self.active_tab].page;
        let Some(chapter) = book.chapter(page) else {
            return;
        };
        let font_size = self.state.epub_font_size.clamp(12.0, 40.0);
        let available = split.map_or(ui.available_width(), |(a, _)| a.width());
        let column_width = |w: f32| {
            (w - (w * 0.08).clamp(20.0, 64.0)).clamp(1.0, (font_size * 38.0).clamp(440.0, 860.0))
        };
        let key = LayoutKey {
            page,
            width: column_width(available),
            font_size,
            line_spacing: self.state.epub_line_spacing.clamp(1.0, 2.4),
            pixels_per_point: ctx.pixels_per_point(),
        };
        let Some(book_key) = self.current_key_str() else {
            return;
        };
        let saved_fraction = self
            .state
            .books
            .get(&book_key)
            .map_or(0.0, |b| b.epub_scroll);
        let second = split.map(|(_, b)| LayoutKey {
            width: column_width(b.width()),
            ..key
        });
        let saved = second.and_then(|_| self.state.books.get(&book_key)?.translations.get(&page));
        let live = second.and_then(|_| self.live.page(&book_key, page));
        let revision = live.as_ref().map_or(0, |live| live.revision());
        let tab = &mut self.tabs[self.active_tab];
        let view = &mut tab.epub_view;
        if view.layout.as_ref().map(|l| l.key) != Some(key)
            || view.paired.as_ref().map(|l| l.key) != second
            || view.saved.as_ref() != saved
            || view.live != revision
        {
            let ready = live.map(|live| live.paragraphs()).unwrap_or_default();
            let mut mapped = saved.and_then(|text| chapter.translations(text));
            if !ready.is_empty() {
                let mapped = mapped.get_or_insert_with(|| vec![None; chapter.blocks.len()]);
                for (place, (block, _)) in crate::translator::written_blocks(chapter).enumerate() {
                    if let Some(text) = ready.get(&place) {
                        mapped[block] = Some(text);
                    }
                }
            }
            let (layout, paired, words) = if second.is_some() {
                layout_columns(ctx, chapter, key, second, mapped.as_deref())
            } else {
                let (layout, words) = layout_chapter(ctx, chapter, key);
                (layout, None, words)
            };
            tab.word_cache.clear();
            tab.word_cache.insert(page, words);
            let mut fraction = saved_fraction;
            if let Some(old) = view.layout.as_ref().filter(|l| l.key.page == page) {
                let i = old
                    .starts
                    .partition_point(|y| *y <= view.offset)
                    .saturating_sub(1);
                if view.offset > 0.0 && i < layout.starts.len() {
                    let offset = layout.starts[i] + view.offset - old.starts[i];
                    fraction = offset / (layout.height - ui.available_height()).max(1.0);
                } else {
                    fraction = 0.0;
                }
            }
            view.pending_fraction.get_or_insert(fraction);
            view.layout = Some(layout);
            view.paired = paired;
            view.saved = saved.cloned();
            view.live = revision;
            tab.selection_popup = None;
        }
        self.tabs[self.active_tab].pending_scroll_to_page = None;
        let layout = self.tabs[self.active_tab].epub_view.layout.take().unwrap();
        let viewport_size = ui.available_height();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("epub", self.tabs[self.active_tab].document_id, page))
            .drag_to_scroll(false)
            .auto_shrink([false, false]);
        let exact = self.tabs[self.active_tab].notebook_jump.take().and_then(|(p, word)|
            (p == page).then(|| self.tabs[self.active_tab].word_cache.get(&p)?.get(word)).flatten())
            .map(|word| (word.y0 * layout.height - 22.0).max(0.0));
        let view = &mut self.tabs[self.active_tab].epub_view;
        let pending_fraction = view.pending_fraction.take();
        let keyboard_scroll = view.keyboard_scroll.take();
        if exact.is_some() || pending_fraction.is_some() || keyboard_scroll.is_some() {
            let max_scroll = (layout.height - viewport_size).max(0.0);
            let start = exact.unwrap_or_else(|| max_scroll * pending_fraction.unwrap_or(saved_fraction).clamp(0.0, 1.0));
            let delta = match keyboard_scroll {
                Some(KeyboardScroll::Points(points)) => points,
                Some(KeyboardScroll::Viewport(fraction)) => fraction * viewport_size,
                None => 0.0,
            };
            scroll = scroll.vertical_scroll_offset((start + delta).clamp(0.0, max_scroll));
        }
        let mut save_picture = None;
        let output = scroll.show_viewport(ui, |ui, viewport| {
            let view = &mut self.tabs[self.active_tab].epub_view;
            let (content, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), layout.height),
                Sense::hover(),
            );
            let (left, right) = split.unwrap_or((content, content));
            let mut visible = HashSet::new();
            let mut paint = |layout: &ChapterLayout, column: Rect| {
                let key = layout.key;
                let rect = Rect::from_min_size(
                    Pos2::new(column.center().x - key.width * 0.5, content.top()),
                    Vec2::new(key.width, layout.height),
                );
                let painter = ui.painter().with_clip_rect(rect);
                for decoration in &layout.decorations {
                    match decoration {
                        Decoration::Picture(i, area) => {
                            let area = area.translate(rect.min.to_vec2());
                            if !ui.is_rect_visible(area) {
                                continue;
                            }
                            let BlockKind::Image { path, size, alt } = &chapter.blocks[*i].kind
                            else {
                                continue;
                            };
                            visible.insert(path.clone());
                            let texture = view.textures.entry(path.clone()).or_insert_with(|| {
                                if size.0 == 0 {
                                    return None;
                                }
                                let pixels =
                                    crate::epub::picture(std::path::Path::new(&book_key), path)?;
                                let image = egui::ColorImage::from_rgba_unmultiplied(
                                    [pixels.width() as usize, pixels.height() as usize],
                                    &pixels,
                                );
                                Some(ctx.load_texture(
                                    "epub picture",
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ))
                            });
                            if let Some(texture) = texture {
                                painter.image(
                                    texture.id(),
                                    area,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                let picture = ui.interact(area, ui.id().with(("notebook-picture", layout.quiet, *i, column.left().to_bits())), Sense::click());
                                picture.context_menu(|ui| {
                                    if ui.button("Add to notebook").clicked() {
                                        save_picture = Some(path.clone());
                                        ui.close_menu();
                                    }
                                });
                            } else {
                                let label = if alt.is_empty() {
                                    "Image unavailable"
                                } else {
                                    alt
                                };
                                let galley = painter.layout(
                                    reorder_line_for_egui(label),
                                    FontId::proportional(key.font_size),
                                    palette.muted,
                                    key.width,
                                );
                                painter.galley(
                                    area.center() - galley.size() * 0.5,
                                    galley,
                                    palette.muted,
                                );
                            }
                        }
                        Decoration::CodePanel(panel) => {
                            let panel = panel.translate(rect.min.to_vec2());
                            if ui.is_rect_visible(panel) {
                                painter.rect_filled(panel, 6.0, palette.panel_bg);
                                painter.rect_stroke(
                                    panel,
                                    6.0,
                                    Stroke::new(1.0_f32, palette.border),
                                );
                            }
                        }
                        Decoration::Divider(y) => {
                            let center = Pos2::new(rect.center().x, rect.top() + y);
                            let half = (key.font_size * 2.0).min(rect.width() * 0.25);
                            painter.line_segment(
                                [center - Vec2::new(half, 0.0), center + Vec2::new(half, 0.0)],
                                Stroke::new(1.0_f32, palette.muted),
                            );
                        }
                        Decoration::Marker(line) => {
                            let pos = rect.min + Vec2::new(line.x, line.y);
                            if ui.is_rect_visible(Rect::from_min_size(pos, line.galley.size())) {
                                painter.galley(pos, line.galley.clone(), palette.text);
                            }
                        }
                    }
                }
                let first = layout
                    .lines
                    .partition_point(|line| line.y + line.galley.size().y < viewport.min.y);
                for line in layout.lines[first..]
                    .iter()
                    .take_while(|line| line.y <= viewport.max.y)
                {
                    painter.galley(
                        rect.min + Vec2::new(line.x, line.y),
                        line.galley.clone(),
                        if layout.quiet {
                            palette.muted
                        } else {
                            palette.text
                        },
                    );
                }
                rect
            };
            let rect = paint(&layout, left);
            if let Some(other) = &view.paired {
                paint(other, right);
            }
            view.textures.retain(|path, _| visible.contains(path));
            self.handle_selection_overlay(ctx, ui, page, rect, CropBounds::default(), palette);
        });
        self.tabs[self.active_tab].epub_view.offset = output.state.offset.y;
        let block = layout
            .starts
            .partition_point(|y| *y <= output.state.offset.y)
            .saturating_sub(1);
        let paragraph = crate::translator::written_blocks(chapter)
            .take_while(|(index, _)| *index < block)
            .count();
        self.live.set_reading(page, paragraph);
        self.tabs[self.active_tab].epub_view.layout = Some(layout);
        if let Some(path) = save_picture {
            let pixels = crate::epub::picture(std::path::Path::new(&book_key), &path);
            self.add_notebook_picture(page, pixels);
        }
        let max_scroll = (output.content_size.y - output.inner_rect.height()).max(0.0);
        let fraction = if max_scroll < 0.5 {
            1.0
        } else {
            (output.state.offset.y / max_scroll).clamp(0.0, 1.0)
        };
        if let Some(book) = self.state.books.get_mut(&book_key) {
            book.epub_scroll = fraction;
            let before_words = chapter.words_before;
            let read = (before_words as f64 + chapter.word_count as f64 * f64::from(fraction))
                .round() as usize;
            book.epub_words_read = book.epub_words_read.max(read);
        }
        if (fraction - saved_fraction).abs() > 0.0001 {
            self.reading_dirty = true;
            if self.tabs[self.active_tab].selection_drag_page.is_none() {
                self.tabs[self.active_tab].selection_popup = None;
            }
            ctx.request_repaint();
        }
    }
}

fn layout_chapter(
    ctx: &egui::Context,
    chapter: &Chapter,
    key: LayoutKey,
) -> (ChapterLayout, Vec<WordBox>) {
    let (layout, _, words) = layout_columns(ctx, chapter, key, None, None);
    (layout, words)
}

fn layout_columns(
    ctx: &egui::Context,
    chapter: &Chapter,
    key: LayoutKey,
    second: Option<LayoutKey>,
    mapped: Option<&[Option<&str>]>,
) -> (ChapterLayout, Option<ChapterLayout>, Vec<WordBox>) {
    let mut original = ChapterLayout::new(key);
    let mut paired = second.map(ChapterLayout::new);
    let mut words = Vec::new();
    let mut scratch = Vec::new();
    for (i, block) in chapter.blocks.iter().enumerate() {
        original.add(ctx, i, block, None, &mut words);
        if let Some(other) = &mut paired {
            scratch.clear();
            other.quiet = mapped.is_none();
            other.add(ctx, i, block, mapped.and_then(|m| m[i]), &mut scratch);
            original.height = original.height.max(other.height);
            other.height = original.height;
        }
    }
    original.height += 12.0;
    let height = original.height;
    for word in &mut words {
        word.x0 = (word.x0 / key.width).clamp(0.0, 1.0);
        word.x1 = (word.x1 / key.width).clamp(0.0, 1.0);
        word.y0 /= height;
        word.y1 /= height;
        for [x0, y0, x1, y1] in &mut word.continuations {
            *x0 = (*x0 / key.width).clamp(0.0, 1.0);
            *x1 = (*x1 / key.width).clamp(0.0, 1.0);
            *y0 /= height;
            *y1 /= height;
        }
    }
    (original, paired, words)
}

impl ChapterLayout {
    fn new(key: LayoutKey) -> Self {
        Self {
            key,
            starts: vec![],
            quiet: false,
            lines: vec![],
            decorations: vec![],
            height: key.font_size * 1.4,
        }
    }
    fn add(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        block: &crate::epub::Block,
        translation: Option<&str>,
        words: &mut Vec<WordBox>,
    ) {
        let key = self.key;
        let mut y = self.height;
        self.starts.push(y);
        let lines = &mut self.lines;
        let decorations = &mut self.decorations;
        let font = match &block.kind {
            BlockKind::Image { size, alt, .. } => {
                let (w, h) = (size.0 as f32, size.1 as f32);
                let scale = (key.width / w.max(1.0)).min(1.0);
                let height = if h == 0.0 {
                    ctx.fonts(|fonts| {
                        fonts
                            .layout(
                                reorder_line_for_egui(alt),
                                FontId::proportional(key.font_size),
                                Color32::PLACEHOLDER,
                                key.width,
                            )
                            .size()
                            .y
                    })
                    .max(key.font_size * 2.0)
                } else {
                    h * scale
                };
                let width = if w == 0.0 { key.width } else { w * scale };
                let rect = Rect::from_center_size(
                    Pos2::new(key.width / 2.0, y + height / 2.0),
                    Vec2::new(width, height),
                );
                decorations.push(Decoration::Picture(index, rect));
                for text in block.text.split_whitespace() {
                    words.push(WordBox {
                        text: text.into(),
                        x0: rect.left(),
                        x1: rect.right(),
                        y0: y,
                        y1: y + height,
                        continuations: Vec::new(),
                    });
                }
                self.height = y + height + key.font_size * 0.5;
                return;
            }
            BlockKind::Heading(level) => {
                let scale = match level {
                    1 => 1.75,
                    2 => 1.38,
                    3 => 1.18,
                    _ => 1.05,
                };
                if !lines.is_empty() {
                    y += key.font_size * 0.55;
                }
                FontId::proportional(key.font_size * scale)
            }
            BlockKind::Paragraph | BlockKind::Quote
                if crate::persian_bidi::needs_math_font(translation.unwrap_or(&block.text)) =>
            {
                FontId::monospace(key.font_size)
            }
            BlockKind::Paragraph | BlockKind::Quote => FontId::proportional(key.font_size),
            BlockKind::Preformatted => FontId::new(key.font_size * 0.88, code_font_family()),
            BlockKind::Ornament => {
                let center_y = y + key.font_size * 0.45;
                decorations.push(Decoration::Divider(center_y));
                // Keep existing word indices for highlights after a decorative block.
                for text in block.text.split_whitespace() {
                    words.push(WordBox {
                        text: text.to_owned(),
                        x0: key.width * 0.5,
                        x1: key.width * 0.5,
                        y0: center_y,
                        y1: center_y,
                        continuations: Vec::new(),
                    });
                }
                self.height = y + key.font_size;
                return;
            }
        };
        let preserve = block.kind == BlockKind::Preformatted;
        let rtl = !preserve
            && (translation.is_some()
                || block
                    .rtl
                    .unwrap_or_else(|| block.text.chars().any(is_persian_arabic)));
        let code_padding = if preserve { font.size * 0.7 } else { 0.0 };
        let panel_top = y;
        y += code_padding;
        let (space_width, row_height) =
            ctx.fonts(|fonts| (fonts.glyph_width(&font, ' '), fonts.row_height(&font)));
        let spacing = if preserve {
            key.line_spacing.min(1.55)
        } else {
            key.line_spacing
        };
        let line_height = (spacing * font.size).max(row_height);
        let mut list_indent = if block.kind == BlockKind::Quote {
            key.font_size.min(key.width * 0.2)
        } else {
            0.0
        };
        if let Some(item) = block.list {
            let depth_indent =
                ((item.depth - 1) as f32 * key.font_size * 0.95).min(key.width * 0.12);
            list_indent = depth_indent + (key.font_size * 2.3).min(key.width * 0.24);
            if let Some(marker) = item.marker {
                let label = match marker {
                    ListMarker::Bullet => "•".to_owned(),
                    ListMarker::Number(number) => format!("{number}."),
                };
                let marker_font = FontId::proportional(key.font_size * 0.85);
                let galley = ctx
                    .fonts(|fonts| fonts.layout_no_wrap(label, marker_font, Color32::PLACEHOLDER));
                let gap = key.font_size * 0.42;
                list_indent =
                    list_indent.max((depth_indent + galley.size().x + gap).min(key.width * 0.42));
                let x = if rtl {
                    key.width - list_indent + gap
                } else {
                    (list_indent - gap - galley.size().x).max(0.0)
                };
                decorations.push(Decoration::Marker(Line { x, y, galley }));
            }
        }
        let content_start = code_padding + if rtl { 0.0 } else { list_indent };
        let content_width = (key.width - list_indent - 2.0 * code_padding).max(1.0);
        let source = translation.unwrap_or(&block.text);
        let visible;
        let source = if source.contains('\u{2066}') {
            visible = source.replace(['\u{2066}', '\u{2069}'], "");
            &visible
        } else {
            source
        };
        for source in source.split('\n') {
            if preserve {
                let line = code_line(
                    ctx,
                    words,
                    source,
                    &font,
                    line_height,
                    content_width,
                    Pos2::new(content_start, y),
                );
                y += line.galley.size().y.max(line_height);
                lines.push(line);
                continue;
            }
            let mut tokens = Vec::new();
            let mut token_width = 0.0;
            let mut rest = source;
            while !rest.is_empty() {
                let trimmed = rest.trim_start_matches(char::is_whitespace);
                if trimmed.is_empty() {
                    break;
                }
                let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
                let text = &trimmed[..end];
                rest = &trimmed[end..];
                let display = reorder_line_for_egui(text);
                let mut prefix = if tokens.is_empty() {
                    String::new()
                } else {
                    " ".to_owned()
                };
                let glyph_width = ctx.fonts(|fonts| {
                    fonts
                        .layout_no_wrap(display, font.clone(), Color32::PLACEHOLDER)
                        .size()
                        .x
                });
                let mut width = glyph_width + prefix.len() as f32 * space_width;
                if !tokens.is_empty() && token_width + width > content_width {
                    let line = visual_line(
                        ctx,
                        words,
                        &tokens,
                        &font,
                        rtl,
                        content_width,
                        Pos2::new(content_start, y),
                    );
                    lines.push(line);
                    y += line_height;
                    tokens.clear();
                    token_width = 0.0;
                    prefix.clear();
                    width = glyph_width;
                }
                let index = words.len();
                words.push(WordBox {
                    text: text.to_owned(),
                    x0: f32::INFINITY,
                    x1: 0.0,
                    y0: 0.0,
                    y1: 0.0,
                    continuations: Vec::new(),
                });
                tokens.push(Token {
                    index,
                    prefix,
                    text: text.to_owned(),
                });
                token_width += width;
            }
            if !tokens.is_empty() {
                lines.push(visual_line(
                    ctx,
                    words,
                    &tokens,
                    &font,
                    rtl,
                    content_width,
                    Pos2::new(content_start, y),
                ));
            }
            y += line_height;
        }
        if preserve {
            y += code_padding;
            decorations.push(Decoration::CodePanel(Rect::from_min_max(
                Pos2::new(
                    if block.list.is_some() {
                        list_indent
                    } else {
                        0.0
                    },
                    panel_top,
                ),
                Pos2::new(key.width, y),
            )));
        }
        y += key.font_size * if block.list.is_some() { 0.3 } else { 0.78 };
        self.height = y;
    }
}

fn code_line(
    ctx: &egui::Context,
    words: &mut Vec<WordBox>,
    source: &str,
    font: &FontId,
    line_height: f32,
    width: f32,
    origin: Pos2,
) -> Line {
    let mut display = String::new();
    let mut indices = Vec::new();
    for chunk in source.split_inclusive(char::is_whitespace) {
        let word = chunk.trim_end_matches(char::is_whitespace);
        if !word.is_empty() {
            let shaped = reorder_line_for_egui(word);
            indices.extend(std::iter::repeat_n(
                Some(words.len()),
                shaped.chars().count(),
            ));
            display.push_str(&shaped);
            words.push(WordBox {
                text: word.to_owned(),
                x0: f32::INFINITY,
                x1: 0.0,
                y0: 0.0,
                y1: 0.0,
                continuations: Vec::new(),
            });
        }
        for ch in chunk[word.len()..].chars() {
            let spaces = if ch == '\t' { 4 } else { 1 };
            display.extend(std::iter::repeat_n(' ', spaces));
            indices.extend(std::iter::repeat_n(None, spaces));
        }
    }
    let mut job = LayoutJob::single_section(
        display,
        TextFormat {
            font_id: font.clone(),
            color: Color32::PLACEHOLDER,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job.wrap.max_width = width;
    let galley = ctx.fonts(|fonts| fonts.layout_job(job));
    let mut indices = indices.into_iter();
    for row in &galley.rows {
        let mut previous = None;
        for (glyph, index) in row.glyphs.iter().zip(indices.by_ref()) {
            if let Some(index) = index {
                let word = &mut words[index];
                let x0 = origin.x + glyph.pos.x;
                let x1 = origin.x + glyph.max_x();
                let y0 = origin.y + row.rect.top();
                let y1 = origin.y + row.rect.bottom();
                if word.x0.is_infinite() {
                    [word.x0, word.y0, word.x1, word.y1] = [x0, y0, x1, y1];
                } else if word.y0 == y0 {
                    word.x1 = x1;
                } else if previous == Some(index) {
                    word.continuations.last_mut().unwrap()[2] = x1;
                } else {
                    word.continuations.push([x0, y0, x1, y1]);
                }
            }
            previous = index;
        }
    }
    Line {
        x: origin.x,
        y: origin.y,
        galley,
    }
}

fn visual_line(
    ctx: &egui::Context,
    words: &mut [WordBox],
    tokens: &[Token],
    font: &FontId,
    rtl: bool,
    width: f32,
    origin: Pos2,
) -> Line {
    let mut glyphs = Vec::new();
    for token in tokens {
        glyphs.extend(token.prefix.chars().map(|ch| (ch, None)));
        let text = if rtl {
            shape_persian_logical(&token.text)
        } else {
            reorder_line_for_egui(&token.text)
        };
        glyphs.extend(text.chars().map(|ch| (ch, Some(token.index))));
    }
    if rtl {
        glyphs = reorder_runs(&glyphs);
    }
    let display = glyphs.iter().map(|&(ch, _)| ch).collect();
    let galley =
        ctx.fonts(|fonts| fonts.layout_no_wrap(display, font.clone(), Color32::PLACEHOLDER));
    let x = origin.x
        + if rtl {
            (width - galley.size().x).max(0.0)
        } else {
            0.0
        };
    for (index, (_, token)) in glyphs.into_iter().enumerate() {
        if let Some(token) = token {
            let word = &mut words[token];
            let glyph_start = galley.pos_from_ccursor(CCursor::new(index)).left();
            let glyph_end = galley.pos_from_ccursor(CCursor::new(index + 1)).left();
            word.x0 = word.x0.min(x + glyph_start);
            word.x1 = word.x1.max(x + glyph_end);
            word.y0 = origin.y;
            word.y1 = origin.y + galley.size().y;
        }
    }
    Line {
        x,
        y: origin.y,
        galley,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::{Block, ListItem};

    #[test]
    fn picture_spread_keeps_indices_alignment_and_drops_offscreen_textures() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.epub");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (name, xml) in [
            (
                "META-INF/container.xml",
                r#"<container><rootfile full-path="book.opf"/></container>"#,
            ),
            (
                "book.opf",
                r#"<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>"#,
            ),
            ("a.xhtml", r#"<svg><image xlink:href="one.png"/></svg>"#),
            (
                "b.xhtml",
                r#"<body><h1>Title</h1><figure><img src="one.png" alt="red dot"/><figcaption>Caption</figcaption></figure><img src="%2e%2e/bad" alt="missing"/><blockquote><p>Quote</p></blockquote><pre>one

two</pre><p>Last</p></body>"#,
            ),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        zip.start_file("one.png", SimpleFileOptions::default())
            .unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(24, 12, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        zip.write_all(png.get_ref()).unwrap();
        zip.finish().unwrap();
        let book = crate::epub::open(&path).unwrap();
        assert_eq!(book.chapters.len(), 1);
        let chapter = &book.chapters[0];
        assert_eq!(chapter.blocks[5].kind, BlockKind::Quote);
        assert!(chapter.translations("ناقص").is_none());
        let saved = "عنوان\n\nتصویر\n\nنقل قول\n\none\n\ntwo\n\nپایان";
        assert_eq!(chapter.translations(saved).unwrap()[3], Some("تصویر"));
        assert!(chapter
            .translations(&saved.replace("one", "changed"))
            .is_none());
        let ctx = egui::Context::default();
        let mut app =
            SmartPdfReaderApp::with_state(&ctx, Default::default(), dir.path().join("state.json"));
        let key = path.to_string_lossy().into_owned();
        app.tabs[0].current_book = Some(path);
        app.tabs[0].epub = Some(Arc::new(book));
        app.state.books.entry(key.clone()).or_default();
        let palette = app.current_eye_profile().tone.palette();
        let frame = |app: &mut SmartPdfReaderApp, h, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(940.0, h))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.draw_bilingual(ctx, ui, palette));
                },
            )
        };
        let output = frame(&mut app, 700.0, vec![]);
        assert!(app.tabs[0].epub_view.paired.as_ref().unwrap().quiet);
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="missing"))
                .count(),
            2
        );
        app.state
            .books
            .get_mut(&key)
            .unwrap()
            .translations
            .insert(1, saved.into());
        app.state.persian_left = true;
        let output = frame(&mut app, 700.0, vec![]);
        let title = reorder_line_for_egui("عنوان");
        assert!(output.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==title && t.pos.x<470.0)
        ));
        let view = &app.tabs[0].epub_view;
        assert_eq!(
            view.layout.as_ref().unwrap().starts,
            view.paired.as_ref().unwrap().starts
        );
        assert_eq!(view.textures["one.png"].as_ref().unwrap().size(), [24, 12]);
        assert_eq!(app.tabs[0].word_cache[&1][8].text, "Last");
        frame(&mut app, 145.0, vec![]);
        for x in [230.0, 710.0] {
            let before = app.tabs[0].epub_view.offset;
            frame(
                &mut app,
                145.0,
                vec![
                    egui::Event::PointerMoved(Pos2::new(x, 100.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -8.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert!(app.tabs[0].epub_view.offset > before);
        }
        app.tabs[0].epub_view.pending_fraction = Some(1.0);
        frame(&mut app, 145.0, vec![]);
        assert!(!app.tabs[0].epub_view.textures.contains_key("one.png"));
    }

    #[test]
    fn narrow_bilingual_pane_wraps_code_and_keeps_one_logical_word() {
        let ctx = egui::Context::default();
        let mut app = SmartPdfReaderApp::with_state(
            &ctx,
            crate::storage::AppState::default(),
            std::env::temp_dir().join("epub-narrow-split-fixture.json"),
        );
        let identifier = "aVeryLongIdentifierThatMustWrapWithoutBecomingSeveralWords";
        let code = format!("  {identifier}");
        let chapter = Chapter {
            blocks: vec![
                Block {
                    kind: BlockKind::Paragraph,
                    text: "مرحلهٔ نخست".into(),
                    rtl: Some(true),
                    list: Some(ListItem {
                        depth: 1,
                        marker: Some(ListMarker::Number(1)),
                    }),
                },
                Block {
                    kind: BlockKind::Preformatted,
                    text: code.clone(),
                    rtl: None,
                    list: Some(ListItem {
                        depth: 2,
                        marker: Some(ListMarker::Bullet),
                    }),
                },
            ],
            text: format!("مرحلهٔ نخست\n\n{code}"),
            word_count: 3,
            words_before: 0,
        };
        let tab = &mut app.tabs[0];
        tab.current_book = Some("narrow.epub".into());
        tab.bilingual_fraction = 0.25;
        tab.epub = Some(Arc::new(crate::epub::EpubBook {
            title: "Narrow split".into(),
            chapters: vec![chapter],
            toc: Vec::new(),
            total_words: 3,
        }));
        app.state
            .books
            .entry("narrow.epub".into())
            .or_default()
            .translations
            .insert(1, "ترجمهٔ نمونه".into());
        let palette = app.current_eye_profile().tone.palette();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 620.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(ctx, |ui| app.draw_bilingual(ctx, ui, palette));
            },
        );
        let tab = &app.tabs[0];
        let layout = tab.epub_view.layout.as_ref().unwrap();
        assert!(layout.key.width < 120.0);
        let line = &layout.lines[layout.lines.len() - 1];
        assert!(line.galley.rows.len() > 1);
        assert_eq!(
            line.galley
                .rows
                .iter()
                .map(|row| row.text())
                .collect::<String>(),
            code
        );
        assert!(line
            .galley
            .rows
            .iter()
            .all(|row| line.x + row.rect.right() <= layout.key.width));
        let painted: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    Some((text.pos.x, text.galley.text()))
                } else {
                    None
                }
            })
            .collect();
        let translated = reorder_line_for_egui("ترجمهٔ نمونه");
        assert!(
            painted
                .iter()
                .any(|&(x, text)| x > 120.0 && text == &translated),
            "{painted:?}"
        );

        let words = &tab.word_cache[&1];
        assert_eq!(words.len(), 3);
        assert_eq!(words[2].text, identifier);
        let page = Rect::from_min_size(Pos2::ZERO, Vec2::new(layout.key.width, layout.height));
        let rects: Vec<_> = crate::reader_canvas::span_screen_rects(
            words,
            crate::storage::WordSpan::new(2, 2),
            page,
            CropBounds::default(),
        )
        .collect();
        assert!(rects.len() > 1);
        let last = rects.last().unwrap().center();
        assert_eq!(
            crate::reader_canvas::hit_word_index(words, last, page, CropBounds::default(), 2.0),
            Some(2)
        );
    }

    #[test]
    fn shows_chapter_hierarchy_and_code_without_counting_list_markers_as_words() {
        let ctx = egui::Context::default();
        super::super::install_ui_and_persian_fonts(&ctx);
        let blocks: Vec<_> = [
            (BlockKind::Heading(1), "Promises", None),
            (BlockKind::Ornament, "❧", None),
            (BlockKind::Heading(2), "Example", None),
            (
                BlockKind::Paragraph,
                "متن فارسی برای آزمایش یک فهرست بلند در فضای کم",
                Some(ListItem {
                    depth: 1,
                    marker: Some(ListMarker::Number(3)),
                }),
            ),
            (BlockKind::Preformatted, "ii\n  WW", None),
        ]
        .into_iter()
        .map(|(kind, text, list)| Block {
            kind,
            text: text.into(),
            rtl: None,
            list,
        })
        .collect();
        let text = blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let chapter = Chapter {
            blocks,
            word_count: text.split_whitespace().count(),
            words_before: 0,
            text,
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let key = LayoutKey {
                page: 1,
                width: 260.0,
                font_size: 19.0,
                line_spacing: 1.45,
                pixels_per_point: 1.0,
            };
            let (layout, words) = layout_chapter(ctx, &chapter, key);
            assert_eq!(layout.lines[0].galley.text(), "Promises");
            assert_eq!(layout.lines[1].galley.text(), "Example");
            assert!(layout.lines[0].galley.size().y > layout.lines[1].galley.size().y);
            let [Decoration::Divider(_), Decoration::Marker(marker), Decoration::CodePanel(panel)] =
                layout.decorations.as_slice()
            else {
                panic!("chapter separator, list marker and code panel should all be rendered");
            };
            assert_eq!(marker.galley.text(), "3.");
            let list_lines = &layout.lines[2..layout.lines.len() - 2];
            assert!(list_lines.len() > 1);
            for line in list_lines {
                assert!(line.x + line.galley.size().x < marker.x);
            }
            let code_lines = &layout.lines[layout.lines.len() - 2..];
            assert_eq!(code_lines[1].galley.text(), "  WW");
            assert!(
                (2.0 * code_lines[0].galley.size().x - code_lines[1].galley.size().x).abs() < 1.0
            );
            assert!(panel.contains(Pos2::new(code_lines[0].x, code_lines[0].y)));
            assert_eq!(
                words
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>(),
                chapter.text.split_whitespace().collect::<Vec<_>>()
            );
        });
    }

    #[test]
    fn native_chapter_copies_logical_persian_and_scrolls_with_the_keyboard() {
        use crate::epub::EpubBook;
        use crate::storage::AppState;
        use std::path::PathBuf;

        let ctx = egui::Context::default();
        let path =
            std::env::temp_dir().join(format!("epub-selection-test-{}.json", std::process::id()));
        let mut app = SmartPdfReaderApp::with_state(
            &ctx,
            AppState {
                toc_open: false,
                ..AppState::default()
            },
            path,
        );
        let text = "از حافظه در Rust استفاده کنید";
        let blocks = vec![
            Block {
                kind: BlockKind::Paragraph,
                text: text.to_owned(),
                rtl: Some(true),
                list: None,
            },
            Block {
                kind: BlockKind::Paragraph,
                text: "A longer chapter for scrolling. ".repeat(150),
                rtl: Some(false),
                list: None,
            },
        ];
        let chapter_text = format!("{}\n\n{}", blocks[0].text, blocks[1].text);
        let word_count = chapter_text.split_whitespace().count();
        let chapter = Chapter {
            blocks,
            text: chapter_text.clone(),
            word_count,
            words_before: 0,
        };
        app.tabs[app.active_tab].epub = Some(Arc::new(EpubBook {
            title: "Memory / حافظه".to_owned(),
            chapters: vec![chapter],
            toc: Vec::new(),
            total_words: word_count,
        }));
        app.tabs[app.active_tab].current_book = Some(PathBuf::from("memory.epub"));
        app.state.books.entry("memory.epub".to_owned()).or_default();
        app.side_open = false;
        app.request_page_text(1);
        assert_eq!(app.tabs[app.active_tab].page_text, chapter_text);

        let palette = crate::eye_care::EyeTone::SepiaBook.palette();
        let screen = Vec2::new(1360.0, 640.0);
        let frame = |app: &mut SmartPdfReaderApp, time: f64, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.handle_reading_shortcuts(ctx);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none())
                        .show(ctx, |ui| app.draw_epub(ctx, ui, palette));
                    app.draw_selection_popup(ctx);
                },
            )
        };
        frame(&mut app, 0.05, vec![]);
        frame(&mut app, 0.10, vec![]);
        let layout = app.tabs[app.active_tab].epub_view.layout.as_ref().unwrap();
        let word = &app.tabs[app.active_tab].word_cache[&1][1];
        let pos = Pos2::new(
            (screen.x - layout.key.width) * 0.5 + (word.x0 + word.x1) * layout.key.width * 0.5,
            (word.y0 + word.y1) * layout.height * 0.5,
        );
        for (i, pressed) in [true, false, true, false].into_iter().enumerate() {
            frame(
                &mut app,
                0.15 + i as f64 * 0.05,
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
        assert_eq!(
            app.tabs[app.active_tab]
                .selection_popup
                .as_ref()
                .unwrap()
                .text,
            "حافظه"
        );
        assert!(!app.side_open);
        let output = frame(&mut app, 0.40, vec![egui::Event::Copy]);
        assert_eq!(output.platform_output.copied_text, "حافظه");

        let key_press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, 0.45, vec![key_press(egui::Key::PageDown)]);
        assert!(app.state.books["memory.epub"].epub_scroll > 0.0);
        assert_eq!(app.tabs[app.active_tab].page, 1);
        frame(&mut app, 0.50, vec![key_press(egui::Key::PageUp)]);
        assert!(app.state.books["memory.epub"].epub_scroll < 0.001);
    }

    #[test]
    fn reflow_keeps_logical_word_indices_and_places_rtl_words_in_visual_order() {
        let ctx = egui::Context::default();
        let text = "از Rust استفاده کنید";
        let chapter = Chapter {
            blocks: vec![Block {
                kind: BlockKind::Paragraph,
                text: text.to_owned(),
                rtl: Some(true),
                list: None,
            }],
            text: text.to_owned(),
            word_count: 4,
            words_before: 0,
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let key = LayoutKey {
                page: 1,
                width: 500.0,
                font_size: 18.0,
                line_spacing: 1.4,
                pixels_per_point: 1.0,
            };
            let (wide, words) = layout_chapter(ctx, &chapter, key);
            assert_eq!(wide.lines.len(), 1);
            assert_eq!(
                words
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>(),
                ["از", "Rust", "استفاده", "کنید"]
            );
            assert!(words[0].x0 > words[1].x0);
            assert_eq!(wide.lines[0].galley.text(), &reorder_line_for_egui(text));
            let (narrow, wrapped) = layout_chapter(ctx, &chapter, LayoutKey { width: 80.0, ..key });
            assert!(narrow.lines.len() > wide.lines.len());
            assert_eq!(
                wrapped.iter().map(|word| &word.text).collect::<Vec<_>>(),
                words.iter().map(|word| &word.text).collect::<Vec<_>>()
            );
        });
    }
}

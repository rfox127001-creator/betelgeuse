//! Logical UTF-8 text, visual caret stops. See UAX #9 L1–L4 and Qt's
//! QTextLayout/CursorMoveStyle: a bidi boundary may have two visual positions.
use std::{ops::Range, sync::Arc};

use eframe::egui::{
    self, Color32, Event, FontId, Galley, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2,
};
use unicode_bidi::{BidiInfo, ParagraphBidiInfo};
use unicode_segmentation::UnicodeSegmentation;

use crate::notebook::Direction;
use crate::persian_bidi::{
    contextual_letter, joins_across, joins_prev, lam_alef_ligature, mirror_bracket,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Caret {
    byte: usize,
    after: bool,
}

impl Caret {
    fn at(byte: usize, after: bool) -> Self {
        Self { byte, after }
    }
}

#[derive(Clone)]
struct Glyph {
    start: usize,
    end: usize,
    middle: Option<usize>,
    display: String,
}

fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.grapheme_indices(true)
        .flat_map(|(at, g)| {
            // ZWNJ is editable on its own rather than deleting it with the preceding letter.
            let mut chars = g.char_indices();
            std::iter::from_fn(move || {
                for (i, c) in chars.by_ref() {
                    if i == 0 || c == '\u{200c}' || g[..i].ends_with('\u{200c}') {
                        return Some(at + i);
                    }
                }
                None
            })
        })
        .chain(std::iter::once(text.len()))
}

fn hidden(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' |
        '\u{2060}'..='\u{206f}' | '\u{feff}')
        || (c.is_control() && c != '\t')
}

fn shape(para: &str) -> Vec<Glyph> {
    let bounds: Vec<_> = boundaries(para).collect();
    let slices: Vec<_> = bounds.windows(2).map(|r| &para[r[0]..r[1]]).collect();
    let first: Vec<_> = slices.iter().map(|g| g.chars().next().unwrap()).collect();
    let mut result = Vec::new();
    let mut i = 0;
    while i < slices.len() {
        let c = first[i];
        let next = first.get(i + 1).copied().unwrap_or('\0');
        let prev = i > 0 && (joins_across(first[i - 1]) || slices[i - 1].ends_with('\u{200d}'));
        let mut glyph = Glyph {
            start: bounds[i],
            end: bounds[i + 1],
            middle: None,
            display: String::new(),
        };
        let tail = &slices[i][c.len_utf8()..];
        if c == 'ل' && tail.chars().all(crate::persian_bidi::is_combining_mark) {
            if let Some(ligature) = lam_alef_ligature(next, prev) {
                glyph.display.push(ligature);
                glyph.display.push_str(tail);
                glyph.display.extend(
                    slices[i + 1][next.len_utf8()..]
                        .chars()
                        .filter(|&c| !hidden(c)),
                );
                glyph.middle = Some(bounds[i + 1]);
                glyph.end = bounds[i + 2];
                result.push(glyph);
                i += 2;
                continue;
            }
        }
        if c == '\t' {
            glyph.display.push_str("    ");
        } else if !hidden(c) {
            let next_joins = next == '\u{200d}' || tail.ends_with('\u{200d}') || joins_prev(next);
            glyph.display.push(contextual_letter(c, prev, next_joins));
            glyph.display.extend(tail.chars().filter(|&c| !hidden(c)));
        }
        result.push(glyph);
        i += 1;
    }
    result
}

#[derive(Clone, Copy, Debug)]
struct Stop {
    x: f32,
    pos: Caret,
}

struct Cell {
    logical: Range<usize>,
    x: Range<f32>,
}

struct Row {
    galley: Arc<Galley>,
    x: f32,
    stops: Vec<Stop>,
    cells: Vec<Cell>,
    newline: Option<usize>,
    rtl: bool,
}

struct Layout {
    rows: Vec<Row>,
    line_height: f32,
}

pub fn show_preview(ui: &mut Ui, text: &str, direction: Direction, size: f32) {
    let width = ui.available_width().max(16.0);
    for line in text.split('\n') {
        let mut plain = String::new();
        let mut bold = Vec::new();
        let (line, heading) = if let Some(title) = line.strip_prefix("# ") {
            (title, true)
        } else if let Some(item) = line.strip_prefix("- ") {
            plain.push_str("• ");
            (item, false)
        } else {
            (line, false)
        };
        crate::notebook_export::inline(line, |part, strong| {
            let start = plain.len();
            plain.push_str(part);
            if strong || heading {
                bold.push(start..plain.len());
            }
        });
        let layout = Layout::new(
            ui,
            &plain,
            direction,
            width,
            size + if heading { 4.0 } else { 0.0 },
        );
        for row in layout.rows {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(width, layout.line_height), Sense::hover());
            let pos = rect.min + Vec2::new(row.x, 0.0);
            let ink = ui.visuals().text_color();
            ui.painter().galley(pos, row.galley.clone(), ink);
            // With the existing regular face, a small second pass adds weight only to bold cells.
            for cell in row.cells {
                if bold
                    .iter()
                    .any(|range| range.start < cell.logical.end && cell.logical.start < range.end)
                {
                    let clip = Rect::from_x_y_ranges(
                        rect.left() + cell.x.start..=rect.left() + cell.x.end,
                        rect.y_range(),
                    );
                    ui.painter().with_clip_rect(clip).galley(
                        pos + Vec2::new(0.45, 0.0),
                        row.galley.clone(),
                        ink,
                    );
                }
            }
        }
    }
}

impl Layout {
    fn new(ui: &Ui, text: &str, direction: Direction, width: f32, size: f32) -> Self {
        let font = FontId::proportional(size);
        let line_height = ui.fonts(|f| f.row_height(&font)) + 3.0;
        let color = ui.visuals().text_color();
        let mut rows = Vec::new();
        let mut offset = 0;
        for para in text.split('\n') {
            let bidi = ParagraphBidiInfo::new(para, direction.level());
            let rtl = bidi.paragraph_level.is_rtl();
            let glyphs = shape(para);
            let widths: Vec<f32> = ui.fonts(|fonts| {
                glyphs
                    .iter()
                    .map(|g| g.display.chars().map(|c| fonts.glyph_width(&font, c)).sum())
                    .collect()
            });
            let mut first = 0;
            loop {
                let mut last = first;
                let mut whitespace = None;
                let mut used = 0.0;
                while let Some(g) = glyphs.get(last) {
                    if last > first && used + widths[last] > width {
                        if let Some(at) = whitespace {
                            last = at;
                        }
                        break;
                    }
                    used += widths[last];
                    last += 1;
                    if para[g.start..g.end].chars().all(char::is_whitespace) {
                        whitespace = Some(last);
                    }
                }
                let line = &glyphs[first..last];
                let mut shown = String::new();
                let mut columns = Vec::new();
                let mut column = 0;
                if let (Some(start), Some(end)) = (line.first(), line.last()) {
                    let levels = bidi.reordered_levels(start.start..end.end);
                    let levels: Vec<_> = line.iter().map(|g| levels[g.start]).collect();
                    for i in BidiInfo::reorder_visual(&levels) {
                        let g = &line[i];
                        let start = column;
                        let odd = levels[i].is_rtl();
                        for c in g.display.chars() {
                            shown.push(if odd { mirror_bracket(c) } else { c });
                            column += 1;
                        }
                        columns.push((g, odd, start, column));
                    }
                }
                let galley = ui.painter().layout_no_wrap(shown, font.clone(), color);
                let x = if rtl {
                    (width - galley.size().x).max(0.0)
                } else {
                    0.0
                };
                let mut stops: Vec<Stop> = Vec::new();
                let mut cells = Vec::new();
                let mut add = |x, pos: Caret| {
                    if stops
                        .last()
                        .is_none_or(|s| s.x != x || s.pos.byte != pos.byte)
                    {
                        stops.push(Stop { x, pos });
                    }
                };
                for (g, odd, start, end) in columns {
                    let row = galley.rows.first();
                    let left = x + row.map_or(0.0, |r| r.x_offset(start));
                    let right = x + row.map_or(0.0, |r| r.x_offset(end));
                    let segments = if let Some(mid) = g.middle {
                        let center = (left + right) * 0.5;
                        let (first, second) = if odd {
                            (mid..g.end, g.start..mid)
                        } else {
                            (g.start..mid, mid..g.end)
                        };
                        [Some((first, left..center)), Some((second, center..right))]
                    } else {
                        [Some((g.start..g.end, left..right)), None]
                    };
                    for (logical, x) in segments.into_iter().flatten() {
                        add(
                            x.start,
                            Caret::at(offset + if odd { logical.end } else { logical.start }, odd),
                        );
                        add(
                            x.end,
                            Caret::at(offset + if odd { logical.start } else { logical.end }, !odd),
                        );
                        cells.push(Cell {
                            logical: offset + logical.start..offset + logical.end,
                            x,
                        });
                    }
                }
                if stops.is_empty() {
                    stops.push(Stop {
                        x,
                        pos: Caret::at(offset, false),
                    });
                }
                let newline = (last == glyphs.len() && offset + para.len() < text.len())
                    .then_some(offset + para.len());
                rows.push(Row {
                    galley,
                    x,
                    stops,
                    cells,
                    newline,
                    rtl,
                });
                if last == glyphs.len() {
                    break;
                }
                first = last;
            }
            offset += para.len() + 1;
        }
        Self { rows, line_height }
    }

    fn visual(&self, caret: Caret) -> (usize, usize) {
        let mut near = (usize::MAX, (0, 0));
        for (y, row) in self.rows.iter().enumerate() {
            for (x, stop) in row.stops.iter().enumerate() {
                if stop.pos == caret {
                    return (y, x);
                }
                let distance = stop.pos.byte.abs_diff(caret.byte);
                if distance < near.0 {
                    near = (distance, (y, x));
                }
            }
        }
        near.1
    }

    fn stop(&self, (row, col): (usize, usize)) -> Stop {
        self.rows[row].stops[col]
    }

    fn nearest(&self, row: usize, x: f32) -> (usize, usize) {
        let stops = &self.rows[row].stops;
        let next = stops.partition_point(|stop| stop.x < x);
        let col = match (next.checked_sub(1), stops.get(next)) {
            (Some(prev), Some(right)) if x - stops[prev].x > right.x - x => next,
            (Some(prev), _) => prev,
            _ => 0,
        };
        (row, col)
    }

    fn hit(&self, pos: Vec2) -> Caret {
        let row = ((pos.y / self.line_height).floor() as usize).min(self.rows.len() - 1);
        self.stop(self.nearest(row, pos.x)).pos
    }

    fn step(&self, (row, col): (usize, usize), right: bool) -> (usize, usize) {
        let stops = self.rows[row].stops.len();
        match (right, self.rows[row].rtl) {
            (true, _) if col + 1 < stops => (row, col + 1),
            (false, _) if col > 0 => (row, col - 1),
            (true, false) | (false, true) if row + 1 < self.rows.len() => {
                let next = &self.rows[row + 1];
                (row + 1, if next.rtl { next.stops.len() - 1 } else { 0 })
            }
            (false, false) | (true, true) if row > 0 => {
                let prev = &self.rows[row - 1];
                (row - 1, if prev.rtl { 0 } else { prev.stops.len() - 1 })
            }
            _ => (row, col),
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    text: String,
    cursor: Caret,
    anchor: Caret,
}

struct Cached {
    layout: Layout,
    text: String,
    style: (Direction, f32, f32, Color32, f32),
}

#[derive(Default)]
pub struct Editor {
    cursor: Caret,
    anchor: Caret,
    preferred_x: Option<f32>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    cache: Option<Cached>,
    preedit: String,
    last_edit: Option<(f64, usize)>,
}

impl Editor {
    fn selection(&self) -> Range<usize> {
        self.cursor.byte.min(self.anchor.byte)..self.cursor.byte.max(self.anchor.byte)
    }

    fn snapshot(&self, text: &str) -> Snapshot {
        Snapshot {
            text: text.to_owned(),
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }

    fn replace(
        &mut self,
        text: &mut String,
        range: Range<usize>,
        insert: &str,
        typing: Option<f64>,
    ) {
        if range.is_empty() && insert.is_empty() {
            return;
        }
        let normalized = insert
            .replace("\r\n", "\n")
            .replace(['\r', '\u{2028}', '\u{2029}'], "\n");
        let group = matches!((typing, self.last_edit), (Some(t), Some((before, byte)))
            if t - before < 0.75 && byte == range.start && range.is_empty());
        if !group {
            if self.undo.len() == 64 {
                self.undo.remove(0);
            }
            self.undo.push(self.snapshot(text));
        }
        self.redo.clear();
        let byte = range.start + normalized.len();
        text.replace_range(range, &normalized);
        let byte = boundaries(text).find(|&i| i >= byte).unwrap_or(text.len());
        self.cursor = Caret::at(byte, true);
        self.anchor = self.cursor;
        self.last_edit = typing.map(|time| (time, byte));
        self.preferred_x = None;
    }

    fn restore(&mut self, text: &mut String, redo: bool) {
        let snapshot = self.snapshot(text);
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(old) = from.pop() {
            to.push(snapshot);
            *text = old.text;
            self.cursor = old.cursor;
            self.anchor = old.anchor;
        }
        self.last_edit = None;
    }

    fn layout(
        &mut self,
        ui: &Ui,
        text: &str,
        direction: Direction,
        width: f32,
        size: f32,
    ) -> &Layout {
        let style = (
            direction,
            width,
            size,
            ui.visuals().text_color(),
            ui.ctx().pixels_per_point(),
        );
        if self
            .cache
            .as_ref()
            .is_none_or(|c| c.style != style || c.text != text)
        {
            self.cache = Some(Cached {
                layout: Layout::new(ui, text, direction, width, size),
                style,
                text: text.to_owned(),
            });
        }
        &self.cache.as_ref().unwrap().layout
    }

    pub fn release_layout(&mut self) {
        self.cache = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        text: &mut String,
        direction: Direction,
        size: f32,
    ) -> bool {
        let id = ui.make_persistent_id("notebook-text");
        let filter = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        } else {
            self.preedit.clear();
        }
        let mut changed = false;
        let mut moved = false;
        let visuals = ui.visuals().clone();
        egui::Frame::none()
            .fill(visuals.extreme_bg_color)
            .stroke(if focused {
                visuals.selection.stroke
            } else {
                visuals.widgets.inactive.bg_stroke
            })
            .rounding(4.0)
            .inner_margin(egui::Margin::same(6.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(82.0)
                    .drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // The scroll bar floats over this gutter.
                        let width = (ui.available_width() - 11.0).max(16.0);
                        if self.cursor.byte > text.len()
                            || !text.is_char_boundary(self.cursor.byte)
                            || self.anchor.byte > text.len()
                            || !text.is_char_boundary(self.anchor.byte)
                        {
                            self.cursor = Caret::default();
                            self.anchor = self.cursor;
                        }
                        let layout = self.layout(ui, text, direction, width, size);
                        let height = (layout.rows.len() as f32 * layout.line_height).max(82.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                        let response = ui
                            .interact(rect, id, Sense::click_and_drag())
                            .on_hover_cursor(egui::CursorIcon::Text)
                            .on_hover_text("Shift+Space inserts a Persian half-space.");
                        let pointer = response.interact_pointer_pos();
                        if (response.is_pointer_button_down_on() || response.clicked())
                            && pointer.is_some()
                        {
                            let pos = pointer.unwrap_or_default();
                            let initial =
                                ui.input(|i| i.pointer.primary_pressed()) || response.clicked();
                            let caret = self
                                .layout(ui, text, direction, width, size)
                                .hit(pos - rect.min);
                            if initial && !ui.input(|i| i.modifiers.shift) {
                                self.anchor = caret;
                            }
                            self.cursor = caret;
                            self.preferred_x = None;
                            self.last_edit = None;
                            if initial {
                                response.request_focus();
                            }
                            moved = true;
                        }
                        if response.has_focus() {
                            let time = ui.input(|i| i.time);
                            let events = ui.input(|i| i.filtered_events(&filter));
                            let mut space = false;
                            let mut enter = false;
                            for event in events {
                                let selected = self.selection();
                                match event {
                                    Event::Copy | Event::Cut if !selected.is_empty() => {
                                        ui.ctx().copy_text(text[selected.clone()].to_owned());
                                        if event == Event::Cut {
                                            self.replace(text, selected, "", None);
                                            changed = true;
                                        }
                                    }
                                    Event::Text(s)
                                        if !(space && (s == " " || s == "\u{200c}")
                                            || enter && (s == "\n" || s == "\r")) =>
                                    {
                                        self.replace(text, selected, &s, Some(time));
                                        changed |= !s.is_empty();
                                    }
                                    Event::Paste(s) | Event::Ime(egui::ImeEvent::Commit(s)) => {
                                        self.preedit.clear();
                                        if !s.is_empty() {
                                            self.replace(text, selected, &s, None);
                                            changed = true;
                                        }
                                    }
                                    Event::Ime(egui::ImeEvent::Preedit(s)) => self.preedit = s,
                                    Event::Ime(egui::ImeEvent::Disabled) => self.preedit.clear(),
                                    Event::Key {
                                        key,
                                        pressed: true,
                                        modifiers: m,
                                        ..
                                    } => {
                                        moved = true;
                                        match key {
                                            Key::Z if m.command => {
                                                changed |= if m.shift {
                                                    !self.redo.is_empty()
                                                } else {
                                                    !self.undo.is_empty()
                                                };
                                                self.restore(text, m.shift);
                                            }
                                            Key::Y if m.command => {
                                                changed |= !self.redo.is_empty();
                                                self.restore(text, true);
                                            }
                                            Key::A if m.command => {
                                                self.anchor = Caret::default();
                                                self.cursor = Caret::at(text.len(), true);
                                            }
                                            Key::Enter | Key::Space
                                                if key == Key::Enter
                                                    || m.shift && !m.command && !m.alt =>
                                            {
                                                enter = key == Key::Enter;
                                                space = !enter;
                                                let inserted =
                                                    if enter { "\n" } else { "\u{200c}" };
                                                self.replace(text, selected, inserted, None);
                                                changed = true;
                                            }
                                            Key::Backspace | Key::Delete => {
                                                let byte = self.cursor.byte;
                                                let range = if !selected.is_empty() {
                                                    selected
                                                } else if key == Key::Backspace {
                                                    boundaries(text)
                                                        .take_while(|&i| i < byte)
                                                        .last()
                                                        .unwrap_or(0)
                                                        ..byte
                                                } else {
                                                    byte..boundaries(text)
                                                        .find(|&i| i > byte)
                                                        .unwrap_or(text.len())
                                                };
                                                changed |= !range.is_empty();
                                                self.replace(text, range, "", None);
                                            }
                                            Key::ArrowLeft
                                            | Key::ArrowRight
                                            | Key::ArrowUp
                                            | Key::ArrowDown
                                            | Key::Home
                                            | Key::End => {
                                                let preferred = self.preferred_x;
                                                let cursor = self.cursor;
                                                let anchor = self.anchor;
                                                let layout =
                                                    self.layout(ui, text, direction, width, size);
                                                let (row, col) = layout.visual(cursor);
                                                let row_stops = &layout.rows[row].stops;
                                                let right = key == Key::ArrowRight;
                                                let vertical =
                                                    matches!(key, Key::ArrowUp | Key::ArrowDown);
                                                let x = preferred.unwrap_or(row_stops[col].x);
                                                let next = match key {
                                                    Key::Home if m.command => Caret::default(),
                                                    Key::End if m.command => {
                                                        Caret::at(text.len(), true)
                                                    }
                                                    Key::Home => {
                                                        row_stops[if layout.rows[row].rtl {
                                                            row_stops.len() - 1
                                                        } else {
                                                            0
                                                        }]
                                                        .pos
                                                    }
                                                    Key::End => {
                                                        row_stops[if layout.rows[row].rtl {
                                                            0
                                                        } else {
                                                            row_stops.len() - 1
                                                        }]
                                                        .pos
                                                    }
                                                    Key::ArrowUp => {
                                                        layout
                                                            .stop(
                                                                layout.nearest(
                                                                    row.saturating_sub(1),
                                                                    x,
                                                                ),
                                                            )
                                                            .pos
                                                    }
                                                    Key::ArrowDown => {
                                                        layout
                                                            .stop(
                                                                layout.nearest(
                                                                    (row + 1)
                                                                        .min(layout.rows.len() - 1),
                                                                    x,
                                                                ),
                                                            )
                                                            .pos
                                                    }
                                                    _ if !m.shift && !selected.is_empty() => {
                                                        let a = layout.visual(anchor);
                                                        layout
                                                            .stop(if right {
                                                                a.max((row, col))
                                                            } else {
                                                                a.min((row, col))
                                                            })
                                                            .pos
                                                    }
                                                    _ => {
                                                        layout
                                                            .stop(layout.step((row, col), right))
                                                            .pos
                                                    }
                                                };
                                                self.cursor = next;
                                                if !m.shift {
                                                    self.anchor = next;
                                                }
                                                self.preferred_x = vertical.then_some(x);
                                                self.last_edit = None;
                                            }
                                            _ => {
                                                moved = false;
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        let cursor = self.cursor;
                        let selected = self.selection();
                        let preedit = self.preedit.clone();
                        let layout = self.layout(ui, text, direction, width, size);
                        let line = layout.line_height;
                        let clip = ui.clip_rect();
                        let first = ((clip.top() - rect.top()) / line).floor().max(0.0) as usize;
                        let last = (((clip.bottom() - rect.top()) / line).ceil().max(0.0) as usize)
                            .min(layout.rows.len());
                        for (i, row) in layout.rows.iter().enumerate().take(last).skip(first) {
                            let y = rect.top() + i as f32 * line;
                            let sel_rect = |left, right| {
                                Rect::from_min_max(
                                    Pos2::new(rect.left() + left, y),
                                    Pos2::new(rect.left() + right, y + line),
                                )
                            };
                            for cell in &row.cells {
                                if selected.start < cell.logical.end
                                    && cell.logical.start < selected.end
                                {
                                    ui.painter().rect_filled(
                                        sel_rect(cell.x.start, cell.x.end.max(cell.x.start + 1.0)),
                                        0.0,
                                        visuals.selection.bg_fill,
                                    );
                                }
                            }
                            if row.newline.is_some_and(|i| selected.contains(&i)) {
                                let (left, right) = if row.rtl {
                                    (row.x - 5.0, row.x)
                                } else {
                                    let end = row.x + row.galley.size().x;
                                    (end, end + 5.0)
                                };
                                ui.painter().rect_filled(
                                    sel_rect(left, right),
                                    0.0,
                                    visuals.selection.bg_fill,
                                );
                            }
                            ui.painter().galley(
                                Pos2::new(rect.left() + row.x, y),
                                row.galley.clone(),
                                visuals.text_color(),
                            );
                        }
                        if response.has_focus() {
                            let (row, col) = layout.visual(cursor);
                            let point = Pos2::new(
                                rect.left() + layout.rows[row].stops[col].x,
                                rect.top() + row as f32 * line,
                            );
                            let caret = Rect::from_min_size(point, Vec2::new(1.0, line));
                            ui.painter().line_segment(
                                [caret.left_top(), caret.left_bottom()],
                                Stroke::new(1.5_f32, visuals.text_color()),
                            );
                            if !preedit.is_empty() {
                                let preview = crate::persian_bidi::reorder_line_for_egui(&preedit);
                                ui.painter().text(
                                    point,
                                    egui::Align2::LEFT_TOP,
                                    preview,
                                    FontId::proportional(size),
                                    visuals.weak_text_color(),
                                );
                            }
                            ui.output_mut(|o| {
                                o.mutable_text_under_cursor = true;
                                o.ime = Some(egui::output::IMEOutput {
                                    rect: rect.intersect(clip),
                                    cursor_rect: caret,
                                });
                            });
                            if changed || moved {
                                ui.scroll_to_rect(caret.expand(2.0), None);
                            }
                        } else if text.is_empty() {
                            ui.painter().text(
                                rect.left_top(),
                                egui::Align2::LEFT_TOP,
                                "Write here…",
                                FontId::proportional(size),
                                visuals.weak_text_color(),
                            );
                        }
                        // The content may have grown since this frame allocated its rect.
                        if changed {
                            ui.ctx().request_repaint();
                        }
                    });
            });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_layout_keeps_numbers_and_paragraph_direction() {
        let ctx = egui::Context::default();
        crate::install_ui_and_persian_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let text = "سلام (Linux ۷.۳) مقدار ۱۲٫۵\nLinux ۱۴۰۳ فارسی\n۱۲۳۴";
                let layout = Layout::new(ui, text, Direction::Auto, 650.0, 17.0);
                assert_eq!(
                    layout.rows.iter().map(|r| r.rtl).collect::<Vec<_>>(),
                    [true, false, false]
                );
                assert!(layout.rows[0].galley.text().contains("(Linux ۷.۳)"));
                assert!(layout.rows[0].galley.text().contains("۱۲٫۵"));
                assert!(layout.rows[1].galley.text().contains("Linux ۱۴۰۳"));
                assert_eq!(layout.rows[2].galley.text(), "۱۲۳۴");
                assert!(Layout::new(ui, text, Direction::Rtl, 650.0, 17.0)
                    .rows
                    .iter()
                    .all(|r| r.rtl));
                assert!(Layout::new(ui, text, Direction::Ltr, 650.0, 17.0)
                    .rows
                    .iter()
                    .all(|r| !r.rtl));
                let joined = shape("سلام");
                assert!(joined
                    .iter()
                    .any(|g| g.display.contains('\u{fefc}') && g.middle.is_some()));
                let half = shape("می‌شود");
                assert!(half
                    .iter()
                    .any(|g| &"می‌شود"[g.start..g.end] == "\u{200c}" && g.display.is_empty()));
                assert!(half[3].display.contains('\u{feb7}'));
            });
        });
    }

    #[test]
    fn random_mixed_and_wrapped_text_keeps_every_caret_reachable() {
        let ctx = egui::Context::default();
        crate::install_ui_and_persian_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let parts = [
                    "می\u{200c}رود",
                    "سلام",
                    "é",
                    "۱۲٫۵",
                    "a/b",
                    " ",
                    "\n",
                    "۴۱۲",
                    "(",
                    ")",
                    "بِ",
                    "🙂",
                    "؟",
                    "\u{2066}",
                    "\u{2069}",
                    "\t",
                ];
                let mut seed = 5_u64;
                for sample in 0..180 {
                    let mut text = String::new();
                    for _ in 0..sample % 53 {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        text.push_str(parts[((seed >> 32) as usize) % parts.len()]);
                    }
                    let width = 24.0 + (sample % 9) as f32 * 17.0;
                    let layout = Layout::new(ui, &text, Direction::Auto, width, 16.0);
                    let mut reachable = std::collections::HashSet::new();
                    for (row, line) in layout.rows.iter().enumerate() {
                        for (col, stop) in line.stops.iter().enumerate() {
                            assert!(text.is_char_boundary(stop.pos.byte));
                            assert_eq!(layout.visual(stop.pos), (row, col), "{text:?}");
                            reachable.insert(stop.pos.byte);
                            for right in [true, false] {
                                let next = layout.step((row, col), right);
                                assert!(text.is_char_boundary(layout.stop(next).pos.byte));
                            }
                        }
                    }
                    assert!(
                        boundaries(&text).all(|b| reachable.contains(&b)),
                        "{text:?}"
                    );
                }
            });
        });
    }

    #[test]
    fn widget_inserts_selects_copies_cuts_and_undoes_logical_text() {
        let ctx = egui::Context::default();
        crate::install_ui_and_persian_fonts(&ctx);
        let mut widget = Editor::default();
        let mut text = String::new();
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>, text: &mut String| {
            time += 0.1;
            ctx.run(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if time < 0.15 {
                            ui.memory_mut(|m| {
                                m.request_focus(ui.make_persistent_id("notebook-text"))
                            });
                        }
                        widget.show(ui, text, Direction::Auto, 17.0);
                    });
                },
            )
        };
        let key = |key, modifiers| Event::Key {
            key,
            modifiers,
            pressed: true,
            repeat: false,
            physical_key: None,
        };
        let no = egui::Modifiers::NONE;
        let cmd = egui::Modifiers::COMMAND;
        frame(vec![], &mut text);
        frame(
            vec![
                Event::Text("می".into()),
                key(Key::Space, egui::Modifiers::SHIFT),
                Event::Text(" ".into()),
                Event::Text("روم Linux ۱۴۰۳".into()),
            ],
            &mut text,
        );
        assert_eq!(text, "می‌روم Linux ۱۴۰۳");
        frame(vec![key(Key::Home, cmd), key(Key::Delete, no)], &mut text);
        assert_eq!(text, "ی‌روم Linux ۱۴۰۳");
        frame(vec![key(Key::Z, cmd)], &mut text);
        assert_eq!(text, "می‌روم Linux ۱۴۰۳");
        frame(vec![key(Key::End, cmd), key(Key::Backspace, no)], &mut text);
        assert_eq!(text, "می‌روم Linux ۱۴۰");
        frame(vec![key(Key::Z, cmd)], &mut text);
        let copied = frame(vec![key(Key::A, cmd), Event::Copy], &mut text);
        assert_eq!(copied.platform_output.copied_text, text);
        let cut = frame(vec![Event::Cut], &mut text);
        assert_eq!(cut.platform_output.copied_text, "می‌روم Linux ۱۴۰۳");
        assert!(text.is_empty());
        frame(vec![Event::Paste("سلام\r\nLinux ۷".into())], &mut text);
        assert_eq!(text, "سلام\nLinux ۷");
        frame(vec![key(Key::Z, cmd), key(Key::Z, cmd)], &mut text);
        assert_eq!(text, "می‌روم Linux ۱۴۰۳");
        frame(vec![key(Key::Y, cmd)], &mut text);
        assert!(text.is_empty());
    }
}

//! Locate pictures and their extracted text once per PDF page texture.
use std::{borrow::Cow, collections::BTreeMap};

use eframe::egui::{self, Pos2, Rect};

use crate::{CropBounds, RawRenderedPage, WordBox};

pub(super) struct PdfFigures {
    pub(super) texture: egui::TextureId,
    pub(super) reflowed: String,
    hide_signs: bool,
    covered_lines: Vec<usize>,
    cells: BTreeMap<usize, String>,
    mixed: BTreeMap<usize, MixedEquation>,
    pub(super) fallback: Vec<Rect>,
    pub(super) strips: Vec<(usize, Rect)>,
}

impl PdfFigures {
    pub(super) fn picture_rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.strips.iter().map(|&(_, r)| r).chain(self.mixed.values().map(|equation| equation.rect))
    }

    pub(super) fn new(
        texture: egui::TextureId,
        raw: &RawRenderedPage,
        words: &[WordBox],
        source: &str,
        math: bool,
    ) -> Self {
        let paragraphs: Vec<_> = source.split("\n\n").collect();
        let rows = crate::pdf_engine::word_rows(words);
        let mut strips = page_strips(raw, words, &rows, &paragraphs, math);
        let mut fallback = Vec::new();
        let mut mixed = BTreeMap::new();
        let mut cells = BTreeMap::new();
        if math {
            for (i, text) in paragraphs.iter().enumerate() {
                if let Some(equation) = mixed_equation(text, words, raw) {
                    // The ordinary display detector may already have found this band.
                    strips.retain(|&(_, r)| {
                        if equation.rect.intersects(r) {
                            fallback.push(r);
                            return false;
                        }
                        true
                    });
                    mixed.insert(i, equation);
                }
            }
            for (at, strip) in &mut strips {
                if let Some((first, rect)) =
                    truth_table(&rows, &paragraphs[..*at], raw.crop, *strip)
                {
                    for (i, text) in paragraphs.iter().enumerate().take(*at).skip(first) {
                        cells.insert(i, last_line(text).to_owned());
                    }
                    *at = first + usize::from(paragraphs[first].contains('\n'));
                    *strip = rect;
                }
            }
        }
        Self {
            texture,
            reflowed: crate::libre::reflow(source),
            hide_signs: math && source.split_whitespace().any(|word| word == "ª"),
            covered_lines: covered_paragraphs(&paragraphs, words, raw, &strips, math)
                .into_iter()
                .zip(paragraphs)
                .map(|(covered, text)| if covered { text.lines().count() } else { 0 })
                .collect(),
            strips,
            fallback,
            cells,
            mixed,
        }
    }
}

// Keep saved and live text intact until the formula has been matched.
pub(super) fn paragraph<'a>(
    figures: Option<&PdfFigures>,
    aligned: bool,
    index: usize,
    mut text: &'a str,
) -> (Cow<'a, str>, Option<Rect>, Cow<'a, str>) {
    let hide_signs = figures.is_some_and(|f| f.hide_signs);
    let mut image = None;
    let mut after = "";
    if let Some(f) = figures.filter(|_| aligned) {
        if let Some(cell) = f.cells.get(&index) {
            if text.trim() == cell {
                text = "";
            } else if let Some(prefix) = text
                .trim_end()
                .strip_suffix(cell)
                .and_then(|s| s.strip_suffix('\n'))
            {
                text = prefix;
            }
        } else if f
            .covered_lines
            .get(index)
            .is_some_and(|&n| n > 0 && text.lines().count() <= n)
            && (equation(text) || text.lines().all(label_line))
        {
            text = "";
        } else if let Some(eq) = f.mixed.get(&index) {
            if let Some((left, _, right)) = eq.split(text) {
                text = left.trim_end();
                after = right.trim_start();
            }
            image = Some(eq.rect);
        }
    }
    (
        display_text(text, hide_signs),
        image,
        display_text(after, hide_signs),
    )
}

// Computer Modern can extract large delimiters as standalone Latin-1 signs.
fn display_text(text: &str, hide_signs: bool) -> Cow<'_, str> {
    let sign = |word: &str| {
        word.chars()
            .all(|c| matches!(c, '©' | 'ª' | '¯' | '¡' | '¢'))
    };
    if !hide_signs || !text.split_whitespace().any(sign) {
        return text.into();
    }
    text.lines()
        .map(|line| {
            line.split_whitespace()
                .filter(|w| !sign(w))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

struct MixedEquation {
    rect: Rect,
    formula: Option<String>,
}

impl MixedEquation {
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, Rect, &'a str)> {
        let formula = self.formula.as_ref()?;
        // The translator may have joined the lines or moved the formula.
        let mut matches = text
            .match_indices(formula.split_whitespace().next()?)
            .filter_map(|(i, _)| {
                if i != 0 && !text[..i].ends_with(char::is_whitespace) {
                    return None;
                }
                let mut rest = &text[i..];
                for token in formula.split_whitespace() {
                    rest = rest.trim_start().strip_prefix(token)?;
                    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                        return None;
                    }
                }
                Some((&text[..i], self.rect, rest))
            });
        let found = matches.next()?;
        matches.next().is_none().then_some(found)
    }
}

fn formula_line(line: &str) -> bool {
    line.split_whitespace().all(|token| {
        // Some math fonts map closing braces to feminine ordinal signs.
        token
            .split(|c: char| !c.is_alphabetic() || c == 'ª')
            .all(|word| {
                word.chars().count() <= 1
                    || matches!(word, "lim" | "sin" | "cos" | "tan" | "log" | "ln")
                    || word.len() == 2
                        && (token.starts_with(|c: char| c.is_ascii_digit())
                            || line.contains(['∈', '⊆']))
            })
    })
}

fn equation(text: &str) -> bool {
    text.lines().all(formula_line)
        && (text.contains([
            '=', '∈', '⊂', '⊆', '∪', '∩', '≤', '≥', '∑', '∫', '√', '∀', '∃', '×', '⇒',
        ]) || text.matches(',').count() >= 3)
}

// Rules and radicals may extend beyond every selectable word in the row.
fn equation_rect(raw: &RawRenderedPage, mut r: Rect, padding: f32) -> Rect {
    let w = raw.width as f32;
    let h = raw.height as f32;
    let margin = 0.01;
    // Trim neighbouring rows from the padding, then follow any strokes
    // crossing the remaining edges out to the first white row.
    let mut band = FULL_PAGE;
    band.min.y = r.top();
    band.max.y = r.bottom();
    let band = clean_edges(raw, band, padding);
    r.min.y = band.top();
    r.max.y = band.bottom();
    let mut top = (r.top() * h).floor() as usize;
    let mut bottom = (r.bottom() * h).ceil() as usize;
    let limit = (h * 0.012).ceil() as usize;
    let first = top.saturating_sub(limit);
    let last = (bottom + limit).min(raw.height);
    while top > first && row_ink(raw, 0., 1., top) {
        top -= 1;
        r.min.y = top as f32 / h;
    }
    while bottom < last && row_ink(raw, 0., 1., bottom - 1) {
        bottom += 1;
        r.max.y = bottom as f32 / h;
    }
    for row in top..bottom {
        let mut pixels = raw.rgba[row * raw.width * 4..(row + 1) * raw.width * 4].chunks_exact(4);
        if let Some(first) = pixels.position(ink) {
            let last = pixels.rposition(ink).map_or(first, |i| first + 1 + i);
            r.min.x = r.min.x.min((first as f32 / w - margin).max(0.));
            r.max.x = r.max.x.max(((last + 1) as f32 / w + margin).min(1.));
        }
    }
    r
}

// Look for a run of short mathematical lines interrupting ordinary prose.
// A single inline expression or a list of numbered items is not enough.
fn mixed_equation(text: &str, words: &[WordBox], raw: &RawRenderedPage) -> Option<MixedEquation> {
    let crop = raw.crop;
    let lines: Vec<_> = text.lines().collect();
    if lines.len() < 3
        || !lines
            .iter()
            .any(|line| line.split_whitespace().filter(|w| long_word(w)).count() >= 2)
    {
        return None;
    }
    let mut groups = lines.split(|line| !formula_line(line)).filter(|group| {
        if group.len() < 2 || !group.iter().any(|line| line.trim().chars().count() <= 3) {
            return false;
        }
        let operator = group.iter().any(|line| {
            line.contains(|c| "=+−±×÷/∑∫√∞→∈∩∪⊆≤≥^_".contains(c))
                || line.contains("lim")
                || line.matches(',').count() >= 3
        });
        let operands = group
            .iter()
            .all(|line| line.trim().chars().all(|c| c.is_ascii_alphanumeric()))
            && group
                .iter()
                .any(|line| line.contains(|c: char| c.is_ascii_alphabetic()));
        operator
            || operands
                && (group.len() == 2
                    || group
                        .iter()
                        .any(|line| line.contains(|c: char| c.is_ascii_digit())))
    });
    let group = groups.next()?;
    let formula = group.join("\n");
    let (before, _) = text.split_once(&formula)?;
    if !before.is_empty() && !before.ends_with('\n') {
        return None;
    }
    let start = before.split_whitespace().map(str::len).sum::<usize>();
    let end = start + formula.split_whitespace().map(str::len).sum::<usize>();
    // One printed operand can be several boxes, e.g. a base and an exponent.
    let mut matches = matching_words(words, text, true);
    let run = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let mut band = Rect::NOTHING;
    let mut above = 0.0_f32;
    let mut below = 1.0_f32;
    let mut offset = 0;
    for word in run {
        if (start..end).contains(&offset) {
            band = band.union(word_rect(word));
        } else if offset < start {
            above = above.max(word.y1);
        } else {
            below = below.min(word.y0);
        }
        offset += word.text.len();
    }
    let separate = groups.next().is_none()
        && above + 0.003 < band.top()
        && below > band.bottom() + 0.003
        && band.left() >= crop.x0
        && band.right() <= crop.x1
        && band.top() >= crop.y0
        && band.bottom() <= crop.y1;
    // The same printed row can contain the numerator, prose and the
    // denominator in different extraction order. Include touching boxes.
    let mut prose = None;
    for _ in 0..2 {
        for w in words {
            if w.y0 < band.bottom() && w.y1 > band.top() {
                if !formula_line(&w.text) && long_word(&w.text) {
                    let center = *prose.get_or_insert((w.y0 + w.y1) * 0.5);
                    if center < w.y0 || center > w.y1 {
                        return None;
                    }
                }
                band = band.union(word_rect(w));
            }
        }
    }
    let band = band.expand2(egui::vec2(0.026, 0.003));
    let rect = crop_rect(crop, band).intersect(FULL_PAGE);
    rect.is_positive().then(|| MixedEquation {
        rect: equation_rect(raw, rect, 0.003),
        formula: (separate && prose.is_none()).then_some(formula),
    })
}

// Repeated T and F also occur in prose. Match the whole grid against the
// consecutive paragraphs immediately before this strip's following paragraph.
fn truth_table(
    rows: &[Vec<&WordBox>],
    preceding: &[&str],
    crop: CropBounds,
    strip: Rect,
) -> Option<(usize, Rect)> {
    let cell = |w: &&WordBox| matches!(w.text.as_str(), "T" | "F");
    let first = rows.iter().position(|row| {
        row.len() >= 2
            && row.iter().all(cell)
            && strip.contains(crop_point(crop, row[0].x0, row[0].y0))
    })?;
    let model = &rows[first];
    let count = rows[first..]
        .iter()
        .take_while(|row| {
            row.len() == model.len()
                && row.iter().all(cell)
                && row
                    .iter()
                    .zip(model)
                    .all(|(a, b)| (a.x0 - b.x0).abs() < 0.005)
        })
        .count();
    if count < 2 {
        return None;
    }
    let mut start = preceding.len().checked_sub(count * model.len())?;
    let body = &rows[first..first + count];
    if !body
        .iter()
        .flatten()
        .map(|w| w.text.as_str())
        .eq(preceding[start..].iter().copied())
    {
        return None;
    }
    // Rules can stop above the last row. Do not reach across a gap to another table.
    let bounds = body
        .iter()
        .map(|row| row_rect(row))
        .fold(Rect::NOTHING, Rect::union);
    let bounds = crop_rect(crop, bounds);
    let mut rect = strip;
    if bounds.bottom() > strip.bottom() + 0.04 {
        return None;
    }
    rect.max.y = strip.bottom().max((bounds.bottom() + 0.003).min(1.));
    if !rect.contains_rect(bounds) {
        return None;
    }
    // The first header may be the last line of the introductory paragraph.
    if first > 0 && start >= model.len() {
        let header = &rows[first - 1];
        let titles = &preceding[start - model.len()..start];
        let bounds = crop_rect(crop, row_rect(header));
        let symbolic = header.iter().all(|w| formula_line(&w.text))
            || header.iter().any(|w| w.text.contains('⇒'));
        let mut with_header = rect;
        with_header.min.y = rect.top().min((bounds.top() - 0.01).max(0.));
        if symbolic
            && with_header.contains_rect(bounds)
            && bounds.bottom() >= strip.top() - 0.005
            && titles.iter().all(|s| !last_line(s).is_empty())
            && titles
                .iter()
                .flat_map(|s| last_line(s).split_whitespace())
                .flat_map(str::chars)
                .eq(header.iter().flat_map(|w| w.text.chars()))
        {
            start -= model.len();
            rect = with_header;
        }
    }
    Some((start, rect))
}

fn last_line(text: &str) -> &str {
    text.lines().next_back().unwrap_or_default().trim()
}

const FULL_PAGE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));

fn word_rect(w: &WordBox) -> Rect {
    Rect::from_min_max(Pos2::new(w.x0, w.y0), Pos2::new(w.x1, w.y1))
}

fn row_rect(row: &[&WordBox]) -> Rect {
    row.iter()
        .fold(Rect::NOTHING, |rect, w| rect.union(word_rect(w)))
}

fn crop_rect(crop: CropBounds, r: Rect) -> Rect {
    Rect::from_min_max(
        crop_point(crop, r.left(), r.top()),
        crop_point(crop, r.right(), r.bottom()),
    )
}

fn long_words(row: &[&WordBox]) -> usize {
    row.iter().filter(|w| long_word(&w.text)).count()
}

fn long_word(word: &str) -> bool {
    word.chars().filter(|c| c.is_alphabetic()).nth(2).is_some()
}

fn crop_point(crop: CropBounds, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        (x - crop.x0) / (crop.x1 - crop.x0),
        (y - crop.y0) / (crop.y1 - crop.y0),
    )
}

// Poppler can reorder text or split a glyph differently in the two streams.
// Return every complete run so callers can check repetitions.
fn matching_words<'a>(
    words: &'a [WordBox],
    text: &'a str,
    split_glyphs: bool,
) -> impl Iterator<Item = &'a [WordBox]> {
    (0..words.len()).filter_map(move |start| {
        let mut rest = text.trim();
        for (i, word) in words[start..].iter().enumerate() {
            rest = rest.strip_prefix(&word.text)?;
            if rest.is_empty() {
                return Some(&words[start..=start + i]);
            }
            if !split_glyphs && !rest.starts_with(char::is_whitespace) {
                return None;
            }
            rest = rest.trim_start();
        }
        None
    })
}

fn label_line(line: &str) -> bool {
    let line = line.trim();
    let prose = "شکل جدول نمودار است را figure caption fig table listing diagram chapter section the this these is are and of with for";
    line.chars().count() <= 48
        && line.split_whitespace().count() <= 3
        && (!line.starts_with("A ") || line.chars().count() == 3)
        && !line.starts_with("An ")
        && !line.contains(['!', '?', '؟', ':', '،', '؛'])
        && line.split_whitespace().all(|token| {
            let word = token.trim_matches(|c: char| !c.is_alphabetic());
            !token.ends_with(['.', ','])
                && !prose
                    .split_whitespace()
                    .any(|w| w.eq_ignore_ascii_case(word))
        })
}

fn ink(pixel: &[u8]) -> bool {
    pixel[..3].iter().any(|c| *c < 210)
}

fn row_ink(raw: &RawRenderedPage, left: f32, right: f32, row: usize) -> bool {
    let pixel = |x: f32| (row * raw.width + (x * raw.width as f32) as usize) * 4;
    raw.rgba[pixel(left)..pixel(right)].chunks_exact(4).any(ink)
}

// A neighbouring glyph can extend past its word box. Move to the first
// blank row, but never follow a continuous stroke through a drawing.
fn clean_edges(raw: &RawRenderedPage, mut strip: Rect, padding: f32) -> Rect {
    let h = raw.height as f32;
    let rows = (strip.top() * h).floor() as usize..(strip.bottom() * h).ceil() as usize;
    let blank = move |&r: &usize| !row_ink(raw, strip.left(), strip.right(), r);
    let limit = (h * padding).ceil() as usize;
    if strip.top() > 0. {
        if let Some(r) = rows.clone().take(limit).find(blank) {
            strip.min.y = strip.top().max(r as f32 / h);
        }
    }
    if strip.bottom() < 1. {
        if let Some(r) = rows.rev().take(limit).find(blank) {
            strip.max.y = strip.bottom().min((r + 1) as f32 / h);
        }
    }
    strip
}

// Exclude rows near selectable text, including glyphs outside the boxes.
fn drawing_rows<'a>(
    raw: &'a RawRenderedPage,
    words: impl Iterator<Item = &'a WordBox> + Clone + 'a,
    strip: Rect,
) -> impl DoubleEndedIterator<Item = usize> + 'a {
    let crop = raw.crop;
    let h = raw.height as f32;
    let left = crop.x0 + strip.left() * (crop.x1 - crop.x0);
    let right = crop.x0 + strip.right() * (crop.x1 - crop.x0);
    ((strip.top() * h).ceil() as usize..(strip.bottom() * h) as usize).filter(move |&r| {
        let y = crop.y0 + r as f32 / h * (crop.y1 - crop.y0);
        !words
            .clone()
            .any(|w| w.x1 > left && w.x0 < right && y >= w.y0 - 0.003 && y <= w.y1 + 0.003)
            && row_ink(raw, strip.left(), strip.right(), r)
    })
}

fn enclosed(raw: &RawRenderedPage, strip: Rect, rows: &[usize], r: Rect) -> bool {
    let h = raw.height as f32;
    let reach = 2. * r.height() * h;
    let near = |start: f32| {
        let i = rows.partition_point(|&row| (row as f32) < start);
        rows.get(i).is_some_and(|&row| row as f32 <= start + reach)
    };
    if near(r.top() * h - reach) && near(r.bottom() * h) {
        return true;
    }
    // Closely stacked labels may leave no clear rows between them.
    // Look for vertical strokes spanning the word on both sides.
    let w = raw.width as f32;
    let top = (r.top() * h).round() as usize;
    let bottom = (r.bottom() * h).round() as usize;
    let stroke = |left: f32, right: f32| {
        top < bottom
            && (left.ceil() as usize..right as usize)
                .any(|x| (top..bottom).all(|y| ink(&raw.rgba[(y * raw.width + x) * 4..])))
    };
    stroke(
        (r.left() * w - reach).max(strip.left() * w),
        r.left() * w - 1.,
    ) && stroke(
        r.right() * w + 1.,
        (r.right() * w + reach).min(strip.right() * w),
    )
}

fn covered_paragraphs(
    paragraphs: &[&str],
    words: &[WordBox],
    raw: &RawRenderedPage,
    strips: &[(usize, Rect)],
    math: bool,
) -> Vec<bool> {
    let crop = raw.crop;
    if strips.is_empty() || words.is_empty() {
        return vec![false; paragraphs.len()];
    }
    // Only nearby drawing rows count. A distant separator is not a border.
    let drawings: Vec<_> = strips
        .iter()
        .map(|&(_, strip)| {
            (
                strip,
                drawing_rows(raw, words.iter(), strip).collect::<Vec<_>>(),
            )
        })
        .collect();
    paragraphs
        .iter()
        .enumerate()
        .map(|(i, &text)| {
            let chapter_title = i > 0
                && paragraphs[i - 1]
                    .split_whitespace()
                    .next()
                    .is_some_and(|w| w.eq_ignore_ascii_case("chapter"));
            let display = math && equation(text);
            if chapter_title || !display && !text.lines().all(label_line) {
                return false;
            }
            let number = text.trim().chars().all(|c| c.is_ascii_digit());
            let runs: Vec<_> = matching_words(words, text, false).collect();
            if runs.len()
                < paragraphs
                    .iter()
                    .filter(|p| p.trim() == text.trim())
                    .count()
            {
                return false;
            }
            drawings.iter().any(|(strip, rows)| {
                runs.iter()
                    .flat_map(|run| run.iter())
                    .flat_map(|word| word.bounds())
                    .all(|[x0, y0, x1, y1]| {
                        let r =
                            Rect::from_min_max(crop_point(crop, x0, y0), crop_point(crop, x1, y1));
                        let margin = y0 < 0.095 || y1 > 0.91;
                        r.is_positive()
                            && strip.contains_rect(r)
                            && if margin {
                                number
                            } else {
                                display || enclosed(raw, *strip, rows, r)
                            }
                    })
            })
        })
        .collect()
}

fn paragraph_index(paragraphs: &[&str], cursor: usize, words: &[&WordBox]) -> Option<usize> {
    let prefix = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    (cursor..paragraphs.len()).find(|&i| {
        paragraphs[i]
            .lines()
            .any(|l| l.trim_start().starts_with(&prefix))
    })
}

// Use Poppler's crop-box word positions and the same raster as the canvas.
// Keep the whole column, including vector strokes outside embedded bitmaps.
// The index is the paragraph following the strip.
fn page_strips(
    raw: &RawRenderedPage,
    words: &[WordBox],
    rows: &[Vec<&WordBox>],
    paragraphs: &[&str],
    math: bool,
) -> Vec<(usize, Rect)> {
    if words.is_empty() {
        return vec![(0, FULL_PAGE)];
    }
    if paragraphs.iter().all(|p| p.trim().is_empty()) {
        return vec![];
    }
    let crop = raw.crop;
    let y = |v: f32| ((v - crop.y0) / (crop.y1 - crop.y0)).clamp(0., 1.);
    let x = |v: f32| ((v - crop.x0) / (crop.x1 - crop.x0)).clamp(0., 1.);
    let columns = crate::pdf_engine::columns(rows);
    let multiple = !columns.is_empty();
    let mut layout: Vec<_> = columns
        .iter()
        .map(|c| (c.bounds, c.rows.as_slice()))
        .collect();
    if !multiple {
        layout.push(([0., 0., 1., 1.], rows));
    }
    let caption_height = layout
        .iter()
        .flat_map(|(_, rows)| *rows)
        .find(|r| r.len() > 1 && r[0].text == "Figure" && r[1].text.ends_with(':'))
        .map(|r| r[0].y1 - r[0].y0);
    let mut strips = vec![];
    let mut cursor = 0;
    let mut side = Vec::new();
    if !multiple {
        // A caption on the right may sit below a narrow drawing alongside
        // prose, or beside the foot of a wide drawing on the left.
        for caption in words.windows(2).filter(|pair| {
            pair[0].x0 > 0.5
                && matches!(pair[0].text.as_str(), "Figure" | "Fig.")
                && pair[1].text.starts_with(|c: char| c.is_ascii_digit())
        }) {
            let c = &caption[0];
            let prefix = format!("{} {}", c.text, caption[1].text);
            let Some(at) = paragraphs
                .iter()
                .rposition(|p| p.trim_start().starts_with(&prefix))
            else {
                continue;
            };
            let cut = c.x0 - 0.012;
            let prose = |row: &&Vec<&WordBox>| {
                row.iter()
                    .filter(|w| w.y1 - w.y0 > (c.y1 - c.y0) * 1.1 && w.text.len() >= 3)
                    .count()
                    >= 4
            };
            let beside = rows
                .iter()
                .filter(prose)
                .filter(|r| {
                    (c.y0 - 0.18..c.y0).contains(&r[0].y0)
                        && r.iter().filter(|w| w.x1 < cut).count() >= 4
                })
                .count()
                >= 3;
            let top = rows
                .iter()
                .filter(|r| prose(r) || r[0].y1 < 0.08)
                .filter(|r| {
                    r[0].y0 < c.y0 && (!beside || r.iter().any(|w| w.x0 < cut && w.x1 > cut))
                })
                .flat_map(|r| r.iter().map(|w| w.y1))
                .fold(0., f32::max);
            let bottom = if beside {
                c.y0
            } else {
                rows.iter()
                    .filter(prose)
                    .find(|r| r[0].y0 > c.y0 && r[0].x0 < cut)
                    .map_or(1., |r| r[0].y0)
            };
            let (left, right) = if beside { (x(cut), 1.) } else { (0., x(cut)) };
            if right <= left || bottom <= top {
                continue;
            }
            let mut rect = clean_edges(
                raw,
                Rect::from_min_max(Pos2::new(left, y(top)), Pos2::new(right, y(bottom))),
                0.012,
            );
            let h = raw.height as f32;
            let band = (rect.top() * h).ceil() as usize..(rect.bottom() * h) as usize;
            let gutter = x(cut);
            let mut other = rect;
            if beside {
                other.min.x = 0.;
                other.max.x = gutter;
            } else {
                other.min.x = gutter;
                other.max.x = 1.;
            }
            // Exclude the adjacent prose or caption, not labels in another panel.
            let text = words.iter().filter(|w| {
                if beside {
                    w.y1 - w.y0 > (c.y1 - c.y0) * 1.1
                } else {
                    w.y0 >= c.y0
                }
            });
            if drawing_rows(raw, text, other).next().is_some() {
                continue;
            }
            if band
                .clone()
                .any(|r| row_ink(raw, (gutter - 0.002).max(0.), (gutter + 0.002).min(1.), r))
            {
                continue;
            }
            let Some(last) = band.rev().find(|&r| row_ink(raw, left, right, r)) else {
                continue;
            };
            rect.max.y = rect.max.y.min((last + 1) as f32 / h + 0.008);
            if rect.height() > 0.045 && rect.width() > 0.1 {
                side.push((at, rect));
            }
        }
    }
    for ([left, top, right, bottom], lines) in layout {
        let (left, right) = (x(left), x(right));
        if right <= left {
            continue;
        }
        let mut start = y(top);
        let mut anchor = cursor;
        for line in lines.iter().map(Some).chain([None]) {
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
                let letters = long_words(line);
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
                index = paragraph_index(paragraphs, cursor, &line[..if caption { 2 } else { 3 }]);
                if let Some(i) = index {
                    cursor = i;
                }
            }
            // On a captioned diagram even the strokes can be entirely inside
            // word boxes. Only require unexplained ink for unlabelled pictures.
            let height = end - start;
            if height > 0.045 {
                let strip = clean_edges(
                    raw,
                    Rect::from_min_max(Pos2::new(left, start), Pos2::new(right, end)),
                    0.012,
                );
                let exclude = if caption && height > 0.06 {
                    &[][..]
                } else {
                    words
                };
                if drawing_rows(raw, exclude.iter(), strip).nth(4).is_some() {
                    // Place the image before extracted labels, which can
                    // occupy several paragraphs.
                    let at = if !multiple && caption {
                        anchor.min(index.unwrap_or(paragraphs.len()))
                    } else {
                        index.unwrap_or(anchor)
                    };
                    strips.push((at, strip));
                }
            }
            if let Some(i) = index {
                anchor = i + 1;
            }

            start = next;
        }
    }
    for (at, rect) in side {
        strips.retain(|&(_, strip)| !strip.intersects(rect));
        strips.push((at, rect));
    }
    if math {
        // Gaps between long lines can contain shorter sentences. Never
        // duplicate those as a figure on a mathematics page.
        strips.retain(|(_, strip)| {
            !words.iter().any(|w| {
                strip.contains(crop_point(crop, (w.x0 + w.x1) * 0.5, (w.y0 + w.y1) * 0.5))
                    && !formula_line(&w.text)
                    && long_word(&w.text)
            })
        });
        for (index, bounds) in pdf_equations(rows, paragraphs) {
            let uv = crop_rect(crop, bounds).intersect(FULL_PAGE);
            if uv.is_positive() && !strips.iter().any(|(_, strip)| strip.contains_rect(uv)) {
                strips.push((index, equation_rect(raw, uv, 0.002)));
            }
        }
    }
    strips.sort_by_key(|(index, _)| *index);
    strips
}

// Find isolated bands of mathematical text bracketed by prose. Use the
// equation's own vertical bounds, not the surrounding strip of whitespace.
fn pdf_equations(rows: &[Vec<&WordBox>], paragraphs: &[&str]) -> Vec<(usize, Rect)> {
    let prose = |row: &[&WordBox]| long_words(row) >= 4;
    let left = rows
        .iter()
        .filter(|row| prose(row))
        .map(|r| r[0].x0)
        .min_by(f32::total_cmp)
        .unwrap_or(0.0);
    let mut cursor = 0;
    let mut displays: Vec<(usize, Rect)> = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        if prose(&rows[index]) {
            if let Some(at) = paragraph_index(paragraphs, cursor, &rows[index][..2]) {
                cursor = at;
            }
            index += 1;
            continue;
        }
        let first = index;
        let mut band = row_rect(&rows[index]);
        index += 1;
        while index < rows.len() && !prose(&rows[index]) {
            let next = row_rect(&rows[index]);
            if next.top() - band.bottom() > 0.004 {
                break;
            }
            band = band.union(next);
            index += 1;
        }
        let prev = first
            .checked_sub(1)
            .map_or(0.0, |i| row_rect(&rows[i]).bottom());
        let next = rows.get(index).map_or(1.0, |r| row_rect(r).top());
        let symbols = equation(
            &rows[first..index]
                .iter()
                .flatten()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        if symbols
            && band.left() > left + 0.03
            && band.top() - prev > 0.003
            && next - band.bottom() > 0.003
        {
            let at = (cursor + 1).min(paragraphs.len());
            let rect = band.expand2(egui::vec2(0.025, 0.002));
            // Consecutive displayed lines under one paragraph share one image.
            if let Some((_, last)) = displays
                .last_mut()
                .filter(|(i, last)| *i == at && rect.top() - last.bottom() < 0.012)
            {
                *last = last.union(rect);
            } else {
                displays.push((at, rect));
            }
        }
    }
    displays
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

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
            let figures = PdfFigures::new(egui::TextureId::default(), &raw, &words, &text, math);
            let covered: Vec<_> = figures
                .covered_lines
                .iter()
                .enumerate()
                .filter_map(|(i, &lines)| (lines > 0).then_some(i))
                .collect();
            let mixed: Vec<_> = figures
                .mixed
                .iter()
                .map(|(i, eq)| (*i, eq.formula.is_some(), eq.rect.height()))
                .collect();
            println!("page {page} covered {covered:?} mixed {mixed:?}");
            let strips = figures.strips;
            let cropped = auto_crop_margins(&raw);
            let cropped_strips =
                PdfFigures::new(egui::TextureId::default(), &cropped, &words, &text, math).strips;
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

    fn pdf_strips(
        raw: &RawRenderedPage,
        words: &[WordBox],
        source: &str,
        math: bool,
    ) -> Vec<(usize, Rect)> {
        PdfFigures::new(Default::default(), raw, words, source, math).strips
    }

    pub(crate) fn boxes(lines: &[(f32, &str)]) -> Vec<WordBox> {
        let mut words = Vec::new();
        for &(y, line) in lines {
            for (i, text) in line.split_whitespace().enumerate() {
                let x = 0.2 + i as f32 * 0.05;
                words.push(WordBox {
                    text: text.into(),
                    x0: x,
                    x1: x + 0.04,
                    y0: y,
                    y1: y + 0.01,
                    continuations: vec![],
                });
            }
        }
        words
    }

    pub(crate) fn paper() -> RawRenderedPage {
        RawRenderedPage {
            width: 200,
            height: 500,
            rgba: vec![255; 400000],
            crop: Default::default(),
        }
    }

    #[test]
    fn table_can_extend_past_the_rules_only_for_matching_cells() {
        let words = boxes(&[
            (0.2, "First choice First ⇒ Second"),
            (0.23, "T F"),
            (0.26, "F T"),
        ]);
        let rows = crate::pdf_engine::word_rows(&words);
        let strip = Rect::from_min_max(Pos2::new(0., 0.21), Pos2::new(1., 0.25));
        let table = |parts: &[&str]| truth_table(&rows, parts, Default::default(), strip);
        assert!(table(&["T", "F", "T", "F"]).is_none());
        assert!(table(&["T", "F"]).is_none());
        let (at, rect) = table(&["First choice", "First ⇒ Second", "T", "F", "F", "T"]).unwrap();
        assert_eq!(at, 0);
        assert!(rect.top() < 0.2 && rect.bottom() > 0.27);
    }

    #[test]
    fn a_saved_label_cannot_absorb_a_caption_line() {
        let mut raw = paper();
        for row in 90..120 {
            raw.rgba[row * 800 + 40] = 0;
        }
        let words = boxes(&[(0.2, "Input Node"), (0.35, "Figure 2: Overview")]);
        let source = "Input Node\n\nFigure 2: Overview\n\nClick Run. Wait.";
        let figures = PdfFigures::new(Default::default(), &raw, &words, source, false);
        let saved = "گره ورودی\n۲ نمای ورودی";
        assert_eq!(paragraph(Some(&figures), true, 0, "گره ورودی").0, "");
        assert_eq!(paragraph(Some(&figures), true, 0, saved).0, saved);
    }

    #[test]
    fn nearby_box_sides_enclose_a_label_even_without_clear_rows() {
        let mut raw = paper();
        for row in 100..105 {
            for x in [34, 54] {
                raw.rgba[(row * 200 + x) * 4] = 0;
            }
        }
        let words = boxes(&[(0.2, "Input")]);
        let covered = |raw: &RawRenderedPage| {
            covered_paragraphs(&["Input"], &words, raw, &[(0, FULL_PAGE)], false)
        };
        assert_eq!(covered(&raw), [true]);
        for row in 100..105 {
            raw.rgba[(row * 200 + 54) * 4] = 255;
        }
        assert_eq!(covered(&raw), [false]);
    }

    #[test]
    fn distant_rule_does_not_enclose_an_instruction() {
        let mut raw = paper();
        raw.rgba[60 * 800..61 * 800].fill(0);
        for row in 130..295 {
            raw.rgba[row * 800 + 40] = 0;
        }
        let words = boxes(&[(0.2, "Press Enter"), (0.7, "Figure 3")]);
        let figures = PdfFigures::new(
            Default::default(),
            &raw,
            &words,
            "Press Enter\n\nFigure 3",
            false,
        );
        assert_eq!(
            paragraph(Some(&figures), true, 0, "اینتر بزنید").0,
            "اینتر بزنید"
        );
    }

    #[test]
    fn a_right_caption_keeps_both_panels_across_a_white_gutter() {
        let mut raw = paper();
        for row in 130..240 {
            for panel in [30..70, 154..180] {
                raw.rgba[row * 800 + panel.start * 4..row * 800 + panel.end * 4].fill(0);
            }
        }
        let mut words = boxes(&[(0.55, "Figure 2: Two panels")]);
        for word in &mut words {
            word.x0 += 0.45;
            word.x1 += 0.45;
        }
        let strips = pdf_strips(&raw, &words, "Figure 2: Two panels", false);
        assert_eq!(strips.len(), 1);
        assert!(strips[0].1.left() <= 0.15 && strips[0].1.right() >= 0.9);

        // A thin second panel can share all its rows with selectable text.
        let mut label = boxes(&[(0.3, "Right")]).remove(0);
        label.x0 = 0.77;
        label.x1 = 0.82;
        words.push(label);
        for row in 130..240 {
            if !(150..155).contains(&row) {
                raw.rgba[row * 800 + 154 * 4..row * 800 + 180 * 4].fill(255);
            }
        }
        let strips = pdf_strips(&raw, &words, "Figure 2: Two panels", false);
        assert_eq!(strips.len(), 1);
        assert!(strips[0].1.right() >= 0.9);
    }

    #[test]
    fn mixed_fraction_includes_overhanging_ink_but_no_neighbouring_rows() {
        let mut raw = paper();
        for row in (136..144).chain(146..155).chain(156..165).chain(167..175) {
            raw.rgba[row * 800 + 200] = 0;
        }
        let words = boxes(&[
            (0.276, "We divide these numbers"),
            (0.3, "x = 1"),
            (0.312, "y"),
            (0.34, "Here is the result"),
        ]);
        let text = "We divide these numbers\nx = 1\ny\nHere is the result";
        let eq = mixed_equation(text, &words, &raw).unwrap();
        let (_, rect, _) = eq.split("پیش x = 1 y پس").unwrap();
        assert!((144.0..=146.0).contains(&(rect.top() * 500.)));
        assert!((165.0..=167.0).contains(&(rect.bottom() * 500.)));

        // The padded edge itself can land halfway through the first pixel.
        for row in [146, 147, 163, 164] {
            raw.rgba[row * 800 + 200] = 255;
        }
        let rect = mixed_equation(text, &words, &raw).unwrap().rect;
        assert!(rect.top() * 500. <= 148. && rect.bottom() * 500. >= 163.);
    }

    #[test]
    fn only_labels_inside_the_drawing_and_page_numbers_disappear() {
        let mut raw = paper();
        for r in 130..300 {
            raw.rgba[r * 800 + 40] = 0;
        }
        let lines = [
            (0.04, "12"),
            (0.2, "Press Enter"),
            (0.31, "Shared Memory Area"),
            (0.34, "Client"),
            (0.4, "Client"),
            (0.6, "Exit"),
            (0.7, "Figure 5"),
        ];
        let source =
            "12\n\nPress Enter\n\nShared Memory Area\nClient\n\nClient\n\nExit\n\nFigure 5";
        let figures = PdfFigures::new(Default::default(), &raw, &boxes(&lines), source, false);
        assert_eq!(figures.covered_lines, [1, 0, 2, 1, 0, 0]);
    }

    #[test]
    fn strip_edges_stop_in_white_space_before_the_neighbouring_glyphs() {
        let mut raw = paper();
        for r in (102..108).chain(112..244).chain(247..255) {
            raw.rgba[r * 800 + 120] = 0;
        }
        let source = "Seven words on the line above here\n\nFigure 4";
        let words = boxes(&[
            (0.2, "Seven words on the line above here"),
            (0.5, "Figure 4"),
        ]);
        let strips = pdf_strips(&raw, &words, source, false);
        let image = strips[0].1;
        assert!((108.0..=112.0).contains(&(image.top() * 500.)));
        assert!((244.0..=247.0).contains(&(image.bottom() * 500.)));
    }

    #[test]
    fn a_side_caption_does_not_cut_off_the_drawing() {
        let mut raw = paper();
        for r in 130..300 {
            raw.rgba[r * 800 + 60] = 0;
        }
        let mut words = boxes(&[(0.55, "Figure 5")]);
        for w in &mut words {
            w.x0 += 0.5;
            w.x1 += 0.5;
        }
        words.extend(boxes(&[
            (0.045, "Running Title"),
            (0.4, "First Second Third Fourth"),
        ]));
        let strips = pdf_strips(&raw, &words, "Figure 5", false);
        assert_eq!(strips.len(), 1);
        assert!(strips[0].1.top() >= 0.055);
        assert!(
            strips[0].1.top() < 0.26 && strips[0].1.bottom() >= 0.6 && strips[0].1.right() < 0.7
        );
    }

    #[test]
    fn a_single_strip_must_contain_every_box_in_order() {
        let crop = CropBounds {
            y0: 0.1,
            y1: 0.9,
            ..Default::default()
        };
        let strip = Rect::from_min_max(Pos2::new(0.1, 0.2), Pos2::new(0.8, 0.5));
        let words = boxes(&[
            (0.24, "Outside"),
            (0.3, "Input Node A B"),
            (0.33, "Figure 2"),
            (0.37, "This short sentence runs here"),
            (0.4, "Repeat"),
            (0.495, "Clipped"),
            (0.6, "Repeat"),
        ]);
        let covered = |s: &str| {
            covered_paragraphs(
                &s.split("\n\n").collect::<Vec<_>>(),
                &words,
                &RawRenderedPage {
                    crop,
                    rgba: vec![0; 400000],
                    ..paper()
                },
                &[(0, strip)],
                false,
            )
        };
        assert_eq!(covered("Outside\n\nInput Node\n\nA B\n\nFigure 2\n\nThis short sentence runs here\n\nRepeat\n\nClipped"),
            [false, true, true, false, false, false, false]);
        for text in ["Node Input", "Outside Input", "A Missing", "A\n\nA"] {
            assert!(!covered(text).contains(&true), "{text}");
        }
    }

    #[test]
    fn page_furniture_and_short_prose_stay_visible() {
        let words = boxes(&[
            (0.08, "Network Basics"),
            (0.22, "Chapter 4"),
            (0.23, "Routing"),
            (0.26, "A short line"),
            (0.3, "Read this"),
            (0.4, "Fig. 3"),
            (0.45, "Label"),
            (0.95, "Author Name"),
        ]);
        let strip = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
        assert_eq!(
            covered_paragraphs(
                &[
                    "Network Basics",
                    "Chapter 4",
                    "Routing",
                    "A short line",
                    "Read this",
                    "Fig. 3",
                    "Label",
                    "Author Name"
                ],
                &words,
                &RawRenderedPage {
                    rgba: vec![0; 400000],
                    ..paper()
                },
                &[(0, strip)],
                false
            ),
            [false, false, false, false, false, false, true, false]
        );
    }

    #[test]
    fn pdf_preserves_ink_between_paragraphs_and_caption_in_crop_coordinates() {
        let mut raw = RawRenderedPage {
            width: 100,
            height: 200,
            rgba: vec![255; 100 * 200 * 4],
            crop: CropBounds {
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
                words.push(WordBox {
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
    fn broken_braces_belong_to_the_display_only_with_a_matching_expression() {
        for formula in ["1 , 4 , 7 , 9", "yz ∈ S"] {
            let text = format!("Write the following set\n©\nªª\n{formula}");
            let words = boxes(&[
                (0.2, "Write the following set"),
                (0.3, "©"),
                (0.3, "ªª"),
                (0.3, formula),
            ]);
            let eq = mixed_equation(&text, &words, &paper()).unwrap();
            let (before, _, after) = eq.split(&text).unwrap();
            assert_eq!((before, after), ("Write the following set\n", ""));
            let source = format!("{text}\n\nª");
            let figures = PdfFigures::new(Default::default(), &paper(), &words, &source, true);
            let translated = format!("پیش © © ªª {formula} ª پس");
            let (left, picture, right) = paragraph(Some(&figures), true, 0, &translated);
            assert_eq!(left, "پیش");
            assert_eq!(picture, Some(eq.rect));
            assert_eq!(right, "پس");
        }
    }

    #[test]
    fn a_display_with_functions_is_not_prose() {
        let source = "Some words before the first display here\n\nsin x = cos y + tan z\n\nSome words after the first display here";
        let mut words = boxes(&[
            (0.2, "Some words before the first display here"),
            (0.3, "sin x = cos y + tan z"),
            (0.4, "Some words after the first display here"),
        ]);
        for w in &mut words {
            if w.y0 == 0.3 {
                w.x0 += 0.1;
                w.x1 += 0.1;
            }
        }
        let figures = PdfFigures::new(Default::default(), &paper(), &words, source, true);
        assert_eq!(figures.covered_lines, [0, 1, 0]);
    }

    #[test]
    fn a_stacked_rule_can_extend_past_both_operands() {
        let mut raw = paper();
        for x in 86..114 {
            raw.rgba[(155 * 200 + x) * 4] = 0;
        }
        for row in (140..149).chain(162..170) {
            raw.rgba[(row * 200 + 100) * 4] = 0;
        }
        let mut words = boxes(&[
            (0.286, "We divide these two numbers here"),
            (0.3, "x = 1"),
            (0.312, "y"),
            (0.326, "More words after the display"),
        ]);
        for w in &mut words {
            if (0.3..0.32).contains(&w.y0) {
                w.x0 = 0.49;
                w.x1 = 0.51;
            }
        }
        let text =
            "We divide these two numbers here\nx = 1\ny\nMore words after the display\n\nNext.";
        let figures = PdfFigures::new(Default::default(), &raw, &words, text, true);
        let (_, r, _) = figures.mixed[&0].split(text).unwrap();
        assert!(r.left() <= 0.43 && r.right() >= 0.57);
        assert!(r.top() >= 149. / 500. && r.bottom() <= 162. / 500.);
        assert_eq!(
            figures.fallback.len(),
            1,
            "keep the ordinary display for a merged translation"
        );
    }

    #[test]
    fn math_gaps_with_running_prose_are_not_figures() {
        let mut raw = paper();
        for y in 135..155 {
            raw.rgba[y * 800 + 60] = 0;
        }
        let words = boxes(&[
            (0.2, "This sentence has many ordinary words before it"),
            (0.3, "Another ordinary sentence ends here."),
            (0.4, "Some more words appear in the following sentence"),
        ]);
        assert!(pdf_strips(&raw, &words, "Several sentences.", true).is_empty());
    }

    #[test]
    fn crowded_math_needs_a_picture_only_in_math_books() {
        let raw = RawRenderedPage {
            width: 100,
            height: 200,
            rgba: vec![255; 80000],
            crop: Default::default(),
        };
        let source = "Consider this simple ratio of two numbers\nx + 1\ny\n2\nwhich gives us the answer we need.";
        let words = boxes(&[
            (0.2, "Consider this simple ratio of two numbers"),
            (0.23, "x + 1"),
            (0.242, "y"),
            (0.254, "2"),
            (0.28, "which gives us the answer we need."),
        ]);
        let figures =
            |math| PdfFigures::new(egui::TextureId::default(), &raw, &words, source, math);
        let plain = figures(false);
        assert!(plain.strips.is_empty() && plain.mixed.is_empty());
        let math = figures(true);
        assert_eq!(math.mixed.len() + math.strips.len(), 1);
        let eq = &math.mixed[&0];
        let (before, image, after) = eq.split("پیش x + 1 y 2 پس").unwrap();
        assert_eq!((before, after), ("پیش ", " پس"));
        assert!(image.top() > 0.21 && image.bottom() < 0.28);
        assert!(eq.split(source).is_some());
        assert!(eq.split("پیش x + 1 y 23 پس").is_none());
        assert!(eq.split("x + 1 y 2 and x + 1 y 2").is_none());
        assert_eq!(eq.rect, image);
    }

    #[test]
    fn overlapping_prose_keeps_its_translation_and_only_the_touched_rows() {
        let source = "Here we solve for x2 =\nlim\nn → ∞\ny\nwith the given values.";
        let words = boxes(&[
            (0.2, "Here we solve for x 2 ="),
            (0.205, "lim"),
            (0.213, "n → ∞"),
            (0.22, "y"),
            (0.25, "with the given values."),
        ]);
        let eq = mixed_equation(source, &words, &paper()).unwrap();
        assert!(eq.split(source).is_none());
        assert!(eq.rect.top() < 0.2 && eq.rect.bottom() < 0.25);
        assert!(mixed_equation(source, &words[1..], &paper()).is_none());
        for text in [
            "Just ordinary words\nx = y\nfollowed by prose.",
            "This numbered list\n1.\n2.\n3.",
            "Try these exercises\n1. x = 2\n2. y = 3",
            "Braces above ordinary prose\n©\nª\n©\nª\nwith more prose.",
        ] {
            assert!(mixed_equation(text, &boxes(&[(0.3, text)]), &paper()).is_none());
        }
    }

    #[test]
    fn a_split_exponent_beside_the_denominator_keeps_the_translation() {
        let text = "Compute this result\np\nb + 3cd\nfor the following value of x2\n.\n2a";
        let words = boxes(&[
            (0.2, "Compute this result"),
            (0.23, "p"),
            (0.24, "b + 3cd"),
            (0.245, "for the following value of x 2"),
            (0.25, "."),
            (0.26, "2a"),
        ]);
        let eq = mixed_equation(text, &words, &paper()).unwrap();
        assert!(eq.formula.is_none());
    }

    #[test]
    fn selectable_equations_need_no_unexplained_ink() {
        let mut raw = RawRenderedPage {
            width: 10,
            height: 200,
            rgba: vec![255; 8000],
            crop: Default::default(),
        };
        let words = vec![WordBox {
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
        assert_eq!(
            covered_paragraphs(&["x∈A"], &words, &raw, &strips, true),
            [true]
        );
    }

    #[test]
    fn scan_keeps_the_complete_raster_after_ocr() {
        let raw = RawRenderedPage {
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
}

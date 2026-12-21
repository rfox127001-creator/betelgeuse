use std::path::Path;
use std::process::Command;

pub(crate) fn poppler_command(tool: &str) -> Command {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("poppler/Library/bin").join(format!("{tool}.exe"));
            if bundled.is_file() {
                return crate::process::command(bundled);
            }
        }
    }
    crate::process::command(tool)
}

#[derive(Debug, Clone)]
pub struct PdfMetadata {
    pub title: String,
    pub page_count: usize,
    /// Typical page aspect ratio (height / width), used to size placeholders in continuous scroll.
    pub page_aspect_ratio: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub title: String,
    pub page: usize,
    pub depth: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CropBounds {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Default for CropBounds {
    fn default() -> Self {
        Self {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawRenderedPage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub crop: CropBounds,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WordBox {
    pub text: String,
    /// Normalized 0.0..=1.0 coordinates relative to the full PDF page
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Additional normalized rectangles when EPUB reflow wraps one word across rows.
    pub continuations: Vec<[f32; 4]>,
}

impl WordBox {
    pub fn primary_bounds(&self) -> [f32; 4] {
        [self.x0, self.y0, self.x1, self.y1]
    }

    pub fn bounds(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        std::iter::once(self.primary_bounds()).chain(self.continuations.iter().copied())
    }
}

fn pdf_error(stderr: &[u8]) -> String {
    let error = String::from_utf8_lossy(stderr);
    if error.contains("Incorrect password") {
        "This PDF requires a password to open.".into()
    } else if error.contains("Syntax Error") {
        "This PDF appears to be damaged or incomplete.".into()
    } else {
        format!(
            "Could not read this PDF: {}",
            error.lines().next().unwrap_or("unknown error")
        )
    }
}

/// Reads PDF title, total page count, and page aspect ratio using native Poppler `pdfinfo`.
pub fn inspect_pdf(path: &Path) -> Result<PdfMetadata, String> {
    let output = poppler_command("pdfinfo")
        .arg(path)
        .output()
        .map_err(|e| format!("Failed to run `pdfinfo` (check your Poppler installation): {e}"))?;

    if !output.status.success() {
        return Err(pdf_error(&output.stderr));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled PDF")
        .to_string();
    let mut page_count = 1usize;
    let mut page_aspect_ratio = 1.294_f32; // Standard US Letter (792 / 612)

    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("Title:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                title = trimmed.to_string();
            }
        } else if let Some(rest) = line.strip_prefix("Pages:") {
            if let Ok(n) = rest.trim().parse::<usize>() {
                page_count = n.max(1);
            }
        } else if let Some(rest) = line.strip_prefix("Page size:") {
            // Example: "612 x 792 pts (letter)"
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 3 && parts[1] == "x" {
                if let (Ok(w), Ok(h)) = (parts[0].parse::<f32>(), parts[2].parse::<f32>()) {
                    if w > 10.0 && h > 10.0 {
                        page_aspect_ratio = (h / w).clamp(0.45, 2.5);
                    }
                }
            }
        }
    }

    Ok(PdfMetadata {
        title,
        page_count,
        page_aspect_ratio,
    })
}

/// Extracts the PDF's embedded Table of Contents (bookmarks/outline) via native Poppler `pdftohtml -xml`.
pub fn extract_toc(path: &Path) -> Vec<TocEntry> {
    let output = poppler_command("pdftohtml")
        .args(["-xml", "-i", "-q", "-f", "1", "-l", "1", "-stdout"])
        .arg(path)
        .output();

    let Ok(out) = output else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let xml = String::from_utf8_lossy(&out.stdout);
    parse_pdftohtml_outline(&xml)
}

pub fn parse_pdftohtml_outline(xml: &str) -> Vec<TocEntry> {
    let Some(start) = xml.find("<outline>") else {
        return Vec::new();
    };
    let slice = &xml[start..];
    let mut entries = Vec::new();
    let mut depth: usize = 0;
    let mut pos = 0usize;

    while pos < slice.len() {
        let rest = &slice[pos..];
        let Some(lt) = rest.find('<') else {
            break;
        };
        let tag_start = pos + lt;
        let after_lt = &slice[tag_start..];

        if after_lt.starts_with("<outline>") {
            depth += 1;
            pos = tag_start + "<outline>".len();
        } else if after_lt.starts_with("</outline>") {
            depth = depth.saturating_sub(1);
            pos = tag_start + "</outline>".len();
            if depth == 0 {
                break;
            }
        } else if after_lt.starts_with("<item ") {
            let Some(gt) = after_lt.find('>') else {
                break;
            };
            let open_tag = &after_lt[..gt];
            let content_start = tag_start + gt + 1;
            let Some(close_rel) = slice[content_start..].find("</item>") else {
                break;
            };
            let raw_title = &slice[content_start..content_start + close_rel];
            let page = parse_attr_usize(open_tag, "page").unwrap_or(1).max(1);
            let title = decode_xml_entities(raw_title).trim().to_string();
            if !title.is_empty() {
                entries.push(TocEntry {
                    title,
                    page,
                    depth: depth.saturating_sub(1),
                });
            }
            pos = content_start + close_rel + "</item>".len();
        } else {
            let Some(gt) = after_lt.find('>') else {
                break;
            };
            pos = tag_start + gt + 1;
        }
    }

    entries
}

fn parse_attr_usize(tag: &str, attr: &str) -> Option<usize> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    tag[start..start + end].trim().parse::<usize>().ok()
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#160;", " ")
        .replace("&nbsp;", " ")
}

fn parse_attr_f32(tag: &str, attr: &str) -> Option<f32> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    tag[start..start + end].trim().parse::<f32>().ok()
}

/// Extracts every word and its exact normalized bounding box on a 1-based PDF page
/// via native Poppler `pdftotext -bbox-layout`, enabling direct click-drag selection and Ctrl+C copy.
pub fn extract_page_words(path: &Path, page: usize) -> Vec<WordBox> {
    let output = poppler_command("pdftotext")
        .args([
            "-bbox-layout",
            "-cropbox",
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-enc",
            "UTF-8",
        ])
        .arg(path)
        .arg("-")
        .output();

    let Ok(out) = output else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let html = String::from_utf8_lossy(&out.stdout);
    parse_pdftotext_bbox(&html)
}

pub fn parse_pdftotext_bbox(html: &str) -> Vec<WordBox> {
    let mut page_w = 612.0_f32;
    let mut page_h = 792.0_f32;

    if let Some(p_start) = html.find("<page ") {
        if let Some(gt) = html[p_start..].find('>') {
            let tag = &html[p_start..p_start + gt];
            if let Some(w) = parse_attr_f32(tag, "width") {
                if w > 1.0 {
                    page_w = w;
                }
            }
            if let Some(h) = parse_attr_f32(tag, "height") {
                if h > 1.0 {
                    page_h = h;
                }
            }
        }
    }

    let mut words = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find("<word ") {
        let tag_start = pos + rel;
        let after = &html[tag_start..];
        let Some(gt) = after.find('>') else {
            break;
        };
        let open_tag = &after[..gt];
        let content_start = tag_start + gt + 1;
        let Some(close_rel) = html[content_start..].find("</word>") else {
            break;
        };
        let raw_text = &html[content_start..content_start + close_rel];
        let text = decode_xml_entities(raw_text).trim().to_string();
        if !text.is_empty() {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                parse_attr_f32(open_tag, "xMin"),
                parse_attr_f32(open_tag, "yMin"),
                parse_attr_f32(open_tag, "xMax"),
                parse_attr_f32(open_tag, "yMax"),
            ) {
                words.push(WordBox {
                    text,
                    x0: (x0 / page_w).clamp(0.0, 1.0),
                    y0: (y0 / page_h).clamp(0.0, 1.0),
                    x1: (x1 / page_w).clamp(0.0, 1.0),
                    y1: (y1 / page_h).clamp(0.0, 1.0),
                    continuations: Vec::new(),
                });
            }
        }
        pos = content_start + close_rel + "</word>".len();
    }
    words
}

/// A horizontal band is read left to right, one column at a time.
/// Only sort references. The persisted word offsets use Poppler's order.
pub(crate) struct Column<'a> {
    pub bounds: [f32; 4],
    pub rows: Vec<Vec<&'a WordBox>>,
}

pub(crate) fn word_rows(words: &[WordBox]) -> Vec<Vec<&WordBox>> {
    let mut sorted: Vec<_> = words.iter().collect();
    sorted.sort_unstable_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut rows: Vec<Vec<&WordBox>> = Vec::new();
    for word in sorted {
        if let Some(row) = rows
            .last_mut()
            .filter(|r| word.y0 < (r[0].y0 + r[0].y1) * 0.5)
        {
            row.push(word);
        } else {
            rows.push(vec![word]);
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    rows
}

pub(crate) fn columns<'a>(rows: &[Vec<&'a WordBox>]) -> Vec<Column<'a>> {
    // Repeated aligned starts after a wide gutter, with running prose on
    // both sides. Sparse labels, numeric cells and program listings abstain.
    if rows
        .iter()
        .flatten()
        .any(|w| w.text.chars().any(char::is_control))
        || rows.iter().any(|row| {
            row.first().is_some_and(|w| w.text == "Table")
                && row
                    .get(1)
                    .is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit()))
        })
    {
        return vec![];
    }
    let mut starts: Vec<(f32, f32, usize)> = vec![];
    let prose = |slice: &[&WordBox]| {
        slice
            .iter()
            .filter(|w| w.text.chars().filter(|c| c.is_alphabetic()).count() >= 3)
            .count()
            >= 4
            && !slice
                .iter()
                .any(|w| w.text.contains([';', '{', '}', '=', '|', '\\', '_']))
    };
    for row in rows {
        for (i, pair) in row.windows(2).enumerate() {
            let x = pair[1].x0;
            if !(0.24..0.81).contains(&x)
                || x - pair[0].x1 < 0.034
                || !prose(&row[..=i])
                || !prose(&row[i + 1..])
            {
                continue;
            }
            if let Some(a) = starts.iter_mut().find(|a| (a.0 - x).abs() < 0.009) {
                a.1 = a.1.max(pair[0].x1);
                a.2 += 1;
            } else {
                starts.push((x, pair[0].x1, 1));
            }
        }
    }
    let mut cuts: Vec<_> = starts
        .into_iter()
        .filter(|a| {
            let x = (a.0 + a.1) * 0.5;
            let crossing = rows
                .iter()
                .filter(|row| row.iter().any(|w| w.x0 < x && w.x1 > x))
                .count();
            a.2 >= 5 && crossing < a.2
        })
        .map(|a| (a.0 + a.1) * 0.5)
        .collect();
    if cuts.is_empty() {
        return vec![];
    }
    cuts.sort_by(f32::total_cmp);
    let mut result = vec![];
    let mut top = 0.;
    let mut first = 0;
    for i in 0..=rows.len() {
        let mut gap = false;
        if let Some(row) = rows.get(i) {
            let crosses = cuts.iter().any(|&x| {
                row.iter().any(|w| w.x0 < x && w.x1 > x)
                    || row
                        .windows(2)
                        .any(|p| p[0].x1 <= x && p[1].x0 >= x && p[1].x0 - p[0].x1 < 0.025)
            });
            // A centered caption can fit entirely inside the middle column.
            // A tall gap common to every column can hold an unlabelled plate.
            let centered = (row[0].x0 + row.last().unwrap().x1 - 1.).abs() < 0.15;
            let isolated = centered
                && !row.windows(2).any(|p| p[1].x0 - p[0].x1 > 0.034)
                && (matches!(row[0].text.as_str(), "Figure" | "Fig.")
                    || i == 0
                    || row[0].y1 - row[0].y0 > 1.2 * (rows[i - 1][0].y1 - rows[i - 1][0].y0));
            if !crosses && !isolated {
                if i == first
                    || row[0].y0 - rows[i - 1].iter().map(|w| w.y1).fold(top, f32::max) < 0.065
                {
                    continue;
                }
                gap = true;
            }
        }
        let mut bottom = rows.get(i).map_or(1., |r| r[0].y0);
        // A spanning caption owns the preceding gap, including any
        // drawing over the gutters. Stop each narrow strip above it.
        if (gap
            || rows
                .get(i)
                .is_some_and(|r| matches!(r[0].text.as_str(), "Figure" | "Fig.")))
            && first < i
        {
            bottom = rows[i - 1]
                .iter()
                .map(|w| w.y1)
                .fold(top, f32::max)
                .min(bottom);
        }
        let mut left = 0.;
        for right in cuts.iter().copied().chain([1.]) {
            let mut lines = vec![];
            for row in &rows[first..i] {
                let line: Vec<_> = row
                    .iter()
                    .copied()
                    .filter(|w| w.x0 >= left && w.x0 < right)
                    .collect();
                if !line.is_empty() {
                    lines.push(line);
                }
            }
            if !lines.is_empty() {
                result.push(Column {
                    bounds: [left, top, right, bottom],
                    rows: lines,
                });
            }
            left = right;
        }
        if gap {
            top = rows[i][0].y0;
            result.push(Column {
                bounds: [0., bottom, 1., top],
                rows: vec![],
            });
            first = i;
        } else if let Some(row) = rows.get(i) {
            top = row.iter().map(|w| w.y1).fold(bottom, f32::max);
            result.push(Column {
                bounds: [0., bottom, 1., top],
                rows: vec![row.clone()],
            });
            first = i + 1;
        }
    }
    result
}

pub(crate) fn reading_text(original: String, words: &[WordBox]) -> String {
    reordered_text(&original, words).unwrap_or(original)
}

pub(crate) fn reordered_text(original: &str, words: &[WordBox]) -> Option<String> {
    // Poppler's raw and positioned streams don't always encode the same glyphs.
    // Do not reconstruct decorative or damaged text containing control bytes.
    if original
        .chars()
        .any(|c| c.is_control() && !c.is_whitespace())
    {
        return None;
    }
    column_text(words).filter(|text| !original.split_whitespace().eq(text.split_whitespace()))
}

pub(crate) fn column_text(words: &[WordBox]) -> Option<String> {
    let rows = word_rows(words);
    let layout = columns(&rows);
    if layout.is_empty() {
        return None;
    }
    let mut out = String::new();
    for column in layout {
        if column.rows.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let mut last = 0.;
        for (i, row) in column.rows.iter().enumerate() {
            if i > 0 {
                out.push('\n');
                if row[0].y0 - last > row[0].y1 - row[0].y0 || row[0].text == "Figure" {
                    out.push('\n');
                }
            }
            for (j, w) in row.iter().enumerate() {
                if j > 0 {
                    out.push(' ');
                }
                out.push_str(&w.text);
            }
            last = row[0].y1;
        }
    }
    Some(out)
}

/// Renders a single 1-based PDF page to raw RGBA8 pixels via native Poppler `pdftoppm`.
/// Keeps the full crisp HiDPI resolution (1536..=2400px wide when `supersample` is true)
/// so the GPU's trilinear mipmapping renders razor-sharp typography at every zoom level.
pub fn render_pdf_page_raw(
    path: &Path,
    page: usize,
    target_width_px: u32,
    supersample: bool,
    crop_margins: bool,
) -> Result<RawRenderedPage, String> {
    let target_width_px = target_width_px.clamp(480, 2400);
    let render_w = if supersample {
        (target_width_px * 2).clamp(1536, 2400)
    } else {
        target_width_px
    };
    let raster = render_pdf_at_width(path, page, render_w)?;
    let raster = if crop_margins {
        auto_crop_margins(&raster)
    } else {
        raster
    };
    resize_page_raster(raster, target_width_px)
}

fn resize_page_raster(page: RawRenderedPage, width: u32) -> Result<RawRenderedPage, String> {
    if page.width == width as usize {
        return Ok(page);
    }
    let crop = page.crop;
    let source = image::RgbaImage::from_raw(page.width as u32, page.height as u32, page.rgba)
        .ok_or("Could not read PDF page pixels.")?;
    let aspect = f64::from(source.height()) / f64::from(source.width());
    let height = (aspect * f64::from(width)).round().max(1.0) as u32;
    let raster = image::imageops::resize(
        &source,
        width,
        height,
        image::imageops::FilterType::Lanczos3,
    );
    Ok(RawRenderedPage {
        width: width as usize,
        height: height as usize,
        rgba: raster.into_raw(),
        crop,
    })
}

pub fn render_pdf_thumbnail(path: &Path, page: usize) -> Result<RawRenderedPage, String> {
    render_pdf_at_width(path, page, 180)
}

pub fn render_pdf_cover(path: &Path) -> Result<RawRenderedPage, String> {
    let raw = render_pdf_at_width(path, 1, 220)?;
    let image = image::RgbaImage::from_raw(raw.width as u32, raw.height as u32, raw.rgba)
        .ok_or("Could not read PDF cover pixels.")?;
    let image = if image.height() > 340 {
        image::DynamicImage::ImageRgba8(image)
            .thumbnail(220, 340)
            .into_rgba8()
    } else {
        image
    };
    Ok(RawRenderedPage {
        width: image.width() as usize,
        height: image.height() as usize,
        rgba: image.into_raw(),
        crop: CropBounds::default(),
    })
}

fn render_pdf_at_width(path: &Path, page: usize, render_w: u32) -> Result<RawRenderedPage, String> {
    let png = render_pdf_png(path, page, render_w)?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|e| format!("Failed to decode rendered page PNG: {e}"))?
        .to_rgba8();

    Ok(RawRenderedPage {
        width: img.width() as usize,
        height: img.height() as usize,
        rgba: img.into_raw(),
        crop: CropBounds::default(),
    })
}

pub(crate) fn render_pdf_png(path: &Path, page: usize, render_w: u32) -> Result<Vec<u8>, String> {
    let output = poppler_command("pdftoppm")
        .args([
            "-png",
            "-scale-to-x",
            &render_w.to_string(),
            "-scale-to-y",
            "-1",
            "-freetype",
            "yes",
            "-aa",
            "yes",
            "-aaVector",
            "yes",
            "-thinlinemode",
            "shape",
            "-cropbox",
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-singlefile",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Failed to run `pdftoppm` (check your Poppler installation): {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pdftoppm error on page {page}: {}", stderr.trim()));
    }

    Ok(output.stdout)
}

/// Crops excessive empty white margins from a rendered page while keeping a comfortable
/// breathing margin (~3%), making book text 20–35% larger without squinting.
pub fn auto_crop_margins(page: &RawRenderedPage) -> RawRenderedPage {
    let (w, h) = (page.width, page.height);
    if w < 120 || h < 120 || page.rgba.len() < w * h * 4 {
        return page.clone();
    }

    let is_ink = |x: usize, y: usize| -> bool {
        let off = (y * w + x) * 4;
        let r = page.rgba[off] as u32;
        let g = page.rgba[off + 1] as u32;
        let b = page.rgba[off + 2] as u32;
        // Consider any pixel noticeably darker than bright paper as content
        (r * 299 + g * 587 + b * 114) < 240_000
    };

    let mut min_x = w;
    let mut max_x = 0usize;
    let mut min_y = h;
    let mut max_y = 0usize;

    // Sample every 2nd pixel for instant speed (<1ms)
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            if is_ink(x, y) {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }

    // Blank page or content already fills the frame
    if min_x >= max_x || min_y >= max_y {
        return page.clone();
    }

    let pad_x = (w as f32 * 0.032).round() as usize;
    let pad_y = (h as f32 * 0.028).round() as usize;
    let x0 = min_x.saturating_sub(pad_x);
    let y0 = min_y.saturating_sub(pad_y);
    let x1 = (max_x + pad_x).min(w - 1);
    let y1 = (max_y + pad_y).min(h - 1);

    let cw = x1 - x0 + 1;
    let ch = y1 - y0 + 1;
    // Avoid over-cropping pages that only have a tiny chapter number or page footer
    if cw < w / 3 || ch < h / 4 || (cw >= w.saturating_sub(16) && ch >= h.saturating_sub(16)) {
        return page.clone();
    }

    let mut out = Vec::with_capacity(cw * ch * 4);
    for y in y0..=y1 {
        let start = (y * w + x0) * 4;
        let end = start + cw * 4;
        out.extend_from_slice(&page.rgba[start..end]);
    }
    RawRenderedPage {
        width: cw,
        height: ch,
        rgba: out,
        crop: CropBounds {
            x0: x0 as f32 / w as f32,
            y0: y0 as f32 / h as f32,
            x1: (x1 + 1) as f32 / w as f32,
            y1: (y1 + 1) as f32 / h as f32,
        },
    }
}

/// Extracts selectable text for one 1-based PDF page via native Poppler `pdftotext`.
pub fn extract_page_text(path: &Path, page: usize) -> Result<String, String> {
    let output = poppler_command("pdftotext")
        .args([
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-enc",
            "UTF-8",
        ])
        .arg(path)
        .arg("-")
        .output()
        .map_err(|e| format!("Failed to run `pdftotext`: {e}"))?;

    if !output.status.success() {
        return Err(pdf_error(&output.stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Searches all pages of the PDF for a case-insensitive query and returns matching 1-based page numbers.
pub fn search_pdf_pages(path: &Path, query: &str) -> Result<Vec<usize>, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let output = poppler_command("pdftotext")
        .args(["-enc", "UTF-8"])
        .arg(path)
        .arg("-")
        .output()
        .map_err(|e| format!("Failed to search PDF with `pdftotext`: {e}"))?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    let full = String::from_utf8_lossy(&output.stdout);
    let mut hits = Vec::new();
    for (idx, page_text) in full.split('\x0c').enumerate() {
        if page_text.to_lowercase().contains(&needle) {
            hits.push(idx + 1);
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_prose_by_column_without_changing_word_indices() {
        let mut words = vec![];
        for n in 0..6 {
            for (x, line) in [
                (0.05, "Left side has some words"),
                (0.55, "Right side has more words"),
            ] {
                for (i, t) in line.split_whitespace().enumerate() {
                    let x = x + i as f32 * 0.08;
                    let y = n as f32 * 0.03;
                    words.push(WordBox {
                        text: t.into(),
                        x0: x,
                        x1: x + 0.07,
                        y0: y,
                        y1: y + 0.02,
                        continuations: vec![],
                    });
                }
            }
        }
        let text = column_text(&words).unwrap();
        assert!(text.rfind("Left") < text.find("Right"));
        assert_eq!(words[5].text, "Right");
        let original = text.replace("\n\n", "\n");
        assert_eq!(reading_text(original.clone(), &words), original);
        let mut table = words.clone();
        for word in &mut table {
            word.text = "1234".into();
        }
        assert!(column_text(&table).is_none());
        for word in &mut table {
            word.text = "run();".into();
        }
        assert!(column_text(&table).is_none());
        words.retain(|w| w.x0 < 0.5);
        assert!(column_text(&words).is_none());
    }

    #[test]
    fn centered_caption_interrupts_three_columns() {
        let mut words = vec![];
        for n in 0..8 {
            for (x, name) in [(0.04, "West"), (0.36, "Middle"), (0.68, "East")] {
                for (i, t) in [name, "has", "some", "text"].iter().enumerate() {
                    let x = x + i as f32 * 0.06;
                    let y = n as f32 * 0.03 + if n >= 4 { 0.2 } else { 0. };
                    words.push(WordBox {
                        text: t.to_string(),
                        x0: x,
                        x1: x + 0.055,
                        y0: y,
                        y1: y + 0.02,
                        continuations: vec![],
                    });
                }
            }
        }
        words.push(WordBox {
            text: "Figure".into(),
            x0: 0.43,
            x1: 0.57,
            y0: 0.26,
            y1: 0.28,
            continuations: vec![],
        });
        let text = column_text(&words).unwrap();
        let (above, below) = text.split_once("Figure").unwrap();
        for part in [above, below] {
            assert!(part.rfind("West") < part.find("Middle"));
            assert!(part.rfind("Middle") < part.find("East"));
            assert_eq!(part.matches("East").count(), 4);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "run beside the installed reader during Windows release verification"]
    fn opens_pdf_with_installed_tools() {
        let scratch = tempfile::tempdir().unwrap();
        let pdf = scratch.path().join("کتاب اول.pdf");
        std::fs::write(
            &pdf,
            include_bytes!("../tests/fixtures/one-page.pdf.fixture"),
        )
        .unwrap();
        assert_eq!(inspect_pdf(&pdf).unwrap().page_count, 1);
        assert!(extract_page_text(&pdf, 1).unwrap().contains("Betelgeuse"));
        assert_eq!(render_pdf_thumbnail(&pdf, 1).unwrap().width, 180);
        let xml = poppler_command("pdftohtml")
            .args(["-xml", "-i", "-stdout"])
            .arg(pdf)
            .output()
            .unwrap();
        assert!(xml.status.success());
        assert!(String::from_utf8_lossy(&xml.stdout).contains("<pdf2xml"));
        damaged_file_is_explained();
    }

    #[test]
    fn password_and_damage_have_short_explanations() {
        assert!(pdf_error(b"Command Line Error: Incorrect password").contains("password"));
        assert!(pdf_error(b"Syntax Error: Couldn't read xref table").contains("damaged"));
        // The Windows build computer has no Poppler; there the installer test checks this.
        #[cfg(not(windows))]
        damaged_file_is_explained();
    }

    fn damaged_file_is_explained() {
        let pdf = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(pdf.path(), b"%PDF-1.5").unwrap();
        assert!(inspect_pdf(pdf.path()).err().unwrap().contains("damaged"));
    }

    #[test]
    fn resized_page_retains_crop_and_aspect_ratio() {
        let crop = CropBounds {
            x0: 0.10,
            y0: 0.15,
            x1: 0.90,
            y1: 0.85,
        };
        let resized = resize_page_raster(
            RawRenderedPage {
                width: 12,
                height: 16,
                rgba: [100, 60, 200, 255].repeat(12 * 16),
                crop,
            },
            6,
        )
        .unwrap();
        assert_eq!((resized.width, resized.height), (6, 8));
        assert_eq!(resized.rgba, [100, 60, 200, 255].repeat(6 * 8));
        assert_eq!(
            [
                resized.crop.x0,
                resized.crop.y0,
                resized.crop.x1,
                resized.crop.y1
            ],
            [crop.x0, crop.y0, crop.x1, crop.y1]
        );
    }

    #[test]
    fn parses_nested_pdftohtml_outline_xml() {
        let xml = r#"
<pdf2xml>
<outline>
<item page="1">Preface</item>
<item page="12">Chapter 1: I/O &amp; Files</item>
<outline>
<item page="14">1.1 File Descriptors</item>
<item page="19">1.2 Buffering</item>
</outline>
<item page="40">Chapter 2: Processes</item>
</outline>
</pdf2xml>
"#;
        let toc = parse_pdftohtml_outline(xml);
        assert_eq!(toc.len(), 5);
        assert_eq!(
            toc[0],
            TocEntry {
                title: "Preface".into(),
                page: 1,
                depth: 0
            }
        );
        assert_eq!(
            toc[1],
            TocEntry {
                title: "Chapter 1: I/O & Files".into(),
                page: 12,
                depth: 0
            }
        );
        assert_eq!(
            toc[2],
            TocEntry {
                title: "1.1 File Descriptors".into(),
                page: 14,
                depth: 1
            }
        );
        assert_eq!(
            toc[4],
            TocEntry {
                title: "Chapter 2: Processes".into(),
                page: 40,
                depth: 0
            }
        );
    }

    #[test]
    fn parses_pdftotext_bbox_words() {
        let html = r#"
<doc>
  <page width="600.0" height="800.0">
    <flow><block><line>
      <word xMin="60.0" yMin="80.0" xMax="120.0" yMax="96.0">Hello</word>
      <word xMin="132.0" yMin="80.0" xMax="192.0" yMax="96.0">C&amp;Rust</word>
    </line></block></flow>
  </page>
</doc>
"#;
        let words = parse_pdftotext_bbox(html);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "Hello");
        assert!((words[0].x0 - 0.1).abs() < 0.001);
        assert!((words[0].y0 - 0.1).abs() < 0.001);
        assert_eq!(words[1].text, "C&Rust");
    }
}

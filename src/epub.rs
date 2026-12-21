use percent_encoding::percent_decode_str;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{escape::resolve_predefined_entity, Reader, XmlVersion};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use zip::ZipArchive;

use crate::pdf_engine::TocEntry;

const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_BOOK_TEXT_BYTES: usize = 48 * 1024 * 1024;
const MAX_BOOK_CSS_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    Preformatted,
    Ornament,
    Quote,
    Image {
        path: String,
        size: (u32, u32),
        alt: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMarker {
    Bullet,
    Number(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListItem {
    pub depth: usize,
    pub marker: Option<ListMarker>,
}

#[derive(Debug)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub rtl: Option<bool>,
    pub list: Option<ListItem>,
}

#[derive(Debug)]
pub struct Chapter {
    pub blocks: Vec<Block>,
    pub text: String,
    pub word_count: usize,
    pub words_before: usize,
}

#[derive(Debug)]
pub struct EpubBook {
    pub title: String,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocEntry>,
    pub total_words: usize,
}

impl Chapter {
    // Older engines also translated img alt text. Accept only complete mappings,
    // checking literal code (which can itself contain blank lines) as an anchor.
    pub fn translations<'a>(&self, saved: &'a str) -> Option<Vec<Option<&'a str>>> {
        for legacy in [false, true] {
            let mut rest = saved;
            let mut mapped = Vec::new();
            for block in &self.blocks {
                let mut translation = None;
                match block.kind {
                    BlockKind::Ornament => {}
                    BlockKind::Image { .. } if !legacy || block.text.is_empty() => {}
                    BlockKind::Preformatted => {
                        let Some(after) = rest.strip_prefix(&block.text) else {
                            break;
                        };
                        rest = after;
                    }
                    _ => {
                        let part = rest.split("\n\n").next()?;
                        if part.trim().is_empty() {
                            break;
                        }
                        translation = Some(part);
                        rest = &rest[part.len()..];
                    }
                }
                if (translation.is_some() || block.kind == BlockKind::Preformatted)
                    && !rest.is_empty()
                {
                    let Some(after) = rest.strip_prefix("\n\n") else {
                        break;
                    };
                    rest = after;
                }
                mapped.push(translation);
            }
            if mapped.len() == self.blocks.len() && rest.is_empty() {
                return Some(mapped);
            }
        }
        None
    }
}

impl EpubBook {
    pub fn chapter(&self, page: usize) -> Option<&Chapter> {
        self.chapters.get(page.checked_sub(1)?)
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = normalize(&query.to_lowercase());
        if query.is_empty() {
            return Vec::new();
        }
        self.chapters
            .iter()
            .enumerate()
            .filter(|(_, chapter)| normalize(&chapter.text.to_lowercase()).contains(&query))
            .map(|(index, _)| index + 1)
            .collect()
    }
}

pub fn is_epub(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("epub"))
}

pub fn open(path: &Path) -> Result<EpubBook, String> {
    let mut archive = open_archive(path)?;
    let package = read_package(&mut archive)?;
    let fallback = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("EPUB");
    let mut book = load_spine(&mut archive, package)?;
    if book.title.is_empty() {
        book.title = fallback.to_owned();
    }
    Ok(book)
}

pub fn cover_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut archive = open_archive(path)?;
    let package = read_package(&mut archive)?;
    let cover = package.items.iter().find(|(id, item)| {
        item.properties
            .split_whitespace()
            .any(|property| property == "cover-image")
            || Some(id.as_str()) == package.legacy_cover.as_deref()
    });
    cover
        .map(|(_, item)| read_entry(&mut archive, &item.path))
        .transpose()
}

fn open_archive(path: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(path).map_err(|err| format!("Could not open EPUB: {err}"))?;
    ZipArchive::new(file).map_err(|err| format!("Invalid EPUB archive: {err}"))
}

fn read_entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>, String> {
    let file = archive
        .by_name(name)
        .map_err(|err| format!("EPUB entry {name}: {err}"))?;
    if file.size() > MAX_ENTRY_BYTES {
        return Err(format!("EPUB entry {name} exceeds the size limit."));
    }
    let mut bytes = Vec::new();
    file.take(MAX_ENTRY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("Could not read EPUB entry {name}: {err}"))?;
    if bytes.len() as u64 > MAX_ENTRY_BYTES {
        return Err(format!("EPUB entry {name} exceeds the size limit."));
    }
    Ok(bytes)
}

// Probe only a bounded header for reflow. Pixels are decoded on first display.
fn picture_size<R: Read + Seek>(archive: &mut ZipArchive<R>, path: &str) -> Option<(u32, u32)> {
    let file = archive.by_name(path).ok()?;
    if file.size() > MAX_ENTRY_BYTES {
        return None;
    }
    let mut header = Vec::new();
    file.take(65536).read_to_end(&mut header).ok()?;
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(header))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    (w > 0 && h > 0 && w <= 8192 && h <= 8192 && w * h <= 12_000_000).then_some((w, h))
}

pub fn picture(book: &Path, path: &str) -> Option<image::RgbaImage> {
    let bytes = read_entry(&mut open_archive(book).ok()?, path).ok()?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    Some(if image.width().max(image.height()) > 2048 {
        image.thumbnail(2048, 2048).to_rgba8()
    } else {
        image.to_rgba8()
    })
}

fn read_package<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Package, String> {
    let container = read_entry(archive, "META-INF/container.xml")?;
    let mut root = None;
    walk_xml(&container, |element| {
        if let Xml::Start(tag, attrs) = element {
            if tag == "rootfile" && root.is_none() {
                root = attr(&attrs, "full-path").and_then(|href| resolve_href("", href));
            }
        }
    })?;
    let path = root.ok_or("EPUB container has no package path.")?;
    let bytes = read_entry(archive, &path)?;
    parse_package(&bytes, &path)
}

struct Item {
    path: String,
    media_type: String,
    properties: String,
}

#[derive(Default)]
struct Package {
    title: String,
    items: HashMap<String, Item>,
    spine: Vec<String>,
    ncx: Option<String>,
    legacy_cover: Option<String>,
}

fn parse_package(xml: &[u8], package_path: &str) -> Result<Package, String> {
    let mut package = Package::default();
    let mut in_title = false;
    walk_xml(xml, |event| match event {
        Xml::Start(tag, attrs) => match tag.as_str() {
            "title" if package.title.is_empty() => in_title = true,
            "item" => {
                if let (Some(id), Some(path)) = (
                    attr(&attrs, "id"),
                    attr(&attrs, "href").and_then(|href| resolve_href(package_path, href)),
                ) {
                    package.items.insert(
                        id.to_owned(),
                        Item {
                            path,
                            media_type: attr(&attrs, "media-type").unwrap_or_default().to_owned(),
                            properties: attr(&attrs, "properties").unwrap_or_default().to_owned(),
                        },
                    );
                }
            }
            "itemref" if attr(&attrs, "linear") != Some("no") => {
                if let Some(id) = attr(&attrs, "idref") {
                    package.spine.push(id.to_owned());
                }
            }
            "spine" => package.ncx = attr(&attrs, "toc").map(str::to_owned),
            "meta" if attr(&attrs, "name") == Some("cover") => {
                package.legacy_cover = attr(&attrs, "content").map(str::to_owned);
            }
            _ => {}
        },
        Xml::End(tag) if tag == "title" => in_title = false,
        Xml::Text(text) if in_title => package.title.push_str(&text),
        _ => {}
    })?;
    package.title = normalize(&package.title);
    Ok(package)
}

fn load_spine<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    package: Package,
) -> Result<EpubBook, String> {
    let mut book = EpubBook {
        title: package.title,
        chapters: Vec::new(),
        toc: Vec::new(),
        total_words: 0,
    };
    let nav = package
        .items
        .values()
        .find(|item| item.properties.split_whitespace().any(|p| p == "nav"));
    let mut labels = nav
        .and_then(|item| {
            read_entry(archive, &item.path)
                .ok()
                .and_then(|xml| navigation_labels(&xml, &item.path).ok())
        })
        .unwrap_or_default();
    let ncx = package
        .ncx
        .as_ref()
        .and_then(|id| package.items.get(id))
        .or_else(|| {
            package
                .items
                .values()
                .find(|item| item.media_type == "application/x-dtbncx+xml")
        });
    if let Some(ncx) = ncx {
        if let Ok(xml) = read_entry(archive, &ncx.path) {
            if let Ok(fallback) = ncx_labels(&xml, &ncx.path) {
                for (path, label) in fallback {
                    labels.entry(path).or_insert(label);
                }
            }
        }
    }
    let mut text_bytes = 0;
    let mut css_bytes = 0;
    let stylesheets: HashSet<_> = package
        .items
        .values()
        .filter(|item| item.media_type == "text/css")
        .map(|item| item.path.as_str())
        .collect();
    let mut styles_cache = HashMap::new();
    let mut pending = Vec::new();
    let mut sizes = HashMap::new();
    for id in package.spine {
        let Some(item) = package.items.get(&id) else {
            continue;
        };
        if !matches!(
            item.media_type.as_str(),
            "application/xhtml+xml" | "text/html"
        ) {
            continue;
        }
        let source = read_entry(archive, &item.path)?;
        text_bytes += source.len();
        if text_bytes > MAX_BOOK_TEXT_BYTES {
            return Err("The EPUB text exceeds the book size limit.".to_owned());
        }
        let mut blocks = parse_xhtml(&source, &item.path, |href, classes| {
            let Some(path) =
                resolve_href(&item.path, href).filter(|p| stylesheets.contains(p.as_str()))
            else {
                return;
            };
            let code_classes = styles_cache.entry(path).or_insert_with_key(|path| {
                if css_bytes >= MAX_BOOK_CSS_BYTES {
                    return HashSet::new();
                }
                let Ok(css) = read_entry(archive, path) else {
                    return HashSet::new();
                };
                css_bytes += css.len();
                if css_bytes > MAX_BOOK_CSS_BYTES {
                    return HashSet::new();
                }
                monospace_classes(&String::from_utf8_lossy(&css))
            });
            classes.extend(code_classes.iter().cloned());
        })
        .map_err(|err| format!("EPUB chapter {}: {err}", item.path))?;
        for block in &mut blocks {
            if let BlockKind::Image { path, size, .. } = &mut block.kind {
                *size = *sizes
                    .entry(path.clone())
                    .or_insert_with(|| picture_size(archive, path).unwrap_or_default());
            }
        }
        // Pages with no legacy words used to be skipped. Keep spine numbering stable.
        if blocks.iter().all(|b| b.text.is_empty()) {
            pending.extend(blocks);
            continue;
        }
        if !pending.is_empty() {
            pending.append(&mut blocks);
            blocks = std::mem::take(&mut pending);
        }
        let page = book.chapters.len() + 1;
        let navigation = labels.get(&item.path);
        let title = navigation
            .map(|label| label.title.clone())
            .or_else(|| {
                blocks
                    .iter()
                    .find(|b| matches!(b.kind, BlockKind::Heading(_)))
                    .map(|b| b.text.clone())
            })
            .unwrap_or_else(|| format!("Chapter {page}"));
        let text = blocks
            .iter()
            .filter(|b| !b.text.is_empty())
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let text = if text.contains('\u{2066}') {
            text.replace(['\u{2066}', '\u{2069}'], "")
        } else {
            text
        };
        let word_count = text.split_whitespace().count();
        book.chapters.push(Chapter {
            blocks,
            text,
            word_count,
            words_before: book.total_words,
        });
        book.total_words += word_count;
        book.toc.push(TocEntry {
            title,
            page,
            depth: navigation.map_or(0, |label| label.depth),
        });
    }
    if !pending.is_empty() {
        if let Some(last) = book.chapters.last_mut() {
            last.blocks.extend(pending);
        } else {
            book.chapters.push(Chapter {
                blocks: pending,
                text: String::new(),
                word_count: 0,
                words_before: 0,
            });
            book.toc.push(TocEntry {
                title: book.title.clone(),
                page: 1,
                depth: 0,
            });
        }
    }
    if book.chapters.is_empty() {
        return Err("This EPUB has no readable XHTML chapters in its spine.".to_owned());
    }
    Ok(book)
}

struct NavigationLabel {
    title: String,
    depth: usize,
}

fn navigation_labels(xml: &[u8], path: &str) -> Result<HashMap<String, NavigationLabel>, String> {
    let mut labels = HashMap::new();
    let mut in_toc = false;
    let mut depth: usize = 0;
    let mut link: Option<(String, String)> = None;
    walk_xml(xml, |event| match event {
        Xml::Start(tag, attrs) if tag == "nav" => {
            in_toc = attr(&attrs, "type")
                .is_some_and(|types| types.split_whitespace().any(|t| t == "toc"))
                || attr(&attrs, "role") == Some("doc-toc");
        }
        Xml::End(tag) if tag == "nav" => {
            in_toc = false;
            depth = 0;
        }
        Xml::Start(tag, _) if in_toc && matches!(tag.as_str(), "ol" | "ul") => depth += 1,
        Xml::End(tag) if in_toc && matches!(tag.as_str(), "ol" | "ul") => {
            depth = depth.saturating_sub(1);
        }
        Xml::Start(tag, attrs) if in_toc && tag == "a" => {
            link = attr(&attrs, "href")
                .and_then(|href| resolve_href(path, href))
                .map(|href| (href, String::new()));
        }
        Xml::Text(text) => {
            if let Some((_, title)) = &mut link {
                title.push_str(&text);
            }
        }
        Xml::End(tag) if tag == "a" => {
            if let Some((path, title)) = link.take() {
                let title = normalize(&title);
                if !title.is_empty() {
                    labels.entry(path).or_insert(NavigationLabel {
                        title,
                        depth: depth.saturating_sub(1),
                    });
                }
            }
        }
        _ => {}
    })?;
    Ok(labels)
}

fn ncx_labels(xml: &[u8], path: &str) -> Result<HashMap<String, NavigationLabel>, String> {
    let mut labels = HashMap::new();
    let mut points = Vec::<String>::new();
    let mut in_map = false;
    let mut in_label = false;
    walk_xml(xml, |event| match event {
        Xml::Start(tag, _) if tag == "navMap" => in_map = true,
        Xml::End(tag) if tag == "navMap" => in_map = false,
        Xml::Start(tag, _) if in_map && tag == "navPoint" => points.push(String::new()),
        Xml::End(tag) if in_map && tag == "navPoint" => {
            points.pop();
        }
        Xml::Start(tag, _) if in_map && tag == "navLabel" => in_label = true,
        Xml::End(tag) if tag == "navLabel" => in_label = false,
        Xml::Text(text) if in_label => {
            if let Some(label) = points.last_mut() {
                label.push_str(&text);
            }
        }
        Xml::Start(tag, attrs) if in_map && tag == "content" => {
            if let (Some(target), Some(title)) = (
                attr(&attrs, "src").and_then(|href| resolve_href(path, href)),
                points.last().map(|title| normalize(title)),
            ) {
                if !title.is_empty() {
                    labels.entry(target).or_insert(NavigationLabel {
                        title,
                        depth: points.len() - 1,
                    });
                }
            }
        }
        _ => {}
    })?;
    Ok(labels)
}

fn resolve_href(base: &str, href: &str) -> Option<String> {
    let path = href.split(['#', '?']).next()?;
    let decoded = percent_decode_str(path).decode_utf8().ok()?;
    if decoded.starts_with('/') || decoded.contains([':', '\\', '\0']) {
        return None;
    }
    if decoded.is_empty() {
        return (!base.is_empty()).then(|| base.to_owned());
    }
    let mut parts: Vec<_> = base
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent)
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn declares_monospace(declarations: &str) -> bool {
    declarations.split(';').any(|declaration| {
        declaration.split_once(':').is_some_and(|(name, value)| {
            name.trim().eq_ignore_ascii_case("font-family")
                && value.split(',').any(|family| {
                    family
                        .split('!')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .eq_ignore_ascii_case("monospace")
                })
        })
    })
}

fn monospace_classes(css: &str) -> HashSet<String> {
    // Recognize simple class rules without applying publisher CSS to native widgets.
    let mut classes = HashSet::new();
    for rule in css.split('}') {
        let Some((selectors, declarations)) = rule.rsplit_once('{') else {
            continue;
        };
        if !declares_monospace(declarations) {
            continue;
        }
        for selector in selectors.split(',') {
            if let Some(class) = selector.trim().strip_prefix('.') {
                if !class.is_empty()
                    && class
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                {
                    classes.insert(class.to_owned());
                }
            }
        }
    }
    classes
}

fn grouped(s: &str) -> String {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' | '−' | '±' | '=' | '/' | '×' | '·' if depth == 0 && i > 0 => {
                return format!("({s})")
            }
            _ => {}
        }
    }
    s.into()
}

// A product in a denominator needs grouping (1/(2x)), while a
// differential such as dx is read as a single operand.
fn denominator(s: &str) -> String {
    let mut chars = s.chars();
    if let Some(first) = chars.next() {
        let product = chars.any(|c| c.is_alphabetic() || matches!(c, '(' | '√'));
        if product
            && !matches!(first, '(' | '√')
            && !(first == 'd' && s.chars().count() == 2)
            && !s.contains(['+', '-', '/', '·', '×'])
        {
            return format!("({s})");
        }
    }
    grouped(s)
}

fn script(s: &str, raised: bool) -> String {
    let (plain, decorated) = if raised {
        ("0123456789+-=()nixy", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱˣʸ")
    } else {
        (
            "0123456789+-=()aeioxhklmnpstuv",
            "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑᵢₒₓₕₖₗₘₙₚₛₜᵤᵥ",
        )
    };
    if raised && s == "∘" {
        return "°".into();
    }
    if matches!(s, "°" | "′") {
        return s.into();
    }
    s.chars()
        .map(|c| decorated.chars().nth(plain.find(c)?))
        .collect::<Option<String>>()
        .unwrap_or_else(|| format!("{}({s})", if raised { '^' } else { '_' }))
}

// Consume one TeX atom, or a sequence up to the closing brace. Bound nesting
// because book content is untrusted. Leave unknown commands legible.
fn tex_part(input: &mut &str, single: bool, depth: usize) -> String {
    if depth > 48 {
        return std::mem::take(input).to_owned();
    }
    let mut out = String::new();
    while let Some(c) = input.chars().next() {
        *input = &input[c.len_utf8()..];
        match c {
            '}' => break,
            '{' => {
                let value = tex_part(input, false, depth + 1);
                if input.starts_with(['^', '_']) {
                    out.push_str(&grouped(&value));
                } else {
                    out.push_str(&value);
                }
            }
            '^' | '_' => out.push_str(&script(&tex_part(input, true, depth + 1), c == '^')),
            '\\' => {
                let end = input
                    .find(|c: char| !c.is_ascii_alphabetic())
                    .unwrap_or(input.len());
                let (name, rest) = input.split_at(end);
                *input = rest;
                match name {
                    "" => {
                        if let Some(c) = input.chars().next() {
                            *input = &input[c.len_utf8()..];
                            match c {
                                '\\' => out.push('\n'),
                                ',' | ';' | '!' | ':' | ' ' => {}
                                _ => out.push(c),
                            }
                        }
                    }
                    "begin" | "end" => {
                        let env = tex_part(input, true, depth + 1);
                        if name == "begin" && env == "array" {
                            tex_part(input, true, depth + 1);
                        }
                        if matches!(
                            env.as_str(),
                            "matrix"
                                | "pmatrix"
                                | "bmatrix"
                                | "vmatrix"
                                | "Vmatrix"
                                | "array"
                                | "cases"
                        ) {
                            let (open, close) = match env.as_str() {
                                "pmatrix" => ('(', ')'),
                                "vmatrix" => ('|', '|'),
                                "Vmatrix" => ('‖', '‖'),
                                "cases" => ('{', '}'),
                                _ => ('[', ']'),
                            };
                            out.push(if name == "begin" { open } else { close });
                        }
                    }
                    "left" | "right" | "big" | "Big" | "tiny" | "Tiny" | "small" | "large"
                    | "Large" | "underline" => {}
                    "dot" | "ddot" => {
                        out.push_str(&tex_part(input, true, depth + 1));
                        out.push(if name == "dot" { '\u{307}' } else { '\u{308}' });
                    }
                    "unicode" => {
                        let number = tex_part(input, true, depth + 1);
                        if let Some(c) = u32::from_str_radix(number.trim_start_matches('x'), 16)
                            .ok()
                            .and_then(char::from_u32)
                        {
                            out.push(c);
                        }
                    }
                    "quad" | "qquad" => out.push(' '),
                    "frac" | "dfrac" | "tfrac" => {
                        let a = tex_part(input, true, depth + 1);
                        let b = tex_part(input, true, depth + 1);
                        out.push_str(&format!("{}/{}", grouped(&a), denominator(&b)));
                    }
                    "sqrt" => {
                        if input.starts_with('[') {
                            if let Some((root, rest)) = input[1..].split_once(']') {
                                out.push_str(&script(root, true));
                                *input = rest;
                            }
                        }
                        let arg = tex_part(input, true, depth + 1);
                        out.push('√');
                        out.push_str(&denominator(&arg));
                    }
                    "text" | "textit" | "textrm" | "mathrm" | "operatorname" | "mathbf" => {
                        *input = input.trim_start();
                        if let Some((value, rest)) =
                            input.strip_prefix('{').and_then(|v| v.split_once('}'))
                        {
                            out.push_str(value);
                            *input = rest;
                        } else {
                            out.push_str(&tex_part(input, true, depth + 1));
                        }
                    }
                    "sin" | "cos" | "tan" | "log" | "ln" | "sec" | "cot" | "arcsin" | "arccos"
                    | "arctan" | "max" | "tanh" | "lim" | "cosh" | "sinh" => {
                        out.push_str(name);
                        out.push(' ');
                    }
                    _ => {
                        let symbol = match name {
                            "longleftarrow" => "←",
                            "longrightarrow" => "→",
                            "triangleleft" => "◁",
                            "therefore" => "∴",
                            "mp" => "∓",
                            "iint" => "∫∫",
                            "iiint" => "∫∫∫",
                            "alpha" => "α",
                            "beta" => "β",
                            "gamma" => "γ",
                            "delta" => "δ",
                            "epsilon" | "varepsilon" => "ε",
                            "theta" => "θ",
                            "pi" => "π",
                            "phi" | "varphi" => "φ",
                            "sigma" => "σ",
                            "omega" => "ω",
                            "rho" => "ρ",
                            "lambda" => "λ",
                            "mu" => "μ",
                            "nu" => "ν",
                            "tau" => "τ",
                            "eta" => "η",
                            "psi" => "ψ",
                            "xi" => "ξ",
                            "chi" => "χ",
                            "kappa" => "κ",
                            "zeta" => "ζ",
                            "Delta" => "Δ",
                            "Sigma" => "Σ",
                            "Omega" => "Ω",
                            "Gamma" => "Γ",
                            "int" => "∫",
                            "sum" => "∑",
                            "infty" => "∞",
                            "partial" => "∂",
                            "times" => "×",
                            "div" => "÷",
                            "cdot" => "·",
                            "le" | "leq" => "≤",
                            "ge" | "geq" => "≥",
                            "ne" | "neq" => "≠",
                            "approx" => "≈",
                            "pm" => "±",
                            "to" | "rightarrow" => "→",
                            "circ" => "∘",
                            "prime" => "′",
                            "ldots" | "dots" => "…",
                            "in" => "∈",
                            "notin" => "∉",
                            "subset" => "⊂",
                            "subseteq" => "⊆",
                            "cup" => "∪",
                            "cap" => "∩",
                            "forall" => "∀",
                            "exists" => "∃",
                            "emptyset" | "varnothing" => "∅",
                            _ => {
                                out.push('\\');
                                name
                            }
                        };
                        out.push_str(symbol);
                    }
                }
            }
            '&' => out.push_str("  "),
            '~' => out.push(' '),
            c if c.is_whitespace() => continue,
            _ => out.push(c),
        }
        if single {
            break;
        }
    }
    out
}

fn tex_math(tex: &str) -> String {
    let mut body = tex
        .trim()
        .trim_start_matches("\\(")
        .trim_start_matches("\\[")
        .trim_end_matches("\\)")
        .trim_end_matches("\\]");
    tex_part(&mut body, false, 0)
}

fn parse_xhtml(
    xml: &[u8],
    base: &str,
    mut load_stylesheet: impl FnMut(&str, &mut HashSet<String>),
) -> Result<Vec<Block>, String> {
    let mut blocks = Vec::new();
    let mut stack = Vec::new();
    let mut skipped = 0;
    let mut svg = 0usize;
    // Depth and byte offsets for the two direct children of a MathML operator.
    let mut operators: Vec<(usize, usize, [Option<usize>; 2])> = Vec::new();
    let mut math_start = None;
    let mut kind = BlockKind::Paragraph;
    let mut text = String::new();
    let mut direction = None;
    let mut lists: Vec<Option<i64>> = Vec::new();
    let mut items = Vec::new();
    let mut code_classes = HashSet::new();
    let flush =
        |blocks: &mut Vec<Block>, text: &mut String, kind, rtl, item: Option<&mut ListItem>| {
            let content = if kind == BlockKind::Preformatted {
                text.trim_matches('\n').to_owned()
            } else {
                // Keep explicit line breaks while collapsing whitespace within each part.
                text.split('\u{2028}')
                    .map(normalize)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            if !content.trim().is_empty() {
                let kind = if matches!(kind, BlockKind::Heading(_) | BlockKind::Paragraph)
                    && content.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{200B}')
                        == "❧"
                {
                    BlockKind::Ornament
                } else {
                    kind
                };
                blocks.push(Block {
                    kind,
                    text: content,
                    rtl,
                    list: item.map(|item| ListItem {
                        depth: item.depth,
                        marker: item.marker.take(),
                    }),
                });
            }
            text.clear();
        };
    let read = walk_chapter(xml, |event| match event {
        Xml::Start(tag, attrs) => {
            if tag == "link"
                && attr(&attrs, "rel").is_some_and(|rel| {
                    rel.split_whitespace()
                        .any(|value| value.eq_ignore_ascii_case("stylesheet"))
                })
            {
                if let Some(href) = attr(&attrs, "href") {
                    load_stylesheet(href, &mut code_classes);
                }
            }
            let ignore = skipped > 0
                || matches!(tag.as_str(), "head" | "script" | "style" | "template")
                || (math_start.is_some()
                    && matches!(tag.as_str(), "annotation" | "annotation-xml"))
                || attr(&attrs, "hidden").is_some()
                || attr(&attrs, "aria-hidden") == Some("true");
            if !ignore && tag == "svg" {
                svg += 1;
            }
            let block = match tag.as_str() {
                "blockquote" => Some(BlockKind::Quote),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    Some(BlockKind::Heading(tag.as_bytes()[1] - b'0'))
                }
                "pre" => Some(BlockKind::Preformatted),
                "p" | "div"
                    if attr(&attrs, "style").is_some_and(declares_monospace)
                        || attr(&attrs, "class").is_some_and(|classes| {
                            classes
                                .split_whitespace()
                                .any(|class| code_classes.contains(class))
                        }) =>
                {
                    Some(BlockKind::Preformatted)
                }
                "p" | "div" if kind == BlockKind::Quote => Some(BlockKind::Quote),
                "p" | "div" | "li" | "section" | "article" | "tr" | "figcaption" | "dd" | "dt"
                | "body" | "hr" => Some(BlockKind::Paragraph),
                _ => None,
            };
            let next_dir = match attr(&attrs, "dir") {
                Some("rtl") => Some(true),
                Some("ltr") => Some(false),
                Some("auto") => None,
                _ => direction,
            };
            stack.push((ignore, block.is_some(), kind.clone(), direction));
            if ignore {
                skipped += 1;
            } else if let Some(block) = block {
                // Preserve indentation and line structure for nested code markup.
                if kind != BlockKind::Preformatted {
                    flush(
                        &mut blocks,
                        &mut text,
                        kind.clone(),
                        direction,
                        items.last_mut(),
                    );
                    kind = block;
                }
                if tag == "li" {
                    let marker = match lists.last_mut() {
                        Some(Some(next)) => {
                            let value = attr(&attrs, "value")
                                .and_then(|value| value.trim().parse().ok())
                                .unwrap_or(*next);
                            *next = value.saturating_add(1);
                            ListMarker::Number(value)
                        }
                        _ => ListMarker::Bullet,
                    };
                    items.push(ListItem {
                        depth: lists.len().max(1),
                        marker: Some(marker),
                    });
                }
                direction = next_dir;
            } else {
                direction = next_dir;
                match tag.as_str() {
                    "ol" => lists.push(Some(
                        attr(&attrs, "start")
                            .and_then(|value| value.trim().parse().ok())
                            .unwrap_or(1),
                    )),
                    "ul" => lists.push(None),
                    "br" => text.push(if kind == BlockKind::Preformatted {
                        '\n'
                    } else {
                        '\u{2028}'
                    }),
                    "td" | "th" => text.push(' '),
                    "math" if svg == 0 => {
                        math_start = Some((text.len(), attr(&attrs, "display") == Some("block")))
                    }
                    "mtr" if math_start.is_some() => text.push_str("\n["),
                    "mfenced" if math_start.is_some() => text.push('('),
                    "msup" | "msub" | "msubsup" | "mfrac" | "msqrt" | "mroot" if svg == 0 => {
                        operators.push((stack.len(), text.len(), [None; 2]))
                    }
                    "img" if attr(&attrs, "data-tex").is_some_and(|t| !t.trim().is_empty()) => {
                        let tex = attr(&attrs, "data-tex").unwrap();
                        let value = tex_math(tex);
                        if value.is_empty() {
                            text.push_str(attr(&attrs, "alt").unwrap_or(tex));
                        } else if tex.trim_start().starts_with("\\[")
                            || tex.contains("\\begin")
                            || value.contains('\n')
                            || value.len() > 160
                        {
                            flush(
                                &mut blocks,
                                &mut text,
                                kind.clone(),
                                direction,
                                items.last_mut(),
                            );
                            blocks.push(Block {
                                kind: BlockKind::Preformatted,
                                text: value.trim().to_owned(),
                                rtl: Some(false),
                                list: None,
                            });
                        } else {
                            text.push_str(" \u{2066}");
                            text.push_str(&value);
                            text.push_str("\u{2069} ");
                        }
                    }
                    "img" | "image" => {
                        flush(
                            &mut blocks,
                            &mut text,
                            kind.clone(),
                            direction,
                            items.last_mut(),
                        );
                        let href =
                            attr(&attrs, if tag == "img" { "src" } else { "href" }).unwrap_or("");
                        let path = resolve_href(base, href)
                            .filter(|_| !href.is_empty())
                            .unwrap_or_default();
                        let alt = attr(&attrs, "alt")
                            .or_else(|| attr(&attrs, "aria-label"))
                            .or_else(|| attr(&attrs, "title"))
                            .map(normalize)
                            .unwrap_or_default();
                        // Only img alt words occupied selection indices in older readers.
                        let legacy = if tag == "img" && svg == 0 {
                            attr(&attrs, "alt").map(normalize).unwrap_or_default()
                        } else {
                            String::new()
                        };
                        blocks.push(Block {
                            kind: BlockKind::Image {
                                path,
                                size: (0, 0),
                                alt,
                            },
                            text: legacy,
                            rtl: direction,
                            list: None,
                        });
                    }
                    _ => {}
                }
            }
        }
        Xml::End(tag) => {
            if let Some((ignore, boundary, previous_kind, previous_dir)) = stack.pop() {
                if ignore {
                    skipped -= 1;
                } else if boundary && previous_kind != BlockKind::Preformatted {
                    flush(
                        &mut blocks,
                        &mut text,
                        kind.clone(),
                        direction,
                        items.last_mut(),
                    );
                    kind = previous_kind;
                }
                if !ignore {
                    match tag.as_str() {
                        "msup" | "msub" | "msubsup" | "mfrac" | "msqrt" | "mroot" if svg == 0 => {
                            if let Some((_, start, split)) = operators.pop() {
                                if let Some(value) = text.get(start..) {
                                    let pos = split[0].unwrap_or(text.len());
                                    let Some((a, b)) =
                                        value.split_at_checked(pos.saturating_sub(start))
                                    else {
                                        return;
                                    };
                                    let (a, b) = (a.trim(), b.trim());
                                    let result = match tag.as_str() {
                                        "mfrac" => format!("{}/{}", grouped(a), denominator(b)),
                                        "msqrt" => format!("√{}", denominator(value.trim())),
                                        "mroot" => {
                                            format!("{}√{}", script(b, true), denominator(a))
                                        }
                                        "msubsup" => {
                                            let middle = split[1].unwrap_or(text.len());
                                            let Some(sub) = text.get(pos..middle) else {
                                                return;
                                            };
                                            format!(
                                                "{}{}{}",
                                                grouped(a),
                                                script(sub.trim(), false),
                                                script(text[middle..].trim(), true)
                                            )
                                        }
                                        _ => format!("{}{}", grouped(a), script(b, tag == "msup")),
                                    };
                                    text.truncate(start);
                                    text.push_str(&result);
                                }
                            }
                        }
                        "mtd" if math_start.is_some() => text.push_str("  "),
                        "mtr" if math_start.is_some() => {
                            text.truncate(text.trim_end().len());
                            text.push(']');
                        }
                        "mfenced" if math_start.is_some() => text.push(')'),
                        "math" if svg == 0 => {
                            if let Some((start, display)) = math_start.take() {
                                if let Some(value) = text.get(start..) {
                                    let value = value.trim().to_owned();
                                    text.truncate(start);
                                    if display || value.contains('\n') || value.len() > 160 {
                                        flush(
                                            &mut blocks,
                                            &mut text,
                                            kind.clone(),
                                            direction,
                                            items.last_mut(),
                                        );
                                        blocks.push(Block {
                                            kind: BlockKind::Preformatted,
                                            text: value,
                                            rtl: Some(false),
                                            list: None,
                                        });
                                    } else {
                                        text.push('\u{2066}');
                                        text.push_str(&value);
                                        text.push('\u{2069}');
                                    }
                                }
                            }
                        }
                        "svg" => svg = svg.saturating_sub(1),
                        "li" => {
                            items.pop();
                        }
                        "ol" | "ul" => {
                            lists.pop();
                        }
                        _ => {}
                    }
                }
                if let Some((depth, _, split)) = operators.last_mut() {
                    if !ignore && *depth == stack.len() {
                        if let Some(slot) = split.iter_mut().find(|slot| slot.is_none()) {
                            *slot = Some(text.len());
                        }
                    }
                }
                direction = previous_dir;
            }
        }
        Xml::Text(value) if skipped == 0 && svg == 0 => text.push_str(if math_start.is_some() {
            value.trim()
        } else {
            &value
        }),
        _ => {}
    });
    flush(&mut blocks, &mut text, kind, direction, items.last_mut());
    if read.is_err() {
        // One damaged chapter must not keep the whole book closed.
        blocks.push(Block {
            kind: BlockKind::Paragraph,
            text: "[The rest of this chapter is damaged in the book file.]".to_owned(),
            rtl: None,
            list: None,
        });
    }
    Ok(blocks)
}

fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

type Attributes = Vec<(String, String)>;

fn attr<'a>(attrs: &'a Attributes, name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

enum Xml {
    Start(String, Attributes),
    End(String),
    Text(String),
}

fn start(
    tag: &BytesStart<'_>,
    reader: &Reader<&[u8]>,
    tolerant: bool,
) -> Result<(String, Attributes), String> {
    let name = String::from_utf8_lossy(tag.local_name().as_ref()).into_owned();
    let attributes = tag
        .attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(|err| err.to_string())?;
            let key = String::from_utf8_lossy(attribute.key.local_name().as_ref()).into_owned();
            let value = attribute
                .decoded_and_normalized_value(XmlVersion::Explicit1_0, reader.decoder())
                .map_err(|err| err.to_string())?
                .into_owned();
            Ok((key, value))
        })
        .filter(|attribute| !tolerant || attribute.is_ok())
        .collect::<Result<_, String>>()?;
    Ok((name, attributes))
}

fn utf8_xml(bytes: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    let (data, little_endian) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, true),
        [0xfe, 0xff, rest @ ..] => (rest, false),
        [b'<', 0, ..] => (bytes, true),
        [0, b'<', ..] => (bytes, false),
        _ => return Ok(Cow::Borrowed(bytes)),
    };
    if data.len() % 2 != 0 {
        return Err("EPUB XML has incomplete UTF-16 data.".to_owned());
    }
    let units: Vec<_> = data
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16(&units)
        .map(|text| Cow::Owned(text.into_bytes()))
        .map_err(|err| err.to_string())
}

fn walk_xml(xml: &[u8], visit: impl FnMut(Xml)) -> Result<(), String> {
    read_xml(xml, false, visit)
}

/// Chapters of real books have unclosed or crossed tags; a reader still shows them.
fn walk_chapter(xml: &[u8], mut visit: impl FnMut(Xml)) -> Result<(), String> {
    let mut open: Vec<String> = Vec::new();
    let result = read_xml(xml, true, |event| match event {
        Xml::Start(name, attrs) => {
            let empty = matches!(
                name.as_str(),
                "br" | "hr" | "img" | "meta" | "link" | "col" | "input" | "wbr"
            );
            visit(Xml::Start(name.clone(), attrs));
            if empty {
                visit(Xml::End(name));
            } else {
                open.push(name);
            }
        }
        Xml::End(name) => {
            // An end without a start is ignored; otherwise everything inside it ends too.
            if let Some(at) = open.iter().rposition(|tag| *tag == name) {
                while open.len() > at {
                    visit(Xml::End(open.pop().unwrap()));
                }
            }
        }
        text => visit(text),
    });
    while let Some(name) = open.pop() {
        visit(Xml::End(name));
    }
    result
}

fn read_xml(xml: &[u8], tolerant: bool, mut visit: impl FnMut(Xml)) -> Result<(), String> {
    let xml = utf8_xml(xml)?;
    let mut reader = Reader::from_reader(xml.as_ref());
    reader.config_mut().check_end_names = !tolerant;
    reader.config_mut().allow_unmatched_ends = tolerant;
    loop {
        match reader.read_event().map_err(|err| err.to_string())? {
            Event::Start(tag) => {
                let (name, attrs) = start(&tag, &reader, tolerant)?;
                visit(Xml::Start(name, attrs));
            }
            Event::Empty(tag) => {
                let (name, attrs) = start(&tag, &reader, tolerant)?;
                visit(Xml::Start(name.clone(), attrs));
                visit(Xml::End(name));
            }
            Event::End(tag) => visit(Xml::End(
                String::from_utf8_lossy(tag.local_name().as_ref()).into_owned(),
            )),
            Event::Text(value) => visit(Xml::Text(
                value
                    .xml10_content()
                    .map_err(|err| err.to_string())?
                    .into_owned(),
            )),
            Event::CData(value) => visit(Xml::Text(
                value.decode().map_err(|err| err.to_string())?.into_owned(),
            )),
            Event::GeneralRef(reference) => {
                let text = if let Some(ch) = reference
                    .resolve_char_ref()
                    .map_err(|err| err.to_string())?
                {
                    ch.to_string()
                } else {
                    let name = reference.decode().map_err(|err| err.to_string())?;
                    resolve_predefined_entity(&name)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("&{name};"))
                };
                visit(Xml::Text(text));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    #[test]
    fn common_tex_uses_mathematical_glyphs() {
        assert_eq!(
            tex_math(r"\(\dfrac{d y}{d x}\leq\sqrt{x^{2}+a_n}\)"),
            "dy/dx≤√(x²+aₙ)"
        );
        assert_eq!(tex_math(r"\int \theta^2"), "∫θ²");
        assert_eq!(tex_math(r"\frac{a+b}{c}"), "(a+b)/c");
        assert_eq!(tex_math(r"\frac{1}{2x}"), "1/(2x)");
        assert_eq!(tex_math(r"{a+b}^{2}"), "(a+b)²");
        let xml=br#"<p>Before<img data-tex="\[\begin{matrix}a &amp; b \\ c &amp; d\end{matrix}\]"/>After</p>"#;
        let blocks = parse_xhtml(xml, "chapter.xhtml", |_, _| {}).unwrap();
        assert_eq!(blocks[1].kind, BlockKind::Preformatted);
        assert_eq!(blocks[1].rtl, Some(false));
        assert_eq!(blocks[1].text, "[a  b\nc  d]");
    }

    #[test]
    fn inline_formulas_keep_operators_and_group_nested_arguments() {
        let xml = br#"<p>Area <math><msup><mi>x</mi><mn>2</mn></msup></math>.</p>
            <p><math><mfrac><msub><mi>x</mi><mi>i</mi></msub><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow></mfrac></math></p>
            <p>See <img data-tex="\(a+b\)"/> here.</p>"#;
        let blocks = parse_xhtml(xml, "chapter.xhtml", |_, _| {}).unwrap();
        assert_eq!(blocks[0].text, "Area \u{2066}x²\u{2069}.");
        assert_eq!(blocks[1].text, "\u{2066}xᵢ/(a+b)\u{2069}");
        assert_eq!(blocks[2].text, "See \u{2066}a+b\u{2069} here.");
    }

    #[test]
    fn damaged_chapters_show_what_can_be_read() {
        let texts = |xml: &str| -> Vec<String> {
            parse_xhtml(xml.as_bytes(), "chapter.xhtml", |_, _| {})
                .unwrap()
                .into_iter()
                .map(|block| block.text)
                .collect()
        };
        assert_eq!(texts("<html><p>One</p><p>cut off"), ["One", "cut off"]);
        assert_eq!(texts("<body><p>One<p>Two</body>"), ["One", "Two"]);
        assert_eq!(
            texts("<p>a <b><i>b</b></i> c</p></div><p>d</p>"),
            ["a b c", "d"]
        );
        assert_eq!(texts("<p>a<br>b</p><p x=1 y>c</p>"), ["a\nb", "c"]);
        let broken = texts("<p>One</p><p>Two</p><!-- never closed");
        assert_eq!(broken[..2], ["One", "Two"]);
        assert!(broken[2].contains("damaged"));
    }

    #[test]
    fn loads_spine_in_order_and_extracts_headings_paragraphs_and_persian() {
        let files: &[(&str, &str)] = &[
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#,
            ),
            (
                "OPS/book.opf",
                r#"<package xmlns:dc="urn:dc"><metadata><dc:title>Systems &amp; Rust</dc:title></metadata>
                <manifest><item id="a" href="text/a%20intro.xhtml" media-type="application/xhtml+xml"/>
                <item id="b" href="text/b.xhtml" media-type="application/xhtml+xml"/>
                <item id="nav" href="nav.xhtml" properties="nav"/>
                <item id="ncx" href="toc/book.ncx" media-type="application/x-dtbncx+xml"/>
                <item id="css" href="styles/chapter.css" media-type="text/css"/></manifest>
                <spine toc="ncx"><itemref idref="b"/><itemref idref="a"/></spine></package>"#,
            ),
            (
                "OPS/nav.xhtml",
                r#"<html xmlns:epub="urn:epub"><nav epub:type="toc"><ol>
                <li><span>Part One</span><ol><li><a href="text/a%20intro.xhtml#start">Overview</a>
                </li></ol></li></ol></nav></html>"#,
            ),
            (
                "OPS/toc/book.ncx",
                r#"<ncx><navMap>
                <navPoint><navLabel><text>Publisher’s chapter title</text></navLabel>
                <content src="../text/b.xhtml"/><navPoint><navLabel><text>Legacy overview</text></navLabel>
                <content src="../text/a%20intro.xhtml#other"/></navPoint></navPoint>
                </navMap></ncx>"#,
            ),
            (
                "OPS/text/a intro.xhtml",
                r#"<html><head><title>Skipped title</title></head>
                <body dir="rtl"><p>سلام <em>Rust</em><br/>اشاره‌گر</p></body></html>"#,
            ),
            (
                "OPS/text/b.xhtml",
                r#"<html><head><link rel="stylesheet" href="../styles/chapter.css"/></head>
                <body><h1>Memory &amp; references</h1>
                <p>A <strong>pointer</strong>&nbsp;holds an address.</p><script>hidden</script>
                <h1>&#x200B;❧&#x200B;</h1><h2>Examples</h2>
                <ol start="4"><li><p>First item</p><ul><li>Nested item</li></ul>
                <p>Continuation</p></li><li value="9">Last item</li></ol>
                <p class="sample">let p = &amp;n;<br/><span>  use_it(p);</span></p>
                </body></html>"#,
            ),
            (
                "OPS/styles/chapter.css",
                ".sample { font-family: Courier, monospace; }",
            ),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, contents) in files {
            writer
                .start_file(
                    *name,
                    SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .unwrap();
            writer.write_all(contents.as_bytes()).unwrap();
        }
        let mut archive = ZipArchive::new(writer.finish().unwrap()).unwrap();
        let package = read_package(&mut archive).unwrap();
        let book = load_spine(&mut archive, package).unwrap();
        assert_eq!(book.title, "Systems & Rust");
        assert_eq!(book.toc[0].title, "Publisher’s chapter title");
        assert_eq!(book.toc[0].page, 1);
        assert_eq!(book.toc[1].title, "Overview");
        assert_eq!(book.toc[1].page, 2);
        assert_eq!(book.toc[1].depth, 1);
        assert_eq!(
            book.chapters[0].blocks[1].text,
            "A pointer holds an address."
        );
        let blocks = &book.chapters[0].blocks;
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert_eq!(blocks[2].kind, BlockKind::Ornament);
        assert_eq!(blocks[3].kind, BlockKind::Heading(2));
        assert_eq!(
            blocks[4..8]
                .iter()
                .map(|block| block.list.unwrap())
                .collect::<Vec<_>>(),
            [
                ListItem {
                    depth: 1,
                    marker: Some(ListMarker::Number(4))
                },
                ListItem {
                    depth: 2,
                    marker: Some(ListMarker::Bullet)
                },
                ListItem {
                    depth: 1,
                    marker: None
                },
                ListItem {
                    depth: 1,
                    marker: Some(ListMarker::Number(9))
                },
            ]
        );
        assert_eq!(blocks[8].kind, BlockKind::Preformatted);
        assert_eq!(blocks[8].text, "let p = &n;\n  use_it(p);");
        assert!(!book.chapters[0].text.contains("4. First"));
        assert!(!book.chapters[0].text.contains("hidden"));
        assert_eq!(book.chapters[1].blocks[0].text, "سلام Rust\nاشاره‌گر");
        assert_eq!(book.chapters[1].blocks[0].rtl, Some(true));
        assert_eq!(book.search("POINTER"), vec![1]);

        let mut package = read_package(&mut archive).unwrap();
        package.items.remove("nav");
        let epub2 = load_spine(&mut archive, package).unwrap();
        assert_eq!(epub2.toc[1].title, "Legacy overview");
        assert_eq!(epub2.toc[1].depth, 1);
        assert_eq!(epub2.toc[1].page, 2);
    }

    #[test]
    fn resolves_archive_only_paths() {
        assert_eq!(
            resolve_href("OPS/nav/toc.xhtml", "../text/a%20b.xhtml#x").as_deref(),
            Some("OPS/text/a b.xhtml")
        );
        assert_eq!(resolve_href("OPS/book.opf", "%2e%2e/%2e%2e/escape"), None);
        assert_eq!(resolve_href("OPS/book.opf", "https://example.com/a"), None);
        assert_eq!(resolve_href("", "/etc/passwd"), None);
    }
}

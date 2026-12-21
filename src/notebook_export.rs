use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use unicode_bidi::ParagraphBidiInfo;
use zip::{write::SimpleFileOptions, ZipWriter};

use crate::notebook::{Direction, Notebook, Source};
use crate::storage::HighlightColor;

#[derive(Clone, Copy)]
pub enum Format {
    Html,
    Markdown,
    Word,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "md",
            Self::Word => "docx",
        }
    }
}

pub fn filename(title: &str, format: Format) -> String {
    let clean: String = title
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if "/\\<>:\"|?*".contains(c) { '-' } else { c })
        .scan(0, |bytes, c| {
            *bytes += c.len_utf8();
            (*bytes <= 160).then_some(c)
        })
        .collect();
    let stem = clean.trim_matches([' ', '.', '-']);
    format!(
        "{} - notebook.{}",
        if stem.is_empty() { "Book" } else { stem },
        format.extension()
    )
}

pub fn write(
    title: &str,
    notebook: &Notebook,
    format: Format,
    dest: &Path,
    replace: bool,
) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        dest.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    match format {
        Format::Html => file.write_all(html(title, notebook).as_bytes())?,
        Format::Markdown => file.write_all(markdown(title, notebook).as_bytes())?,
        Format::Word => word(title, notebook, file.as_file_mut())?,
    }
    file.as_file().sync_data()?;
    if replace {
        file.persist(dest)?;
    } else {
        file.persist_noclobber(dest)?;
    }
    Ok(())
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        out.push_str(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            '\u{fffe}' | '\u{ffff}' => continue,
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => continue,
            c => {
                out.push(c);
                continue;
            }
        });
    }
    out
}

fn md_literal(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        // Escaping autolinks as well as markup keeps book text inert in Markdown.
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn color_name(color: HighlightColor) -> &'static str {
    match color {
        HighlightColor::Yellow => "Yellow",
        HighlightColor::Green => "Green",
        HighlightColor::Cyan => "Cyan",
        HighlightColor::Rose => "Rose",
    }
}

fn color_hex(color: HighlightColor) -> &'static str {
    match color {
        HighlightColor::Yellow => "FEEC74",
        HighlightColor::Green => "B2F2C0",
        HighlightColor::Cyan => "AEE6FF",
        HighlightColor::Rose => "FFC2D6",
    }
}

pub fn decode_png(data: &str) -> Option<Vec<u8>> {
    // The notebook only stores locally encoded PNGs, but a backup is editable.
    if data.len() > 16 * 1024 * 1024 {
        return None;
    }
    let png = STANDARD.decode(data).ok()?;
    (png.get(..8)? == b"\x89PNG\r\n\x1a\n"
        && png.get(12..16)? == b"IHDR"
        && png_size(&png).into_iter().all(|v| (1..=1600).contains(&v)))
    .then_some(png)
}

fn png_size(png: &[u8]) -> [u32; 2] {
    [16, 20].map(|i| {
        png.get(i..i + 4)
            .and_then(|s| s.try_into().ok())
            .map_or(0, u32::from_be_bytes)
    })
}

pub(super) fn inline(mut text: &str, mut push: impl FnMut(&str, bool)) {
    while let Some((before, rest)) = text.split_once("**") {
        let Some((bold, after)) = rest.split_once("**") else {
            break;
        };
        push(before, false);
        if bold.is_empty() {
            push("****", false);
        } else {
            push(bold, true);
        }
        text = after;
    }
    push(text, false);
}

fn html(title: &str, notebook: &Notebook) -> String {
    let title = escaped(title);
    let mut out = format!(
        r#"<!doctype html>
<html lang="fa" dir="rtl"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
body{{font:1.1rem/1.65 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#212121}}
article{{margin:1rem 0;padding:.8rem 1rem;border:1px solid #ccc;border-radius:.5rem}}
small{{color:#555}} p,blockquote{{white-space:pre-wrap;overflow-wrap:anywhere;margin:.4em 0}}
blockquote{{padding:.4em .8em;border-inline-start:.25rem solid #777}}
ul{{padding-inline-start:1.5em}} li{{text-align:start}}
img{{display:block;max-width:100%;max-height:70vh;margin:.5em auto;object-fit:contain}}
@media print{{body{{margin:0;max-width:none}}article{{break-inside:auto}}h1,h2,small{{break-after:avoid}}
img{{break-inside:avoid;max-height:18cm}}blockquote{{print-color-adjust:exact;-webkit-print-color-adjust:exact}}}}
</style>
<h1 dir="auto">{title}</h1>
"#
    );
    for block in &notebook.blocks {
        out.push_str("<article>\n");
        if let Some(page) = block.source.page() {
            let _ = writeln!(out, "<small dir=\"ltr\">Page {page}</small>");
        }
        match &block.source {
            Source::Quote {
                quote,
                color,
                persian,
                ..
            } => {
                for (text, translation) in [(quote, false), (persian, true)] {
                    for line in text.lines().filter(|line| !line.is_empty()) {
                        let line = escaped(line);
                        if translation {
                            let _ = writeln!(out, "<p dir=\"auto\">{line}</p>");
                        } else if let Some(color) = color {
                            let _ = writeln!(out, "<blockquote dir=\"auto\" style=\"background:#{}\">{line}</blockquote>", color_hex(*color));
                        } else {
                            let _ = writeln!(out, "<blockquote dir=\"auto\">{line}</blockquote>");
                        }
                    }
                }
            }
            Source::Figure { png, .. } => {
                if decode_png(png).is_some() {
                    let _ = writeln!(
                        out,
                        "<img alt=\"Book figure\" src=\"data:image/png;base64,{png}\">"
                    );
                }
            }
            Source::Text => {}
        }
        let dir = match block.direction {
            Direction::Auto => "auto",
            Direction::Ltr => "ltr",
            Direction::Rtl => "rtl",
        };
        let mut list = None;
        for line in block.text.lines() {
            let (tag, text) = if let Some(text) = line.strip_prefix("# ") {
                ("h2", text)
            } else if let Some(text) = line.strip_prefix("- ") {
                ("li", text)
            } else {
                ("p", line)
            };
            let dir = if tag == "li" && dir == "auto" {
                if ParagraphBidiInfo::new(text, None).paragraph_level.is_rtl() {
                    "rtl"
                } else {
                    "ltr"
                }
            } else {
                dir
            };
            let item_direction = (tag == "li").then_some(dir);
            if list != item_direction {
                if list.is_some() {
                    out.push_str("</ul>\n");
                }
                if item_direction.is_some() {
                    let _ = writeln!(out, "<ul dir=\"{dir}\">");
                }
                list = item_direction;
            }
            let _ = write!(out, "<{tag} dir=\"{dir}\">");
            if text.is_empty() {
                out.push_str("<br>");
            }
            inline(text, |text, bold| {
                if bold {
                    out.push_str("<strong>");
                }
                out.push_str(&escaped(text));
                if bold {
                    out.push_str("</strong>");
                }
            });
            let _ = writeln!(out, "</{tag}>");
        }
        if list.is_some() {
            out.push_str("</ul>\n");
        }
        out.push_str("</article>\n");
    }
    out.push_str("</html>\n");
    out
}

fn markdown(title: &str, notebook: &Notebook) -> String {
    let mut out = format!("# {}\n\n", md_literal(&title.replace(['\n', '\r'], " ")));
    for block in &notebook.blocks {
        if let Some(page) = block.source.page() {
            let _ = write!(out, "**Page {page}");
            if let Source::Quote {
                color: Some(color), ..
            } = block.source
            {
                let _ = write!(out, " ({})", color_name(color));
            }
            out.push_str("**\n\n");
        }
        match &block.source {
            Source::Quote { quote, persian, .. } => {
                for text in [quote, persian].into_iter().filter(|s| !s.is_empty()) {
                    for line in text.lines() {
                        // Escape indentation too, to keep a quote from becoming a code block.
                        let _ = writeln!(out, "> {}", md_literal(line.trim_start()));
                    }
                    out.push('\n');
                }
            }
            Source::Figure { png, .. } => {
                if decode_png(png).is_some() {
                    let _ = writeln!(out, "![Book figure](data:image/png;base64,{png})\n");
                }
            }
            Source::Text => {}
        }
        for line in block.text.lines() {
            let text = line
                .strip_prefix("# ")
                .or_else(|| line.strip_prefix("- "))
                .unwrap_or(line);
            out.push_str(&line[..line.len() - text.len()]);
            inline(text, |text, bold| {
                if bold {
                    out.push_str("**");
                }
                out.push_str(&md_literal(text));
                if bold {
                    out.push_str("**");
                }
            });
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

fn word(title: &str, notebook: &Notebook, writer: &mut std::fs::File) -> io::Result<()> {
    let mut zip = ZipWriter::new(writer);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut body = String::new();
    let mut links = String::new();
    paragraph(&mut body, title, Direction::Auto, "", 40, false);
    for (i, block) in notebook.blocks.iter().enumerate() {
        if let Some(page) = block.source.page() {
            paragraph(
                &mut body,
                &format!("Page {page}"),
                Direction::Ltr,
                "",
                20,
                false,
            );
        }
        match &block.source {
            Source::Quote {
                quote,
                color,
                persian,
                ..
            } => {
                let shade = color.map_or(String::new(), |color| {
                    format!(r#"<w:shd w:val="clear" w:fill="{}"/>"#, color_hex(color))
                });
                for line in quote.lines() {
                    paragraph(&mut body, line, Direction::Auto, &shade, 24, false);
                }
                for line in persian.lines() {
                    paragraph(&mut body, line, Direction::Auto, "", 24, false);
                }
            }
            Source::Figure { png, .. } => {
                if let Some(png) = decode_png(png) {
                    let id = i + 1;
                    let file = format!("media/figure{id}.png");
                    zip.start_file(format!("word/{file}"), SimpleFileOptions::default())?;
                    zip.write_all(&png)?;
                    let [width, height] = png_size(&png).map(f64::from);
                    let scale = (5_400_000.0 / width).min(6_800_000.0 / height).min(9525.0);
                    let (cx, cy) = ((width * scale) as u64, (height * scale) as u64);
                    let _ = write!(
                        links,
                        r#"<Relationship Id="img{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{file}"/>"#
                    );
                    let _ = write!(
                        body,
                        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline>
<wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Figure {id}"/>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>
<pic:nvPicPr><pic:cNvPr id="{id}" name="Figure {id}"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill><a:blip r:embed="img{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
                    );
                }
            }
            Source::Text => {}
        }
        for line in block.text.lines() {
            if let Some(h) = line.strip_prefix("# ") {
                paragraph(&mut body, h, block.direction, "", 32, true);
            } else if let Some(item) = line.strip_prefix("- ") {
                paragraph(
                    &mut body,
                    &format!("• {item}"),
                    block.direction,
                    "",
                    24,
                    true,
                );
            } else {
                paragraph(&mut body, line, block.direction, "", 24, true);
            }
        }
        body.push_str("<w:p/>");
    }
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rel_ns = "http://schemas.openxmlformats.org/package/2006/relationships";
    let main_rel = format!(
        r#"<Relationships xmlns="{rel_ns}"><Relationship Id="doc" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    let image_rels = format!(r#"<Relationships xmlns="{rel_ns}">{links}</Relationships>"#);
    let document = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{body}</w:body></w:document>"#
    );
    for (name, xml) in [
        ("[Content_Types].xml", types),
        ("_rels/.rels", &main_rel),
        ("word/document.xml", &document),
        ("word/_rels/document.xml.rels", &image_rels),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n")?;
        zip.write_all(xml.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

fn paragraph(
    out: &mut String,
    text: &str,
    direction: Direction,
    shade: &str,
    size: u8,
    markup: bool,
) {
    let mut plain = String::new();
    let mut styles = Vec::new();
    let mut piece = |text: &str, bold| {
        if !text.is_empty() {
            let at = plain.len();
            plain.push_str(text);
            styles.push((at..plain.len(), bold || size >= 32));
        }
    };
    if markup {
        inline(text, piece);
    } else {
        piece(text, false);
    }
    let bidi = ParagraphBidiInfo::new(&plain, direction.level());
    let rtl = bidi.paragraph_level.is_rtl();
    let outline = if size == 32 {
        r#"<w:outlineLvl w:val="1"/>"#
    } else {
        ""
    };
    let _ = write!(
        out,
        r#"<w:p><w:pPr>{shade}<w:bidi w:val="{}"/><w:jc w:val="start"/>{outline}</w:pPr>"#,
        u8::from(rtl)
    );
    for (range, bold) in styles {
        let mut start = range.start;
        let emit = |out: &mut String, text: &str, rtl: bool| {
            let bold = if bold { "<w:b/><w:bCs/>" } else { "" };
            let _ = write!(
                out,
                r#"<w:r><w:rPr>{bold}<w:sz w:val="{size}"/><w:szCs w:val="{size}"/><w:rtl w:val="{}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#,
                u8::from(rtl),
                escaped(text)
            );
        };
        for (offset, _) in plain[range.clone()].char_indices().skip(1) {
            let i = range.start + offset;
            if bidi.levels[start].is_rtl() != bidi.levels[i].is_rtl() {
                emit(out, &plain[start..i], bidi.levels[start].is_rtl());
                start = i;
            }
        }
        emit(out, &plain[start..range.end], bidi.levels[start].is_rtl());
    }
    out.push_str("</w:p>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notebook::Block;
    use std::io::Read;

    fn sample() -> Notebook {
        let mut bytes = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut bytes),
            &[0, 120, 200, 255],
            1,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let mut text = Block::new(
            Source::Text,
            "# مرور\n- **Linux ۱۴۰۳**\n- <write>\n\nپایان".into(),
        );
        text.direction = Direction::Rtl;
        Notebook {
            blocks: vec![
                Block::new(
                    Source::Quote {
                        page: 19,
                        span: None,
                        quote: "<script>alert('x')</script>\n[link](https://example.test)".into(),
                        color: Some(HighlightColor::Cyan),
                        persian: "می‌روم & برمی‌گردم".into(),
                    },
                    String::new(),
                ),
                Block::new(
                    Source::Figure {
                        page: 20,
                        png: STANDARD.encode(bytes).into(),
                    },
                    String::new(),
                ),
                text,
            ],
            ..Notebook::default()
        }
    }

    #[test]
    fn html_and_markdown_escape_sources_and_keep_logical_text() {
        let notebook = sample();
        let html = html("</title><img src=x>", &notebook);
        assert!(html.contains("<html lang=\"fa\" dir=\"rtl\">"));
        assert!(html.contains("@media print"));
        assert!(html.contains("background:#AEE6FF"));
        assert!(html.contains("Page 19"));
        assert!(html.contains("data:image/png;base64,iVBOR"));
        assert!(html.contains("<h2 dir=\"rtl\">مرور</h2>"));
        assert!(html.contains("<ul dir=\"rtl\">\n<li dir=\"rtl\"><strong>Linux ۱۴۰۳</strong></li>"));
        assert!(html.contains("می‌روم &amp; برمی‌گردم"));
        assert!(!html.contains("<script>") && !html.contains("<img src=x>"));
        let md = markdown("# Study", &notebook);
        assert!(md.starts_with("# \\# Study"));
        assert!(md.contains("**Page 19 (Cyan)**"));
        assert!(md.contains("![Book figure](data:image/png;base64,iVBOR"));
        assert!(md.contains("# مرور\n- **Linux ۱۴۰۳**"));
        assert!(md.contains(r"\[link\]\(https\:\/\/example\.test\)"));
        assert!(!md.contains("<script>"));
    }

    #[test]
    fn word_package_has_valid_xml_and_picture_relationships() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.docx");
        write("Title & سرویس", &sample(), Format::Word, &file, false).unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
        ] {
            let mut xml = String::new();
            zip.by_name(part).unwrap().read_to_string(&mut xml).unwrap();
            let mut reader = quick_xml::Reader::from_str(&xml);
            while !matches!(reader.read_event().unwrap(), quick_xml::events::Event::Eof) {}
            if part == "word/document.xml" {
                assert!(xml.contains("w:bidi w:val=\"1\""));
                assert!(xml.contains("w:rtl w:val=\"0\""));
                assert!(xml.contains("Linux ۱۴۰۳"));
                assert!(xml.contains("r:embed=\"img2\""));
                assert!(xml.contains("&lt;script&gt;"));
            } else if part.ends_with("document.xml.rels") {
                assert!(xml.contains("Target=\"media/figure2.png\""));
            }
        }
        let mut image = Vec::new();
        zip.by_name("word/media/figure2.png")
            .unwrap()
            .read_to_end(&mut image)
            .unwrap();
        assert_eq!(
            image::load_from_memory(&image)
                .unwrap()
                .into_rgba8()
                .as_raw(),
            &[0, 120, 200, 255]
        );
    }

    #[test]
    fn no_export_can_overwrite_without_explicit_permission() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            filename(" ../Unsafe\\title<> ", Format::Html),
            "Unsafe-title - notebook.html"
        );
        let dest = dir.path().join(filename("عنوان", Format::Html));
        std::fs::write(&dest, "original").unwrap();
        let not_allowed = write("عنوان", &sample(), Format::Html, &dest, false).unwrap_err();
        assert_eq!(not_allowed.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "original");
        write("عنوان", &sample(), Format::Html, &dest, true).unwrap();
        assert!(std::fs::read_to_string(&dest)
            .unwrap()
            .starts_with("<!doctype html>"));
    }
}

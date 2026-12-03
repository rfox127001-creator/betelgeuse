use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use std::path::Path;
use std::process::Command;

use crate::pdf_engine::{TocEntry, WordBox};
use crate::storage::WordSpan;

pub struct PageReference {
    pub span: WordSpan,
    pub target: usize,
}

pub struct AnnotatedLink {
    pub bounds: WordBox,
    pub target: usize,
}

pub fn extract_annotations(path: &Path, page: usize, count: usize) -> Vec<AnnotatedLink> {
    let number = page.to_string();
    let output = Command::new("pdftohtml")
        .args(["-xml", "-i", "-q", "-f", &number, "-l", &number, "-stdout"])
        .arg(path)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default();
            parse_annotations(&output.stdout, stem, page, count)
        }
        _ => Vec::new(),
    }
}

fn parse_annotations(
    xml: &[u8],
    stem: &str,
    source_page: usize,
    count: usize,
) -> Vec<AnnotatedLink> {
    let document = format!("{stem}.html");
    let mut reader = Reader::from_reader(xml);
    let mut links = Vec::new();
    let mut page_size = None;
    let mut text_box = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                let name = tag.local_name();
                let value = |name: &[u8]| {
                    tag.try_get_attribute(name)
                        .ok()
                        .flatten()
                        .and_then(|attr| {
                            attr.decoded_and_normalized_value(
                                XmlVersion::Explicit1_0,
                                reader.decoder(),
                            )
                            .ok()
                        })
                        .map(|value| value.into_owned())
                };
                let dimension =
                    |name: &[u8]| value(name)?.parse::<f32>().ok().filter(|n| n.is_finite());
                match name.as_ref() {
                    b"page" => {
                        page_size = dimension(b"width")
                            .zip(dimension(b"height"))
                            .filter(|&(w, h)| w > 0.0 && h > 0.0);
                    }
                    b"text" => {
                        text_box = (|| {
                            let (w, h) = page_size?;
                            let (x, y) = (dimension(b"left")?, dimension(b"top")?);
                            Some(WordBox {
                                text: String::new(),
                                x0: x / w,
                                y0: y / h,
                                x1: (x + dimension(b"width")?) / w,
                                y1: (y + dimension(b"height")?) / h,
                                continuations: Vec::new(),
                            })
                        })();
                    }
                    b"a" => {
                        if let Some((bounds, target)) =
                            text_box
                                .as_ref()
                                .zip(value(b"href").as_deref().and_then(|href| {
                                    let (file, destination) = href.rsplit_once('#')?;
                                    if !file.is_empty() && file != document {
                                        return None;
                                    }
                                    destination.parse::<usize>().ok().filter(|&page| {
                                        page > 0 && page <= count && page != source_page
                                    })
                                }))
                        {
                            links.push(AnnotatedLink {
                                bounds: bounds.clone(),
                                target,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(tag)) if tag.local_name().as_ref() == b"text" => text_box = None,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    links
}

pub fn detect(
    words: &[WordBox],
    toc: &[TocEntry],
    page: usize,
    count: usize,
) -> Vec<PageReference> {
    let mut references: Vec<PageReference> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if references
            .last()
            .is_some_and(|link| link.span.end_idx >= index)
        {
            continue;
        }
        let term = reference_token(&word.text).to_ascii_lowercase();
        let next = words.get(index + 1).filter(|next| same_line(word, next));
        let mut last = index;
        let target = if matches!(term.as_str(), "page" | "p.") {
            last += 1;
            next.and_then(|word| {
                reference_token(&word.text)
                    .trim_end_matches('.')
                    .parse()
                    .ok()
            })
        } else if let Some(number) = term.strip_prefix("p.") {
            number.trim_end_matches('.').parse().ok()
        } else if term == "section" || term == "§" {
            last += 1;
            next.and_then(|word| section_target(reference_token(&word.text), toc, true))
        } else {
            section_target(term.strip_prefix('§').unwrap_or(&term), toc, false)
        };
        if let Some(target) =
            target.filter(|target| *target > 0 && *target <= count && *target != page)
        {
            references.push(PageReference {
                span: WordSpan::new(index, last),
                target,
            });
        }
    }
    references
}

fn reference_token(text: &str) -> &str {
    text.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.' && ch != '§')
        .trim_start_matches('.')
}

fn section_target(term: &str, toc: &[TocEntry], explicit: bool) -> Option<usize> {
    let term = term.trim_end_matches('.');
    if term.is_empty()
        || (!explicit && !term.contains('.'))
        || !term
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|ch| ch.is_ascii_digit()))
    {
        return None;
    }
    let mut targets = toc
        .iter()
        .filter(|entry| {
            let mut words = entry.title.split_whitespace();
            let mut first = words.next().unwrap_or_default();
            if first.eq_ignore_ascii_case("chapter") || first.eq_ignore_ascii_case("section") {
                first = words.next().unwrap_or_default();
            }
            reference_token(first).trim_end_matches('.') == term
        })
        .map(|entry| entry.page);
    let target = targets.next()?;
    targets.all(|other| other == target).then_some(target)
}

fn same_line(a: &WordBox, b: &WordBox) -> bool {
    a.y0.max(b.y0) < a.y1.min(b.y1) && b.x0 >= a.x0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, x: f32, y: f32) -> WordBox {
        WordBox {
            text: text.to_owned(),
            x0: x,
            x1: x + 0.05,
            y0: y,
            y1: y + 0.03,
            continuations: Vec::new(),
        }
    }

    #[test]
    fn reads_native_internal_links_without_accepting_external_urls() {
        let xml = r##"<pdf2xml><page width="900" height="1200">
            <text top="120" left="90" width="450" height="36"><a href="book.html#3">Jump</a></text>
            <text top="150" left="90" width="80" height="30"><a href="#5">Next</a></text>
            <text top="180" left="90" width="80" height="30"><a href="https://example.org/book.html#4">External</a></text>
            <text top="210" left="90" width="80" height="30"><a href="other.html#4">Other file</a></text>
            <text top="240" left="90" width="80" height="30"><a href="#19">Out of range</a></text>
            </page></pdf2xml>"##;
        let links = parse_annotations(xml.as_bytes(), "book", 1, 6);
        assert_eq!(
            links.iter().map(|link| link.target).collect::<Vec<_>>(),
            [3, 5]
        );
        assert_eq!(links[0].bounds.y0, 0.1);
        assert_eq!(links[0].bounds.x1, 0.6);
    }

    #[test]
    fn recognizes_page_and_section_targets_and_rejects_out_of_bounds_or_cross_line() {
        let words = [
            word("page", 0.1, 0.1),
            word("12,", 0.2, 0.1),
            word("(p.5)", 0.3, 0.1),
            word("p.", 0.1, 0.2),
            word("7.", 0.2, 0.2),
            word("Section", 0.1, 0.3),
            word("2.4:", 0.2, 0.3),
            word("2.4", 0.1, 0.4),
            word("page", 0.2, 0.4),
            word("99", 0.3, 0.4),
            word("page", 0.9, 0.5),
            word("8", 0.1, 0.6),
        ];
        let toc = [TocEntry {
            title: "2.4 Memory".to_owned(),
            page: 9,
            depth: 1,
        }];
        let targets: Vec<_> = detect(&words, &toc, 1, 30)
            .into_iter()
            .map(|link| (link.span.start_idx, link.target))
            .collect();
        // The explicit section and the stand-alone section number are both discoverable.
        assert_eq!(targets, [(0, 12), (2, 5), (3, 7), (5, 9), (7, 9)]);
        let mut duplicate = toc.to_vec();
        duplicate.push(TocEntry {
            title: "2.4 Another chapter".to_owned(),
            page: 18,
            depth: 1,
        });
        assert_eq!(detect(&words, &duplicate, 1, 30).len(), 3);
    }
}

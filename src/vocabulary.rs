use eframe::egui::{self, RichText};

use crate::storage::VocabEntry;

use super::SmartPdfReaderApp;

pub fn english_term(text: &str) -> Option<&str> {
    let word = crate::reader_canvas::single_word(text)?;
    (word.bytes().any(|byte| byte.is_ascii_alphabetic())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')))
    .then_some(word)
}

pub fn sentence_at(source: &str, offset: usize) -> String {
    let leading = &source[..offset];
    let trailing = &source[offset..];
    let end_of_sentence = |c: char| matches!(c, '.' | '!' | '?' | '؟' | '\n');
    let start = leading.rfind(end_of_sentence).map_or(0, |index| {
        index
            + leading[index..]
                .chars()
                .next()
                .expect("boundary character")
                .len_utf8()
    });
    let end = trailing
        .find(end_of_sentence)
        .map_or(source.len(), |index| {
            offset
                + index
                + trailing[index..]
                    .chars()
                    .next()
                    .expect("boundary character")
                    .len_utf8()
        });
    plain(&source[start..end]).chars().take(480).collect()
}

fn plain(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn anki_tsv(entries: &[VocabEntry]) -> String {
    let mut export = String::new();
    for entry in entries {
        let front = plain(&entry.term);
        let mut back = plain(&entry.meaning_fa);
        for detail in [plain(&entry.context_sentence), source_label(entry)] {
            if !detail.is_empty() {
                back.push_str(" · ");
                back.push_str(&detail);
            }
        }
        append_cell(&mut export, &front);
        export.push('\t');
        append_cell(&mut export, &back);
        export.push('\n');
    }
    export
}

fn append_cell(output: &mut String, value: &str) {
    if value.contains('"') {
        output.push('"');
        output.push_str(&value.replace('"', "\"\""));
        output.push('"');
    } else {
        output.push_str(value);
    }
}

fn source_label(entry: &VocabEntry) -> String {
    let title = plain(&entry.book_title);
    if title.is_empty() {
        String::new()
    } else {
        format!("{title} (p. {})", entry.page)
    }
}

fn markdown(entries: &[VocabEntry]) -> String {
    let escape = |text: &str| plain(text).replace('\\', "\\\\").replace('|', "\\|");
    let mut export =
        "# Vocabulary\n\n| Word | Persian | Context | Source |\n| --- | --- | --- | --- |\n"
            .to_owned();
    for entry in entries {
        export.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            escape(&entry.term),
            escape(&entry.meaning_fa),
            escape(&entry.context_sentence),
            escape(&source_label(entry))
        ));
    }
    export
}

impl SmartPdfReaderApp {
    pub(super) fn save_word(
        &mut self,
        term: &str,
        meaning: &str,
        page: usize,
        from_selection: bool,
    ) {
        let Some(term) = english_term(term) else {
            return;
        };
        if meaning.trim().is_empty() {
            return;
        }
        let tab = &self.tabs[self.active_tab];
        let selected = tab
            .text_selection
            .filter(|span| from_selection && span.page == page);
        let context_sentence = if let Some((words, index)) = selected.and_then(|span| {
            tab.word_cache
                .get(&page)
                .map(|words| (words, span.start_idx.min(span.end_idx)))
        }) {
            let mut paragraph = String::new();
            let mut offset = 0;
            for (at, word) in words
                .iter()
                .enumerate()
                .take(index.saturating_add(64))
                .skip(index.saturating_sub(64))
            {
                if !paragraph.is_empty() {
                    paragraph.push(' ');
                }
                if at == index {
                    offset = paragraph.len();
                }
                paragraph.push_str(&word.text);
            }
            sentence_at(&paragraph, offset)
        } else if tab.page == page {
            // Search a normalized ASCII copy. ASCII case conversion preserves byte offsets.
            let source = &tab.page_text;
            let lowered = source.to_ascii_lowercase();
            lowered
                .match_indices(&term.to_ascii_lowercase())
                .find(|(offset, matched)| {
                    let word_byte =
                        |ch: u8| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-');
                    let before = offset
                        .checked_sub(1)
                        .and_then(|index| lowered.as_bytes().get(index));
                    let after = lowered.as_bytes().get(offset + matched.len());
                    !before.is_some_and(|&ch| word_byte(ch))
                        && !after.is_some_and(|&ch| word_byte(ch))
                })
                .map_or_else(String::new, |(offset, _)| sentence_at(source, offset))
        } else {
            String::new()
        };
        let entry = VocabEntry {
            term: term.to_owned(),
            meaning_fa: meaning.trim().to_owned(),
            context_sentence,
            book_title: tab.title.clone(),
            page,
        };
        if self.state.vocabulary.iter().any(|existing| {
            existing.term.eq_ignore_ascii_case(&entry.term)
                && existing.meaning_fa == entry.meaning_fa
                && existing.book_title == entry.book_title
                && existing.page == entry.page
        }) {
            self.status_msg = format!("{term} is already saved from this page.");
            return;
        }
        self.state.vocabulary.push(entry);
        self.save_state();
        self.status_msg = format!("Saved {term} to Vocab.");
    }

    pub(super) fn draw_dictionary(&mut self, ui: &mut egui::Ui) {
        ui.label("Offline English to Persian dictionary");
        let tab = &mut self.tabs[self.active_tab];
        if ui
            .add(egui::TextEdit::singleline(&mut tab.lookup_query).hint_text("English term"))
            .changed()
        {
            tab.dictionary_meaning.clear();
        }
        let Some(term) = english_term(&tab.lookup_query).map(str::to_owned) else {
            return;
        };
        let page = tab.page;
        let meaning = if let Some((fa, note)) = crate::dictionary::lookup_en_fa(&term) {
            super::draw_persian(ui, &format!("{fa} ({note})"));
            fa.to_owned()
        } else {
            ui.small("No offline entry. Add a Persian meaning to save this word.");
            ui.add(
                egui::TextEdit::singleline(&mut tab.dictionary_meaning)
                    .hint_text("Persian meaning"),
            );
            tab.dictionary_meaning.clone()
        };
        if ui
            .add_enabled(!meaning.trim().is_empty(), egui::Button::new("Save Word"))
            .clicked()
        {
            let from_selection = english_term(&tab.selected_text)
                .is_some_and(|word| word.eq_ignore_ascii_case(&term));
            let page = if from_selection {
                tab.text_selection.map_or(page, |span| span.page)
            } else {
                page
            };
            self.save_word(&term, &meaning, page, from_selection);
        }
    }

    pub(super) fn draw_vocabulary(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut self.vocab_filter).hint_text("Search vocabulary"));
        ui.horizontal_wrapped(|ui| {
            for (name, ext, encode) in [
                (
                    "Export Anki (.tsv)",
                    "tsv",
                    anki_tsv as fn(&[VocabEntry]) -> String,
                ),
                ("Export Markdown", "md", markdown),
            ] {
                if ui
                    .add_enabled(!self.state.vocabulary.is_empty(), egui::Button::new(name))
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format!("vocabulary.{ext}"))
                        .add_filter(name, &[ext])
                        .save_file()
                    {
                        self.status_msg = match std::fs::write(path, encode(&self.state.vocabulary))
                        {
                            Ok(()) => "Vocabulary exported.".to_owned(),
                            Err(err) => format!("Could not export vocabulary: {err}"),
                        };
                    }
                }
            }
        });
        if self.state.vocabulary.is_empty() {
            ui.small("Save a word from the dictionary or a word selection.");
            return;
        }
        let query = self.vocab_filter.to_lowercase();
        let mut delete = None;
        egui::ScrollArea::vertical()
            .id_salt("vocabulary-list")
            .show(ui, |ui| {
                for (index, entry) in self.state.vocabulary.iter().enumerate().rev() {
                    if ![
                        &entry.term,
                        &entry.meaning_fa,
                        &entry.context_sentence,
                        &entry.book_title,
                    ]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
                    {
                        continue;
                    }
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&entry.term).strong());
                            if ui.small_button("Delete").clicked() {
                                delete = Some(index);
                            }
                        });
                        super::draw_persian(ui, &entry.meaning_fa);
                        if !entry.context_sentence.is_empty() {
                            super::draw_persian(ui, &entry.context_sentence);
                        }
                        ui.small(crate::persian_bidi::reorder_line_for_egui(&source_label(
                            entry,
                        )));
                        ui.separator();
                    });
                }
            });
        if let Some(index) = delete {
            self.state.vocabulary.remove(index);
            self.save_state();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anki_export_has_two_lf_delimited_utf8_fields_per_note() {
        let entry = VocabEntry {
            term: "pointer\t".into(),
            meaning_fa: "اشاره‌گر\r\nآدرس".into(),
            context_sentence: "A pointer\tholds an address.\n".into(),
            book_title: "Learn C\r".into(),
            page: 12,
        };
        let output = anki_tsv(&[entry.clone(), entry]);
        assert_eq!(output.lines().count(), 2);
        assert!(output.lines().all(|line| line.split('\t').count() == 2));
        assert_eq!(
            output.lines().next().unwrap(),
            "pointer\tاشاره‌گر آدرس · A pointer holds an address. · Learn C (p. 12)"
        );
    }

    #[test]
    fn anki_escapes_quotes_in_the_meaning() {
        let entry = VocabEntry {
            term: "pointer".into(),
            meaning_fa: "\"اشاره‌گر\"".into(),
            ..Default::default()
        };
        assert_eq!(anki_tsv(&[entry]), "pointer\t\"\"\"اشاره‌گر\"\"\"\n");
    }

    #[test]
    fn extracts_the_sentence_containing_the_selected_occurrence() {
        let text = "قبلی؟ A pointer holds an address. Read the next page.";
        assert_eq!(
            sentence_at(text, text.find("pointer").unwrap()),
            "A pointer holds an address."
        );
        assert_eq!(english_term("pointer."), Some("pointer"));
        assert_eq!(english_term("حافظه"), None);
    }
}

use super::*;

pub(super) struct BookTab {
    pub(super) current_book: Option<PathBuf>,
    pub(super) document_id: u64,
    pub(super) epub: Option<Arc<EpubBook>>,
    pub(super) epub_view: EpubView,
    pub(super) jump_history: JumpHistory,
    pub(super) title: String,
    pub(super) page: usize,
    pub(super) page_count: usize,
    pub(super) page_aspect_ratio: f32,
    pub(super) page_input: String,
    pub(super) pending_scroll_to_page: Option<usize>,
    pub(super) notebook_jump: Option<(usize, usize)>,
    pub(super) raw_cache: HashMap<(usize, u32), RawRenderedPage>,
    pub(super) tex_cache: HashMap<(usize, u32, EyeCareProfile), egui::TextureHandle>,
    pub(super) in_flight_renders: HashSet<(usize, u32)>,
    pub(super) page_aspects: HashMap<usize, f32>,
    pub(super) desired_render_width: u32,
    pub(super) raster_generation: u64,
    pub(super) zoom_percent: f32,
    pub(super) canvas_geometry: Option<CanvasGeometry>,
    pub(super) canvas_offset: Vec2,
    pub(super) drawn_offset_y: f32,
    pub(super) canvas_page_tops: Vec<f32>,
    pub(super) page_metrics_dirty: bool,
    pub(super) thumbnail_jump: bool,
    pub(super) pan_button: Option<egui::PointerButton>,
    pub(super) zoom_wheel_active: bool,
    pub(super) pending_zoom_save: Option<Instant>,
    pub(super) word_cache: HashMap<usize, Vec<WordBox>>,
    pub(super) in_flight_words: HashSet<usize>,
    pub(super) page_references: HashMap<usize, Vec<pdf_references::PageReference>>,
    pub(super) annotated_links: HashMap<usize, Vec<pdf_references::AnnotatedLink>>,
    pub(super) text_selection: Option<TextSelection>,
    pub(super) selection_drag_page: Option<usize>,
    pub(super) selected_text: String,
    pub(super) selection_popup: Option<SelectionPopup>,
    pub(super) popup_id: u64,
    pub(super) left_tab: LeftTab,
    pub(super) toc_entries: Vec<TocEntry>,
    pub(super) toc_expanded: HashSet<usize>,
    pub(super) toc_loading: bool,
    pub(super) toc_filter: String,
    pub(super) thumbnails: HashMap<usize, Option<Thumbnail>>,
    pub(super) in_flight_thumbnails: HashSet<(u64, usize)>,
    pub(super) page_text: String,
    pub(super) page_text_for_page: usize,
    pub(super) extracted_text_ready: bool,
    pub(super) selection_text: String,
    pub(super) translation_output: String,
    pub(super) translating: bool,
    pub(super) search_open: bool,
    pub(super) search_query: String,
    pub(super) search_id: u64,
    pub(super) search_hits: Vec<usize>,
    pub(super) lookup_query: String,
    pub(super) note_draft: String,
    pub(super) note_color: HighlightColor,
    pub(super) focused_note: Option<usize>,
    pub(super) fit_width: bool,
    pub(super) layout: PageLayout,
    pub(super) pending_search_jump: Option<usize>,
    pub(super) bilingual_split: bool,
    pub(super) pdf_figures: Option<pdf_figures::PdfFigures>,
    pub(super) persian_anchor: Option<bilingual::PersianAnchor>,
    pub(super) bilingual_fraction: f32,
    pub(super) dictionary_meaning: String,
    pub(super) ocr_consent_page: Option<usize>,
}

impl BookTab {
    pub(super) fn ready_pdf_text(&self, page: usize) -> Option<&str> {
        (self.epub.is_none()
            && self.page_text_for_page == page
            && self.extracted_text_ready
            && self.word_cache.contains_key(&page))
        .then_some(&self.page_text)
        .map(String::as_str)
    }

    pub(super) fn apply_page_text(&mut self, text: String) {
        self.extracted_text_ready = true;
        self.pdf_figures = None;
        if self.selected_text.is_empty()
            && (self.selection_text.is_empty() || self.selection_text == self.page_text)
        {
            self.selection_text.clone_from(&text);
        }
        self.page_text = text;
    }

    pub(super) fn new(document_id: u64, state: &AppState) -> Self {
        Self {
            current_book: None,
            document_id,
            epub: None,
            epub_view: EpubView::default(),
            jump_history: JumpHistory::default(),
            title: "Betelgeuse".to_string(),
            page: 1,
            page_count: 1,
            page_aspect_ratio: 1.294,
            page_input: "1".to_string(),
            pending_scroll_to_page: None,
            notebook_jump: None,
            raw_cache: HashMap::new(),
            tex_cache: HashMap::new(),
            in_flight_renders: HashSet::new(),
            page_aspects: HashMap::new(),
            desired_render_width: 1280,
            raster_generation: 0,
            zoom_percent: state.zoom_percent as f32,
            canvas_geometry: None,
            canvas_offset: Vec2::ZERO,
            drawn_offset_y: 0.0,
            canvas_page_tops: Vec::new(),
            page_metrics_dirty: true,
            thumbnail_jump: false,
            pan_button: None,
            zoom_wheel_active: false,
            pending_zoom_save: None,
            word_cache: HashMap::new(),
            in_flight_words: HashSet::new(),
            page_references: HashMap::new(),
            annotated_links: HashMap::new(),
            text_selection: None,
            selection_drag_page: None,
            selected_text: String::new(),
            selection_popup: None,
            popup_id: 0,
            left_tab: LeftTab::Toc,
            toc_entries: Vec::new(),
            toc_expanded: HashSet::new(),
            toc_loading: false,
            toc_filter: String::new(),
            thumbnails: HashMap::new(),
            in_flight_thumbnails: HashSet::new(),
            page_text: String::new(),
            page_text_for_page: 0,
            extracted_text_ready: false,
            selection_text: String::new(),
            translation_output: String::new(),
            translating: false,
            search_open: false,
            search_query: String::new(),
            search_id: 0,
            search_hits: Vec::new(),
            lookup_query: String::new(),
            note_draft: String::new(),
            note_color: HighlightColor::Yellow,
            focused_note: None,
            fit_width: state.fit_width,
            layout: if state.two_page {
                PageLayout::TwoPage
            } else if state.continuous_scroll {
                PageLayout::Continuous
            } else {
                PageLayout::Single
            },
            pending_search_jump: None,
            bilingual_split: false,
            pdf_figures: None,
            persian_anchor: None,
            bilingual_fraction: 0.5,
            dictionary_meaning: String::new(),
            ocr_consent_page: None,
        }
    }
}

impl SmartPdfReaderApp {
    pub(super) fn book_index(&self, document_id: u64) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.document_id == document_id)
    }

    pub(super) fn show_library(&mut self) {
        self.activate_tab(0);
    }

    pub(super) fn activate_tab(&mut self, index: usize) {
        if index == self.active_tab || index >= self.tabs.len() {
            return;
        }
        self.leave_tab();
        self.active_tab = index;
        self.resume_tab();
    }

    fn leave_tab(&mut self) {
        self.stop_preparing();
        self.stop_read_aloud();
        let tab = &mut self.tabs[self.active_tab];
        // The inactive tab holds its geometry and selection. Raster pixels are rebuilt on return.
        tab.epub_view.textures.clear();
        tab.tex_cache.clear();
        tab.raw_cache.clear();
        tab.in_flight_renders.clear();
        tab.raster_generation = tab.raster_generation.wrapping_add(1);
        tab.pan_button = None;
        tab.selection_drag_page = None;
        tab.zoom_wheel_active = false;
        self.save_state();
    }

    fn resume_tab(&mut self) {
        self.reading_clock.switch_book(Instant::now());
        self.reading_dirty = false;
        self.status_msg.clear();
        if let Some(page) = self.tabs[self.active_tab].pending_search_jump.take() {
            self.jump_to(page);
        }
    }

    pub(super) fn close_tab(&mut self, index: usize) {
        if index == 0 || index >= self.tabs.len() {
            return;
        }
        if index == self.active_tab {
            self.leave_tab();
            self.tabs.remove(index);
            self.active_tab = index.min(self.tabs.len() - 1);
            self.resume_tab();
        } else {
            self.tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
        }
        self.save_state();
    }

    pub(super) fn cycle_tabs(&mut self, backwards: bool) {
        let last = self.tabs.len() - 1;
        if last == 0 {
            return;
        }
        let next = if backwards {
            if self.active_tab <= 1 {
                last
            } else {
                self.active_tab - 1
            }
        } else if self.active_tab == last {
            1
        } else {
            self.active_tab + 1
        };
        self.activate_tab(next);
    }

    pub(super) fn draw_tab_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("book-tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .small_button("+ Open")
                    .on_hover_text("Open another book")
                    .clicked()
                {
                    self.pick_book();
                }
                if ui
                    .selectable_label(self.active_tab == 0, "Library")
                    .clicked()
                {
                    self.show_library();
                }
                if self.tabs.len() <= 1 {
                    return;
                }
                ui.separator();
                let mut activate = None;
                let mut close = None;
                egui::ScrollArea::horizontal()
                    .id_salt("open-books")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (index, tab) in self.tabs.iter().enumerate().skip(1) {
                                ui.push_id(tab.document_id, |ui| {
                                    let title = persian_bidi::reorder_line_for_egui(&tab.title);
                                    if ui
                                        .add_sized(
                                            [145.0, 24.0],
                                            egui::Button::new(&title)
                                                .selected(index == self.active_tab)
                                                .truncate(),
                                        )
                                        .on_hover_text(title)
                                        .clicked()
                                    {
                                        activate = Some(index);
                                    }
                                    if ui
                                        .small_button("x")
                                        .on_hover_text(format!("Close {}", tab.title))
                                        .clicked()
                                    {
                                        close = Some(index);
                                    }
                                });
                            }
                        });
                    });
                if let Some(index) = activate {
                    self.activate_tab(index);
                }
                if let Some(index) = close {
                    self.close_tab(index);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_tabs(ctx: &egui::Context, name: &str) -> SmartPdfReaderApp {
        let directory =
            std::env::temp_dir().join(format!("reader-tabs-{}-{name}", std::process::id()));
        let mut app =
            SmartPdfReaderApp::with_state(ctx, AppState::default(), directory.join("state.json"));
        for (id, path, page) in [(1, "systems.pdf", 4), (2, "memory.epub", 7)] {
            let mut tab = BookTab::new(id, &app.state);
            tab.current_book = Some(path.into());
            tab.title = path.to_owned();
            tab.page = page;
            tab.page_count = 20;
            tab.page_text_for_page = page;
            tab.page_input = page.to_string();
            app.tabs.push(tab);
        }
        app
    }

    #[test]
    fn ctrl_tab_and_ctrl_w_keep_each_books_position_and_selection() {
        let ctx = egui::Context::default();
        let mut app = app_with_tabs(&ctx, "shortcuts");
        app.activate_tab(1);
        app.tabs[1].zoom_percent = 165.0;
        app.tabs[1].fit_width = false;
        app.tabs[1].canvas_offset = Vec2::new(19.0, 212.0);
        app.tabs[1].search_hits = vec![4, 8];
        app.tabs[1].selected_text = "pointer".to_owned();
        app.tabs[1].text_selection = Some(TextSelection {
            page: 4,
            start_idx: 6,
            end_idx: 6,
        });
        app.tabs[1].toc_entries = vec![TocEntry {
            title: "Memory".into(),
            page: 4,
            depth: 0,
        }];
        let key = |ctx: &egui::Context, app: &mut SmartPdfReaderApp, key, modifiers| {
            let _ = ctx.run(
                egui::RawInput {
                    modifiers,
                    events: vec![
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        },
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers,
                        },
                    ],
                    ..egui::RawInput::default()
                },
                |ctx| app.handle_reading_shortcuts(ctx),
            );
        };
        key(&ctx, &mut app, egui::Key::Tab, egui::Modifiers::CTRL);
        assert_eq!(app.active_tab, 2);
        assert_eq!(app.tabs[2].page, 7);
        app.show_library();
        assert_eq!(app.tabs.len(), 3);
        app.activate_tab(2);
        key(&ctx, &mut app, egui::Key::W, egui::Modifiers::CTRL);
        assert_eq!(app.active_tab, 1);
        let first = &app.tabs[1];
        assert_eq!(first.page, 4);
        assert_eq!(first.zoom_percent, 165.0);
        assert!(!first.fit_width);
        assert_eq!(first.canvas_offset, Vec2::new(19.0, 212.0));
        assert_eq!(first.search_hits, [4, 8]);
        assert_eq!(first.selected_text, "pointer");
        assert_eq!(first.text_selection.unwrap().start_idx, 6);
        assert_eq!(first.toc_entries[0].title, "Memory");
        key(&ctx, &mut app, egui::Key::W, egui::Modifiers::CTRL);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs.len(), 1);
    }

    #[test]
    fn worker_results_update_inactive_books_without_touching_the_visible_one() {
        let ctx = egui::Context::default();
        let mut app = app_with_tabs(&ctx, "workers");
        app.activate_tab(2);
        app.tabs[2].page_text = "Current chapter".to_owned();
        app.tabs[1].translating = true;
        let destination = PathBuf::from("systems.pdf");
        let translation = "متن فارسی".to_owned();
        for event in [
            BgEvent::OcrReady {
                path: destination.clone(),
                page: 4,
                result: Ok("Recognized pointer".to_owned()),
            },
            BgEvent::PageTextReady {
                document_id: 1,
                page: 4,
                text: String::new(),
            },
            BgEvent::Translated(
                TranslationTarget {
                    document_id: 1,
                    path: destination,
                    page: 4,
                    cache_page: true,
                    engine: "LibreTranslate".to_owned(),
                },
                Ok(translation.clone()),
            ),
        ] {
            app.bg_tx.send(event).unwrap();
        }
        app.poll_background(&ctx);
        assert!(!app.tabs[1].translating);
        assert_eq!(app.tabs[1].page_text, "Recognized pointer");
        assert_eq!(app.tabs[2].page_text, "Current chapter");
        assert_eq!(app.state.books["systems.pdf"].translations[&4], translation);
        assert!(app.tabs[2].translation_output.is_empty());
        app.close_tab(1);
        assert_eq!(app.active_tab, 1);
        assert_eq!(app.tabs[1].document_id, 2);
        app.bg_tx
            .send(BgEvent::PageTextReady {
                document_id: 1,
                page: 7,
                text: "Stale".to_owned(),
            })
            .unwrap();
        app.poll_background(&ctx);
        assert_eq!(app.tabs[1].page_text, "Current chapter");
    }
}

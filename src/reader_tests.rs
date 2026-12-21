use super::*;
use crate::reader_canvas::{single_word, slot_index, spread_pages};

#[test]
fn embedded_fonts_rasterize_ascii_and_shaped_persian() {
    let ctx = egui::Context::default();
    install_ui_and_persian_fonts(&ctx);

    let mut definitions = egui::FontDefinitions::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        definitions = ctx.fonts(|fonts| fonts.lock().fonts.definitions().clone());
    });
    let defaults = egui::FontDefinitions::default();
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let registered = &definitions.families[&family];
        assert_eq!(&registered[..2], ["NotoSans", "Vazirmatn"]);
        assert_eq!(&registered[2..], defaults.families[&family]);
    }

    let ascii: String = (' '..='~').collect();
    let persian = persian_bidi::reorder_line_for_egui("سلام، می‌شود");
    for form in ['\u{FEE3}', '\u{FBFD}', '\u{FEFC}'] {
        assert!(
            persian.contains(form),
            "shaper omitted U+{:04X}",
            form as u32
        );
    }

    // Test each face by itself so egui's fallback cannot supply a missing glyph.
    for (name, samples) in [
        ("NotoSans", &[ascii.as_str()][..]),
        ("Vazirmatn", &[ascii.as_str(), persian.as_str()][..]),
    ] {
        let bytes = definitions.font_data[name].font.as_ref();
        assert!(bytes.len() >= 12, "{name} has a truncated font header");
        assert!(matches!(&bytes[..4], b"\0\x01\0\0" | b"OTTO"));

        let family = egui::FontFamily::Name(name.into());
        definitions
            .families
            .insert(family.clone(), vec![name.to_owned()]);
        let font_id = egui::FontId::new(24.0, family);
        ctx.set_fonts(definitions.clone());
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                for &sample in samples {
                    {
                        let mut font_cache = fonts.lock();
                        let characters = font_cache.fonts.font(&font_id).characters();
                        for ch in sample.chars() {
                            assert!(
                                characters.contains_key(&ch),
                                "{name} lacks U+{:04X}",
                                ch as u32
                            );
                        }
                    }
                    let text = fonts.layout_no_wrap(
                        sample.to_owned(),
                        font_id.clone(),
                        egui::Color32::WHITE,
                    );
                    for glyph in &text.rows[0].glyphs {
                        assert!(glyph.advance_width > 0.0, "{name}: {}", glyph.chr);
                        assert!(
                            glyph.chr.is_whitespace() || !glyph.uv_rect.is_nothing(),
                            "{name}: {} has no rasterized glyph",
                            glyph.chr
                        );
                    }
                }
            });
        });
    }
}

#[test]
fn pairs_even_and_odd_pages_and_keeps_an_unpaired_last_page() {
    assert_eq!(spread_pages(1, 8), 1..=2);
    assert_eq!(spread_pages(2, 8), 1..=2);
    assert_eq!(spread_pages(4, 8), 3..=4);
    assert_eq!(spread_pages(8, 8), 7..=8);
    assert_eq!(spread_pages(5, 5), 5..=5);
    assert_eq!(spread_pages(1, 1), 1..=1);
}

#[test]
fn finds_slots_and_normalizes_only_single_word_selections() {
    let tops = [0.0, 150.0, 410.0, 700.0];
    assert_eq!(slot_index(&tops, 149.0), 0);
    assert_eq!(slot_index(&tops, 150.0), 1);
    assert_eq!(slot_index(&tops, 700.0), 2);
    assert_eq!(single_word("  (pointer), "), Some("pointer"));
    assert_eq!(single_word("foo_bar"), Some("foo_bar"));
    assert_eq!(single_word("two words"), None);
    assert_eq!(single_word("…"), None);
}

struct ReaderTest {
    ctx: egui::Context,
    app: SmartPdfReaderApp,
    state_path: PathBuf,
    time: f64,
}

impl ReaderTest {
    fn new(name: &str, two_page: bool) -> Self {
        let ctx = egui::Context::default();
        let state_path = std::env::temp_dir().join(format!(
            "betelgeuse-test-{}-{name}.json",
            std::process::id()
        ));
        let mut app = SmartPdfReaderApp::with_state(
            &ctx,
            AppState {
                two_page,
                continuous_scroll: false,
                toc_open: false,
                ..AppState::default()
            },
            state_path.clone(),
        );
        app.side_open = false;
        app.tabs[app.active_tab].current_book = Some(PathBuf::from("test.pdf"));
        app.tabs[app.active_tab].page_count = 2;
        app.tabs[app.active_tab]
            .in_flight_renders
            .extend([(10, 0), (11, 0), (12, 0)]);
        app.tabs[app.active_tab].page_text_for_page = 2;
        for (page, term) in [(1, "memory"), (2, "pointer")] {
            app.tabs[app.active_tab].word_cache.insert(
                page,
                vec![
                    WordBox {
                        text: term.to_owned(),
                        x0: 0.10,
                        y0: 0.10,
                        x1: 0.20,
                        y1: 0.14,
                        continuations: Vec::new(),
                    },
                    WordBox {
                        text: "buffer".to_owned(),
                        x0: 0.10,
                        y0: 0.18,
                        x1: 0.20,
                        y1: 0.22,
                        continuations: Vec::new(),
                    },
                ],
            );
            app.tabs[app.active_tab].raw_cache.insert(
                (page, 640),
                RawRenderedPage {
                    width: 8,
                    height: 10,
                    rgba: vec![255; 8 * 10 * 4],
                    crop: CropBounds::default(),
                },
            );
            app.tabs[app.active_tab].page_aspects.insert(page, 1.25);
        }
        Self {
            ctx,
            app,
            state_path,
            time: 0.0,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) -> egui::FullOutput {
        self.time += 0.05;
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 640.0))),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                self.app.handle_reading_shortcuts(ctx);
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(ctx, |ui| {
                        self.app.draw_canvas(ctx, ui, EyeTone::SepiaBook.palette());
                    });
                self.app.draw_selection_popup(ctx);
            },
        )
    }

    fn mouse(&mut self, pos: Pos2, button: egui::PointerButton, pressed: bool) {
        self.frame(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            egui::Modifiers::NONE,
        );
    }
}

impl Drop for ReaderTest {
    fn drop(&mut self) {
        // Flush the test state before removing the isolated file.
        let replacement = StateWriter::new(self.state_path.clone(), |_, _| {});
        drop(std::mem::replace(&mut self.app.state_writer, replacement));
        let _ = std::fs::remove_file(&self.state_path);
    }
}

#[test]
fn selects_words_on_both_pages_and_keeps_popup_in_zen() {
    let mut test = ReaderTest::new("selection", true);
    let primary = egui::PointerButton::Primary;
    let none = egui::Modifiers::NONE;
    test.frame(vec![], none);
    test.frame(vec![], none);

    let left = Pos2::new(106.0, 110.0);
    let right = Pos2::new(785.0, 110.0);
    for _ in 0..2 {
        test.mouse(right, primary, true);
        test.mouse(right, primary, false);
    }
    let popup = test.app.tabs[test.app.active_tab]
        .selection_popup
        .as_ref()
        .unwrap();
    assert_eq!(popup.text, "pointer");
    assert_eq!(test.app.tabs[test.app.active_tab].page, 2);
    assert!(!test.app.side_open);
    assert!(!test.app.state.toc_open);

    test.mouse(left, primary, true);
    let end = Pos2::new(left.x, 170.0);
    test.frame(vec![egui::Event::PointerMoved(end)], none);
    test.mouse(end, primary, false);
    assert_eq!(
        test.app.tabs[test.app.active_tab]
            .selection_popup
            .as_ref()
            .unwrap()
            .text,
        "memory buffer"
    );
    assert_eq!(test.app.tabs[test.app.active_tab].page, 1);

    let output = test.frame(vec![egui::Event::Copy], egui::Modifiers::CTRL);
    assert_eq!(output.platform_output.copied_text, "memory buffer");
}

#[test]
fn ctrl_wheel_and_both_pan_gestures_move_the_reader_without_selecting() {
    let mut test = ReaderTest::new("gestures", false);
    let none = egui::Modifiers::NONE;
    let center = Pos2::new(680.0, 300.0);
    test.frame(vec![], none);
    test.frame(vec![egui::Event::PointerMoved(center)], none);
    test.frame(
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, 3.0),
            modifiers: egui::Modifiers::CTRL,
        }],
        egui::Modifiers::CTRL,
    );
    for _ in 0..10 {
        test.frame(vec![], none);
    }
    assert!(!test.app.state.fit_width);
    assert!(
        test.app.tabs[test.app.active_tab].zoom_percent > 178.0
            && test.app.tabs[test.app.active_tab].zoom_percent <= ZOOM_MAX
    );

    let start = test.app.tabs[test.app.active_tab].canvas_offset;
    test.mouse(center, egui::PointerButton::Middle, true);
    let after_middle = center - Vec2::new(35.0, 52.0);
    test.frame(vec![egui::Event::PointerMoved(after_middle)], none);
    test.mouse(after_middle, egui::PointerButton::Middle, false);
    assert!(test.app.tabs[test.app.active_tab].canvas_offset.x >= start.x + 34.0);
    assert!(test.app.tabs[test.app.active_tab].canvas_offset.y >= start.y + 51.0);

    test.frame(
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: none,
        }],
        none,
    );
    let start = test.app.tabs[test.app.active_tab].canvas_offset;
    test.mouse(center, egui::PointerButton::Primary, true);
    let after_space = center - Vec2::new(44.0, 60.0);
    test.frame(vec![egui::Event::PointerMoved(after_space)], none);
    test.mouse(after_space, egui::PointerButton::Primary, false);
    assert!(test.app.tabs[test.app.active_tab].canvas_offset.x >= start.x + 43.0);
    assert!(test.app.tabs[test.app.active_tab].canvas_offset.y >= start.y + 59.0);
    assert!(test.app.tabs[test.app.active_tab].text_selection.is_none());
    assert!(test.app.tabs[test.app.active_tab].selection_popup.is_none());
}

#[test]
fn queue_checkpoints_follow_the_original_book_and_survive_restart() {
    let mut test = ReaderTest::new("queue", false);
    let key = "original.pdf".to_owned();
    test.app.translation_queue = Some(TranslationQueue {
        key: key.clone(),
        engine: "qwen".to_owned(),
        started: Instant::now(),
        cancelled: Arc::new(AtomicBool::new(false)),
        total: 2,
        done: 0,
        saved: 0,
        save_error: None,
        pending_saves: 0,
        finished: None,
    });
    test.app
        .update_translation_queue(QueueUpdate::Page(2, Some("نخست".to_owned())));
    test.app.state.toc_open = true;
    test.app.save_state();
    test.app
        .update_translation_queue(QueueUpdate::Page(3, Some("دوم".to_owned())));
    test.app.update_translation_queue(QueueUpdate::Finished {
        cancelled: false,
        error: None,
    });
    assert_eq!(test.app.tabs[test.app.active_tab].translation_output, "");
    // Wait for the two asynchronous checkpoints, then deliver the acknowledgements
    // to the normal UI handler. The worker writes the intermediate snapshot first.
    test.app.finish_translation_queue();
    assert!(test.app.translation_queue.is_some());
    let mut checkpoints = Vec::new();
    let mut events = Vec::new();
    for _ in 0..2 {
        let ev = test.app.bg_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let BgEvent::QueuePageSaved(page, result) = &ev else {
            panic!("Expected a checkpoint")
        };
        assert!(result.is_ok());
        checkpoints.push(*page);
        events.push(ev);
    }
    assert_eq!(checkpoints, [2, 3]);
    for event in events {
        test.app.bg_tx.send(event).unwrap();
    }
    test.app.poll_background(&test.ctx);
    assert!(test.app.translation_queue.is_none());
    let json = std::fs::read_to_string(&test.state_path).unwrap();
    let state: AppState = serde_json::from_str(&json).unwrap();
    assert_eq!(state.books[&key].translations[&2], "نخست");
    assert_eq!(state.books[&key].translated_by[&2], "qwen");
    assert_eq!(state.books[&key].translations[&3], "دوم");
    assert!(state.toc_open);
}

#[test]
fn pdf_reference_click_and_alt_arrows_follow_jump_history() {
    let mut test = ReaderTest::new("jump-history", true);
    test.app.tabs[test.app.active_tab].page = 2;
    let words = test.app.tabs[test.app.active_tab]
        .word_cache
        .get_mut(&2)
        .unwrap();
    words[0].text = "page".to_owned();
    words[1].text = "1".to_owned();
    words[1].x0 = 0.22;
    words[1].x1 = 0.25;
    words[1].y0 = words[0].y0;
    words[1].y1 = words[0].y1;
    let none = egui::Modifiers::NONE;
    test.frame(vec![], none);
    test.frame(vec![], none);
    let point = Pos2::new(785.0, 110.0);
    test.mouse(point, egui::PointerButton::Primary, true);
    test.mouse(point, egui::PointerButton::Primary, false);
    assert_eq!(test.app.tabs[test.app.active_tab].page, 1);
    assert_eq!(
        test.app.tabs[test.app.active_tab].jump_history.back_stack,
        [2]
    );

    let alt = egui::Modifiers::ALT;
    let arrow = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: alt,
    };
    test.frame(vec![arrow(egui::Key::ArrowLeft)], alt);
    assert_eq!(test.app.tabs[test.app.active_tab].page, 2);
    assert_eq!(
        test.app.tabs[test.app.active_tab]
            .jump_history
            .forward_stack,
        [1]
    );
    test.frame(vec![arrow(egui::Key::ArrowRight)], alt);
    assert_eq!(test.app.tabs[test.app.active_tab].page, 1);
}

#[test]
fn highlights_reopen_the_note_and_resolve_only_intact_spans_in_the_crop() {
    use crate::reader_canvas::span_screen_rects;
    use crate::storage::WordSpan;

    let mut test = ReaderTest::new("highlights", true);
    let none = egui::Modifiers::NONE;
    test.frame(vec![], none);
    test.frame(vec![], none);
    let start = Pos2::new(106.0, 110.0);
    let end = Pos2::new(106.0, 170.0);
    test.mouse(start, egui::PointerButton::Primary, true);
    test.frame(vec![egui::Event::PointerMoved(end)], none);
    test.mouse(end, egui::PointerButton::Primary, false);
    test.app.save_selection_highlight(HighlightColor::Green);

    let book = &test.app.state.books["test.pdf"];
    let note = &book.notes[0];
    assert_eq!(note.quote, "memory buffer");
    assert_eq!(note.span, Some(WordSpan::new(0, 1)));
    assert_eq!(note.color, HighlightColor::Green);
    let restored: storage::BookState =
        serde_json::from_str(&serde_json::to_string(book).unwrap()).unwrap();
    assert_eq!(restored.notes[0].span, note.span);
    let words = &test.app.tabs[test.app.active_tab].word_cache[&1];
    let span = highlights::matching_span(note, words).unwrap();
    let crop = CropBounds {
        y0: 0.16,
        ..CropBounds::default()
    };
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
    let marks: Vec<_> = span_screen_rects(words, span, rect, crop).collect();
    assert_eq!(marks.len(), 1);
    assert!((marks[0].min.y - 2.38).abs() < 0.02);
    assert!(highlights::matching_span(note, &words[1..]).is_none());

    test.time += 1.0;
    test.frame(vec![], none);
    test.mouse(start, egui::PointerButton::Primary, true);
    test.mouse(start, egui::PointerButton::Primary, false);
    assert_eq!(test.app.side_tab, SideTab::Notes);
    assert_eq!(test.app.tabs[test.app.active_tab].focused_note, Some(0));
    assert!(test.app.side_open);
}

struct ReaderUi {
    ctx: egui::Context,
    time: f64,
    screen_size: Vec2,
}

impl ReaderUi {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            time: 0.0,
            screen_size: Vec2::new(1360.0, 880.0),
        }
    }

    fn frame(&mut self, app: &mut SmartPdfReaderApp, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.05;
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen_size)),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| app.draw_frame(ctx),
        )
    }

    fn click(&mut self, app: &mut SmartPdfReaderApp, point: Pos2) -> egui::FullOutput {
        let event = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(app, vec![egui::Event::PointerMoved(point), event(true)]);
        self.frame(app, vec![event(false)])
    }
}

fn locate_label(output: &egui::FullOutput, label: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|clipped| {
        if let egui::Shape::Text(galley) = &clipped.shape {
            (galley.galley.text() == label).then(|| galley.visual_bounding_rect().center())
        } else {
            None
        }
    })
}

#[test]
fn compact_toolbar_keeps_navigation_visible_and_groups_book_actions() {
    let mut test = ReaderTest::new("compact-toolbar", false);
    let mut ui = ReaderUi::new(test.ctx.clone());
    ui.screen_size.x = 500.0;
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let contents = locate_label(&frame, "Contents").unwrap();
    for label in ["View", "Translate", "Listen", "Tools"] {
        let position = locate_label(&frame, label).unwrap();
        assert!(
            (position.y - contents.y).abs() < 6.0,
            "{label}: {position:?}"
        );
    }
    for label in [
        "Find",
        "Fullscreen",
        "Fit Width",
        "Listen to original",
        "Bookmark",
    ] {
        assert!(locate_label(&frame, label).is_none());
    }

    ui.click(&mut test.app, locate_label(&frame, "View").unwrap());
    let frame = ui.frame(&mut test.app, vec![]);
    let two_page = locate_label(&frame, "Two-Page").unwrap();
    let frame = ui.click(&mut test.app, two_page);
    assert_eq!(test.app.page_layout(), PageLayout::TwoPage);
    ui.click(&mut test.app, locate_label(&frame, "Tools").unwrap());
    let frame = ui.frame(&mut test.app, vec![]);
    let bookmark = locate_label(&frame, "Bookmark").unwrap();
    ui.click(&mut test.app, bookmark);
    assert!(test.app.is_current_page_bookmarked());

    test.app.tabs[0].epub = Some(Arc::new(epub::EpubBook {
        title: "Sample EPUB".into(),
        chapters: Vec::new(),
        toc: Vec::new(),
        total_words: 0,
    }));
    let frame = ui.frame(&mut test.app, vec![]);
    ui.click(&mut test.app, locate_label(&frame, "View").unwrap());
    let frame = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&frame, "Text size").is_some());
    assert!(locate_label(&frame, "Line spacing").is_some());
    assert!(locate_label(&frame, "Two-Page").is_none());
}

#[test]
fn long_contents_entries_keep_the_pdf_beside_the_sidebar() {
    let mut test = ReaderTest::new("contents-spacing", false);
    test.app.state.toc_open = true;
    test.app.select_layout(PageLayout::Continuous);
    let tab = &mut test.app.tabs[0];
    tab.fit_width = false;
    tab.zoom_percent = 183.0;
    let title =
        "Advanced network programming and interoperability across mixed application deployments";
    tab.toc_entries = vec![
        TocEntry {
            title: "Introduction".into(),
            page: 1,
            depth: 0,
        },
        TocEntry {
            title: title.into(),
            page: 2,
            depth: 4,
        },
    ];
    let mut ui = ReaderUi::new(test.ctx.clone());
    ui.screen_size = Vec2::new(1920.0, 1000.0);
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&frame, title).is_none());
    test.app.tabs[0].toc_filter = "mixed application".into();
    let filtered = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&filtered, title).is_some());
    test.app.tabs[0].toc_filter.clear();
    let collapsed = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&collapsed, title).is_none());
    let expander = collapsed
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "+" && text.pos.x < 45.0 => {
                Some(text.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("chapter expander");
    ui.click(&mut test.app, expander);
    let frame = ui.frame(&mut test.app, vec![]);
    let canvas_left = ui.ctx.available_rect().left();
    assert!(
        (240.0..=255.0).contains(&canvas_left),
        "Contents reserved {canvas_left} points"
    );

    let page_frame = frame
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(frame)
                if frame.rect.width() > 1300.0 && frame.rect.height() > 1000.0 =>
            {
                Some(frame.rect)
            }
            _ => None,
        })
        .expect("PDF page frame");
    assert!((3.0..=7.0).contains(&(page_frame.left() - canvas_left)));
    let title_galley = frame
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == title => Some(text),
            _ => None,
        })
        .expect("Long contents title");
    assert!(title_galley.galley.elided);
    assert!(frame.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text)
            if text.galley.text() == "2" && text.pos.x > 200.0 && text.pos.x < canvas_left)
    }));
    ui.click(&mut test.app, title_galley.visual_bounding_rect().center());
    assert_eq!(test.app.tabs[0].page, 2);
}

#[test]
fn wide_pdf_fit_uses_the_canvas_and_keeps_a_slim_page_gap() {
    let mut test = ReaderTest::new("wide-fit", false);
    test.app.state.toc_open = true;
    test.app.select_layout(PageLayout::Continuous);
    test.app.tabs[0].fit_width = true;
    test.app.tabs[0].page_aspects = [(1, 0.32), (2, 0.32)].into();
    let mut ui = ReaderUi::new(test.ctx.clone());
    ui.screen_size = Vec2::new(1920.0, 1400.0);
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let canvas_left = ui.ctx.available_rect().left();
    let page_frames: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(frame)
                if frame.rect.width() > 1600.0 && (500.0..560.0).contains(&frame.rect.height()) =>
            {
                Some(frame.rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(page_frames.len(), 2);
    for page in &page_frames {
        assert!((3.0..=7.0).contains(&(page.left() - canvas_left)));
        assert!((3.0..=7.0).contains(&(ui.screen_size.x - page.right())));
    }
    assert!((7.0..=9.0).contains(&(page_frames[1].top() - page_frames[0].bottom())));
    assert_eq!(test.app.tabs[0].canvas_offset.x, 0.0);

    let view = locate_label(&frame, "View").unwrap();
    ui.click(&mut test.app, view);
    let menu = ui.frame(&mut test.app, vec![]);
    let original = locate_label(&menu, "Original Colors").unwrap();
    ui.click(&mut test.app, original);
    assert_eq!(test.app.state.eye_tone, EyeTone::OriginalColors);
    assert!(test.app.current_eye_profile().tone.palette().is_dark);
}

#[test]
fn toolbar_toggle_opens_the_split_and_divider_can_be_dragged() {
    let mut test = ReaderTest::new("split-toolbar", false);
    let mut ui = ReaderUi::new(test.ctx.clone());
    let _ = ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let toggle = locate_label(&frame, "Translate").unwrap();
    let frame = ui.click(&mut test.app, toggle);
    let original = locate_label(&frame, "Persian").expect("Right reading pane");
    assert!(test.app.tabs[0].bilingual_split);
    let start = Pos2::new(680.0, 400.0);
    let end = start + Vec2::new(100.0, 0.0);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    ui.frame(
        &mut test.app,
        vec![egui::Event::PointerMoved(start), pointer(start, true)],
    );
    ui.frame(&mut test.app, vec![egui::Event::PointerMoved(end)]);
    let frame = ui.frame(&mut test.app, vec![pointer(end, false)]);
    assert!(test.app.tabs[0].bilingual_fraction > 0.55);
    assert!(locate_label(&frame, "Persian").unwrap().x > original.x + 50.0);
}

#[test]
fn original_colors_keeps_the_study_panel_compact_and_exposes_pdf_geometry_controls() {
    let mut test = ReaderTest::new("original-colors-study-panel", false);
    test.app.side_open = true;
    test.app.side_tab = SideTab::EyeCare;
    test.app.state.eye_tone = EyeTone::OriginalColors;
    test.app.state.brightness_pct = 75;
    test.app.state.warmth_pct = 26;
    let mut ui = ReaderUi::new(test.ctx.clone());
    ui.screen_size = Vec2::new(1920.0, 1040.0);
    let _ = ui.ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ui.screen_size)),
            ..Default::default()
        },
        |ctx| {
            egui::SidePanel::right("study_panel")
                .exact_width(620.0)
                .show(ctx, |_| {});
        },
    );
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let panel_width = ui.screen_size.x - ui.ctx.available_rect().right();
    assert!((270.0..=440.0).contains(&panel_width), "{panel_width}");
    assert!(locate_label(&frame, "Brightness").is_some());
    assert!(locate_label(&frame, "HiDPI supersampling").is_some());
    let crop = locate_label(&frame, "Crop PDF margins").unwrap();
    assert!(locate_label(&frame, "Text contrast").is_none());
    assert!(locate_label(&frame, "Blue-light warmth").is_none());
    ui.click(&mut test.app, crop);
    assert!(test.app.state.auto_crop_margins);

    let frame = ui.frame(&mut test.app, vec![]);
    ui.click(&mut test.app, locate_label(&frame, "Sage").unwrap());
    let frame = ui.frame(&mut test.app, vec![]);
    assert_eq!(test.app.state.eye_tone, EyeTone::SageEyeRest);
    assert_eq!(test.app.state.warmth_pct, 26);
    assert_eq!(test.app.current_eye_profile().brightness_pct, 75);
    assert!(locate_label(&frame, "Text contrast").is_some());
    assert!(locate_label(&frame, "Blue-light warmth").is_some());
    assert!(ui.screen_size.x - ui.ctx.available_rect().right() <= 440.0);
    ui.click(&mut test.app, locate_label(&frame, "Reset").unwrap());
    assert_eq!(test.app.state.brightness_pct, 100);
}

#[test]
fn background_translation_respects_edits_and_page_changes() {
    let mut test = ReaderTest::new("background", false);
    let app = &mut test.app;
    let key = app.current_key_str().unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    let cfg = &mut app.state.translator;
    cfg.backend = TranslatorBackend::BuiltIn;
    cfg.offline_model = file.path().display().to_string();
    cfg.offline_program = cfg.offline_model.clone();
    app.tabs[app.active_tab].page_count = 5;
    app.prepare_from(1);
    assert_eq!(app.prepare_pages, [1, 2, 3]);

    let book = app.state.books.entry(key.clone()).or_default();
    book.translations.insert(1, "edited".into());
    book.translated_by.insert(1, translator::BUILT_IN.into());
    app.preparing = Some(Arc::new(AtomicBool::new(false)));
    app.apply_prepared(
        1,
        "model".into(),
        Some("quick".into()),
        Ok(Some("late".into())),
    );
    assert_eq!(app.state.books[&key].translations[&1], "edited");
    assert_eq!(app.prepare_pages, [2, 3]);

    let cancel = Arc::new(AtomicBool::new(false));
    app.preparing = Some(cancel.clone());
    app.tabs[app.active_tab].bilingual_split = true;
    app.change_location(2, false, false);
    assert!(cancel.load(Ordering::Relaxed));
    app.apply_prepared(
        2,
        translator::BUILT_IN.into(),
        None,
        Ok(Some("late".into())),
    );
    assert!(!app.state.books[&key].translations.contains_key(&2));
    assert_eq!(app.prepare_pages, [2, 3, 4]);
    app.state.translator.improve_in_background = false;
    app.prepare_from(2);
    assert!(app.prepare_pages.is_empty());

    let cancel = Arc::new(AtomicBool::new(false));
    app.preparing = Some(cancel.clone());
    let mut other = BookTab::new(1, &app.state);
    other.current_book = Some("other.pdf".into());
    app.tabs.push(other);
    app.activate_tab(app.tabs.len() - 1);
    assert!(cancel.load(Ordering::Relaxed));
    app.apply_prepared(
        1,
        translator::BUILT_IN.into(),
        None,
        Ok(Some("late".into())),
    );
    assert!(app
        .state
        .books
        .get("other.pdf")
        .is_none_or(|book| book.translations.is_empty()));
}

#[test]
fn whole_book_skips_finished_pages_and_can_redo_those_of_another_engine() {
    let mut test = ReaderTest::new("whole-book", false);
    test.app.tabs[test.app.active_tab].page_count = 4;
    test.app.tabs[test.app.active_tab].page = 2;
    let key = test.app.current_key_str().expect("open book");
    test.app.state.translator.backend = crate::translator::TranslatorBackend::OpenAiCompatible;
    test.app.state.translator.openai_model = "qwen".into();
    let book = test.app.state.books.entry(key).or_default();
    book.translations = [(1, "قدیمی".to_owned()), (3, "خوب".to_owned())].into();
    book.translated_by = [(3, "qwen".to_owned())].into();
    assert_eq!(test.app.pages_to_translate(true), [2, 4]);
    test.app.ai_setup.redo_other_engines = true;
    assert_eq!(test.app.pages_to_translate(true), [2, 4, 1]);
    assert_eq!(test.app.pages_to_translate(false), [4]);
}

#[test]
fn setup_tab_hides_the_key_and_changing_the_service_removes_it() {
    let mut test = ReaderTest::new("ai-setup", false);
    let mut ui = ReaderUi::new(test.ctx.clone());
    test.app.side_open = true;
    test.app.side_tab = SideTab::Settings;
    let translator = &mut test.app.state.translator;
    translator.backend = crate::translator::TranslatorBackend::OpenAiCompatible;
    translator.openai_base_url = "https://openrouter.ai/api/v1".into();
    translator.openai_api_key = "secret-key".into();
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&frame, "secret-key").is_none());
    let provider = locate_label(&frame, "OpenRouter").unwrap();
    ui.click(&mut test.app, provider);
    let frame = ui.frame(&mut test.app, vec![]);
    let other = locate_label(&frame, "LM Studio (this computer)").unwrap();
    ui.click(&mut test.app, other);
    let translator = &test.app.state.translator;
    assert_eq!(translator.openai_base_url, "http://127.0.0.1:1234/v1");
    assert_eq!(translator.openai_api_key, "");
}

#[test]
fn offline_model_setup_says_what_is_missing() {
    let mut test = ReaderTest::new("offline-setup", false);
    let mut ui = ReaderUi::new(test.ctx.clone());
    test.app.side_open = true;
    test.app.side_tab = SideTab::Settings;
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let choice = locate_label(&frame, "Small AI model (offline, from a file)").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    test.app.preparing = Some(cancel.clone());
    ui.click(&mut test.app, choice);
    assert!(cancel.load(Ordering::Relaxed));
    test.app.state.translator.offline_program = "/nowhere/llama-server".into();
    let frame = ui.frame(&mut test.app, vec![]);
    assert!(locate_label(&frame, "1. Model: none chosen").is_some());
    assert!(locate_label(&frame, "2. llama-server: not found").is_some());
    assert_eq!(test.app.state.translator.internet_host(), None);
}

#[test]
fn whole_book_asks_before_it_starts() {
    let mut test = ReaderTest::new("whole-book-confirm", false);
    let mut ui = ReaderUi::new(test.ctx.clone());
    test.app.side_open = true;
    test.app.side_tab = SideTab::Translate;
    ui.frame(&mut test.app, vec![]);
    let frame = ui.frame(&mut test.app, vec![]);
    let button = locate_label(&frame, "Translate whole book").unwrap();
    ui.click(&mut test.app, button);
    let frame = ui.frame(&mut test.app, vec![]);
    assert!(test.app.translation_queue.is_none());
    assert!(locate_label(&frame, "2 pages with LibreTranslate.").is_some());
    assert!(locate_label(&frame, "Start").is_some());
}

#[test]
fn listening_skips_empty_pages_waits_for_translation_and_stops_on_failure() {
    let mut test = ReaderTest::new("listen-book", false);
    let key = test.app.current_key_str().unwrap();
    test.app.tabs[test.app.active_tab].page_count = 2;
    test.app.tabs[test.app.active_tab].page = 1;
    // Pages without letters start no speech program, so the test needs no sound.
    let book = test.app.state.books.entry(key).or_default();
    book.translations = [(1, "۱".to_owned()), (2, "۲".to_owned())].into();
    test.app.listen_persian(&test.ctx);
    assert!(test.app.listening.is_none());
    assert_eq!(test.app.status_msg, "The book is finished.");

    let key = test.app.current_key_str().unwrap();
    test.app
        .state
        .books
        .get_mut(&key)
        .unwrap()
        .translations
        .remove(&2);
    // test.pdf does not exist, so its translation fails without using a server.
    test.app.listen_persian(&test.ctx);
    assert!(test.app.listening.is_some() && test.app.translation_queue.is_some());
    let deadline = Instant::now() + Duration::from_secs(5);
    while test.app.translation_queue.is_some() && Instant::now() < deadline {
        test.app.poll_background(&test.ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    test.app.advance_listening(&test.ctx);
    assert!(test.app.listening.is_none());
    assert!(
        test.app.status_msg.contains("Page 2"),
        "{}",
        test.app.status_msg
    );
}

#[test]
fn the_next_page_is_prepared_once_the_queue_of_this_page_has_closed() {
    let mut test = ReaderTest::new("listen-ahead", false);
    test.app.tabs[0].page_count = 3;
    test.app.tabs[0].page = 1;
    test.app.start_translation_queue(&test.ctx, vec![1]);
    test.app.listen_persian(&test.ctx);
    // The queue of page 1 is still open: nothing new may start.
    test.app.prepare_next_page(&test.ctx);
    assert_eq!(test.app.translation_queue.as_ref().unwrap().total, 1);
    test.app.translation_queue = None;
    test.app.prepare_next_page(&test.ctx);
    assert!(test.app.translation_queue.is_some());
    // The same page is asked for only once.
    test.app.translation_queue = None;
    test.app.prepare_next_page(&test.ctx);
    assert!(test.app.translation_queue.is_none());
}

#[test]
#[ignore = "Set READER_BOOK, READER_PAGE and optionally READER_PNG"]
fn spread_preview() {
    let path = PathBuf::from(std::env::var_os("READER_BOOK").unwrap());
    let page: usize = std::env::var("READER_PAGE").unwrap().parse().unwrap();
    let ctx = egui::Context::default();
    let temp = tempfile::tempdir().unwrap();
    let mut app = SmartPdfReaderApp::with_state(
        &ctx,
        AppState::default(),
        temp.path().join("preview-state.json"),
    );
    let tab = &mut app.tabs[0];
    tab.current_book = Some(path.clone());
    tab.page = page;
    tab.layout = PageLayout::Single;
    tab.bilingual_split = true;
    tab.fit_width = true;
    tab.in_flight_renders.extend([(0, 0), (0, 1), (0, 2)]);
    let book = app
        .state
        .books
        .entry(path.to_string_lossy().into_owned())
        .or_default();
    if epub::is_epub(&path) {
        let epub = epub::open(&path).unwrap();
        let mut count = 0;
        for block in epub.chapters.iter().flat_map(|c| &c.blocks) {
            if let epub::BlockKind::Image {
                path: entry, size, ..
            } = &block.kind
            {
                count += 1;
                if std::env::var_os("CHECK_IMAGES").is_some() {
                    assert_ne!(size.0, 0);
                    assert!(epub::picture(&path, entry).is_some());
                }
            }
        }
        eprintln!("{count} EPUB pictures");
        tab.page_count = epub.chapters.len();
        tab.epub = Some(Arc::new(epub));
        tab.page_text = tab
            .epub
            .as_ref()
            .unwrap()
            .chapter(page)
            .unwrap()
            .text
            .clone();
    } else {
        tab.page_count = page;
        let words = extract_page_words(&path, page);
        tab.page_text = pdf_engine::reading_text(extract_page_text(&path, page).unwrap(), &words);
        tab.word_cache.insert(page, words);
        let raw = render_pdf_page_raw(&path, page, 960, false, false).unwrap();
        tab.page_aspects
            .insert(page, raw.height as f32 / raw.width as f32);
        tab.raw_cache.insert((page, 960), raw);
    }
    tab.extracted_text_ready = true;
    tab.page_text_for_page = page;
    if let Some(file) = std::env::var_os("READER_TEXT") {
        book.translations
            .insert(page, std::fs::read_to_string(file).unwrap());
    }
    if let Ok(scroll) = std::env::var("READER_SCROLL") {
        book.epub_scroll = scroll.parse().unwrap();
    }
    let expect_scan = std::env::var_os("READER_OCR").is_some();
    if expect_scan {
        assert!(app.page_is_scanned());
        let tool = app.ocr_tool.clone().expect("Tesseract is not installed");
        let text = crate::ocr::recognize(&path, page, crate::ocr::OcrEngine::Tesseract(tool))
            .expect("Tesseract could not read the test page");
        println!("OCR recognized {} words", text.split_whitespace().count());
        app.apply_ocr(path.clone(), page, Ok(text.clone()));
        assert!(!app.page_is_scanned());
        assert_eq!(app.cached_ocr_text(), Some(text.as_str()));
        let config = TranslatorConfig {
            backend: TranslatorBackend::BuiltIn,
            ..Default::default()
        };
        let output = translate_page(
            &config,
            &path,
            None,
            Some(&text),
            page,
            &AtomicBool::new(false),
            false,
        )
        .unwrap()
        .unwrap();
        assert!(output.chars().any(crate::persian_bidi::is_persian_arabic));
        app.state
            .books
            .get_mut(path.to_string_lossy().as_ref())
            .unwrap()
            .translations
            .insert(page, output);
    }
    let palette = app.current_eye_profile().tone.palette();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 1200.0));
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(palette.canvas_bg))
                .show(ctx, |ui| app.draw_bilingual(ctx, ui, palette));
        },
    );
    if let Some(figures) = &app.tabs[0].pdf_figures {
        eprintln!("PDF strips {:?}", figures.strips);
    }
    if expect_scan {
        let figures = app.tabs[0].pdf_figures.as_ref().unwrap();
        assert_eq!(
            figures.strips,
            [(0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)))]
        );
    }
    // Software rasterizer for a single frame. Sample egui's font atlas and page textures.
    let mut textures = HashMap::new();
    for (id, delta) in output.textures_delta.set {
        let size = delta.image.size();
        let pixels = match delta.image {
            egui::ImageData::Color(c) => c.pixels.clone(),
            egui::ImageData::Font(f) => f.srgba_pixels(None).collect(),
        };
        textures.insert(id, (size, pixels));
    }
    let mut png = image::RgbImage::new(1440, 1200);
    for shape in ctx.tessellate(output.shapes, output.pixels_per_point) {
        let egui::epaint::Primitive::Mesh(mesh) = shape.primitive else {
            continue;
        };
        let ([w, h], pixels) = &textures[&mesh.texture_id];
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
            let bounds = Rect::from_points(&[a.pos, b.pos, c.pos])
                .intersect(shape.clip_rect)
                .intersect(screen);
            let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
            let det = cross(b.pos - a.pos, c.pos - a.pos);
            if det.abs() < 0.00001 {
                continue;
            }
            for y in bounds.top() as u32..bounds.bottom().ceil() as u32 {
                for x in bounds.left() as u32..bounds.right().ceil() as u32 {
                    let d = Pos2::new(x as f32 + 0.5, y as f32 + 0.5) - a.pos;
                    let u = cross(d, c.pos - a.pos) / det;
                    let v = cross(b.pos - a.pos, d) / det;
                    if u < 0.0 || v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let uv = a.uv + (b.uv - a.uv) * u + (c.uv - a.uv) * v;
                    let tex = pixels[((uv.y * *h as f32) as usize).min(h - 1) * w
                        + ((uv.x * *w as f32) as usize).min(w - 1)];
                    let channel = |i: usize| {
                        tex[i] as f32
                            * (a.color[i] as f32 * (1.0 - u - v)
                                + b.color[i] as f32 * u
                                + c.color[i] as f32 * v)
                            / 255.0
                    };
                    for (i, value) in png.get_pixel_mut(x, y).0.iter_mut().enumerate() {
                        *value = (channel(i) + *value as f32 * (1.0 - channel(3) / 255.0)) as u8;
                    }
                }
            }
        }
    }
    if let Some(file) = std::env::var_os("READER_PNG") {
        png.save_with_format(file, image::ImageFormat::Png).unwrap();
    }
}

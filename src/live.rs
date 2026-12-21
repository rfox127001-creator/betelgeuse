//! Shows each paragraph of a slow translation as soon as it is ready,
//! and tells the translator which paragraph the reader is looking at.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// One per window. It knows the page being translated now.
#[derive(Clone, Default)]
pub struct Live {
    current: Arc<Mutex<Option<Arc<LivePage>>>>,
    /// The page on the screen and its first visible paragraph.
    reading: Arc<Mutex<(usize, usize)>>,
}

impl Live {
    /// A late answer for an earlier page goes to that page's own copy, never to this one.
    pub fn begin(&self, book: &str, page: usize, ctx: &eframe::egui::Context) -> Arc<LivePage> {
        let live = Arc::new(LivePage {
            book: book.to_owned(),
            page,
            reading: self.reading.clone(),
            request: Mutex::default(),
            done: Mutex::default(),
            ctx: ctx.clone(),
        });
        *lock(&self.current) = Some(live.clone());
        live
    }

    pub fn end(&self, page: Option<usize>) {
        let mut current = lock(&self.current);
        if page.is_none_or(|page| current.as_ref().is_some_and(|live| live.page == page)) {
            *current = None;
        }
    }

    pub fn page(&self, book: &str, page: usize) -> Option<Arc<LivePage>> {
        lock(&self.current)
            .clone()
            .filter(|live| live.page == page && live.book == book)
    }

    pub fn set_reading(&self, page: usize, paragraph: usize) {
        *lock(&self.reading) = (page, paragraph);
    }
}

/// How the paragraphs of one request belong to the page.
#[derive(Debug, Default)]
struct Request {
    /// Empty: the request is the whole page.
    places: Vec<usize>,
    labels: BTreeMap<usize, String>,
    formulas: Vec<Vec<String>>,
}

#[derive(Debug)]
pub struct LivePage {
    book: String,
    page: usize,
    reading: Arc<Mutex<(usize, usize)>>,
    request: Mutex<Request>,
    done: Mutex<BTreeMap<usize, String>>,
    ctx: eframe::egui::Context,
}

impl LivePage {
    pub fn set_places(&self, places: &[usize]) {
        let mut request = lock(&self.request);
        request.places = places.to_vec();
        request.formulas.clear();
    }

    pub fn set_labels(&self, labels: BTreeMap<usize, String>) {
        lock(&self.request).labels = labels;
    }

    pub fn set_formulas(&self, formulas: Vec<Vec<String>>) {
        lock(&self.request).formulas = formulas;
    }

    /// Which of the waiting paragraphs comes next: the one being read, then those after it,
    /// and only then those before it.
    pub fn next(&self, waiting: impl Iterator<Item = usize>) -> usize {
        let (page, paragraph) = *lock(&self.reading);
        if page != self.page {
            return 0;
        }
        let request = lock(&self.request);
        waiting
            .map(|index| request.places.get(index).copied().unwrap_or(index))
            .position(|place| place >= paragraph)
            .unwrap_or(0)
    }

    pub fn ready(&self, index: usize, text: &str) {
        let request = lock(&self.request);
        let text = match request.formulas.get(index) {
            Some(kept) if !kept.is_empty() => match crate::libre::restore_marks(text, kept, "mq") {
                Some(text) => text,
                None => return,
            },
            _ => text.to_owned(),
        };
        let place = request.places.get(index).copied().unwrap_or(index);
        let text = match request.labels.get(&place) {
            Some(label) => format!("{label} {text}"),
            None => text,
        };
        drop(request);
        lock(&self.done).insert(place, text);
        self.ctx.request_repaint();
    }

    pub fn paragraphs(&self) -> BTreeMap<usize, String> {
        lock(&self.done).clone()
    }

    pub fn count(&self) -> usize {
        lock(&self.done).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paragraph_being_read_comes_first() {
        let live = Live::default();
        let page = live.begin("book", 3, &Default::default());
        assert_eq!(page.next([0, 1, 2, 3].into_iter()), 0);
        live.set_reading(3, 2);
        assert_eq!(page.next([0, 1, 2, 3].into_iter()), 2);
        assert_eq!(page.next([0, 1, 3].into_iter()), 2);
        assert_eq!(page.next([0, 1].into_iter()), 0);
        // Another page on the screen says nothing about this one.
        live.set_reading(4, 1);
        assert_eq!(page.next([0, 1, 2].into_iter()), 0);
    }

    #[test]
    fn ready_paragraphs_reach_their_own_place_and_page() {
        let live = Live::default();
        let old = live.begin("book", 1, &Default::default());
        let page = live.begin("book", 2, &Default::default());
        old.ready(0, "دیر");
        assert!(live.page("book", 1).is_none() && live.page("other", 2).is_none());
        page.set_labels([(5, "فصل 4.".to_owned())].into());
        page.set_places(&[3, 5]);
        page.set_formulas(vec![vec![], vec!["x²".into()]]);
        page.ready(1, "عدد mq0");
        let shown = live.page("book", 2).unwrap().paragraphs();
        assert_eq!(shown.len(), 1);
        assert!(shown[&5].starts_with("فصل 4. عدد") && shown[&5].contains("x²"));
        live.end(Some(1));
        assert!(live.page("book", 2).is_some());
        live.end(Some(2));
        assert!(live.page("book", 2).is_none());
    }
}

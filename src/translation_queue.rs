use std::sync::atomic::{AtomicBool, Ordering};

use crate::storage::BookState;
use crate::translator::{TranslatorBackend, BUILT_IN};

/// Prepare quick copies first. Only a known built-in copy can be replaced.
pub fn next_background(book: &BookState, pages: &[usize]) -> Option<(usize, TranslatorBackend)> {
    for &page in pages {
        if !book.translations.contains_key(&page) {
            return Some((page, TranslatorBackend::BuiltIn));
        }
    }
    pages
        .iter()
        .copied()
        .find(|page| {
            book.translated_by
                .get(page)
                .is_some_and(|label| label == BUILT_IN)
        })
        .map(|page| (page, TranslatorBackend::OfflineModel))
}

pub fn upcoming_pages(
    current: usize,
    page_count: usize,
    cached: impl Fn(usize) -> bool,
) -> Vec<usize> {
    (current.saturating_add(1)..=page_count.min(current.saturating_add(5)))
        .filter(|&page| !cached(page))
        .collect()
}

/// The rest of the book first, then the pages before the current one.
pub fn book_pages(current: usize, page_count: usize, cached: impl Fn(usize) -> bool) -> Vec<usize> {
    (current.max(1)..=page_count)
        .chain(1..current.min(page_count + 1))
        .filter(|&page| !cached(page))
        .collect()
}

/// One bad page must not end a night of work, but a stopped server must.
const MAX_FAILURES_IN_A_ROW: usize = 3;

#[derive(Debug, PartialEq, Eq)]
pub enum QueueUpdate {
    Page(usize, Option<String>),
    Failed(usize),
    Finished {
        cancelled: bool,
        error: Option<String>,
    },
}

pub fn run(
    pages: Vec<usize>,
    cancelled: &AtomicBool,
    mut translate: impl FnMut(usize) -> Result<Option<String>, String>,
    mut report: impl FnMut(QueueUpdate),
) {
    let mut error = None;
    let mut failures = 0;
    for page in pages {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        match translate(page) {
            Ok(result) => {
                failures = 0;
                report(QueueUpdate::Page(page, result));
            }
            Err(reason) => {
                error = Some(format!("Page {page}: {reason}"));
                report(QueueUpdate::Failed(page));
                failures += 1;
                if failures == MAX_FAILURES_IN_A_ROW {
                    break;
                }
            }
        }
    }
    report(QueueUpdate::Finished {
        cancelled: cancelled.load(Ordering::Relaxed),
        error,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_copies_then_upgrades_leave_other_translations_alone() {
        use TranslatorBackend::{BuiltIn, OfflineModel};
        let mut book = BookState::default();
        let pages = [4, 5, 6];
        for page in pages {
            assert_eq!(next_background(&book, &pages), Some((page, BuiltIn)));
            book.translations.insert(page, "سریع".into());
            book.translated_by.insert(page, BUILT_IN.into());
        }
        assert_eq!(next_background(&book, &pages), Some((4, OfflineModel)));
        book.translated_by.insert(4, "Hy-MT3".into());
        book.translated_by.remove(&5);
        assert_eq!(next_background(&book, &pages), Some((6, OfflineModel)));
        book.translated_by.insert(6, "AI server".into());
        assert_eq!(next_background(&book, &pages), None);
    }

    #[test]
    fn plans_only_uncached_pages_in_the_next_five_positions() {
        assert_eq!(upcoming_pages(3, 20, |p| p == 5), vec![4, 6, 7, 8]);
        assert_eq!(upcoming_pages(8, 10, |_| false), vec![9, 10]);
        assert!(upcoming_pages(10, 10, |_| false).is_empty());
    }

    #[test]
    fn keeps_finished_pages_and_stops_before_the_next_request_on_cancel() {
        let cancelled = AtomicBool::new(false);
        let mut updates = Vec::new();
        run(
            vec![2, 3, 4],
            &cancelled,
            |p| {
                if p == 3 {
                    cancelled.store(true, Ordering::Relaxed);
                }
                Ok((p == 3).then(|| "ترجمه".to_owned()))
            },
            |update| updates.push(update),
        );
        assert_eq!(
            updates,
            vec![
                QueueUpdate::Page(2, None),
                QueueUpdate::Page(3, Some("ترجمه".to_owned())),
                QueueUpdate::Finished {
                    cancelled: true,
                    error: None
                },
            ]
        );
    }

    #[test]
    fn plans_the_whole_book_from_the_current_page() {
        assert_eq!(book_pages(3, 5, |p| p == 4), vec![3, 5, 1, 2]);
        assert_eq!(book_pages(1, 2, |_| false), vec![1, 2]);
        assert!(book_pages(1, 0, |_| false).is_empty());
    }

    #[test]
    fn a_single_bad_page_is_skipped() {
        let mut updates = Vec::new();
        run(
            vec![1, 2, 3],
            &AtomicBool::new(false),
            |page| {
                if page == 2 {
                    Err("bad".to_owned())
                } else {
                    Ok(None)
                }
            },
            |update| updates.push(update),
        );
        assert_eq!(updates[1], QueueUpdate::Failed(2));
        assert_eq!(updates[2], QueueUpdate::Page(3, None));
    }

    #[test]
    fn stops_after_repeated_failures_with_the_last_page() {
        let mut updates = Vec::new();
        run(
            vec![6, 7, 8, 9],
            &AtomicBool::new(false),
            |_| Err("Service unavailable".to_owned()),
            |update| updates.push(update),
        );
        assert_eq!(
            updates,
            vec![
                QueueUpdate::Failed(6),
                QueueUpdate::Failed(7),
                QueueUpdate::Failed(8),
                QueueUpdate::Finished {
                    cancelled: false,
                    error: Some("Page 8: Service unavailable".to_owned()),
                }
            ]
        );
    }
}

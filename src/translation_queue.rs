use std::sync::atomic::{AtomicBool, Ordering};

pub fn upcoming_pages(
    current: usize,
    page_count: usize,
    cached: impl Fn(usize) -> bool,
) -> Vec<usize> {
    (current.saturating_add(1)..=page_count.min(current.saturating_add(5)))
        .filter(|&page| !cached(page))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum QueueUpdate {
    Page(usize, Option<String>),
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
    for page in pages {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        match translate(page) {
            Ok(result) => report(QueueUpdate::Page(page, result)),
            Err(reason) => {
                error = Some(format!("Page {page}: {reason}"));
                break;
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
    fn reports_failure_with_the_requested_page() {
        let mut updates = Vec::new();
        run(
            vec![7, 8],
            &AtomicBool::new(false),
            |_| Err("Service unavailable".to_owned()),
            |update| updates.push(update),
        );
        assert_eq!(
            updates,
            vec![QueueUpdate::Finished {
                cancelled: false,
                error: Some("Page 7: Service unavailable".to_owned()),
            }]
        );
    }
}

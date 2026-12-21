//! Per-book study notes. Captures are snapshots, not links into mutable notes or caches.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::storage::{BookNote, HighlightColor, WordSpan};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Auto,
    Rtl,
    Ltr,
}

impl Direction {
    pub fn level(self) -> Option<unicode_bidi::Level> {
        match self {
            Self::Auto => None,
            Self::Rtl => Some(unicode_bidi::Level::rtl()),
            Self::Ltr => Some(unicode_bidi::Level::ltr()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Text,
    Quote {
        page: usize,
        span: Option<WordSpan>,
        quote: String,
        color: Option<HighlightColor>,
        persian: String,
    },
    Figure {
        page: usize,
        // Shared by the UI, autosave snapshots and backup writer. Always a PNG.
        png: Arc<str>,
    },
}

impl Source {
    pub fn page(&self) -> Option<usize> {
        match self {
            Self::Text => None,
            Self::Quote { page, .. } | Self::Figure { page, .. } => Some(*page),
        }
    }

    pub fn highlight(note: &BookNote, persian: String) -> Self {
        Self::Quote {
            page: note.page,
            span: note.span,
            quote: note.quote.clone(),
            color: Some(note.color),
            persian,
        }
    }

    fn is_highlight(&self, note: &BookNote) -> bool {
        matches!(self, Self::Quote { page, span, quote, color: Some(_), .. }
            if (*page, *span, quote) == (note.page, note.span, &note.quote))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub source: Source,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub direction: Direction,
}

impl Block {
    pub fn new(source: Source, text: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            id: format!(
                "{:x}-{:x}-{:x}",
                now.as_nanos(),
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ),
            source,
            text,
            direction: Direction::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notebook {
    pub blocks: Vec<Block>,
    pub auto_highlights: bool,
    pub earlier_offered: bool,
}

impl Default for Notebook {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            auto_highlights: true,
            earlier_offered: false,
        }
    }
}

impl Notebook {
    pub fn missing<'a>(&'a self, notes: &'a [BookNote]) -> impl Iterator<Item = &'a BookNote> {
        notes.iter().filter(|note| {
            !note.quote.is_empty()
                && !self
                    .blocks
                    .iter()
                    .any(|block| block.source.is_highlight(note))
        })
    }

    pub fn capture_highlight(&mut self, note: &BookNote, persian: String) {
        if !self.auto_highlights || note.quote.is_empty() {
            return;
        }
        if let Some(block) = self
            .blocks
            .iter_mut()
            .find(|block| block.source.is_highlight(note))
        {
            if let Source::Quote {
                color,
                persian: saved,
                ..
            } = &mut block.source
            {
                *color = Some(note.color);
                if !persian.is_empty() {
                    *saved = persian;
                }
            }
        } else {
            self.blocks.push(Block::new(
                Source::highlight(note, persian),
                note.note.clone(),
            ));
        }
    }
}

// Merge notebook changes relative to the last local snapshot. Keep both versions
// when two windows change the same block, and keep edits over concurrent deletions.
pub fn merge(base: &Notebook, local: &Notebook, disk: &Notebook) -> Notebook {
    use std::collections::HashMap;
    if base == disk || local == disk {
        return local.clone();
    }
    if base == local {
        return disk.clone();
    }
    let by_id = |book: &Notebook| {
        book.blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.clone(), i))
            .collect::<HashMap<_, _>>()
    };
    let (old, ours, theirs) = (by_id(base), by_id(local), by_id(disk));
    let lookup = |blocks: &[Block], index: &HashMap<String, usize>, id: &str| {
        index.get(id).map(|&i| blocks[i].clone())
    };
    let survivors = |book: &Notebook| {
        book.blocks
            .iter()
            .filter(|b| {
                old.contains_key(&b.id) && ours.contains_key(&b.id) && theirs.contains_key(&b.id)
            })
            .map(|b| b.id.clone())
            .collect::<Vec<_>>()
    };
    // Respect the other window's order when this window didn't reorder.
    let (first, second, first_index) = if survivors(base) == survivors(local) {
        (disk, local, &theirs)
    } else {
        (local, disk, &ours)
    };
    let mut result = Notebook {
        auto_highlights: if base.auto_highlights != local.auto_highlights {
            local.auto_highlights
        } else {
            disk.auto_highlights
        },
        earlier_offered: local.earlier_offered || disk.earlier_offered,
        blocks: Vec::new(),
    };
    for block in first.blocks.iter().chain(
        second
            .blocks
            .iter()
            .filter(|b| !first_index.contains_key(&b.id)),
    ) {
        let previous = lookup(&base.blocks, &old, &block.id);
        let local = lookup(&local.blocks, &ours, &block.id);
        let disk = lookup(&disk.blocks, &theirs, &block.id);
        match (previous, local, disk) {
            (old, local, disk) if old == local => result.blocks.extend(disk),
            (old, local, disk) if old == disk || local == disk => result.blocks.extend(local),
            (_, Some(ours), Some(theirs)) => {
                result.blocks.push(ours);
                let mut copy = Block::new(theirs.source, theirs.text);
                copy.direction = theirs.direction;
                result.blocks.push(copy);
            }
            (_, local, disk) => result.blocks.extend(local.or(disk)),
        }
    }
    result
}

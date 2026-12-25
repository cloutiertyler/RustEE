//! The room text is drawn in, kept between texts: it is large, and it holds the font and size
//! last hinted, whose programs are then not run again for every label.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use view::font::TextScratch;

/// How many are kept a thread: texts drawn inside one another are few.
const KEPT_MAX: usize = 4;
const _: () = assert!(KEPT_MAX > 0, "one at least");

thread_local! {
    static KEPT: RefCell<Vec<Box<TextScratch>>> = const { RefCell::new(Vec::new()) };
}

/// A scratch borrowed from the thread's, given back when dropped.
pub struct Scratch(Option<Box<TextScratch>>);

/// One of the thread's, or a new one when none is free.
pub fn take() -> Scratch {
    let kept = KEPT.with_borrow_mut(Vec::pop);
    let scratch = Scratch(Some(kept.unwrap_or_default()));
    assert!(scratch.0.is_some(), "held until it is dropped");
    assert!(scratch.outline.point_count <= scratch.outline.points.len(), "a glyph's points");
    scratch
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(scratch) = self.0.take() else { return };
        KEPT.with_borrow_mut(|kept| {
            if kept.len() < KEPT_MAX {
                kept.push(scratch);
            }
            assert!(kept.len() <= KEPT_MAX, "only a few kept");
        });
    }
}

impl Deref for Scratch {
    type Target = TextScratch;

    fn deref(&self) -> &TextScratch {
        self.0.as_ref().expect("held until it is dropped")
    }
}

impl DerefMut for Scratch {
    fn deref_mut(&mut self) -> &mut TextScratch {
        self.0.as_mut().expect("held until it is dropped")
    }
}

#[cfg(test)]
mod tests {
    use super::{KEPT, KEPT_MAX, take};

    /// A scratch given back is the next one taken, and no more than a few are kept.
    #[test]
    fn scratches_are_kept() {
        let place = || {
            let scratch = take();
            std::ptr::from_ref(&*scratch) as usize
        };
        assert_eq!(place(), place(), "the same one again");
        let many: Vec<_> = (0..KEPT_MAX + 2).map(|_| take()).collect();
        drop(many);
        assert_eq!(KEPT.with_borrow(Vec::len), KEPT_MAX);
    }
}

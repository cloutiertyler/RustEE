//! The room of the fixed lists that stand for lists the original lets grow.
//!
//! The original keeps them in vectors, deques and maps. One of ours that is full must never leave
//! an entry out: the game would go on differently from the original's, with nothing to say why
//! (`notes/port_bounds.md`). So whoever adds to such a list asks here for its next place, and the
//! game stops when there is none. A list the original bounds too refuses as the original does and
//! does not ask.

/// The place of one more entry in a list of `what` that holds `count` and has room for `most`:
/// `count` itself. The game stops when the list is full, naming the caller's line.
#[track_caller]
#[inline]
pub fn place(what: &str, count: usize, most: usize) -> usize {
    assert!(most > 0, "a list of {what} with room");
    assert!(count < most, "the {what} are full: {count}, {most} fit");
    count
}

/// Puts `entry` at the end of the first `count` entries of `list`, a list of `what`, and counts
/// it. The game stops when the list is full, naming the caller's line.
#[track_caller]
#[inline]
pub fn push<T>(what: &str, list: &mut [T], count: &mut usize, entry: T) {
    let at = place(what, *count, list.len());
    list[at] = entry;
    *count = at + 1;
    assert!(*count <= list.len(), "within the list");
}

#[cfg(test)]
mod tests {
    /// A list fills to its last place, in order.
    #[test]
    fn a_list_fills() {
        let (mut list, mut count) = ([0u8; 3], 0usize);
        for entry in 1..=3 {
            super::push("numbers", &mut list, &mut count, entry);
        }
        assert_eq!((list, count), ([1, 2, 3], 3));
    }

    /// One more stops the game with what the list holds and what fits.
    #[test]
    #[should_panic(expected = "the numbers are full: 3, 3 fit")]
    fn one_more_than_a_list_holds_stops_the_game() {
        super::push("numbers", &mut [0u8; 3], &mut 3, 4);
    }
}

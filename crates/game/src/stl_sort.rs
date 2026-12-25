//! The library `std::sort` the original was linked with, so that a sort whose keys tie leaves
//! the tied elements where the original leaves them. Every instantiation the port meets is the
//! same code: the four-byte ones (`StdSort_00440338` with `_Sort` 00440855 and the partition
//! 00440c47; `StdSort_0048d6b1` with 0048db18, 0046b0c5 and the heap 0048e212, 0048e256) and the
//! eight-byte ones (`StdSort_Stride8_00488a8d`; `FinalInsertionSort_Stride8_00639427` with
//! 0063a780, 0063b27b, 0063b200, 0063b23a; `FinalInsertionSort_Stride8_006394e7`, the whole
//! sort despite its name, with 0063a8c9, 0063b521 and 0063b490) **[sure for the shape, read in
//! each]**.
//!
//! A range of up to sixteen elements is insertion sorted. A longer one is partitioned with a
//! depth budget, at first the element count: while a part is longer than sixteen, a spent
//! budget heap sorts it (`_Make_heap`, `_Sort_heap`); otherwise the first, middle and last are
//! put in order by swaps (middle below first, last below middle, middle below first), the
//! middle's value is the pivot of the unguarded partition, the budget is halved, the left part
//! is sorted with it (recursion) and the right part goes on (the loop). Then the first sixteen
//! are insertion sorted and every later element inserted unguarded.
//!
//! The port keeps the left parts still to sort on a bounded stack instead of recursing, which
//! leaves the same order since the parts never overlap and each keeps its own budget.
//! (`game::behavior::approach` had a copy of this, as `computer` had one without the budget or
//! the swaps; both now call this one.)

/// The longest range the insertion sort takes alone (`_ISORT_MAX`).
pub(crate) const SORT_MAX: usize = 16;
/// Parts the partitioning keeps waiting: the budget halves with every part pushed, so a
/// range that fits a `u32` never has more than 33 waiting.
const STACK_MAX: usize = 64;

/// Sorts `items` as the library's `std::sort(first, last, less)` does.
pub fn sort<T: Copy>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    run::<T, true>(items, less);
}

/// [`sort`] for a comparison that is not a strict weak order, as the selection's is
/// (`selection_order`): the same steps, so the same result the library leaves, with no claim
/// that the result is sorted. A comparison with a cycle can send the unguarded partition's
/// scans past the range's ends, where the original reads the selection vector's spare capacity
/// (stale pointers to units that left it) or the heap beyond it, or the heap block's header
/// before it, and dereferences them as units: a crash or a result from freed memory, which no
/// port can reproduce. Here each scan stops at the range's end instead, so the sort never
/// panics and is deterministic **[port]**; a comparison without a cycle never reaches the ends,
/// so the library's result is unchanged. A range of up to sixteen, the insertion sort, never
/// reads past it.
pub fn sort_any_order<T: Copy>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    run::<T, false>(items, less);
}

/// The sort, its postconditions checked when `CHECKED` (a strict weak order).
fn run<T: Copy, const CHECKED: bool>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    let length = items.len();
    assert!(u32::try_from(length).is_ok(), "a range a 32-bit iterator spans");
    if length <= SORT_MAX {
        insertion_sort::<T, CHECKED>(items, less);
        return;
    }
    partition_all::<T, CHECKED>(items, less);
    insertion_sort::<T, CHECKED>(&mut items[..SORT_MAX], less);
    for at in SORT_MAX..length {
        unguarded_insert(items, at, less);
    }
    assert!(!CHECKED || items.windows(2).all(|w| !less(&w[1], &w[0])), "sorted");
    assert_eq!(items.len(), length, "the range stays");
}

/// `_Insertion_sort`: each element after the first goes to the front when it is less than the
/// first, else is inserted unguarded.
fn insertion_sort<T: Copy, const CHECKED: bool>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    for at in 1..items.len() {
        let value = items[at];
        if less(&value, &items[0]) {
            items.copy_within(0..at, 1);
            items[0] = value;
        } else {
            unguarded_insert(items, at, less);
        }
    }
    assert!(!CHECKED || items.windows(2).all(|w| !less(&w[1], &w[0])), "sorted");
    assert!(items.len() <= u32::MAX as usize, "a bounded range");
}

/// `_Unguarded_insert`: moves the element at `at` back past every element greater than it.
/// Something before it is not greater, so the walk stops inside the range.
fn unguarded_insert<T: Copy>(items: &mut [T], at: usize, less: &impl Fn(&T, &T) -> bool) {
    let value = items[at];
    let mut hole = at;
    while hole > 0 && less(&value, &items[hole - 1]) {
        items[hole] = items[hole - 1];
        hole -= 1;
    }
    items[hole] = value;
    assert!(hole <= at, "moved back or kept");
    assert!(hole == 0 || !less(&value, &items[hole - 1]), "after the last not greater");
}

/// The median of three by swaps, then the unguarded partition round the middle's value
/// (00440c47, 0046b0c5, 0063b27b); returns where the right part starts.
fn partition<T: Copy>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) -> usize {
    let length = items.len();
    assert!(length > SORT_MAX, "a part to partition");
    let middle = length / 2;
    if less(&items[middle], &items[0]) {
        items.swap(0, middle);
    }
    if less(&items[length - 1], &items[middle]) {
        items.swap(middle, length - 1);
    }
    if less(&items[middle], &items[0]) {
        items.swap(0, middle);
    }
    let pivot = items[middle];
    let (mut first, mut last) = (0usize, length);
    loop {
        // The ends hold the scans only when the comparison has a cycle (`sort_any_order`).
        while first + 1 < length && less(&items[first], &pivot) {
            first += 1;
        }
        last -= 1;
        while last > 0 && less(&pivot, &items[last]) {
            last -= 1;
        }
        if last <= first {
            // Both parts hold something, as a strict weak order always leaves them.
            let cut = first.clamp(1, length - 1);
            assert!(cut > 0 && cut < length, "both parts hold something");
            return cut;
        }
        items.swap(first, last);
        first += 1;
    }
}

/// `_Sort`: partitions every part longer than [`SORT_MAX`] until none is, a part whose budget
/// is spent heap sorted instead.
fn partition_all<T: Copy, const CHECKED: bool>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    let mut stack = [(0usize, 0usize, 0usize); STACK_MAX];
    stack[0] = (0, items.len(), items.len());
    let mut waiting = 1usize;
    for _ in 0..=items.len() {
        if waiting == 0 {
            break;
        }
        waiting -= 1;
        let (first, last, mut budget) = stack[waiting];
        let mut first = first;
        while last - first > SORT_MAX {
            if budget == 0 {
                heap_sort::<T, CHECKED>(&mut items[first..last], less);
                break;
            }
            let cut = first + partition(&mut items[first..last], less);
            budget /= 2;
            assert!(waiting < STACK_MAX, "the budget halves, so the stack stays shallow");
            stack[waiting] = (first, cut, budget);
            waiting += 1;
            first = cut;
        }
    }
    assert!(waiting == 0, "every part sorted");
}

/// `_Make_heap` then `_Sort_heap` (0048e212 and 0048e256, 0063b200 and 0063b23a), for a part
/// whose budget is spent: `StdMakeHeap_0048e3c4` adjusts each parent from `length / 2 − 1`
/// down to 0 with its own value; the sort pops while two or more remain (0048e421, 0048e633,
/// 0048e7d3: the last takes the top, and the old last is adjusted in from the top over the
/// rest) **[sure, read in each]**.
fn heap_sort<T: Copy, const CHECKED: bool>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    let length = items.len();
    let mut hole = length / 2;
    while hole > 0 {
        hole -= 1;
        let value = items[hole];
        adjust_heap(items, (hole, length), value, less);
    }
    let mut bottom = length;
    while bottom > 1 {
        let value = items[bottom - 1];
        items[bottom - 1] = items[0];
        bottom -= 1;
        adjust_heap(items, (0, bottom), value, less);
    }
    assert!(!CHECKED || items.windows(2).all(|w| !less(&w[1], &w[0])), "the heap sort sorts");
}

/// `_Adjust_heap` (0046bad8): the hole goes down to the right child's place, or the left's when
/// the right is less than it, and to the lone left child at the bottom; then `_Push_heap`
/// (00441241) puts the value back up while its parent is less than it.
fn adjust_heap<T: Copy>(
    items: &mut [T],
    (mut hole, bottom): (usize, usize),
    value: T,
    less: &impl Fn(&T, &T) -> bool,
) {
    let top = hole;
    let mut child = 2 * hole + 2;
    while child < bottom {
        if less(&items[child], &items[child - 1]) {
            child -= 1;
        }
        items[hole] = items[child];
        hole = child;
        child = 2 * child + 2;
    }
    if child == bottom {
        items[hole] = items[bottom - 1];
        hole = bottom - 1;
    }
    while hole > top {
        let parent = (hole - 1) / 2;
        if !less(&items[parent], &value) {
            break;
        }
        items[hole] = items[parent];
        hole = parent;
    }
    items[hole] = value;
    assert!(hole < bottom.max(1), "inside the heap");
    assert!(top <= hole || bottom == 0, "at or below the top");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    /// Sorted output whatever the input, and ties kept by the library's rules: a short range
    /// is insertion sorted, so equal keys keep their order; a long one is partitioned, whose
    /// swaps move tied elements, as in the original. Checked against the order the library's
    /// steps give by hand on 17 equal keys: the pivot is equal to everything, so the partition
    /// swaps the ends inward pair by pair.
    #[test]
    fn sorts_as_the_library_does() {
        let mut state = 12345u32;
        for length in [0usize, 1, 2, 15, 16, 17, 40, 121, 300] {
            let mut items: Vec<(u32, u32)> = (0..u32::try_from(length).unwrap())
                .map(|at| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (state >> 28, at)
                })
                .collect();
            super::sort(&mut items, &|a, b| a.0 < b.0);
            assert!(items.windows(2).all(|w| w[0].0 <= w[1].0), "sorted, length {length}");
        }
        let mut short: Vec<(u32, u32)> = (0..16).map(|at| (at % 2, at)).collect();
        super::sort(&mut short, &|a, b| a.0 < b.0);
        let evens: Vec<u32> = short[..8].iter().map(|p| p.1).collect();
        assert_eq!(evens, [0, 2, 4, 6, 8, 10, 12, 14], "stable when short");
        let mut equal: Vec<(u32, u32)> = (0..17).map(|at| (0, at)).collect();
        super::sort(&mut equal, &|a, b| a.0 < b.0);
        let order: Vec<u32> = equal.iter().map(|p| p.1).collect();
        assert_eq!(order, [16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
    }

    /// The median of three is put in place by swaps before the partition (0046b0c5): on 17
    /// keys with the largest first, the smallest in the middle and a middle key last, the
    /// swaps leave the smallest first, so the partition starts from a range the by-value
    /// median would not have; and a part whose budget is spent is heap sorted, sorted too.
    #[test]
    fn the_median_is_swapped_into_place() {
        let mut keys: Vec<(u32, u32)> = (0..17).map(|at| (5, at)).collect();
        keys[0] = (9, 0);
        keys[8] = (1, 8);
        let mut copy = keys.clone();
        super::partition(&mut copy, &|a, b| a.0 < b.0);
        assert_eq!(copy[0], (1, 8), "the smallest swapped to the front");
        assert_eq!(copy[16], (9, 0), "the largest swapped to the back");
        let mut heap: Vec<(u32, u32)> = (0..40).map(|at| ((at * 7) % 5, at)).collect();
        super::heap_sort::<(u32, u32), true>(&mut heap, &|a, b| a.0 < b.0);
        assert!(heap.windows(2).all(|w| w[0].0 <= w[1].0), "the heap sort sorts");
    }

    /// A comparison with a cycle over more than sixteen elements (`sort_any_order`, as the
    /// selection's comparator can be): always less, never less, and a three-way cycle of
    /// rock, paper and scissors on 17 to 60 elements each leave a permutation of the input,
    /// never a panic, and the same one every time.
    #[test]
    fn a_cycle_never_runs_past_the_range() {
        let cycle = |a: &u32, b: &u32| (b % 3 + 3 - a % 3) % 3 == 1;
        let always = |_: &u32, _: &u32| true;
        let never = |_: &u32, _: &u32| false;
        for length in 17u32..=60 {
            let input: Vec<u32> = (0..length).map(|i| (i * 7919 + 13) % 101).collect();
            let mut sorted_input = input.clone();
            sorted_input.sort_unstable();
            for run in 0..3 {
                let mut items = input.clone();
                match run {
                    0 => super::sort_any_order(&mut items, &cycle),
                    1 => super::sort_any_order(&mut items, &always),
                    _ => super::sort_any_order(&mut items, &never),
                }
                let mut again = input.clone();
                match run {
                    0 => super::sort_any_order(&mut again, &cycle),
                    1 => super::sort_any_order(&mut again, &always),
                    _ => super::sort_any_order(&mut again, &never),
                }
                assert_eq!(items, again, "deterministic");
                items.sort_unstable();
                assert_eq!(items, sorted_input, "a permutation");
            }
        }
    }
}

//! The units tab's cargo list (`EEUIFSELBCargoList`, control 0x3f2, captioned "Cargo" by string
//! 0x503c) and its Remove button (`EEUIFSEBRemoveCargo`, 0x3f4, string 0x503b;
//! `notes/scenario-editor.md` 3.4).
//!
//! `EESEUnit::UpdateSelection` (0058c1df) refills the list: for each chosen unit in the order
//! chosen, each occupant of its complex unit's occupant list (`+0x70`), in the list's order,
//! goes in through `FUN_00589d3e`, which inserts it before the first line whose name its own
//! sorts below (`operator<` on `UWideString`, `_mbscmp`: a byte compare), so the list is sorted
//! by the occupants' class names (`dbobjects` `name_string_id`, class `+0x560`) with equal
//! names in the order they came. The line chosen before stays chosen when the list still has
//! it, else the last line is (none chosen counts as the first). Remove
//! (`DeleteSelectedCargoUnit_00589e29`) deletes the chosen line's unit by its id
//! (`EESEADeleteUnit` with an id, `Execute` 00596990): out of the selection if it was chosen,
//! unloaded from its holder, which refills the list when the holder is chosen.

use super::{Brush, Editing};

/// One line of the cargo list: the occupant's class name, and its unit id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub name: String,
    pub id: u32,
}

/// `FUN_00589d3e`: `line` goes in before the first line whose name it sorts below, else last.
pub(super) fn insert(lines: &mut Vec<Line>, line: Line) {
    let before = lines.len();
    let at = lines.iter().position(|l| line.name.as_bytes() < l.name.as_bytes());
    let at = at.unwrap_or(lines.len());
    lines.insert(at, line);
    assert_eq!(lines.len(), before + 1, "one line more");
    assert!(lines[at..].iter().skip(1).all(|l| lines[at].name.as_bytes() < l.name.as_bytes()));
}

/// The line chosen after a refill (`EESEUnit::UpdateSelection`): the one chosen before if the
/// list still has it, else the last; none for an empty list.
pub(super) fn chosen_after(chosen: usize, count: usize) -> Option<usize> {
    let after = if count == 0 { None } else { Some(chosen.min(count - 1)) };
    assert!(after.is_none_or(|a| a < count), "a line of the list");
    assert!(count == 0 || after.is_some(), "a list with lines has one chosen");
    after
}

impl Editing {
    /// The cargo list for the chosen units (`EESEUnit::UpdateSelection`), each occupant named
    /// by `class_name`. An occupant id the chunk does not hold is left out **[port: the
    /// original's list holds unit pointers, so it cannot name a missing one]**.
    pub(super) fn cargo_lines(
        &self,
        brush: &Brush,
        class_name: &dyn Fn(u32) -> String,
    ) -> Vec<Line> {
        let mut holders = Vec::new();
        let mut classes = std::collections::BTreeMap::new();
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            classes.insert(u.unit_id, u.class_id);
            if u.complex && u.links.occupant_count > 0 {
                holders.push((u.unit_id, u.links));
            }
        });
        let mut lines = Vec::new();
        for chosen in brush.selection.ids() {
            let Some((_, links)) = holders.iter().find(|(id, _)| id == chosen) else { continue };
            for id in occupants(&self.players, links) {
                let Some(class) = classes.get(&id) else { continue };
                insert(&mut lines, Line { name: class_name(*class), id });
            }
        }
        assert!(lines.len() <= classes.len(), "each line a unit of the chunk");
        assert!(lines.windows(2).all(|w| w[0].name.as_bytes() <= w[1].name.as_bytes()));
        lines
    }

    /// Remove (`DeleteSelectedCargoUnit_00589e29`): the chosen line's unit deleted by its id,
    /// out of the selection if it was chosen; whether it was.
    pub(super) fn remove_cargo(&mut self, brush: &mut Brush, lines: &[Line]) -> bool {
        let Some(at) = chosen_after(brush.cargo_chosen, lines.len()) else { return false };
        let id = lines[at].id;
        if brush.selection.contains(id) {
            let carries = self.carries(id);
            brush.selection.remove(id, carries);
        }
        self.checkpoint();
        let deleted = self.delete(&[id]);
        assert!(at < lines.len(), "a line of the list");
        assert!(!brush.selection.contains(id), "out of the selection");
        deleted > 0
    }
}

/// The ids in a holder's occupant list, in its order.
fn occupants<'c>(
    chunk: &'c [u8],
    links: &scenario::players::Links,
) -> impl Iterator<Item = u32> + 'c {
    let start = links.occupants_at as usize;
    let end = start.saturating_add(links.occupant_count as usize * 4);
    let list = chunk.get(start..end).unwrap_or(&[]);
    assert_eq!(list.len() % 4, 0, "whole ids");
    assert!(list.len() <= chunk.len(), "inside the chunk");
    list.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, id: u32) -> Line {
        Line { name: name.to_owned(), id }
    }

    /// `FUN_00589d3e`'s insertion: sorted by bytes (capitals before small letters, as
    /// `_mbscmp` compares), equal names in the order they came.
    #[test]
    fn lines_go_in_sorted_with_equals_in_order() {
        let mut lines = Vec::new();
        for (name, id) in [("Spearman", 1), ("Archer", 2), ("Spearman", 3), ("archer", 4)] {
            insert(&mut lines, line(name, id));
        }
        insert(&mut lines, line("Archer", 5));
        let ids: Vec<u32> = lines.iter().map(|l| l.id).collect();
        assert_eq!(ids, [2, 5, 1, 3, 4]);
    }

    /// `EESEUnit::UpdateSelection`'s choice: kept while the list has it, else the last line.
    #[test]
    fn the_chosen_line_is_kept_or_the_last() {
        assert_eq!(chosen_after(1, 3), Some(1));
        assert_eq!(chosen_after(5, 3), Some(2));
        assert_eq!(chosen_after(0, 0), None);
    }
}

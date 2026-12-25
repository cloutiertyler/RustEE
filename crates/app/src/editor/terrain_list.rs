//! The terrain tab's terrain list (`EESEUITerrainTypeLB`, made by `EEUIFSETerrain` 0059b710):
//! the terrains the editor lists (`show_in_editor`), sorted (`FUN_0059e7f6` runs over the list
//! after it is gathered, by name without case, `_mbsicmp` in `CompareTerrainNames` 0059ebf9),
//! each line drawn with the terrain's texture at
//! its left (`DrawPolygons` 0059acd1 places the entry's bitmap at the line's left corner, a
//! square of the line's height, and `SetTexture` 0059b04f hands it the terrain's texture).
//!
//! Both lists are `UIListBox`es 84 high with a border of 2 and lines 16 high (0059b710,
//! 0059d272), so five lines show, with a scroll bar when there are more. Choosing a terrain
//! selects its own colour type and scrolls it into view (`EEUIETerrainTypeChange::ProcessEvent`
//! 0059b56b through `UIListBox`'s slot 0x90, 0059cd3a). Each terrain's swatch is the first piece
//! of its texture set (`<base>_1.sst` of the terrain's `terrain_texture_path`, as
//! `scene::Textures` loads it); a terrain of objects alone shows its first object's button.

use std::path::Path;
use view::controls::ListBox;

/// The lines a list shows (`(84 - 2 * 2) / 16`, 0059d272) and a line's height (0x10).
pub(super) const ROWS: u32 = 5;
pub(super) const LINE: f32 = 16.0;

/// The first line each list shows: the terrains' and the colours'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tops {
    pub terrain: u32,
    pub colour: u32,
}

/// Which of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Terrain,
    Colour,
}

/// A list's lines in view, the first one's place in the list, and whether it has a scroll bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rows<T> {
    pub lines: Vec<(T, String)>,
    pub scrolls: bool,
}

/// The lines of `all` in view when `top` is the first one shown.
pub(super) fn rows<T: Copy>(all: &[(T, String)], top: u32) -> Rows<T> {
    let mut list = ListBox::new(u32::try_from(all.len()).unwrap_or(0), ROWS);
    list.set_top(top);
    let lines: Vec<_> = all.iter().skip(list.top() as usize).take(ROWS as usize).cloned().collect();
    assert!(lines.len() <= ROWS as usize, "a page at most");
    assert!(lines.len() == all.len().min(ROWS as usize), "a full page when there are lines");
    Rows { lines, scrolls: list.scrolls() }
}

/// The first line shown after line `at` of `count` is chosen: as it was, or the least scroll
/// that brings the line into view (0059cd3a).
pub(super) fn into_view(top: u32, at: usize, count: usize) -> u32 {
    let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), ROWS);
    list.set_top(top);
    let at = u32::try_from(at).unwrap_or(0);
    if at < list.top() {
        list.set_top(at);
    } else if at >= list.top() + ROWS {
        list.set_top(at + 1 - ROWS);
    }
    assert!(at as usize >= count || (list.top()..list.top() + ROWS).contains(&at), "in view");
    list.top()
}

/// The first line shown after the scroll bar moves the list by `lines`.
pub(super) fn scrolled(top: u32, lines: i32, count: usize) -> u32 {
    let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), ROWS);
    list.set_top(top);
    list.set_top(list.top().saturating_add_signed(lines));
    assert!(list.top() <= list.count(), "within the lines");
    assert!(list.scrolls() || list.top() == 0, "nothing to scroll");
    list.top()
}

/// The listed terrains `listed` sorted by their names `names` without case (`_mbsicmp`
/// folds to lower case), ties in the database's order.
pub(super) fn sorted(listed: &[u8], names: &[String]) -> Vec<u8> {
    let name = |t: &u8| names.get(usize::from(*t)).map_or_else(String::new, |n| n.to_lowercase());
    let mut order = listed.to_vec();
    order.sort_by_key(name);
    assert_eq!(order.len(), listed.len(), "no terrain lost");
    assert!(order.iter().all(|t| listed.contains(t)), "only listed terrains");
    order
}

/// The first class of the objects terrain `row` scatters, when they are all it paints (its byte
/// `+0x87`): its picture stands for the terrain (`RefreshTerrainTextures` 0059c5bb). The list
/// runs through the record's ranges that have both ends, in order (004d54a0).
fn scattered(row: &db::generated::dbterrain_terrain::Row<'_>) -> Option<u32> {
    let ranges = [
        (row.object_first_0(), row.object_last_0()),
        (row.object_first_1(), row.object_last_1()),
        (row.object_first_2(), row.object_last_2()),
    ];
    let first = ranges.into_iter().find(|(first, last)| *first != 0 && *last != 0 && first <= last);
    let class = first.filter(|_| row.objects_only()).and_then(|(class, _)| class.try_into().ok());
    assert!(class != Some(0), "a range from none");
    assert!(class.is_none() || row.objects_only(), "only the terrains of objects");
    class
}

/// Each terrain's swatch by terrain index: the first piece of its texture set, or the button of
/// the first object it scatters when it paints nothing else, if its files are there.
pub(super) fn swatches(root: &Path) -> Vec<Option<(u32, u32, Vec<u32>)>> {
    let table = std::fs::read(root.join("game/data/db/dbterrain.dat")).unwrap_or_default();
    let mut found = Vec::new();
    let mut path = String::new();
    let _ = db::variable::frame("dbterrain.dat", &table, &mut |piece| {
        if piece.kind == "terrain_texture_path" {
            let text = String::from_utf8_lossy(piece.record.bytes);
            path = text.split('\0').next().unwrap_or("").to_owned();
        } else if piece.kind == "terrain" {
            let row = db::generated::dbterrain_terrain::Row::new(piece.record);
            let row = row.filter(|r| r.slot() != -1 && r.show_in_editor());
            let base = std::mem::take(&mut path);
            let base = base.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
            let file = root.join(format!("game/data/textures/{base}_1.sst"));
            found.push(match row.map(|r| scattered(&r)) {
                Some(Some(class)) => crate::hud::class_portrait(root, class),
                Some(None) if !base.is_empty() => crate::scene::picture(&file),
                _ => None,
            });
        }
    });
    assert!(found.len() < 1 << 12, "a bounded table");
    found
}

/// Each terrain type's colours in the palette's order, by the type's position in
/// `dbterraintype` (`EEUIFSETerrain` 0059b710 gives each line the colours from the type's
/// `+0xc` to its `+0x10`); none where the table or the palette cannot be read.
pub(super) fn strips(root: &Path) -> Vec<Vec<u32>> {
    let palette = crate::scene::palette(root);
    let runs = crate::scene::type_runs(root).unwrap_or_default();
    let strip = |run: &Option<(u8, u8)>| {
        let (first, count) = run.map_or((0, 0), |(f, n)| (usize::from(f), usize::from(n)));
        let colours = palette.get(first..first + count).unwrap_or_default();
        colours.iter().map(|[r, g, b]| u32::from_be_bytes([0, *r, *g, *b])).collect()
    };
    let strips: Vec<Vec<u32>> = runs.iter().map(strip).collect();
    assert_eq!(strips.len(), runs.len(), "a strip a type");
    assert!(strips.iter().all(|s| s.len() <= 256), "runs of the palette");
    strips
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        ["Water", "Grass", "Desert", "Snow", "Forest", "Rock"].map(str::to_owned).to_vec()
    }

    /// The list is by name; five lines show from the first one, held to the last page, and a
    /// line chosen scrolls the list only as far as brings it into view.
    #[test]
    fn the_list_is_sorted_and_scrolls_the_chosen_line_into_view() {
        let order = sorted(&[0, 1, 2, 3, 4, 5], &names());
        assert_eq!(order, [2, 4, 1, 5, 3, 0], "Desert, Forest, Grass, Rock, Snow, Water");
        let lines: Vec<(u8, String)> =
            order.iter().map(|t| (*t, names()[usize::from(*t)].clone())).collect();
        let ids = |top| rows(&lines, top).lines.iter().map(|l| l.0).collect::<Vec<_>>();
        assert_eq!(ids(0), [2, 4, 1, 5, 3], "from the top");
        assert_eq!(ids(9), [4, 1, 5, 3, 0], "to the bottom");
        assert!(rows(&lines, 0).scrolls && !rows(&lines[..5], 0).scrolls, "a bar past five");
        assert_eq!(rows(&lines, 0).lines[2].1, "Grass", "named");
        assert_eq!(into_view(0, 3, 12), 0, "in view already");
        assert_eq!(into_view(0, 7, 12), 3, "down to it");
        assert_eq!(into_view(6, 2, 12), 2, "up to it");
        assert_eq!(into_view(0, 0, 0), 0, "nothing listed");
        assert_eq!((scrolled(0, 1, 6), scrolled(1, 1, 6), scrolled(0, -1, 6)), (1, 1, 0));
    }

    /// The listed types' colours are read from the user's palette, and the preview's corners are
    /// the first, a third in, a third from the end and the last. Skipped without the data.
    #[test]
    fn a_colour_line_holds_its_types_colours() {
        let corners = super::super::panel::corners;
        assert_eq!(corners(&[7]), [7; 4]);
        assert_eq!(corners(&[1, 2]), [1, 1, 2, 2]);
        assert_eq!(corners(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]), [0, 3, 8, 11]);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbterraintype.dat").exists() {
            return;
        }
        let strips = strips(&root);
        let listed = super::super::colour_list(&root);
        assert!(!listed.is_empty(), "types are listed");
        assert!(listed.iter().all(|(kind, _)| !strips[*kind as usize].is_empty()), "each coloured");
    }

    /// With the user's data, a terrain that paints only objects has a class to show (0059c5bb),
    /// and no other terrain has. Skipped without the data.
    #[test]
    fn a_terrain_of_objects_shows_its_first_object() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(table) = std::fs::read(root.join("game/data/db/dbterrain.dat")) else { return };
        let (mut objects, mut others) = (0, 0);
        db::variable::frame("dbterrain.dat", &table, &mut |piece| {
            if piece.kind != "terrain" {
                return;
            }
            let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record) else {
                return;
            };
            let class = scattered(&row);
            if row.objects_only() && row.show_in_editor() {
                assert!(class.is_some(), "an object to show");
                objects += 1;
            } else if !row.objects_only() {
                assert_eq!(class, None, "its texture shows");
                others += 1;
            }
        })
        .unwrap();
        assert!(objects > 0 && others > 0, "terrains of both kinds");
    }
}

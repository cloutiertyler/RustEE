//! The object page's default name (`EESETSObject` 0058281d, called last by
//! `UpdateControlsFromData` 005822ec). An object whose name opens with `<` is named after what
//! it asks for, and the name is rebuilt in the brackets of the field:
//!
//! - **Selected units on** (the check box at `+0x3c`, the record's frozen byte): with no unit
//!   chosen, string 0x32c9; else the first unit's class name (its class's string `+0x560`) and
//!   the unit's id modulo 1000, with `+` (`DAT_008adb9c`) after them when more than one unit is
//!   chosen.
//! - **Otherwise**, the first of these that is set: the object it is a subset of (combo
//!   `+0x94`), as `#:` (`DAT_008adb98`) and that object's name; the unit type (combo `+0x7c`),
//!   by its line's text; the class (combo `+0x70`), by its line's text; and with none of them,
//!   the owner combo's text (`+0x68`), a space (`DAT_008a4d8c`) and string 0x5033. A `*`
//!   (`DAT_008a4df0`) follows when the Dynamic check box (`+0x60`) is on.
//!
//! The brackets are `DAT_008ac900` (`<`) and `DAT_008ac8fc` (`>`); the strings were read from the
//! user's `Empire Earth.exe`.

/// What an object asks for, as the page's controls hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Query<'a> {
    /// The units chosen on the map: the first one's class name and id, and how many.
    Units { first: Option<(&'a str, u32)>, count: u32 },
    /// The filters: the parent object's name, the unit type's line, the class's line (each when
    /// set), the owner's text, and whether the query is dynamic.
    Filters {
        parent: Option<&'a str>,
        unit_type: Option<&'a str>,
        class: Option<&'a str>,
        owner: &'a str,
        dynamic: bool,
    },
}

/// The two strings the name uses: 0x32c9 for no unit chosen and 0x5033 after the owner.
#[derive(Clone, Copy, Debug)]
pub(super) struct Words<'a> {
    pub none: &'a str,
    pub owners: &'a str,
}

/// The object page's list box of the units chosen (`+0x48`, filled by 0058281d with its
/// units check box set): one line per unit, its class's name (the class's string `+0x560`), in
/// the order chosen; a unit whose class cannot be named has no line.
pub(super) fn selected_unit_lines(
    ids: &[u32],
    class_name: &dyn Fn(u32) -> Option<String>,
) -> Vec<String> {
    let lines: Vec<String> = ids.iter().filter_map(|id| class_name(*id)).collect();
    assert!(lines.len() <= ids.len(), "a line per unit at most");
    assert!(ids.is_empty() == lines.is_empty() || ids.iter().any(|id| class_name(*id).is_none()));
    lines
}

/// The unit id's number in a name: the whole id, its owner's byte with it, modulo 1000 (the
/// unsigned remainder of the unit's `+0x24` at 005829e8).
fn number(id: u32) -> u32 {
    id % 1000
}

/// The default name of an object that asks for `query`, in its brackets.
pub(super) fn default_name(query: &Query<'_>, words: Words<'_>) -> String {
    let body = match *query {
        Query::Units { first, count } => {
            let mut body = match first {
                Some((class, id)) => format!("{class}{}", number(id)),
                None => words.none.to_owned(),
            };
            if count > 1 {
                body.push('+');
            }
            body
        }
        Query::Filters { parent, unit_type, class, owner, dynamic } => {
            let mut body = match (parent, unit_type, class) {
                (Some(parent), _, _) => format!("#:{parent}"),
                (None, Some(line), _) | (None, None, Some(line)) => line.to_owned(),
                (None, None, None) => format!("{owner} {}", words.owners),
            };
            if dynamic {
                body.push('*');
            }
            body
        }
    };
    let name = format!("<{body}>");
    assert!(name.starts_with('<') && name.ends_with('>'), "bracketed");
    assert!(name.len() >= 3 || body.is_empty(), "a body between the brackets");
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: Words<'static> = Words { none: "None", owners: "Units" };

    /// Each branch of 0058281d: no unit chosen, one unit (id modulo 1000), several (`+`), a
    /// parent (`#:`, ahead of the unit type), the unit type ahead of the class, the class, the
    /// owner and string 0x5033 with none of them, and `*` for a dynamic query but not for
    /// chosen units.
    #[test]
    fn the_default_name_follows_the_pages_branches() {
        let name = |query: Query<'_>| default_name(&query, WORDS);
        assert_eq!(name(Query::Units { first: None, count: 0 }), "<None>");
        assert_eq!(name(Query::Units { first: Some(("Archer", 1234)), count: 1 }), "<Archer234>");
        assert_eq!(name(Query::Units { first: Some(("Archer", 7)), count: 3 }), "<Archer7+>");
        let filters = |parent, unit_type, class, dynamic| Query::Filters {
            parent,
            unit_type,
            class,
            owner: "Player 1",
            dynamic,
        };
        assert_eq!(name(filters(Some("Gate"), Some("Archer"), Some("Epoch"), false)), "<#:Gate>");
        assert_eq!(name(filters(None, Some("Archer"), Some("Epoch"), false)), "<Archer>");
        assert_eq!(name(filters(None, None, Some("Epoch 3"), false)), "<Epoch 3>");
        assert_eq!(name(filters(None, None, None, false)), "<Player 1 Units>");
        assert_eq!(name(filters(None, None, None, true)), "<Player 1 Units*>");
        assert_eq!(name(filters(Some("Gate"), None, None, true)), "<#:Gate*>");
    }

    /// The list box has a line per unit, in the order chosen, named by its class.
    #[test]
    fn the_selected_list_names_each_unit_by_its_class() {
        let name = |id: u32| (id != 9).then(|| format!("Class{id}"));
        assert_eq!(selected_unit_lines(&[3, 1, 3], &name), ["Class3", "Class1", "Class3"]);
        assert_eq!(selected_unit_lines(&[3, 9], &name), ["Class3"], "an unnamed unit has no line");
        assert!(selected_unit_lines(&[], &name).is_empty(), "none chosen, none listed");
    }

    /// A unit's number is its whole id modulo 1000, the player byte above the count with it.
    #[test]
    fn a_units_number_is_its_whole_id() {
        assert_eq!(number(0), 0);
        assert_eq!(number(999), 999);
        assert_eq!(number(1000), 0);
        assert_eq!(number(0x0500_03e9), 81, "83,887,081");
    }
}

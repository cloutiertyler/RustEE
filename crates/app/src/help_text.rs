//! The help strings the command panel builds as the mouse rests (`notes/command_panel.md` 9):
//! a square's (`EEUIFMGStatusButton::GetHelpString` 00657ba4), an upgrade button's
//! (`EEUIBUpgrade::GetHelpString` 006405bd) and the unit portrait's
//! (`EEUICPortrait::GetHelpString` 00642496), with the helpers they share: a stat's name
//! (`FUN_00626e74`), a level's gain (`game::upgrade_offers`), a cost
//! (`EETechTreeNode::FormatCost_005be9f9`) and a hot key's name (`UIHotKey::GetHotKeyName`).
//!
//! A class a trigger renamed for the person (the class copy's own name, `+0x4c` when `+0x58` is
//! set) goes by that name in a square's text ([`GivenNames`]); an item's name in the portrait's
//! text stays the class's, as 00642496 reads the class's own string.

use game::world::{STOCKPILE_SLOTS, World};

use crate::message_box::string;

/// Text 0x7546, "Unit Improvements Not Allowed".
const NOT_ALLOWED: u32 = 0x7546;
/// Text 0x7544, "At Maximum".
const AT_MAXIMUM: u32 = 0x7544;
/// Text 0x7548, "Power": the price of a power, and stat 8 for a class with no flight time.
const POWER: u32 = 0x7548;
/// Text 0x7536, "Flight Time": stat 8 for a class that flies.
const FLIGHT_TIME: u32 = 0x7536;
/// Text 0x7705, "Pop Cost".
const POP_COST: u32 = 0x7705;
/// A command's name is text 6001 plus its id (`0x1771 + command`).
const COMMAND_NAMES: u32 = 0x1771;
/// The commands that also show a priest's conversion cost (20 and 35, `0x14` and `0x23`), and
/// the unit classes (`class+0x4b4`) of the priests that show it.
const CONVERTS: [i32; 2] = [0x14, 0x23];
const PRIESTS: [i32; 3] = [0xd, 0xe, 0x1a];
/// The tech kind of a power (`dbtechtree` kind 5): priced in the unit's power, not resources.
const KIND_POWER: i32 = 5;
/// The names effects gave players' classes, by player and class
/// (`crate::presentation::Presentation::class_names`).
pub type GivenNames = std::collections::BTreeMap<(u8, u16), String>;

/// The resources a cost names, in the order it names them (food, gold, iron, stone, wood), with
/// their names' texts (0x75a4 Food, 0x75a7 Gold, 0x75a8 Iron, 0x75a6 Stone, 0x75a5 Wood).
const COST_ORDER: [(usize, u32); 5] =
    [(2, 0x75a4), (5, 0x75a7), (6, 0x75a8), (4, 0x75a6), (3, 0x75a5)];

const _: () = assert!(STOCKPILE_SLOTS > 6, "slots 2 to 6 hold the resources");

/// Each tech's name text (`dbtechtree` `name_string_id`, node `+0x74`) and whether it makes an
/// object (`creates_object`, `+0x7c`), by tech id.
#[derive(Default)]
pub struct TechTexts {
    texts: std::collections::BTreeMap<i32, (i32, bool)>,
}

impl TechTexts {
    /// Reads them from `game/data/db/dbtechtree.dat`; empty when it cannot be read.
    pub fn load(root: &std::path::Path) -> TechTexts {
        let mut texts = std::collections::BTreeMap::new();
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbtechtree.dat")) else {
            return TechTexts::default();
        };
        let _ = db::variable::frame("dbtechtree.dat", &bytes, &mut |piece| {
            // An epoch is offered as any tech is; the first is where a game starts.
            if piece.kind == "epoch" {
                let row = db::generated::dbtechtree_epoch::Row::new(piece.record);
                if let Some(row) = row.filter(|r| r.tech_id() > 0) {
                    texts.insert(row.tech_id(), (row.name_string_id(), false));
                }
            }
            if piece.kind != "tech" {
                return;
            }
            let Some(row) = db::generated::dbtechtree_tech::Row::new(piece.record) else { return };
            if row.tech_id() != 0 {
                texts.insert(row.tech_id(), (row.name_string_id(), row.creates_object()));
            }
        });
        assert!(texts.len() < 1 << 16, "a bounded table");
        assert!(!texts.contains_key(&0), "empty slots are skipped");
        TechTexts { texts }
    }

    pub(crate) fn of(&self, id: i32) -> (i32, bool) {
        self.texts.get(&id).copied().unwrap_or((-1, false))
    }
}

/// A stat's name (`FUN_00626e74`): stat 8 is the flight time for a class that flies and the
/// power otherwise; stat 13 has none.
pub fn stat_name(dll: Option<&[u8]>, stat: u8, flies: bool) -> String {
    let id = match stat {
        0 => 0x7537,
        1 => 0x7530,
        2 => 0x753a,
        3 => 0x753b,
        4 => 0x753d,
        5 => 0x753c,
        6 => 0x7539,
        7 => 0x7538,
        8 if flies => FLIGHT_TIME,
        8 => POWER,
        9 => 0x7532,
        10 => 0x753f,
        11 => 0x7531,
        12 => 0x753e,
        14 => 0x7535,
        15 => 0x7533,
        _ => return String::new(),
    };
    assert!((0x7530..=0x7548).contains(&id), "the stat names' texts");
    assert!(stat < 16, "a stat index");
    string(dll, id)
}

/// A cost (`FormatCost_005be9f9`): for each resource, in food, gold, iron, stone and wood
/// order, whose price at the full factor is above 0, its name, ": ", the amount at the factor
/// asked for, and a space.
pub fn cost_text(
    dll: Option<&[u8]>,
    full: &[i32; STOCKPILE_SLOTS],
    at: &[i32; STOCKPILE_SLOTS],
) -> String {
    let mut text = String::new();
    for (slot, name) in COST_ORDER {
        if full[slot] > 0 {
            text.push_str(&string(dll, name));
            text.push_str(&format!(": {} ", at[slot]));
        }
    }
    assert!(COST_ORDER.iter().all(|(s, _)| *s < STOCKPILE_SLOTS), "resource slots");
    assert!(text.is_empty() || text.ends_with(' '), "each amount ends with a space");
    text
}

/// A hot key's name, as `UIHotKey::GetHotKeyName` writes a letter's (its key's name before
/// " key"), in parentheses after a space, as the square's help string adds it.
fn with_key(text: String, key: Option<char>) -> String {
    let Some(key) = key else { return text };
    assert!(key.is_ascii_alphabetic(), "the panel's keys are letters");
    let joined = format!("{text} ({})", key.to_ascii_uppercase());
    assert!(joined.len() == text.len() + 4, "a space, a letter and parentheses");
    joined
}

/// The help string of a command panel square (`EEUIFMGStatusButton::GetHelpString` 00657ba4)
/// for `player`'s panel unit `unit`.
///
/// `given` holds the names effects gave players' classes (the class record's own name,
/// `player+0x878[class]` `+0x4c`), which the person's own takes the place of the class's.
pub fn square(
    (world, player, unit): (&World<'_>, u8, u32),
    entry: &crate::panel::Entry,
    (dll, techs, class_names): (Option<&[u8]>, &TechTexts, &[i32]),
    given: &GivenNames,
) -> String {
    match entry.what {
        crate::panel::What::Command(id) => command(world, unit, id, dll, entry.key),
        crate::panel::What::Tech(position) => {
            let Some(tech) = world.techs().get(position) else { return String::new() };
            let names = (dll, techs, class_names);
            let text = tech_text((world, player, unit), tech, names, given);
            with_key(text, entry.key)
        }
    }
}

/// A tech's square: the object's name (the tech's own text when it makes none), ": " and its
/// price, the population it takes when more than 1, and the tech's text when it makes an
/// object.
fn tech_text(
    (world, player, unit): (&World<'_>, u8, u32),
    tech: &game::techs::Tech,
    (dll, techs, class_names): (Option<&[u8]>, &TechTexts, &[i32]),
    given: &GivenNames,
) -> String {
    let (text_id, creates) = techs.of(tech.id);
    let class = u16::try_from(tech.object).ok().filter(|c| *c >= 1 && world.class(*c).is_some());
    let (mut text, population) = match class {
        None => (u32::try_from(text_id).map_or(String::new(), |id| string(dll, id)), 0),
        Some(class) => {
            let name = class_names.get(usize::from(class)).copied().unwrap_or(-1);
            let own = given.get(&(player, class)).filter(|n| !n.is_empty()).cloned();
            let name = own
                .unwrap_or_else(|| u32::try_from(name).map_or(String::new(), |id| string(dll, id)));
            (name, world.kind(player, class).population)
        }
    };
    text.push_str(": ");
    if tech.kind == KIND_POWER {
        let cost = u8::try_from(tech.calamity)
            .ok()
            .and_then(|c| world.calamity_class(c))
            .map_or(0, |c| c.cost);
        text.push_str(&format!("{}: {cost}", string(dll, POWER)));
    } else {
        // `FormatCost` at the button's producer (`+0x130`, the panel unit's object).
        let producer = world.unit(unit).map(|u| u.class);
        let price = match class {
            Some(class) => world.price_at(player, class, tech, producer),
            None => world.research_price_at(player, tech, producer),
        };
        text.push_str(&cost_text(dll, &price, &price));
    }
    if population > 1 {
        text.push_str(&format!(" {}: {population}", string(dll, POP_COST)));
    }
    if creates && text_id > 0 {
        text.push(' ');
        text.push_str(&string(dll, u32::try_from(text_id).expect("positive")));
    }
    assert!(text.contains(": "), "a name and its price");
    assert!(world.unit(unit).is_none_or(|u| u.owner == player), "the person's panel unit");
    text
}

/// A command's square: its name (text 6001 plus its id); for Convert, when the unit is a
/// priest, ": Power: " and the conversion's cost; then its hot key.
fn command(world: &World<'_>, unit: u32, id: i32, dll: Option<&[u8]>, key: Option<char>) -> String {
    let mut text = u32::try_from(id).map_or(String::new(), |i| string(dll, COMMAND_NAMES + i));
    let priest =
        world.unit(unit).filter(|u| PRIESTS.contains(&world.kind(u.owner, u.class).unit_class));
    if let (true, Some(priest)) = (CONVERTS.contains(&id), priest) {
        let cost = world.conversion_cost(priest);
        text.push_str(&format!(": {}: {cost}", string(dll, POWER)));
    }
    assert!(id >= 0 || text.is_empty(), "a command's id is not negative");
    let text = with_key(text, key);
    assert!(key.is_none() || text.ends_with(')'), "the key last");
    text
}

/// The help string of the upgrade button for `stat` of the class of `owner`'s unit `unit`
/// (`EEUIBUpgrade::GetHelpString` 006405bd): the stat's name, then " At Maximum" when no level
/// is left, else the next level's gain (" + N"), ": " and its price, the class's tech cost times
/// the stat's cost fraction times the level, for each resource the tech costs. In a game whose
/// options forbid unit improvements (`DAT_00918e9b`) it is only "Unit Improvements Not Allowed".
pub fn upgrade(
    world: &World<'_>,
    (owner, unit): (u8, u32),
    stat: u8,
    dll: Option<&[u8]>,
) -> String {
    let Some(class) = world.unit(unit).map(|u| u.class) else { return String::new() };
    if world.options().unit_improvements != 1 {
        return string(dll, NOT_ALLOWED);
    }
    let flies = world.class(class).is_some_and(|c| c.flight_milliseconds > 0);
    let mut text = stat_name(dll, stat, flies);
    match world.upgrade_offer(owner, class, stat) {
        game::upgrade_offers::Offer::Exhausted => {
            text.push(' ');
            text.push_str(&string(dll, AT_MAXIMUM));
        }
        game::upgrade_offers::Offer::Next { gain, price } => {
            text.push_str(&format!(" + {gain}: "));
            match price {
                None => text.push_str("No Technology Node Associated With This Object"),
                Some(price) => {
                    let tech = game::techs::find(world.techs(), world.kind(owner, class).tech_id);
                    let full = tech.map_or([0; STOCKPILE_SLOTS], |t| world.price(owner, class, t));
                    text.push_str(&cost_text(dll, &full, &price));
                }
            }
        }
    }
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    assert!(world.unit(unit).is_some(), "a unit to read");
    text
}

/// The help string of the scenario editor's button for `stat` of its unit `unit`, `owner`'s
/// (`EEUIBUpgrade::GetHelpString` 006405bd with the flag `+0x12c`): the stat's name and the next
/// level's gain with a space after it, or, for a stat the class lacks, " At Maximum" alone.
pub fn editor_upgrade(
    world: &World<'_>,
    (owner, unit): (u8, u32),
    stat: u8,
    dll: Option<&[u8]>,
) -> String {
    let Some(class) = world.unit(unit).map(|u| u.class) else { return String::new() };
    let has = world.class(class).is_some_and(|c| game::upgrades::class_has_stat(c, stat));
    let flies = world.class(class).is_some_and(|c| c.flight_milliseconds > 0);
    let text = if has {
        let gain = world.editor_level_gain(owner, class, stat);
        format!("{} + {gain} ", stat_name(dll, stat, flies))
    } else {
        format!(" {}", string(dll, AT_MAXIMUM))
    };
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    assert!(text.starts_with(' ') || has, "a stat's name first");
    text
}

/// Text 0x2afd, "Left/Right Click to cancel %s research", and 0x2afc, "... %s improvement".
const CANCEL_RESEARCH: u32 = 0x2afd;
const CANCEL_IMPROVEMENT: u32 = 0x2afc;

/// The unit portrait's help string for `player`'s unit `unit` (`EEUICPortrait::GetHelpString`
/// 00642496), `upper` when the mouse is in its upper half: with the upgrade bar showing, text
/// 0x2afc with the head upgrade's stat, unless production shows too and the mouse is over its
/// upper half, which reads text 0x2afd with the item's name (its class's when the tech makes an
/// object, else the tech's text); production alone always reads 0x2afd. Nothing for another
/// player's unit, whose portrait shows neither.
pub fn portrait(
    (world, player, unit): (&World<'_>, u8, u32),
    upper: bool,
    (dll, techs, class_names): (Option<&[u8]>, &TechTexts, &[i32]),
) -> String {
    let Some(found) = world.unit(unit).filter(|u| u.owner == player) else { return String::new() };
    let upgrading = world.upgrade_progress(player, found.class);
    let producing = crate::panel::production_progress(world, player, unit).is_some();
    let item = || {
        let name = match *world.queue(found).first()? {
            game::units::Item::Unit(class) => class_names.get(usize::from(class)).copied(),
            game::units::Item::Research(position) => {
                world.techs().get(usize::from(position)).map(|t| techs.of(t.id).0)
            }
            game::units::Item::Empty => None,
        };
        let name = u32::try_from(name?).ok().map_or(String::new(), |id| string(dll, id));
        Some(string(dll, CANCEL_RESEARCH).replacen("%s", &name, 1))
    };
    let text = match upgrading {
        Some(_) if producing && upper => item(),
        Some((stat, _, _)) => {
            let flies = world.class(found.class).is_some_and(|c| c.flight_milliseconds > 0);
            let name = stat_name(dll, stat, flies);
            Some(string(dll, CANCEL_IMPROVEMENT).replacen("%s", &name, 1))
        }
        None if producing => item(),
        None => None,
    };
    assert!(found.owner == player, "the person's own unit");
    text.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cost names each resource the full price has, in food, gold, iron, stone, wood order,
    /// with the scaled amount, even when that rounds to 0; a resource with no full price is left
    /// out.
    #[test]
    fn costs_name_their_resources_in_order() {
        let full = [0, 0, 50, 25, 0, 10, 0];
        let at = [0, 0, 5, 2, 0, 0, 0];
        let text = cost_text(None, &full, &at);
        assert_eq!(text, ": 5 : 0 : 2 ", "no DLL: names empty, food then gold then wood");
        assert_eq!(cost_text(None, &[0; STOCKPILE_SLOTS], &at), "", "nothing costs nothing");
    }

    /// The key comes last, upper case in parentheses; no key leaves the text alone.
    #[test]
    fn keys_close_the_text() {
        assert_eq!(with_key("Stop".into(), Some('s')), "Stop (S)");
        assert_eq!(with_key("Stop".into(), None), "Stop");
        assert_eq!(stat_name(None, 13, false), "", "stat 13 has no name");
    }
}

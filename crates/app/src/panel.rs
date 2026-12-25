//! The command panel's train/research grid (`notes/command_panel.md` 2, 3): for the panel's unit,
//! each tech it offers that the player may build now, in the square its button names, with that
//! button's icon; dithered when the player cannot pay or the unit lacks the power. A left click
//! trains or researches at once, or enters placement (a building, from a unit that moves) or
//! aiming (a power); the next click on the world then builds or casts, and a right click ends it.
//!
//! The unit's nine commands (`notes/command_panel.md` 2.1, 3.5) sit on the Action buttons'
//! squares (slots 0..2, 16..18, 32..34) with their icons. Stop, Explore, Patrol, Lock, Unlock,
//! Replant Farms, Disband and Self Destruct act on the selection at once (Patrol sends the
//! whole selection round its leader's town, `EEMPatrol` with −1); Rally Point, Garrison, Unload,
//! Attack Ground and Heal aim; Set Unit Behavior and Set Formation open their
//! sub-panels.
//!
//! The airport's Fighter, Bomber and third rally commands aim (`EEMSetAirportCommand` 8, 9, 10,
//! on the unit clicked if any) and its Cancel clears them; the third is not offered before epoch
//! 10 (`UpdateTimedRallyButtons_006522c6`).
//! Whether a tech's object is placed or trained is its class's to say (slot 21, whether it is a
//! building), not the producer's: a carrier trains planes, a wall places its gate.

use game::command::Action;
use game::world::World;

/// The command panel's buttons from `dbbuttons`: each record's square and icon, by position.
pub struct Buttons {
    slots: Vec<i32>,
    /// Each command's hot key index (1..26 for A..Z).
    keys: Vec<i32>,
    icons: Vec<Option<(u32, u32, Vec<u32>)>>,
    /// Each class's buildable techs by id, in its record's order (`dbobjects` 0x47c, the first
    /// `buildable_tech_count`; `EEUnitClass` copies them to `class+0x2c`), by class position.
    class_techs: Vec<Vec<i32>>,
}

/// The airport's object (`class+0x4b8` 0x42), whose third rally command waits for epoch 10.
const AIRPORT: u16 = 0x42;
/// The airport's third rally command and the epoch (tech tree `+0x4e4`) it waits for
/// (`UpdateTimedRallyButtons_006522c6`).
const AIRPORT_RALLY_EPOCH: u8 = 10;

/// One square the panel shows: its slot, its `dbbuttons` position (for the icon), what it
/// does, and whether it is dithered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub slot: u8,
    pub button: i32,
    pub what: What,
    pub dithered: bool,
    /// Its hot key, lower case.
    pub key: Option<char>,
}

/// What a square stands for: a tech (its position in the rules) or a command (its id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Tech(usize),
    Command(i32),
}

/// The squares of the nine Action buttons, in command order (`notes/command_panel.md` 1).
pub const ACTION_SLOTS: [u8; 9] = [0, 1, 2, 16, 17, 18, 32, 33, 34];
/// The Stop command's id (`dbbuttons` 3, `EEMStopActiveGroup`).
pub const STOP: i32 = 3;
/// The Explore command's id (`dbbuttons` 23).
pub const EXPLORE: i32 = 23;
/// The Rally Point command's id (`dbbuttons` 7).
pub const RALLY: i32 = 7;
/// Garrison (UI mode 7; `notes/command_panel.md` 3.5, `notes/garrisons.md` 2.1): the next
/// click on a building garrisons the selected citizens in it.
pub const GARRISON: i32 = 24;
/// Unload Transport (`dbbuttons` 2): a Fortress-like unit (unit class 29) unloads where it
/// stands, any other transport aims at the point to unload at (UI mode 3, cursor 12).
pub const UNLOAD: i32 = 2;
/// The unit class that unloads where it stands (`class+0x4b4` 29, the Fortress in the data).
pub const UNLOADS_IN_PLACE: i32 = 29;
/// Attack Ground (`dbbuttons` 6): aims at a point beyond the unit's minimum range (UI mode 19).
pub const ATTACK_GROUND: i32 = 6;
/// Patrol (`dbbuttons` 18).
pub const PATROL: i32 = 18;
/// Disband (`dbbuttons` 31, `EEMDisband`).
pub const DISBAND: i32 = 31;
/// Lock and Unlock (`dbbuttons` 25, 26, `EEMLockUnlock` with 1 and 0).
pub const LOCK: i32 = 25;
pub const UNLOCK: i32 = 26;
/// Replant Farms (`dbbuttons` 19, `EEMReplantFarms` with −1: every selected granary).
pub const REPLANT: i32 = 19;
/// Heal (Mech) and Heal (`dbbuttons` 27, 34): both aim (UI mode 16, `EEMHealUnit`).
pub const HEAL_MECH: i32 = 27;
pub const HEAL: i32 = 34;
/// Self Destruct (`dbbuttons` 28, `EEMSelfDestruct`).
pub const SELF_DESTRUCT: i32 = 28;
/// The airport's Fighter and Bomber Rally Point commands and its third (`dbbuttons` 9, 10, 12:
/// UI modes 8, 9 and 10, which send those numbers as `EEMSetAirportCommand`'s command
/// **[likely]**), and its Cancel (`dbbuttons` 22, `EEMClearAirportCommands`).
pub const FIGHTER_RALLY: i32 = 9;
pub const BOMBER_RALLY: i32 = 10;
pub const AIRPORT_RALLY: i32 = 12;
pub const AIRPORT_CANCEL: i32 = 22;
/// The Set Unit Behavior and Set Formation commands (`dbbuttons` 29, 30): they open the stance
/// and formation sub-panels.
pub const SET_BEHAVIOR: i32 = 29;
pub const SET_FORMATION: i32 = 30;

/// What the next click on the world does, after a placement or power button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// Place a building of `class` for the citizen `builder`.
    Build { builder: u32, class: u16 },
    /// Place a gate of the class tech `tech` makes, for the citizen `builder`, over the wall
    /// piece clicked (UI mode 11, `EEUIFMainGame::BeginGatePlacement` 0064f86c).
    Gate { builder: u32, tech: i32 },
    /// Place a wall of the class tech `tech` makes, for the selection's citizens, `builder` the
    /// panel's, from the first tile clicked to the second (UI mode 6, `EEUIBuildWall`).
    Wall { builder: u32, tech: i32 },
    /// Cast the power of tech `tech` from `caster`, on a unit when `on_unit`, else on a tile.
    Cast { caster: u32, tech: i32, on_unit: bool },
    /// Set `building`'s rally point (the Rally Point command, UI mode 2).
    Rally { building: u32 },
    /// Garrison the selection, `citizen` the panel's, in the building clicked (UI mode 7).
    Garrison { citizen: u32 },
    /// Unload `transport` at the point clicked (UI mode 3).
    Unload { transport: u32 },
    /// The selection attacks the ground clicked, `unit` the panel's (UI mode 19).
    AttackGround { unit: u32 },
    /// The selection heals the unit clicked, `unit` the panel's (UI mode 16).
    Heal { unit: u32 },
    /// `airport` takes command `command` at the point clicked, on the unit there if any (UI
    /// modes 8 to 10).
    AirportCommand { airport: u32, command: u8 },
}

impl Aim {
    /// The unit the aim belongs to: the builder, caster, building, or panel unit.
    pub fn unit(self) -> u32 {
        let unit = match self {
            Aim::Build { builder, .. } => builder,
            Aim::Gate { builder, .. } | Aim::Wall { builder, .. } => builder,
            Aim::Cast { caster, .. } => caster,
            Aim::Rally { building } => building,
            Aim::Garrison { citizen } => citizen,
            Aim::Unload { transport } => transport,
            Aim::AttackGround { unit } | Aim::Heal { unit } => unit,
            Aim::AirportCommand { airport, .. } => airport,
        };
        assert!(!matches!(self, Aim::Cast { tech, .. } if tech <= 0), "a power names its tech");
        assert!(!matches!(self, Aim::Build { class: 0, .. }), "a building has a class");
        assert!(!matches!(self, Aim::AirportCommand { command: 0..8, .. }), "a rally command");
        unit
    }

    /// The same aim for `unit`, the panel's by now: every mode asks for the panel's unit at its
    /// click (`GetPanelUnit_006518bb`), but a cast, which keeps the caster it began with.
    pub fn followed_by(self, unit: u32) -> Aim {
        let aim = match self {
            Aim::Build { class, .. } => Aim::Build { builder: unit, class },
            Aim::Gate { tech, .. } => Aim::Gate { builder: unit, tech },
            Aim::Wall { tech, .. } => Aim::Wall { builder: unit, tech },
            Aim::Cast { .. } => self,
            Aim::Rally { .. } => Aim::Rally { building: unit },
            Aim::Garrison { .. } => Aim::Garrison { citizen: unit },
            Aim::Unload { .. } => Aim::Unload { transport: unit },
            Aim::AttackGround { .. } => Aim::AttackGround { unit },
            Aim::Heal { .. } => Aim::Heal { unit },
            Aim::AirportCommand { command, .. } => Aim::AirportCommand { airport: unit, command },
        };
        assert!(std::mem::discriminant(&aim) == std::mem::discriminant(&self), "the same mode");
        assert!(matches!(aim, Aim::Cast { .. }) || aim.unit() == unit, "another unit's");
        aim
    }
}

/// An order the selection's units each take at a press, as the original's message orders the
/// whole selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Each {
    Stop,
    Explore,
    /// The leader's town's patrol (`EEMPatrol`, 0x73, with −1).
    Patrol,
    /// Lock (true) or unlock.
    Lock(bool),
    /// Replant around each selected granary.
    Replant,
    Disband,
    SelfDestruct,
}

impl Each {
    /// The command for one selected unit.
    pub fn action(self, unit: u32) -> Action {
        let action = match self {
            Each::Stop => Action::Stop { unit },
            Each::Explore => Action::Explore { unit },
            Each::Patrol => Action::Member {
                order: game::selection_orders::PATROL,
                unit,
                a: u32::MAX,
                b: 0,
                marks: 0,
            },
            Each::Lock(locked) => Action::Lock { unit, locked },
            Each::Replant => Action::Member {
                order: game::selection_orders::REPLANT,
                unit,
                a: u32::MAX,
                b: 0,
                marks: 0,
            },
            Each::Disband => Action::Disband { unit },
            Each::SelfDestruct => Action::SelfDestruct { unit },
        };
        assert!(!matches!(action, Action::Delete { .. }), "Disband is not Delete");
        assert!(!matches!(self, Each::Lock(_)) || matches!(action, Action::Lock { .. }));
        assert!(!matches!(action, Action::Replant { .. }), "the button names no granary");
        assert!(!matches!(self, Each::Disband) || matches!(action, Action::Disband { .. }));
        assert!(
            !matches!(self, Each::SelfDestruct) || matches!(action, Action::SelfDestruct { .. })
        );
        action
    }
}

/// What a press on a square does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Command(Action),
    Aim(Aim),
    /// An order for every selected unit.
    Each(Each),
    /// Open or close a sub-panel (`crate::hud::STANCES`, `crate::hud::FORMATIONS`).
    Open(u8),
}

/// The side of an icon's cell in a button texture, in texels (`0x29`, `FUN_004cfe6b`).
const ICON_CELL: i64 = 41;

/// A `dbbuttons` record's icon texture under `game/data`, starting at its cell
/// ([`icon_cell`]).
fn icon_of(
    root: &std::path::Path,
    row: &db::generated::dbbuttons::Row<'_>,
) -> Option<(u32, u32, Vec<u32>)> {
    let name = String::from_utf8_lossy(row.texture_file())
        .split('\0')
        .next()
        .unwrap_or("")
        .replace('\\', "/")
        .to_lowercase();
    let path = root.join(format!("game/data/{name}.sst"));
    let icon = if name.is_empty() { None } else { crate::scene::picture(&path) };
    assert!(icon.is_none() || !name.is_empty(), "a named texture");
    assert!(icon.as_ref().is_none_or(|(w, h, _)| *w > 0 && *h > 0), "an icon with texels");
    icon.map(|icon| icon_cell(icon, (row.icon_column(), row.icon_row())))
}

/// The icon a button draws from its texture: `LoadButtonTexture_004cfe6b` puts the icon's
/// corner at (`icon_column`, `icon_row`) times 41 texels (button `+0x18`, `+0x1c`, as shares of
/// the texture's size), and the draws (`004cff8b`, `004d016b`) add it to their texture
/// coordinates on a texture left at the engine's clamp (`GETexture::GETexture`), so a corner
/// past the texture's side reads its last texel. Shifted here with the same clamp, so the
/// draws take the picture from its first texel as for any other button. Every retail record
/// but one has the cell (0, 0) and is returned as it is; record 1162 (`but_radardish`, 64
/// texels a side) has (5, 5), which reads past both sides: one texel, its last corner's,
/// everywhere. The textures are loaded whole, so the share is of the full size (the low
/// memory option's dropped levels are not taken).
fn icon_cell(icon: (u32, u32, Vec<u32>), (column, row): (i32, i32)) -> (u32, u32, Vec<u32>) {
    let (w, h, texels) = icon;
    assert_eq!(texels.len() as u64, u64::from(w) * u64::from(h), "a whole picture");
    if column == 0 && row == 0 {
        return (w, h, texels);
    }
    // A texel a coordinate reads, clamped to the picture as the texture's addressing clamps.
    let clamp = |at: u32, cell: i32, side: u32| {
        let read = i64::from(at) + i64::from(cell) * ICON_CELL;
        u32::try_from(read.clamp(0, i64::from(side) - 1)).expect("inside the side")
    };
    let shifted: Vec<u32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| texels[(clamp(y, row, h) * w + clamp(x, column, w)) as usize])
        .collect();
    assert_eq!(shifted.len(), texels.len(), "the same size");
    (w, h, shifted)
}

/// Button `position`'s icon, read by itself.
pub(crate) fn button_icon(root: &std::path::Path, position: u32) -> Option<(u32, u32, Vec<u32>)> {
    use db::generated::dbbuttons::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbbuttons.dat")).ok()?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).ok()?;
    let row = table.record(position).and_then(Row::new)?;
    assert!(position < table.count(), "a record of the table");
    icon_of(root, &row)
}

impl Buttons {
    /// Reads `dbbuttons` and each button's icon texture under `game/data`.
    pub fn load(root: &std::path::Path) -> Result<Buttons, String> {
        use db::generated::dbbuttons::{RECORD_BYTES, Row};
        let bytes = std::fs::read(root.join("game/data/db/dbbuttons.dat"))
            .map_err(|e| format!("dbbuttons: {e}"))?;
        let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
        let (mut slots, mut icons, mut keys) = (Vec::new(), Vec::new(), Vec::new());
        for position in 0..table.count() {
            let Some(row) = table.record(position).and_then(Row::new) else { continue };
            slots.push(row.ui_location());
            keys.push(row.hotkey_index());
            icons.push(icon_of(root, &row));
        }
        assert_eq!(slots.len(), icons.len(), "a square and an icon per record");
        assert!(table.count() == 0 || !slots.is_empty(), "records read");
        assert!(icons.iter().flatten().all(|(w, h, _)| *w > 0 && *h > 0), "icons with texels");
        assert!(slots.len() <= table.count() as usize, "a record each");
        assert_eq!(keys.len(), slots.len(), "a key per record");
        let class_techs = class_techs(root)?;
        Ok(Buttons { slots, keys, icons, class_techs })
    }

    /// The techs class `class` lists as buildable, by id, in its record's order.
    pub fn class_techs(&self, class: u16) -> &[i32] {
        let list = self.class_techs.get(usize::from(class)).map_or(&[][..], Vec::as_slice);
        assert!(list.len() <= CLASS_TECHS_MAX as usize, "a bounded list");
        assert!(list.iter().all(|id| *id != -1), "only the entries counted");
        list
    }

    /// The square a button names (`ui_location`, button object `+0x20`), as the rebuild takes
    /// it (`EEUIFMGMainGroup_cpp_00651a19`): none when negative or 10,000 or more, else at most
    /// the last square, 95.
    pub fn slot(&self, button: i32) -> Option<u8> {
        let slot = usize::try_from(button).ok().and_then(|b| self.slots.get(b)).copied()?;
        let found = (0..10_000).contains(&slot).then(|| u8::try_from(slot.min(95)).expect("95"));
        assert!(found.is_none_or(|s| s < 96), "on the grid");
        assert!(found.is_none() || button >= 0, "only a button has a square");
        found
    }

    /// Whether `button` has a record (`GetButtonRecord_005bb037` finds it): a command shows on
    /// its Action square whatever its record's own square.
    pub fn exists(&self, button: i32) -> bool {
        let found = usize::try_from(button).is_ok_and(|b| b < self.slots.len());
        assert!(!found || button >= 0, "a position");
        assert_eq!(self.slots.len(), self.keys.len(), "a key per record");
        found
    }

    /// A command button's hot key.
    pub fn key(&self, button: i32) -> Option<char> {
        let index = usize::try_from(button).ok().and_then(|b| self.keys.get(b)).copied()?;
        let key = letter(index);
        assert!(key.is_none_or(|k| k.is_ascii_lowercase()), "a letter");
        assert!(key.is_none() || button >= 0, "only a button has a key");
        key
    }

    /// A button's icon.
    pub fn icon(&self, button: i32) -> Option<&(u32, u32, Vec<u32>)> {
        let icon = usize::try_from(button).ok().and_then(|b| self.icons.get(b))?.as_ref();
        assert!(icon.is_none_or(|(w, h, t)| t.len() == (w * h) as usize), "a whole icon");
        assert!(icon.is_none() || button >= 0, "only a button has an icon");
        icon
    }
}

/// The length of a class's buildable list (`dbobjects` 0x47c, 200 tech ids).
const CLASS_TECHS_MAX: u32 = 200;

/// Every class's buildable list from `dbobjects` (`EEUnitClass::EEUnitClass` 0061c35b): the
/// first `buildable_tech_count` ids of the 200 at 0x47c, the order the panel walks them in.
fn class_techs(root: &std::path::Path) -> Result<Vec<Vec<i32>>, String> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    const LIST_AT: u32 = 0x47c;
    let bytes = std::fs::read(root.join("game/data/db/dbobjects.dat"))
        .map_err(|e| format!("dbobjects: {e}"))?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let mut lists = Vec::with_capacity(table.count() as usize);
    for position in 0..table.count() {
        let Some(record) = table.record(position) else { break };
        let count = Row::new(record)
            .map_or(0, |r| u32::try_from(r.buildable_tech_count()).unwrap_or(0))
            .min(CLASS_TECHS_MAX);
        let list: Vec<i32> = (0..count)
            .filter_map(|at| record.i32_at(LIST_AT + 4 * at))
            .filter(|id| *id != -1)
            .collect();
        lists.push(list);
    }
    assert!(lists.len() <= table.count() as usize, "a list per record");
    assert!(lists.iter().all(|l| l.len() <= CLASS_TECHS_MAX as usize), "bounded lists");
    Ok(lists)
}

/// The letter a hot key index names (`dbuihotkey` 1..26, A..Z), lower case.
pub fn letter(index: i32) -> Option<char> {
    let offset = u8::try_from(index).ok().filter(|i| (1..=26).contains(i))?;
    let key = char::from(b'a' + offset - 1);
    assert!(key.is_ascii_lowercase(), "a to z");
    assert!((1..=26).contains(&index), "an index of a letter");
    Some(key)
}

/// The squares that hot key `key` presses, among `shown` in the order the panel was filled:
/// every one that has it, the last filled first. `UIForm::UpdateKeyboard` (lle 1007280c) walks a
/// group's hot keys from its end and stops at the first that fires only when that one's `+0x35`
/// is clear, and `RebuildCommandButtons_00651a19` sets it on each of the panel's. A carrier has
/// Stop and Cancel on P, a Town Center two heroes' upgrades on X or on Z.
pub fn keyed<'a>(shown: impl Iterator<Item = &'a Entry>, key: char) -> Vec<Entry> {
    assert!(key.is_ascii_lowercase(), "a letter");
    let mut pressed: Vec<Entry> = shown.filter(|e| e.key == Some(key)).copied().collect();
    pressed.reverse();
    assert!(pressed.iter().all(|e| e.slot < 96), "squares of the grid");
    pressed
}

/// The squares the panel shows for `player`'s unit `unit` as the rebuild fills them
/// (`EEUIFMGMainGroup::RebuildCommandButtons_00651a19`, `notes/command_panel.md` 2.1): its
/// class's commands on the Action squares, then each tech of its class's buildable list, in the
/// list's order, that the player may build now, in its button's square; a later tech takes a
/// square an earlier one holds.
pub fn entries(world: &World<'_>, player: u8, unit: u32, buttons: &Buttons) -> Vec<Entry> {
    // The rebuild's gate: a unit with hit points (`+0x3c`) that takes commands (`+0x335`),
    // finished (`+0x340`; a building site shows nothing), of the local player, who is not out
    // (`+0x467` makes the player compared with none) and is a person (slot 29, `IsHuman`).
    let Some(found) = world
        .unit(unit)
        .filter(|u| u.alive && u.hit_points > 0 && u.owner == player && !u.foundation)
    else {
        return Vec::new();
    };
    if world.player(player).is_none_or(|p| p.defeated) || !world.is_human(player) {
        return Vec::new();
    }
    let mut made = commands(world, found, buttons);
    let techs = world.techs();
    for id in buttons.class_techs(found.class) {
        let Some(position) = techs.binary_search_by_key(id, |t| t.id).ok() else { continue };
        let tech = &techs[position];
        // Available (the node's slot 1), and either still open to queueing (node `+0x1d`, which
        // the town centres move for the Capitol and the Settlement) or already in the unit's
        // own production queue (`IsTechBeingProduced_004928b7`).
        let at = u16::try_from(position).expect("under TECH_COUNT_MAX");
        // A node that makes nothing is not available once researched (`IsAvailable` 005bef72:
        // `+4`, unless `+0x7c`), and queuing it anywhere shuts its `+0x1d` until a refund.
        let research = tech.object < 0;
        let done = research && world.researched(player, at);
        let open = world.town_tech_open(player, tech.id)
            && !(research && world.research_queued(player, at));
        if done
            || !world.available(player, tech)
            || !(open || in_production(world, techs, found, tech.id))
        {
            continue;
        }
        let Some(slot) = buttons.slot(tech.button) else { continue };
        if made.iter().any(|e| e.slot == slot && matches!(e.what, What::Command(_))) {
            continue;
        }
        made.retain(|e| e.slot != slot);
        made.push(Entry {
            slot,
            button: tech.button,
            what: What::Tech(position),
            dithered: dithered(world, found, tech),
            key: letter(tech.hotkey),
        });
    }
    assert!(made.len() <= 96, "a square each at most");
    assert!(made.iter().all(|e| e.key.is_none_or(|k| k.is_ascii_lowercase())), "letter keys");
    let tech_of = |e: &Entry| match e.what {
        What::Tech(t) => Some(t),
        What::Command(_) => None,
    };
    assert!(made.iter().filter_map(tech_of).all(|t| t < techs.len()), "rules' techs");
    assert!(
        made.iter().all(|e| made.iter().filter(|o| o.slot == e.slot).count() == 1),
        "a square shows one button"
    );
    assert!(
        made.iter().filter_map(tech_of).all(|t| world.available(player, &techs[t])),
        "only what may be built now"
    );
    made
}

/// The class's nine commands on the Action squares: ids 2 to 49 whose `dbbuttons` record
/// exists (`GetButtonRecord_005bb037`); an airport's third rally command (12) not before epoch
/// 10 (`UpdateTimedRallyButtons_006522c6`, the tech tree's `+0x4e4`).
fn commands(world: &World<'_>, found: &game::units::Unit, buttons: &Buttons) -> Vec<Entry> {
    let commands = world.kind(found.owner, found.class).commands;
    let early = found.class == AIRPORT
        && world.player(found.owner).is_some_and(|p| p.epoch < AIRPORT_RALLY_EPOCH);
    assert_eq!(commands.len(), ACTION_SLOTS.len(), "a square per command");
    assert!(ACTION_SLOTS.iter().all(|s| *s < 96), "the Action squares lie on the grid");
    let made: Vec<Entry> = commands
        .iter()
        .zip(ACTION_SLOTS)
        .filter(|(id, _)| (2..50).contains(*id) && buttons.exists(**id))
        .filter(|(id, _)| !(early && **id == AIRPORT_RALLY))
        .map(|(id, slot)| Entry {
            slot,
            button: *id,
            what: What::Command(*id),
            dithered: false,
            key: buttons.key(*id),
        })
        .collect();
    assert!(made.len() <= ACTION_SLOTS.len(), "a command a square");
    assert!(!early || made.iter().all(|e| e.what != What::Command(AIRPORT_RALLY)), "held back");
    made
}

/// Whether tech `tech_id` is in `found`'s production queue (`IsTechBeingProduced_004928b7`:
/// the unit's queue of tech ids `+0x4c..+0x50` holds it).
fn in_production(
    world: &World<'_>,
    techs: &[game::techs::Tech],
    found: &game::units::Unit,
    tech_id: i32,
) -> bool {
    let queue = world.queue(found);
    let held = queue.iter().any(|item| match *item {
        game::units::Item::Unit(class) => world.kind(found.owner, class).tech_id == tech_id,
        game::units::Item::Research(position) => {
            techs.get(usize::from(position)).is_some_and(|t| t.id == tech_id)
        }
        game::units::Item::Empty => false,
    });
    assert!(!held || !queue.is_empty(), "only a queue holds it");
    assert!(queue.len() <= game::units::QUEUE_MAX, "a bounded queue");
    held
}

/// Whether the panel unit `found`'s square for `tech` is dithered, as each frame's
/// `EEUIFMGStatusButton::CopyData` (00657893, `+0x14a`) decides: a power when the caster lacks
/// its mana; another tech when `CanBuildTech` fails at the unit's object (the button's
/// `+0x130`), count 1, with the price at that producer and mode 3.
pub fn dithered(world: &World<'_>, found: &game::units::Unit, tech: &game::techs::Tech) -> bool {
    let power = u8::try_from(tech.calamity).ok().and_then(|c| world.calamity_class(c));
    let powered = power.is_none_or(|c| found.mana >= c.cost);
    let terms = (tech, Some(found.class));
    let affordable = power.is_some()
        || world
            .can_build_tech(found.owner, terms, 1, true, game::can_build::Limited::Both)
            .is_ok();
    assert!(power.is_some() || powered, "only a power needs mana");
    assert!(power.is_none() || tech.calamity >= 0, "a power names its calamity");
    !(affordable && powered)
}

/// Each frame's look of the squares built for `unit` (`EEUIFMGStatusButton::CopyData`
/// 00657893): every tech square's dithering again; the squares themselves stay as built.
pub fn refresh(world: &World<'_>, unit: u32, entries: &mut [Entry]) {
    let Some(found) = world.unit(unit) else { return };
    let techs = world.techs();
    for entry in entries.iter_mut() {
        if let What::Tech(position) = entry.what
            && let Some(tech) = techs.get(position)
        {
            entry.dithered = dithered(world, found, tech);
        }
    }
    assert!(entries.iter().all(|e| !e.dithered || matches!(e.what, What::Tech(_))), "techs");
    assert!(entries.len() <= 96, "a square each at most");
}

/// The unit classes (`class+0x4b4`) whose panel counts the buildings they are to build rather
/// than a production queue: the citizen (6) and the fishing boat (22).
const BUILDERS: [i32; 2] = [6, 22];

/// The number each of `entries`' squares shows for the panel's unit `unit`
/// (`EEUIFMainGroup::UpdateQueueCounts` 0065241c, `notes/command_panel.md` 4): every button's
/// count is cleared, and when the unit is `player`'s each item of its production queue (a
/// citizen's, each building it is to build) adds one to the first tech button, in square order,
/// whose tech is the item's. Commands count nothing. The original counts runs of equal items
/// together, which adds up the same. The port's citizen holds one building to build at a time
/// (its build goal's site), so a citizen's count is at most one.
pub fn queue_counts(world: &World<'_>, player: u8, unit: u32, entries: &[Entry]) -> Vec<u32> {
    let mut counts = vec![0u32; entries.len()];
    let Some(found) = world.unit(unit).filter(|u| u.owner == player) else { return counts };
    let tech_of = |item: &game::units::Item| match *item {
        game::units::Item::Unit(class) => Some(world.kind(found.owner, class).tech_id),
        game::units::Item::Research(position) => {
            world.techs().get(usize::from(position)).map(|t| t.id)
        }
        game::units::Item::Empty => None,
    };
    let items: Vec<i32> = if BUILDERS.contains(&world.kind(found.owner, found.class).unit_class) {
        // The site its build goal names (`EEUGBuildRepair`), queued or under way.
        let site = match found.order_goal().target {
            game::behavior::Target::Build { site, .. } => world.unit(site),
            _ => None,
        };
        site.map(|s| world.kind(s.owner, s.class).tech_id).into_iter().collect()
    } else {
        world.queue(found).iter().filter_map(tech_of).collect()
    };
    for item in &items {
        let first = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| match e.what {
                What::Tech(t) => world.techs().get(t).is_some_and(|t| t.id == *item),
                What::Command(_) => false,
            })
            .min_by_key(|(_, e)| e.slot);
        if let Some((index, _)) = first {
            counts[index] += 1;
        }
    }
    assert_eq!(counts.len(), entries.len(), "a count per square");
    assert!(counts.iter().sum::<u32>() as usize <= items.len(), "each item counted once at most");
    assert!(
        entries.iter().zip(&counts).all(|(e, c)| *c == 0 || matches!(e.what, What::Tech(_))),
        "commands count nothing"
    );
    counts
}

/// The number of levels of `stat` queued behind the head of `player`'s upgrade queue for
/// `class` (`FUN_00556bb4`, stored on each upgrade button's `+0x128` by
/// `EEUIFMGMainGroup::UpdateButtonQueueCounts` 00656cf2): the head, in progress, is not
/// counted. Only the status bars draw it (`EEUIFMGStatusBar::CopyData` 00652da4).
pub fn queued_levels(world: &World<'_>, player: u8, class: u16, stat: u8) -> u32 {
    let kind = world.kind(player, class);
    let queued = usize::from(kind.upgrade_queued);
    assert!(queued <= kind.upgrade_queue.len(), "a bounded queue");
    let behind = kind.upgrade_queue[..queued].iter().skip(1).filter(|s| **s == stat).count();
    let count = u32::try_from(behind).expect("a short queue");
    assert!(count as usize <= queued.saturating_sub(1), "only behind the head");
    count
}

/// What pressing `entry`'s square does for `unit`: a command's ([`press_command`]), or its
/// tech's ([`press_tech`]).
pub fn press(world: &World<'_>, unit: u32, entry: &Entry) -> Option<Press> {
    let pressed = match entry.what {
        What::Tech(tech) => press_tech(world, unit, tech),
        What::Command(command) => press_command(world, unit, command),
    };
    assert!(
        pressed != Some(Press::Each(Each::Stop)) || entry.what == What::Command(STOP),
        "Stop's own"
    );
    assert!(
        pressed != Some(Press::Each(Each::Explore)) || entry.what == What::Command(EXPLORE),
        "Explore's"
    );
    assert!(
        !matches!(pressed, Some(Press::Aim(Aim::Garrison { .. })))
            || entry.what == What::Command(GARRISON),
        "Garrison's"
    );
    assert!(
        !matches!(pressed, Some(Press::Open(_)))
            || matches!(entry.what, What::Command(SET_BEHAVIOR | SET_FORMATION)),
        "only the sub-panel commands open one"
    );
    assert!(entry.slot < 96, "a square of the grid");
    assert!(matches!(entry.what, What::Tech(_)) || !entry.dithered, "commands are never dithered");
    pressed
}

/// What pressing command `command`'s button does for the panel's unit `unit`
/// (`EEUIFMGStatusButton::ExecuteCommand` 00658176, `notes/command_panel.md` 3.5): the commands
/// the port has a lockstep command for; `None` for the rest.
pub fn press_command(world: &World<'_>, unit: u32, command: i32) -> Option<Press> {
    let found = world.unit(unit)?;
    let in_place = world.kind(found.owner, found.class).unit_class == UNLOADS_IN_PLACE;
    assert!(command < 50, "a command's id, below the techs' buttons");
    assert!(found.id == unit, "the panel's unit");
    let pressed = match command {
        STOP => Press::Each(Each::Stop),
        EXPLORE => Press::Each(Each::Explore),
        PATROL => Press::Each(Each::Patrol),
        LOCK | UNLOCK => Press::Each(Each::Lock(command == LOCK)),
        REPLANT => Press::Each(Each::Replant),
        DISBAND => Press::Each(Each::Disband),
        SELF_DESTRUCT => Press::Each(Each::SelfDestruct),
        HEAL | HEAL_MECH => Press::Aim(Aim::Heal { unit }),
        RALLY => Press::Aim(Aim::Rally { building: unit }),
        GARRISON => Press::Aim(Aim::Garrison { citizen: unit }),
        UNLOAD if in_place => {
            let (x, y) = found.tile();
            let (x, y) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
            Press::Command(Action::Unload { transport: unit, x, y })
        }
        UNLOAD => Press::Aim(Aim::Unload { transport: unit }),
        ATTACK_GROUND => Press::Aim(Aim::AttackGround { unit }),
        SET_BEHAVIOR => Press::Open(crate::hud::STANCES),
        SET_FORMATION => Press::Open(crate::hud::FORMATIONS),
        FIGHTER_RALLY | BOMBER_RALLY | AIRPORT_RALLY => Press::Aim(Aim::AirportCommand {
            airport: unit,
            command: match command {
                FIGHTER_RALLY => 8,
                BOMBER_RALLY => 9,
                _ => 10,
            },
        }),
        AIRPORT_CANCEL => Press::Command(Action::ClearAirport { airport: unit }),
        _ => return None,
    };
    assert!(
        !matches!(pressed, Press::Command(Action::Unload { .. })) || in_place,
        "only a fortress unloads where it stands"
    );
    assert!(!matches!(pressed, Press::Aim(a) if a.unit() != unit), "the panel unit's aim");
    assert!(!matches!(pressed, Press::Open(_)) || command >= SET_BEHAVIOR, "sub-panels");
    assert!(command != AIRPORT_CANCEL || matches!(pressed, Press::Command(_)), "Cancel acts");
    assert!(
        !matches!(pressed, Press::Aim(Aim::AirportCommand { command, .. }) if !(8..=10).contains(&command)),
        "the airport's three rallies send 8, 9 and 10"
    );
    assert!(
        !matches!(pressed, Press::Command(Action::ClearAirport { .. }))
            || command == AIRPORT_CANCEL,
        "only Cancel clears an airport"
    );
    assert!(
        !matches!(pressed, Press::Aim(Aim::Heal { .. })) || matches!(command, HEAL | HEAL_MECH),
        "only the heal buttons aim a heal"
    );
    assert!(
        !matches!(pressed, Press::Each(_))
            || matches!(
                command,
                STOP | EXPLORE | PATROL | LOCK | UNLOCK | REPLANT | DISBAND | SELF_DESTRUCT
            ),
        "the selection acts only from its own buttons"
    );
    Some(pressed)
}

/// What pressing the square of tech `tech` (a position) does for `unit`
/// (`EEUIFMGStatusButton::ButtonUp` 006573d3): a power aims, a building from a unit that moves
/// places, a unit trains and anything else is researched.
pub fn press_tech(world: &World<'_>, unit: u32, tech: usize) -> Option<Press> {
    let found = world.unit(unit).filter(|u| u.alive)?;
    let made = *world.techs().get(tech)?;
    let press = if made.kind == game::techs::POWER_KIND {
        let class = u8::try_from(made.calamity).ok().and_then(|c| world.calamity_class(c))?;
        let on_unit = class.on_unit();
        Press::Aim(Aim::Cast { caster: unit, tech: made.id, on_unit })
    } else if let Ok(class) = u16::try_from(made.object) {
        // Placed when the object is a building (class slot 21; the carriers answer no, unit
        // class 21 besides), whoever makes it (`EEUIFMGStatusButton::ButtonUp` 006573d3).
        let kind = world.class(class)?;
        if !game::units::is_building(kind) {
            Press::Command(Action::Train { building: unit, class })
        } else if made.kind == game::techs::WALL_KIND {
            // Wall placement (mode 6).
            Press::Aim(Aim::Wall { builder: unit, tech: made.id })
        } else if kind.unit_class == game::behavior::gates::GATE_CLASS {
            // Gate placement (`notes/command_panel.md` 3.1), from a citizen or a wall.
            Press::Aim(Aim::Gate { builder: unit, tech: made.id })
        } else {
            Press::Aim(Aim::Build { builder: unit, class })
        }
    } else {
        Press::Command(Action::Research { building: unit, tech: made.id })
    };
    assert!(made.produced_by(found.class) || made.producer_count == 0, "a tech the unit offers");
    assert!(
        !matches!(press, Press::Aim(Aim::Cast { .. })) || made.kind == game::techs::POWER_KIND,
        "only a power aims a cast"
    );
    assert!(
        made.kind != game::techs::POWER_KIND || made.calamity >= 0,
        "a power names its calamity"
    );
    Some(press)
}

/// The command an aim becomes on a click at `tile`, with `unit` the unit under the cursor.
pub fn aimed(aim: Aim, tile: Option<(u16, u16)>, unit: Option<u32>) -> Option<Action> {
    let action = match aim {
        Aim::Build { builder, class } => Action::Build { unit: builder, class, tile: tile? },
        // The orientation is the world's to find (`main::aimed_click`).
        Aim::Gate { .. } | Aim::Wall { .. } => return None,
        Aim::Cast { caster, tech, on_unit: true } => {
            Action::CastOn { unit: caster, tech, target: unit?, tile: tile? }
        }
        Aim::Cast { caster, tech, on_unit: false } => {
            Action::Cast { unit: caster, tech, tile: tile? }
        }
        // The unit under the cursor or −1 (`FUN_006597ff`, `FUN_0050ec37`).
        Aim::Rally { building } => Action::SetRally {
            building,
            tile: tile?,
            target: unit.unwrap_or(game::command::NO_TARGET),
        },
        Aim::Garrison { citizen } => Action::Garrison { unit: citizen, container: unit? },
        Aim::Unload { transport } => {
            let (x, y) = tile?;
            Action::Unload { transport, x, y }
        }
        Aim::AttackGround { unit: by } => Action::AttackGround { unit: by, tile: tile? },
        Aim::Heal { unit: by } => Action::Heal { unit: by, target: unit? },
        Aim::AirportCommand { airport, command } => {
            Action::AirportCommand { airport, command, tile: tile?, target: unit, append: false }
        }
    };
    assert!(!matches!(action, Action::CastOn { .. }) || unit.is_some(), "a unit to cast on");
    assert!(
        !matches!(action, Action::Heal { target, .. } if Some(target) != unit),
        "a heal on the unit clicked"
    );
    assert!(
        !matches!(action, Action::Garrison { container, .. } if Some(container) != unit),
        "a garrison in the building clicked"
    );
    assert!(!matches!(action, Action::Cast { .. } | Action::Build { .. }) || tile.is_some());
    assert!(
        !matches!(action, Action::Unload { .. } | Action::AttackGround { .. }) || tile.is_some(),
        "a point to act at"
    );
    let actor = match (aim, action) {
        (Aim::Build { builder, .. }, Action::Build { unit, .. }) => builder == unit,
        (Aim::Rally { building }, Action::SetRally { building: b, .. }) => building == b,
        (Aim::Garrison { citizen }, Action::Garrison { unit, .. }) => citizen == unit,
        (Aim::Unload { transport }, Action::Unload { transport: t, .. }) => transport == t,
        (Aim::AttackGround { unit: by }, Action::AttackGround { unit, .. })
        | (Aim::Heal { unit: by }, Action::Heal { unit, .. }) => by == unit,
        (Aim::Cast { caster, .. }, Action::Cast { unit, .. } | Action::CastOn { unit, .. }) => {
            caster == unit
        }
        (Aim::AirportCommand { airport, .. }, Action::AirportCommand { airport: a, .. }) => {
            airport == a
        }
        _ => false,
    };
    assert!(actor, "the aim's own unit acts");
    assert!(!matches!(action, Action::SetRally { .. }) || tile.is_some(), "a rally needs a tile");
    assert!(!matches!(action, Action::AirportCommand { .. }) || tile.is_some(), "a point");
    assert!(
        !matches!(action, Action::AirportCommand { target, .. } if target != unit),
        "an airport command on the unit clicked"
    );
    assert!(
        !matches!(action, Action::CastOn { target, .. } if Some(target) != unit),
        "a unit cast on the unit clicked"
    );
    Some(action)
}

/// A short label for an upgrade stat, our own, standing in for its icon.
fn stat_label(stat: u8) -> &'static str {
    let label = match stat {
        0 => "AoE",
        1 => "Atk",
        2 => "Arw",
        3 => "Gun",
        4 => "Lsr",
        5 => "Msl",
        6 => "Prc",
        7 => "Shk",
        11 => "Rng",
        12 => "Rep",
        14 => "Spd",
        15 => "Cap",
        _ => "?",
    };
    assert!(!label.is_empty(), "a label");
    assert!(label.len() <= 3, "fits a small square");
    label
}

/// Whether the button of `stat` is dimmed for `player` (`EEUIBUpgrade::IsDimmed_0064050d`),
/// whose selection's first unit is of class `panel`: always without one (the selection empty,
/// as when another player's unit is looked at), when the game's options forbid unit
/// improvements (`DAT_00918e9b`), when the class can take no further level of the stat
/// (`FUN_00556c16`, [`World::upgrade_exhausted`]), and for the repair stat or one whose increase
/// fraction is not above 0. The class is the selection's, not the shown unit's.
fn stat_dimmed(world: &World<'_>, player: u8, panel: Option<u16>, stat: u8) -> bool {
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    let Some(class) = panel else { return true };
    assert!(world.class(class).is_some(), "a class of the game");
    world.options().unit_improvements != 1
        || world.upgrade_exhausted(player, class, stat)
        || stat == game::upgrades::REPAIR
        || world.upgrade_fraction(player, class, stat) <= 0.0
}

/// Whether the scenario editor dims the button of `stat` for its unit of `class`
/// (`EEUIBUpgrade::IsDimmed_0064050d` with the editor's flag `+0x12c`): only when the class
/// lacks the stat (`ClassHasUpgradeStat` 006266b5).
pub fn editor_stat_dimmed(world: &World<'_>, class: u16, stat: u8) -> bool {
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    let Some(base) = world.class(class) else { return true };
    let dimmed = !game::upgrades::class_has_stat(base, stat);
    assert!(stat != 13 || dimmed, "no class has stat 13");
    dimmed
}

/// The status box's buttons for `player`'s `unit`, as the player sees them: [`box_buttons`].
pub fn upgrade_buttons(world: &World<'_>, player: u8, unit: u32) -> Vec<crate::hud::UpgradeButton> {
    let buttons = box_buttons(world, (player, player), unit);
    assert!(buttons.len() <= game::upgrades::BUTTONS, "nine at most");
    assert!(buttons.is_empty() || world.unit(unit).is_some(), "a unit of the world");
    buttons
}

/// The status box's buttons for `unit` with `owner`'s stats, `viewer` looking
/// (`notes/command_panel.md` 8): each stat its class offers, in the box's order, with the base
/// value plus the bonus beside it, dimmed unless another level can be queued and the stat has a
/// step to give; a transport's as the room its passengers take out of its own, not shown to its
/// owner's enemies; then what the unit carries or holds ([`carried`]).
pub fn box_buttons(
    world: &World<'_>,
    (viewer, owner): (u8, u8),
    unit: u32,
) -> Vec<crate::hud::UpgradeButton> {
    let Some(class) = world.unit(unit).map(|u| u.class) else { return Vec::new() };
    let Some(base) = world.class(class) else { return Vec::new() };
    let kind = world.kind(owner, class);
    let (stats, count) = game::upgrades::offered(base);
    assert!(count <= game::upgrades::BUTTONS, "nine at most");
    assert_eq!(kind.upgrade, base.upgrade, "a player's copy keeps its record");
    let hostile = viewer != owner && world.at_war(owner, viewer);
    // The person's own unit shown is the selection's first; another's is shown only with the
    // selection empty, which dims every button.
    let panel = (viewer == owner).then_some(class);
    let room = game::upgrades::TRANSPORT_CAPACITY;
    let offered = stats[..count].iter().filter(|s| **s != room || !hostile).map(|s| (*s, None));
    let load = carried(world, unit).map(|load| (room, Some(load)));
    let buttons: Vec<crate::hud::UpgradeButton> = offered
        .chain(load)
        .take(game::upgrades::BUTTONS)
        .enumerate()
        .map(|(index, (stat, load))| {
            let shown = |c: &game::classes::Class| game::upgrades::shown_value(c, stat);
            let bonus = game::upgrades::shown_bonus(kind, base, stat);
            let text = match load {
                Some(load) => load.text(),
                None if stat == room => {
                    format!("{}/{}", world.aboard(unit).1, base.transport_capacity)
                }
                None => format!("{}+{}", shown(base), bonus),
            };
            let dimmed = stat_dimmed(world, viewer, panel, stat);
            crate::hud::UpgradeButton {
                index: u8::try_from(index).expect("nine"),
                stat,
                resource: load.map(|l| l.resource),
                label: stat_label(stat),
                text,
                dimmed,
                queued: queued_levels(world, owner, class, stat),
            }
        })
        .collect();
    assert!(buttons.len() <= game::upgrades::BUTTONS, "nine at most");
    assert!(buttons.iter().all(|b| b.index < 9), "places among nine");
    assert!(buttons.iter().all(|b| b.label != "?"), "every offered stat has a label");
    buttons
}

/// What a unit carries or holds, as the status box shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carried {
    /// The resource type, 2 food to 6 iron.
    pub resource: u8,
    pub amount: u32,
    /// The most a citizen or a fishing boat carries.
    pub most: Option<u32>,
}

impl Carried {
    /// "7/15" for a gatherer, else the amount alone.
    pub fn text(self) -> String {
        let text = self
            .most
            .map_or_else(|| self.amount.to_string(), |most| format!("{}/{most}", self.amount));
        assert!(self.amount > 0, "something to show");
        assert!(text.contains('/') == self.most.is_some(), "a gatherer's share");
        text
    }
}

/// What `unit` carries or holds (`UpdateUpgradeButtonText_00655e96`'s end): its resource
/// (`u+0x38`, 2 food to 6 iron) and amount (`u+0x40`), when above none; with its player's
/// carrying capacity (stats `+0x14c`) for a citizen (unit class 6) or a fishing boat (22). A
/// tree, a mine or a farm shows what it has left.
pub fn carried(world: &World<'_>, unit: u32) -> Option<Carried> {
    let found = world.unit(unit)?;
    let class = world.class(found.class)?;
    let gathers =
        matches!(class.unit_class, game::units::CITIZEN_CLASS | game::units::FISHING_BOAT_CLASS);
    let (resource, amount) = if gathers || found.load > 0 {
        (i32::from(found.load_type), found.load)
    } else {
        (world.resource_type_of(found), found.amount)
    };
    let resource = u8::try_from(resource).ok().filter(|r| (2..=6).contains(r))?;
    let capacity = world.kind(found.owner, found.class).carry_capacity;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few units")]
    let most = gathers.then_some((capacity + 0.5).max(0.0) as u32);
    assert!((2..=6).contains(&resource), "food to iron");
    assert!(most.is_none() || gathers, "only a gatherer has a most");
    (amount > 0).then_some(Carried { resource, amount, most })
}

/// What a status bar measures (`EEUIFMGStatusBox_cpp_006549c1`): the left bar a unit's hit
/// points; the middle one an airplane's flight time, a building's garrison or a priest's mana.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gauge {
    HitPoints,
    Flight,
    Garrison,
    Mana,
}

/// One status bar as the status box fills it and `UpdateUpgradeButtonText_00655e96` writes it:
/// the gauge, its value and range ("%d/%d" under the bar), the bonus over the class's own
/// ("+ %d" over the bar; none for a garrison), the upgrade stat a click buys, whether it can be
/// clicked (`+0x14f`), whether it is dimmed (`EEUIBUpgrade::IsDimmed_0064050d`) and the levels
/// of its stat queued behind the head (`+0x128`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusBar {
    pub gauge: Gauge,
    pub now: u32,
    pub most: u32,
    pub bonus: Option<u32>,
    pub stat: u8,
    pub clickable: bool,
    pub dimmed: bool,
    pub queued: u32,
}

/// The unit class whose flight time shows no bar (`+0x4b4` 28, tested before the flight bar).
const NO_FLIGHT_BAR: i32 = 28;

/// The gates' unit class (`class+0x4b4` 25), whose name the status box follows with its lock.
const GATES: i32 = 25;

/// What the status box adds to a gate's name (`EEUIFMGStatusBox_cpp_006549c1`, after the name
/// at 00654af1): "(Locked)" (0x7c7c) while its player has locked it (`+0x33c`), else
/// "(Unlocked)" (0x7c7d), appended with no space between. Any other unit adds nothing.
pub fn lock_caption(world: &World<'_>, unit: u32) -> Option<u32> {
    let found = world.unit(unit)?;
    let gate = world.kind(found.owner, found.class).unit_class == GATES;
    let caption = gate.then_some(if found.locked { LOCKED } else { UNLOCKED });
    assert!(caption.is_none() || gate, "only a gate says its lock");
    assert!(caption.is_none_or(|c| c == LOCKED || c == UNLOCKED), "one of the two");
    caption
}

/// The two words of [`lock_caption`] (`Language.dll`).
pub const LOCKED: u32 = 0x7c7c;
pub const UNLOCKED: u32 = 0x7c7d;

/// The status box's two bars for `unit` as `player` sees it (`EEUIFMGStatusBox_cpp_006549c1`):
/// the left one, hit points, for any class with hit points but resources (unit class 1); the
/// middle one, the first of flight time (a class with flight time, not of unit class 28),
/// garrison (a class with room, unless its owner is another player hostile to `player`) and mana
/// (a class with mana). Hit points, flight time and mana can be clicked to buy their stat (9, 8,
/// 8); a garrison cannot. Flight time is in whole seconds (the original divides by 1000).
pub fn status_bars(world: &World<'_>, player: u8, unit: u32) -> [Option<StatusBar>; 2] {
    let Some(unit) = world.unit(unit) else { return [None, None] };
    let Some(base) = world.class(unit.class) else { return [None, None] };
    let kind = world.kind(unit.owner, unit.class);
    let own = unit.owner == player;
    let bar = |gauge, (now, most): (u32, u32), bonus, stat: u8, clickable| StatusBar {
        gauge,
        now,
        most,
        bonus,
        stat,
        clickable,
        dimmed: stat_dimmed(world, player, own.then_some(unit.class), stat),
        queued: if own { queued_levels(world, player, unit.class, stat) } else { 0 },
    };
    let left = (base.hit_points > 0 && base.unit_class != 1).then(|| {
        let bonus = kind.hit_points.saturating_sub(base.hit_points);
        let points = (unit.hit_points, kind.hit_points);
        bar(Gauge::HitPoints, points, Some(bonus), game::upgrades::HIT_POINTS, true)
    });
    let hostile = !own && world.at_war(unit.owner, player);
    let middle = if base.flight_milliseconds > 0 && base.unit_class != NO_FLIGHT_BAR {
        let seconds = (unit.flight_milliseconds / 1000, kind.flight_milliseconds / 1000);
        let bonus = kind.flight_milliseconds.saturating_sub(base.flight_milliseconds) / 1000;
        Some(bar(Gauge::Flight, seconds, Some(bonus), game::upgrades::MANA, true))
    } else if base.garrison_capacity > 0 && !hostile {
        let room = (unit.garrison, base.garrison_capacity);
        Some(bar(Gauge::Garrison, room, None, game::upgrades::TRANSPORT_CAPACITY, false))
    } else if base.mana_maximum > 0 {
        let bonus = kind.mana_maximum.saturating_sub(base.mana_maximum);
        let mana = (unit.mana, kind.mana_maximum);
        Some(bar(Gauge::Mana, mana, Some(bonus), game::upgrades::MANA, true))
    } else {
        None
    };
    assert!(left.is_none_or(|b| b.gauge == Gauge::HitPoints), "the left bar is hit points");
    assert!(middle.is_none_or(|b| b.clickable != (b.gauge == Gauge::Garrison)), "clickable");
    assert!(middle.is_none_or(|b| b.bonus.is_none() == (b.gauge == Gauge::Garrison)));
    [left, middle]
}

/// How far the item at the front of `unit`'s production queue has come, as `(done, total)`
/// milliseconds, for the portrait's progress (`FUN_0064297d`, from `EEUICPortrait::SetUnit`
/// and the status box's update): only for the person's own unit (`+0x18` is the local player)
/// with an item started (`+0x27c`, the milliseconds left, above 0). The interface works the
/// total out afresh from the item's tech, as the original does: the tech's build time
/// (`vtable+0x10`: an epoch's whole for the person, `EETechTreeEpoch::GetBuildTime`) times the
/// made class's multiplier (`+0x94`, one less the time cut) for a tech that makes an object, else
/// 1.0, truncated (`_ftol`). A retry's five seconds can leave more than the total, so the done
/// part is never below 0.
pub fn production_progress(world: &World<'_>, player: u8, unit: u32) -> Option<(u32, u32)> {
    let found = world.unit(unit).filter(|u| u.owner == player && u.alive)?;
    if found.production_milliseconds <= 0 {
        return None;
    }
    let total = match *world.queue(found).first()? {
        game::units::Item::Unit(class) => {
            let kind = world.kind(found.owner, class);
            let tech = game::techs::find(world.techs(), kind.tech_id)?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "_ftol")]
            let made = (f64::from(tech.build_milliseconds) * f64::from(1.0 - kind.time_cut)) as u32;
            made
        }
        game::units::Item::Research(position) => {
            world.techs().get(usize::from(position))?.build_milliseconds
        }
        game::units::Item::Empty => return None,
    };
    let left = u32::try_from(found.production_milliseconds).expect("above 0");
    let total = total.max(1);
    let done = total.saturating_sub(left);
    assert!(done < total || left == 0, "a started item has time left");
    assert!(total > 0, "a share needs a whole");
    Some((done, total))
}

#[cfg(test)]
mod tests {
    use game::command::Action;

    /// A key that two squares share presses both, the last filled first; another's, neither.
    #[test]
    fn a_shared_key_presses_every_square() {
        let entry = |slot, key| super::Entry {
            slot,
            button: 1,
            what: super::What::Command(super::STOP),
            dithered: false,
            key,
        };
        let shown =
            [entry(1, Some('p')), entry(2, None), entry(16, Some('p')), entry(17, Some('b'))];
        let slots =
            |key| -> Vec<u8> { super::keyed(shown.iter(), key).iter().map(|e| e.slot).collect() };
        assert_eq!(slots('p'), [16, 1]);
        assert_eq!(slots('b'), [17]);
        assert!(slots('z').is_empty(), "nobody's key");
    }

    /// `LoadButtonTexture_004cfe6b`'s cell: (0, 0) leaves the picture as it is; a cell shifts
    /// it by 41 texels a step, and past a side every coordinate reads the last texel, as the
    /// texture's clamp does (record 1162's (5, 5) on 64 texels: its last corner everywhere).
    #[test]
    fn a_button_icon_starts_at_its_cell() {
        let side = 64u32;
        let picture: Vec<u32> = (0..side * side).collect();
        let whole = super::icon_cell((side, side, picture.clone()), (0, 0));
        assert_eq!(whole.2, picture, "the first cell is the picture");
        let (w, h, one) = super::icon_cell((side, side, picture.clone()), (1, 0));
        assert_eq!((w, h), (side, side));
        assert_eq!(one[0], 41, "a cell across");
        assert_eq!(one[22], 63, "clamped at the right side");
        assert_eq!(one[usize::try_from(side).unwrap()], side + 41, "rows unshifted");
        let (_, _, corner) = super::icon_cell((side, side, picture), (5, 5));
        assert!(corner.iter().all(|t| *t == side * side - 1), "the last corner everywhere");
    }

    /// A building aim takes the clicked tile; a unit cast needs a unit; a tile cast a tile.
    #[test]
    fn aims_become_commands() {
        let build = super::Aim::Build { builder: 1, class: 34 };
        assert_eq!(
            super::aimed(build, Some((3, 4)), None),
            Some(Action::Build { unit: 1, class: 34, tile: (3, 4) })
        );
        let plague = super::Aim::Cast { caster: 1, tech: 1019, on_unit: true };
        assert_eq!(super::aimed(plague, Some((3, 4)), None), None, "no unit under the cursor");
        assert_eq!(
            super::aimed(plague, Some((3, 4)), Some(9)),
            Some(Action::CastOn { unit: 1, tech: 1019, target: 9, tile: (3, 4) })
        );
        let quake = super::Aim::Cast { caster: 1, tech: 1018, on_unit: false };
        assert_eq!(
            super::aimed(quake, Some((5, 6)), Some(9)),
            Some(Action::Cast { unit: 1, tech: 1018, tile: (5, 6) })
        );
        let heal = super::Aim::Heal { unit: 1 };
        assert_eq!(super::aimed(heal, Some((5, 6)), None), None, "no unit to heal");
        assert_eq!(
            super::aimed(heal, Some((5, 6)), Some(9)),
            Some(Action::Heal { unit: 1, target: 9 })
        );
    }

    /// Each selection-wide button's order names the unit it is sent for: Disband is its own
    /// command, not Delete.
    #[test]
    fn each_order_names_its_unit() {
        use super::Each;
        assert_eq!(Each::Lock(true).action(4), Action::Lock { unit: 4, locked: true });
        assert_eq!(Each::Lock(false).action(4), Action::Lock { unit: 4, locked: false });
        let replant = Each::Replant.action(4);
        assert!(matches!(replant, Action::Member { order: 0x81, unit: 4, a: u32::MAX, .. }));
        assert_eq!(Each::Disband.action(4), Action::Disband { unit: 4 });
        assert_eq!(Each::SelfDestruct.action(4), Action::SelfDestruct { unit: 4 });
        assert_eq!(Each::Stop.action(4), Action::Stop { unit: 4 });
    }

    /// Hot key indices 1..26 are the letters a..z (Stop's 16 is p); others are none.
    #[test]
    fn hot_keys_are_letters() {
        assert_eq!(super::letter(1), Some('a'));
        assert_eq!(super::letter(16), Some('p'));
        assert_eq!(super::letter(26), Some('z'));
        assert_eq!(super::letter(0), None);
        assert_eq!(super::letter(27), None);
        assert_eq!(super::letter(-1), None);
    }

    /// The Garrison aim: a click on a building orders the citizen into it; a click on bare
    /// ground orders nothing.
    #[test]
    fn a_garrison_aim_takes_the_building_clicked() {
        let aim = super::Aim::Garrison { citizen: 7 };
        let order = super::aimed(aim, Some((3, 4)), Some(9));
        assert_eq!(order, Some(Action::Garrison { unit: 7, container: 9 }));
        assert_eq!(super::aimed(aim, Some((3, 4)), None), None, "no building, no order");
    }

    /// The aims the command buttons start become their commands on a click: Unload unloads the
    /// transport at the tile, Attack Ground attacks it; neither orders anything without a tile
    /// under the mouse.
    #[test]
    fn command_aims_become_their_commands() {
        let unload = super::Aim::Unload { transport: 4 };
        let order = super::aimed(unload, Some((7, 8)), None);
        assert_eq!(order, Some(Action::Unload { transport: 4, x: 7, y: 8 }));
        let ground = super::Aim::AttackGround { unit: 5 };
        let order = super::aimed(ground, Some((7, 8)), Some(9));
        assert_eq!(order, Some(Action::AttackGround { unit: 5, tile: (7, 8) }), "the ground");
        for aim in [unload, ground] {
            assert_eq!(super::aimed(aim, None, Some(9)), None, "no tile, no order");
        }
        assert_eq!(ground.unit(), 5);
        assert_eq!(unload.unit(), 4);
    }

    /// Over Waterloo's world, each command button raises its command for a moving unit of a
    /// player's (`ExecuteCommand` 00658176): Stop, Explore, Patrol and Disband act on the
    /// selection; Rally, Garrison, Unload and Attack Ground aim with the unit; Set Unit Behavior and
    /// Set Formation open their sub-panels; Lock (25), with no command in the port, does nothing.
    #[test]
    fn each_command_button_raises_its_command() {
        use super::{Aim, Each, Press};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let unit = world
            .units()
            .iter()
            .find(|u| {
                let kind = world.kind(u.owner, u.class);
                u.alive && u.owner > 0 && kind.maximum_velocity > 0.0 && kind.unit_class != 29
            })
            .expect("Waterloo has soldiers")
            .id;
        let press = |command| super::press_command(&world, unit, command);
        assert_eq!(press(super::STOP), Some(Press::Each(Each::Stop)));
        assert_eq!(press(super::EXPLORE), Some(Press::Each(Each::Explore)));
        assert_eq!(press(super::DISBAND), Some(Press::Each(Each::Disband)));
        assert_eq!(press(super::LOCK), Some(Press::Each(Each::Lock(true))));
        assert_eq!(press(super::UNLOCK), Some(Press::Each(Each::Lock(false))));
        assert_eq!(press(super::REPLANT), Some(Press::Each(Each::Replant)));
        assert_eq!(press(super::SELF_DESTRUCT), Some(Press::Each(Each::SelfDestruct)));
        assert_eq!(press(super::HEAL), Some(Press::Aim(Aim::Heal { unit })));
        assert_eq!(press(super::HEAL_MECH), Some(Press::Aim(Aim::Heal { unit })));
        assert_eq!(press(super::RALLY), Some(Press::Aim(Aim::Rally { building: unit })));
        assert_eq!(press(super::GARRISON), Some(Press::Aim(Aim::Garrison { citizen: unit })));
        assert_eq!(press(super::UNLOAD), Some(Press::Aim(Aim::Unload { transport: unit })));
        assert_eq!(press(super::ATTACK_GROUND), Some(Press::Aim(Aim::AttackGround { unit })));
        // `ExecuteCommand` 00658176's case 0x12 makes the patrol message at once (`FUN_006586e9`
        // with 0xffffffff), as Explore's does its own; it starts no aiming mode.
        assert_eq!(press(super::PATROL), Some(Press::Each(Each::Patrol)));
        let sent = Each::Patrol.action(unit);
        assert!(matches!(sent, Action::Member { order: 0x73, a: u32::MAX, .. }), "{sent:?}");
        assert_eq!(press(super::SET_BEHAVIOR), Some(Press::Open(crate::hud::STANCES)));
        assert_eq!(press(super::SET_FORMATION), Some(Press::Open(crate::hud::FORMATIONS)));
        assert_eq!(
            press(22),
            Some(Press::Command(Action::ClearAirport { airport: unit })),
            "the airport's Cancel clears its commands"
        );
        let entry = super::Entry {
            slot: 0,
            button: super::STOP,
            what: super::What::Command(super::STOP),
            dithered: false,
            key: Some('p'),
        };
        let pressed = super::press(&world, unit, &entry);
        assert_eq!(pressed, Some(Press::Each(Each::Stop)), "a square presses");
    }

    /// Over Waterloo's world, the status bars follow the status box's tests unit by unit: no
    /// hit-point bar on a resource, a garrison bar (unclickable, without a bonus, counting the
    /// garrison against the class's room) on a player's own building with room, and the middle
    /// bar's gauge chosen flight time first, then garrison, then mana.
    #[test]
    fn the_status_bars_follow_the_box() {
        use super::Gauge;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let (mut garrisons, mut resources) = (0, 0);
        for unit in world.units().iter().filter(|u| u.alive) {
            let base = world.class(unit.class).unwrap();
            let [left, middle] = super::status_bars(&world, unit.owner, unit.id);
            if base.unit_class == 1 {
                resources += 1;
                assert_eq!(left, None, "a resource shows no hit points");
            } else if base.hit_points > 0 {
                let left = left.unwrap();
                assert_eq!(
                    (left.now, left.gauge, left.stat),
                    (unit.hit_points, Gauge::HitPoints, 9)
                );
            }
            let expected = if base.flight_milliseconds > 0 && base.unit_class != 28 {
                Some(Gauge::Flight)
            } else if base.garrison_capacity > 0 {
                Some(Gauge::Garrison)
            } else if base.mana_maximum > 0 {
                Some(Gauge::Mana)
            } else {
                None
            };
            assert_eq!(middle.map(|b| b.gauge), expected, "class {}", unit.class);
            if let Some(bar) = middle.filter(|b| b.gauge == Gauge::Garrison) {
                garrisons += 1;
                assert!(!bar.clickable && bar.bonus.is_none(), "a garrison is not bought here");
                assert_eq!((bar.now, bar.most), (unit.garrison, base.garrison_capacity));
            }
        }
        assert!(garrisons > 0 && resources > 0, "Waterloo has towns and trees");
    }

    /// The status box's last buttons (`UpdateUpgradeButtonText_00655e96`), over Waterloo's world:
    /// a tree shows its wood, a citizen sent to it "n/15" once it has cut some and nothing
    /// before, a transport the room its passengers take of its own, hidden from its owner's
    /// enemies, and a fishing boat no attack. The citizen's box is drawn into
    /// `game/compare/port-carried-load.bmp`.
    #[test]
    fn the_box_shows_loads_and_room() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let of = |w: &game::world::World<'_>, unit_class: i32| {
            (0..u16::MAX)
                .take_while(|c| w.class(*c).is_some())
                .find(|c| {
                    w.class(*c).is_some_and(|k| k.unit_class == unit_class && k.hit_points > 0)
                })
                .expect("a class of the kind")
        };
        let wooden = |u: &&game::units::Unit| {
            u.alive && u.amount > 0 && world.class(u.class).is_some_and(|c| c.resource_type == 3)
        };
        let tree = *world.units().iter().find(wooden).expect("Waterloo has trees");
        let wood = super::carried(&world, tree.id).expect("a tree holds wood");
        assert_eq!((wood.resource, wood.text()), (3, tree.amount.to_string()));
        // The first of unit class 6 is the engineer, who gathers nothing.
        let citizen = (0..u16::MAX)
            .take_while(|c| world.class(*c).is_some())
            .find(|c| {
                world.class(*c).is_some_and(|k| {
                    k.unit_class == game::units::CITIZEN_CLASS && k.gather_milliseconds[0] > 0
                })
            })
            .expect("a citizen who cuts wood");
        let cutter = (1..6u8)
            .flat_map(|d| [(d, 0), (0, d)])
            .find_map(|(x, y)| {
                let at = (tree.x + f32::from(x), tree.y + f32::from(y));
                world.spawn(1, citizen, at.0, at.1, None).ok()
            })
            .expect("a place by the tree");
        assert_eq!(super::carried(&world, cutter), None, "empty hands");
        let before = super::upgrade_buttons(&world, 1, cutter).len();
        let action = Action::Gather { unit: cutter, target: tree.id };
        let tick = world.tick();
        world.submit(game::command::Command { tick, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..4000 {
            if super::carried(&world, cutter).is_some() {
                break;
            }
            world.step();
        }
        let load = super::carried(&world, cutter).expect("some wood cut");
        assert_eq!((load.resource, load.most), (3, Some(15)));
        let buttons = super::upgrade_buttons(&world, 1, cutter);
        assert_eq!(buttons.len(), before + 1, "after its stats");
        let last = buttons.last().unwrap();
        assert_eq!((last.resource, last.text.as_str()), (Some(3), load.text().as_str()));
        let hud = crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap();
        let mut pixels = vec![0x0020_4020u32; 800 * 600];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        hud.draw(800, 600, true, &mut canvas);
        assert_eq!(hud.draw_upgrades(&buttons, (800, 600), &mut canvas) as usize, buttons.len());
        let file = root.join("game/compare/port-carried-load.bmp");
        crate::hud::tests::save_bmp(&file, (800, 600), &pixels);
        let ship = of(&world, 18);
        let ship = world.spawn(1, ship, tree.x + 8.0, tree.y, None).expect("a transport");
        let room = world.class(world.unit(ship).unwrap().class).unwrap().transport_capacity;
        let seen = super::box_buttons(&world, (1, 1), ship);
        assert_eq!(seen.last().unwrap().text, format!("0/{room}"), "its room, none aboard");
        let enemy = (2..16u8).find(|p| world.at_war(1, *p)).expect("an enemy");
        let looked = super::box_buttons(&world, (enemy, 1), ship);
        assert_eq!(looked.len(), seen.len() - 1);
        // Another's unit is looked at with the selection empty, so `IsDimmed_0064050d` finds no
        // first selected unit and dims every button (and bar), whatever its owner could buy.
        assert!(looked.iter().all(|b| b.dimmed), "every button dimmed for a look");
        let bars = super::status_bars(&world, enemy, ship);
        assert!(bars.iter().flatten().all(|b| b.dimmed), "every bar dimmed for a look");
        let boat = of(&world, game::units::FISHING_BOAT_CLASS);
        let boat = world.spawn(1, boat, tree.x, tree.y + 8.0, None).expect("a fishing boat");
        let shown = super::upgrade_buttons(&world, 1, boat);
        assert!(shown.iter().all(|b| b.stat != game::upgrades::ATTACK), "no attack button");
    }

    /// The status box follows a gate's name with its lock (`EEUIFMGStatusBox_cpp_006549c1`,
    /// strings 0x7c7c and 0x7c7d): over Waterloo's world, a gate built for player 1 says
    /// "Unlocked", and after its player's `EEMLockUnlock` "Locked"; a soldier adds nothing.
    #[test]
    fn a_gate_says_its_lock() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let soldier = *world.units().iter().find(|u| u.owner == 1 && u.alive).unwrap();
        assert_eq!(super::lock_caption(&world, soldier.id), None, "only a gate");
        let gate = (0..u16::MAX)
            .take_while(|c| world.class(*c).is_some())
            .find(|c| world.class(*c).is_some_and(|k| k.unit_class == 25))
            .expect("the game has gates");
        let built = world.spawn(1, gate, soldier.x + 4.0, soldier.y + 4.0, None).unwrap();
        assert_eq!(super::lock_caption(&world, built), Some(super::UNLOCKED), "as built");
        let action = Action::Lock { unit: built, locked: true };
        let tick = world.tick();
        world.submit(game::command::Command { tick, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert!(world.unit(built).unwrap().locked, "its player locked it");
        assert_eq!(super::lock_caption(&world, built), Some(super::LOCKED), "locked");
        if let Some(dll) = crate::hud::language(&root) {
            let mut text = [0u16; 32];
            let n = db::strings::string(&dll, super::LOCKED, &mut text).unwrap();
            assert_eq!(String::from_utf16_lossy(&text[..n]), "(Locked)");
        }
    }

    /// A tech's square is its button's `ui_location` as the rebuild takes it: none when negative
    /// or 10,000 or more, else clamped to 95; a command needs only its record to exist.
    #[test]
    fn squares_follow_the_rebuilds_rule() {
        let slots = vec![-1, 0, 95, 96, 9_999, 10_000];
        let buttons = super::Buttons {
            keys: vec![0; slots.len()],
            icons: vec![None; slots.len()],
            slots,
            class_techs: Vec::new(),
        };
        let squares: Vec<Option<u8>> = (0..6).map(|b| buttons.slot(b)).collect();
        assert_eq!(squares, [None, Some(0), Some(95), Some(95), Some(95), None]);
        assert!(buttons.exists(0) && buttons.exists(5), "records, whatever their squares");
        assert!(!buttons.exists(6) && !buttons.exists(-1), "no record");
    }
}

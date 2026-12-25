//! The live view's marks of the selection's goals (`game::graphical_goals`, `view::goal_marks`,
//! `notes/rendering.md` 10.6.1): the manager's lists of effects, one a mark, kept from frame to
//! frame as `EEGraphicalGoalManager` keeps them.
//!
//! Each frame the world names the viewer's marks in order; the `i`th mark of a kind takes the
//! `i`th effect of that kind's list, a new one appended at the back when the list is shorter
//! (`EEGraphicalGoalManager::AddGoal` 004fcd9c), and the effects it named are moved to its
//! points (`FUN_004fcc29`: a line's two ends, an icon's end). Then each list loses effects from
//! its front until it is no longer than the frame's count (`TrimGoals` 004fd659), so when a
//! selection's marks fall, the effects left at the back keep last frame's places for a frame
//! **[sure: the original's order]**. Every icon steps each frame (`EEE3DIcon::Update`).
//!
//! The conversion indicator (record 0x5e) is an icon too, on a unit a priest works on
//! ([`State::feed_conversions`]).

use game::graphical_goals::{Goals, MARKS, Mark, RECORDS};
use std::collections::BTreeMap;
use view::effects::Kind;
use view::goal_marks::Icon;
use view::model_effects::Look;

/// The marks a kind's list holds at most (the game's bound).
const LIST_MAX: usize = game::graphical_goals::GOALS_MAX;
const _: () = assert!(MARKS == RECORDS.len() && LIST_MAX >= 64);
/// The conversion indicator's record (`dbgfxeffects` 94, "Priest Conversion Indiator"), which
/// `AttemptConversion_005fff1b` names itself.
const CONVERSION: u16 = 0x5e;

/// The manager's lists: the lines' ends, and each icon kind's icons.
#[derive(Debug, Default)]
pub struct State {
    lines: Vec<([f32; 3], [f32; 3])>,
    icons: [Vec<Icon>; MARKS],
    goals: Option<Box<Goals>>,
    /// The indicator each priest keeps (its handle `+0x2bc`), by the priest's id, with the
    /// unit it stands on.
    conversions: BTreeMap<u32, (u32, Icon)>,
    /// The indicators the viewer sees.
    seen: Vec<Icon>,
}

impl State {
    /// The conversion indicators of one frame: a priest's attempt on an enemy it has the mana
    /// for (`AttemptConversion_005fff1b`) puts one icon on the target, unless it has one; it
    /// goes when the priest stops converting or the target is its own (`FUN_005e9641`, from its
    /// update 00600664, the action's entry 00600267 and `ConvertTarget_006000c6`), or when its
    /// own lifetime ends. It stands at its unit's place, lifted by the unit's height at its
    /// model's first frame (`FUN_004e9107`, `FUN_005ec90c` with 0). `viewer` sees those on
    /// tiles in its sight.
    fn feed_conversions(
        &mut self,
        world: &game::world::World<'_>,
        viewer: u8,
        (kinds, shapes): (&[Kind], &crate::effects::Library),
        elapsed: f32,
    ) {
        let (Some(Kind::Model(kind)), Some(look)) =
            (kinds.get(usize::from(CONVERSION)), icon_look(kinds, CONVERSION))
        else {
            return;
        };
        let mut kept = BTreeMap::new();
        for priest in world.living().filter(|u| !u.held) {
            let held = self.conversions.remove(&priest.id);
            let Some(target) = converts(world, priest) else { continue };
            let held = held.filter(|(unit, _)| *unit == target.id);
            if held.is_none() && priest.mana < world.conversion_cost(priest) {
                continue;
            }
            let [x, y, z] = crate::effects::unit_place(world, target);
            let place = [x, y, z + crate::warp_view::height_at(world, target, 0)];
            let (_, mut icon) = held.unwrap_or_else(|| {
                let icon = Icon::new(CONVERSION, &look, place);
                let spun = shapes.shape(CONVERSION).map_or(icon, |(model, _)| icon.spun(&model));
                (target.id, spun)
            });
            icon.place = place;
            if icon.step(kind, &look, elapsed) {
                kept.insert(priest.id, (target.id, icon));
            }
        }
        self.conversions = kept;
        self.seen.clear();
        self.seen.extend(self.conversions.values().map(|(_, icon)| *icon).filter(|icon| {
            crate::effects::in_sight(world.map(), viewer, (icon.place[0], icon.place[1]))
        }));
        assert!(self.conversions.len() <= world.units().len(), "one a priest");
        assert!(self.seen.len() <= self.conversions.len(), "those in sight");
    }

    /// One frame of `elapsed` milliseconds of `viewer`'s marks in `world`, its icons' records
    /// in `shapes`.
    pub fn feed(
        &mut self,
        world: &game::world::World<'_>,
        viewer: u8,
        shapes: &crate::effects::Library,
        elapsed: f32,
    ) {
        let kinds = shapes.kinds.as_slice();
        let kept = u32::try_from(self.icons[Mark::Rally.index()].len()).unwrap_or(u32::MAX);
        let goals = self.goals.get_or_insert_with(|| Box::new(Goals::EMPTY));
        world.graphical_goals(viewer, kept, goals);
        let mut made = [0usize; MARKS];
        for goal in goals.goals() {
            let at = goal.mark.index();
            let slot = made[at];
            made[at] += 1;
            if goal.mark == Mark::Line {
                if slot == self.lines.len() {
                    self.lines.push((goal.start, goal.end));
                }
                self.lines[slot] = (goal.start, goal.end);
                continue;
            }
            let record = RECORDS[at];
            let Some(look) = icon_look(kinds, record) else { continue };
            let list = &mut self.icons[at];
            if slot == list.len() {
                let icon = Icon::new(record, &look, goal.end);
                let spun = shapes.shape(record).map_or(icon, |(model, _)| icon.spun(&model));
                list.push(spun);
            }
            list[slot].place = goal.end;
        }
        trim(&mut self.lines, goals.count(Mark::Line));
        for (at, list) in self.icons.iter_mut().enumerate() {
            let count = u32::try_from(made[at]).unwrap_or(u32::MAX);
            trim(list, count);
            for icon in list.iter_mut() {
                let (Some(Kind::Model(kind)), Some(look)) =
                    (kinds.get(usize::from(icon.kind)), icon_look(kinds, icon.kind))
                else {
                    continue;
                };
                icon.step(kind, &look, elapsed);
            }
        }
        self.feed_conversions(world, viewer, (kinds, shapes), elapsed);
        assert!(self.lines.len() <= LIST_MAX, "a bounded list");
        assert!(self.icons.iter().all(|l| l.len() <= LIST_MAX), "bounded lists");
    }

    /// The lines to draw, each from its start to its end.
    pub fn lines(&self) -> &[([f32; 3], [f32; 3])] {
        assert!(self.lines.len() <= LIST_MAX, "a bounded list");
        assert!(self.lines.iter().all(|(a, b)| a.iter().chain(b).all(|v| v.is_finite())));
        &self.lines
    }

    /// The icons to draw, every kind's and the conversions' in sight.
    pub fn icons(&self) -> impl Iterator<Item = &Icon> {
        assert!(self.icons.iter().all(|l| l.len() <= LIST_MAX), "bounded lists");
        assert!(self.icons[Mark::Line.index()].is_empty(), "lines are no icons");
        self.icons.iter().flatten().chain(&self.seen)
    }
}

/// The enemy `priest` is converting (its action ConvertEnemyUnit, 2004), standing on the map.
fn converts<'w>(
    world: &'w game::world::World<'_>,
    priest: &game::units::Unit,
) -> Option<&'w game::units::Unit> {
    if priest.action != game::behavior::priest::CONVERT_ENEMY_UNIT {
        return None;
    }
    let game::behavior::Target::Unit { id, .. } = priest.goal.target else { return None };
    let target = world.unit(id).filter(|t| t.alive && !t.held)?;
    assert_ne!(target.id, priest.id, "a priest never converts itself");
    assert!(priest.alive, "a living priest");
    (target.owner != priest.owner && world.at_war(priest.owner, target.owner)).then_some(target)
}

/// Drops entries from the front of `list` until it holds at most `count` (`TrimGoals`).
fn trim<T>(list: &mut Vec<T>, count: u32) {
    let keep = usize::try_from(count).unwrap_or(usize::MAX);
    if list.len() > keep {
        let excess = list.len() - keep;
        list.drain(..excess);
    }
    assert!(list.len() <= keep, "trimmed");
    assert!(list.len() <= LIST_MAX || keep > LIST_MAX, "bounded");
}

/// Record `record`'s icon look, when it is an icon.
fn icon_look(kinds: &[Kind], record: u16) -> Option<view::model_effects::IconLook> {
    let found = match kinds.get(usize::from(record)) {
        Some(Kind::Model(kind)) => match kind.look {
            Look::Icon(look) => Some(look),
            _ => None,
        },
        _ => None,
    };
    assert!(found.is_none_or(|l| l.opacity.is_finite()), "an opacity");
    assert!(usize::from(record) < kinds.len() || found.is_none(), "a record of the table");
    found
}

/// Gives each icon record and each effect on a unit in `kinds` its graphic's animation 13 (`EEE3DIcon::Initialize`
/// 004e89df: the start frame `+0x384`, the count `+0x49c` (end less start plus one, as the
/// loader `FUN_004d1f6a` counts it), the milliseconds a frame `+0x3f4`), read from
/// `db/dbgraphics.dat`.
pub fn give_animations(db: &std::path::Path, kinds: &mut [Kind]) {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut animations: Vec<(u32, u32, u32)> = Vec::new();
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic" {
            let record = db::Record { bytes: piece.record.bytes };
            let row = db::generated::dbgraphics_graphic::Row::new(record);
            let read = row.and_then(|row| {
                let first = u32::try_from(row.animation_13_start_frame()).ok()?;
                let last = u32::try_from(row.animation_13_end_frame()).ok()?.max(first);
                let time = u32::try_from(row.animation_13_frame_time_milliseconds()).ok()?;
                Some((first, last - first + 1, time))
            });
            animations.push(read.unwrap_or((0, 1, 0)));
        }
    });
    if framed.is_err() {
        return;
    }
    for kind in kinds.iter_mut() {
        let Kind::Model(model) = kind else { continue };
        let found = usize::try_from(model.graphic).ok().and_then(|g| animations.get(g));
        let Some(&(first, frames, time)) = found else { continue };
        // The effects on units take the same animation (`EEE3DDisease::Initialize` 004e3816).
        match &mut model.look {
            Look::Icon(look) => {
                (look.first_frame, look.frames, look.frame_milliseconds) = (first, frames, time);
            }
            Look::OnUnit(look) => {
                (look.first_frame, look.frames, look.frame_milliseconds) = (first, frames, time);
            }
            _ => {}
        }
    }
    assert!(animations.iter().all(|a| a.1 >= 1), "an animation has a frame");
    assert!(animations.len() <= game::models::GRAPHIC_COUNT_MAX, "graphics the game names");
}

#[cfg(test)]
mod tests {
    use super::{CONVERSION, State, icon_look};
    use game::behavior::priest::CONVERT_ENEMY_UNIT;
    use game::command::{Action, Command};

    /// Every record the marks and the effects on units name is read from the user's table as
    /// what draws it, with its model: the icons (type 2) and the disease, the hurricane, the
    /// virus and the shield (35, 36, 66, 69). Skipped without the user's files.
    #[test]
    fn the_tables_records_read_as_icons_and_effects_on_units() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbgfxeffects.dat")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let library = crate::effects::Library::load(&root);
        let table =
            db::Table::parse(&bytes, u32::try_from(view::effects::RECORD_BYTES).unwrap()).unwrap();
        let (mut icons, mut on_units) = (0, 0);
        for (record, kind) in (0u16..).zip(&library.kinds) {
            let read = table.record(u32::from(record)).unwrap().bytes;
            let look = match kind {
                view::effects::Kind::Model(kind) => Some(kind.look),
                _ => None,
            };
            match i32::from_le_bytes(read[0x6c..0x70].try_into().unwrap()) {
                2 => {
                    assert!(icon_look(&library.kinds, record).is_some(), "record {record}");
                    icons += 1;
                }
                35 | 36 | 66 | 69 => {
                    let on_unit = matches!(look, Some(view::model_effects::Look::OnUnit(_)));
                    assert!(on_unit, "record {record}");
                    on_units += 1;
                }
                _ => {}
            }
        }
        assert!(icons > 4 && on_units >= 4, "{icons} icons, {on_units} on units");
        for mark in super::RECORDS.iter().skip(1).chain([&CONVERSION]) {
            assert!(library.shape(*mark).is_some(), "record {mark}'s model");
        }
    }

    /// A priest ordered at an enemy beside it: the record is an icon; the target wears one
    /// indicator from the first attempt the priest has the mana for, above its place and
    /// growing within the record's radius, and none once the attempts stop; a viewer without
    /// sight of it is shown nothing. Skipped without the user's files.
    #[test]
    fn a_priest_s_target_wears_one_indicator() {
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
        let library = crate::effects::Library::load(&root);
        let kinds = library.kinds.as_slice();
        assert!(icon_look(kinds, CONVERSION).is_some(), "a 3D icon");
        let converting = |k: &game::classes::Class| k.unit_class == 13 && k.conversion_chance > 0.0;
        let class = (0..u16::MAX)
            .take_while(|c| world.class(*c).is_some())
            .find(|c| world.class(*c).is_some_and(converting))
            .expect("a priest");
        let mine = *world.units().iter().find(|u| u.owner == 1 && u.alive && !u.held).unwrap();
        let enemy = (2..16).find(|p| world.at_war(1, *p)).expect("an enemy");
        let priest = world.spawn(1, class, mine.x + 1.0, mine.y + 1.0, None).unwrap();
        let target = world.spawn(enemy, mine.class, mine.x + 3.0, mine.y + 1.0, None).unwrap();
        let action = Action::Attack { unit: priest, target };
        world.submit(Command { tick: world.tick(), player: 1, sequence: 0, action }).unwrap();
        let (mut state, mut blind) = (State::default(), State::default());
        let mut worn = 0;
        for _ in 0..4000 {
            world.step();
            state.feed_conversions(&world, 1, (kinds, &library), 50.0);
            blind.feed_conversions(&world, 15, (kinds, &library), 50.0);
            assert_eq!(blind.icons().count(), 0, "no one of the fifteenth player's sees it");
            let Some(now) = world.unit(priest).filter(|u| u.action == CONVERT_ENEMY_UNIT) else {
                assert!(state.conversions.is_empty(), "the attempts stopped");
                if worn > 0 {
                    break;
                }
                continue;
            };
            let Some((on, icon)) = state.conversions.get(&priest) else {
                assert!(
                    now.mana < world.conversion_cost(now)
                        || world.unit(target).is_none_or(|t| !t.alive),
                    "short of mana, or done"
                );
                continue;
            };
            worn += 1;
            let wearer = world.unit(*on).unwrap();
            assert_eq!(*on, target);
            assert!(icon.place[2] > wearer.z, "above it");
            assert!((0.0..=0.2).contains(&icon.scale()), "the record's small swing");
        }
        assert!(worn > 0, "the target wore it");
    }
}

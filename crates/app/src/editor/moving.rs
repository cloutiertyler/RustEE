//! The move of a unit that stands on the map (`EESEAMoveUnit`, `notes/scenario-editor.md` 3.7).
//!
//! A double click on a unit in the units tab picks it up (`EESEUnit::UpdateMouse` 0058c4f1;
//! `PickUp` 005977a3), with every unit chained after it (`+0x1d0`); the Move button takes the
//! first unit chosen **[port]**. The original sets each aside, off the map, and shows its
//! ghost; a click puts it down only where the ghost is placeable (00597826), so a click
//! elsewhere keeps it held. Put down (`Execute` 00597472), a unit goes on the footprint's
//! corner or the tile as a new one does, stands level or pitched to the ground's climb at its
//! own yaw (`SetOrientationYPR(yaw, pitch, 0)`), a helicopter at its flight height, or goes
//! aboard the carrier under the mouse, which then joins the selection.
//!
//! The port leaves the unit where it is until it is put down, testing the place on the scenario
//! without it, so giving the move up (Escape, the right button) leaves it there, where the
//! original's `Cancel` (00597a17) deletes the unit it held **[port]**. A gate is not held: a double
//! click kills it and starts its placement again, for its owner (0058c4f1). The ground is levelled
//! under a building put down (`Editing::level_ground`), under each part of an airport.

use super::{Brush, Editing};
use scenario::put_down::{Place, put_down};

/// The gates' unit class (`dbobjects` 0x120, class `+0x4b4`, 0x19 in 0058c4f1).
const GATE_UNIT_CLASS: i32 = 25;
/// The airport's class, whose chained parts are each levelled under (00597472).
const AIRPORT: u32 = 0x42;

/// How soon a second click on the same unit picks it up: the input system's double press.
const DOUBLE_MILLISECONDS: u128 = crate::presses::BUTTON_DOUBLE_MILLISECONDS as u128;

/// A unit put down: where, and how it stands.
struct Down {
    place: Place,
    population: u32,
}

impl Editing {
    /// Unit `id` and the units chained after it, as `PickUp_005977a3` takes them; none for a
    /// chain past the bound (a damaged file), which is not moved.
    fn chain_of(&self, id: u32) -> Option<Vec<u32>> {
        let links = self.chain_links();
        let mut chain = Vec::new();
        let link = |at: u32| links.get(&at).copied();
        scenario::delete::chained_after(id, &link, &mut |part| {
            if !chain.contains(&part) {
                chain.push(part);
            }
        })
        .ok()?;
        assert!(chain.first() == Some(&id), "the unit first");
        assert!(chain.len() <= scenario::delete::CHAIN_MAX as usize + 1, "a bounded chain");
        Some(chain)
    }

    /// Runs `run` on the scenario with `chain` off it, as the original sets the held units off
    /// the map before it looks for a place; everything is then as it was.
    fn without<R>(&mut self, chain: &[u32], run: impl FnOnce(&mut Editing) -> R) -> R {
        let mut out = vec![0u8; self.players.len()];
        let deleted = scenario::delete::delete_units(&self.players, chain, &mut out, &mut |_| {});
        let kept = self.players.len();
        let Ok(length) = deleted else { return run(self) };
        out.truncate(length as usize);
        let whole = std::mem::replace(&mut self.players, out);
        let ran = run(self);
        self.players = whole;
        assert_eq!(self.players.len(), kept, "the scenario as it was");
        assert!(length as usize <= kept, "fewer units, fewer bytes");
        ran
    }

    /// The entry of unit `id`.
    fn unit_entry(&self, id: u32) -> Option<scenario::players::Unit> {
        let mut found = None;
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            if u.unit_id == id && found.is_none() {
                found = Some(u);
            }
        });
        assert!(found.is_none_or(|u| u.unit_id == id), "the unit asked for");
        assert!(!self.players.is_empty(), "a players chunk");
        found
    }

    /// The ghost of unit `id` held over `tile`: its class's, tested without the unit on the
    /// map, with the unit's own model on its own frame (a wall's piece, a tree's kind) turned as
    /// the unit stands; `under` is the unit under the mouse.
    pub(super) fn moving_ghost(
        &mut self,
        id: u32,
        (tile, under): ((u32, u32), Option<u32>),
    ) -> Option<super::placing::Ghost> {
        let unit = self.unit_entry(id)?;
        let class = u16::try_from(unit.class_id).ok()?;
        let owner = u8::try_from(unit.owner).ok()?;
        let stands = self.drawn(id).map(|at| self.placed[at]);
        let chain = self.chain_of(id)?;
        let under = under.filter(|carrier| unit.complex && !chain.contains(carrier));
        let mut ghost = self.without(&chain, |e| e.ghost((owner, class), (tile, under)))?;
        if let (Some(model), Some(stands)) = (ghost.model.as_mut(), stands) {
            (model.model, model.frame) = (stands.model, stands.frame);
            model.rotation = stands.rotation;
        }
        assert!(under != Some(id), "no unit stands on itself");
        assert!(ghost.side >= 1, "a footprint");
        assert!(chain.contains(&id), "the unit held");
        Some(ghost)
    }

    /// Puts unit `id` down with the mouse on `tile` and `under` the unit there; whether it was,
    /// and the carrier it went aboard, if any. `None` leaves it where it stood: the ghost is
    /// not placeable there, or it is a gate.
    pub(super) fn put_unit_down(
        &mut self,
        id: u32,
        (tile, under): ((u32, u32), Option<u32>),
    ) -> Option<Option<u32>> {
        let unit = self.unit_entry(id)?;
        let mouse = (i32::try_from(tile.0).ok()?, i32::try_from(tile.1).ok()?);
        if self.is_gate(id) || unit.tile_x == scenario::players::OFF_MAP {
            return None;
        }
        let chain = self.chain_of(id)?;
        assert!(chain.contains(&id), "the unit moves with its chain");
        let under = under.filter(|carrier| unit.complex && !chain.contains(carrier));
        let mut down = self.without(&chain, |e| e.site_of(&unit, (mouse, under)))?;
        let (kept, ground) = (self.players.clone(), self.world.map_chunk_mut().to_vec());
        let class = u16::try_from(unit.class_id).ok()?;
        for part in &chain {
            let mut place = if *part == id {
                down.place
            } else {
                let Some(entry) = self.unit_entry(*part) else { continue };
                shifted(&entry, (&unit, &down.place))
            };
            // The level is the building's height, and an airport's parts stand at the last's.
            if place.holder.is_none() && (*part == id || unit.class_id == AIRPORT) {
                let level = self.level_ground(class, place.tile);
                place.rows[11] = level.unwrap_or(place.rows[11]);
            }
            if *part == id {
                down.place = place;
            }
            if put_down(&mut self.players, *part, &place) != Ok(true) {
                self.players = kept;
                self.world.map_chunk_mut().copy_from_slice(&ground);
                return None;
            }
        }
        if let Some(carrier) = down.place.holder {
            let mut out = vec![0u8; self.players.len() + 4];
            let seat = (carrier, id);
            let boarded = scenario::board::board(&self.players, seat, down.population, &mut out);
            let Ok(Some(length)) = boarded else {
                self.players = kept;
                self.world.map_chunk_mut().copy_from_slice(&ground);
                return None;
            };
            out.truncate(length as usize);
            self.players = out;
        }
        self.redraw(&chain);
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        assert!(down.place.holder.is_none() || self.drawn(id).is_none(), "aboard is not drawn");
        Some(down.place.holder)
    }

    /// Whether unit `id` is of a gate class.
    fn is_gate(&mut self, id: u32) -> bool {
        let class = self.unit_entry(id).and_then(|u| u16::try_from(u.class_id).ok());
        let Some(class) = class else { return false };
        let kind = self.with_world(|w| w.class(class).map(|c| c.unit_class));
        let gate = kind.ok().flatten() == Some(GATE_UNIT_CLASS);
        assert!(id >> 24 < 17, "an id");
        assert!(class < 1 << 15, "a class of the database");
        gate
    }

    /// The units tab's click on `under`, the unit under the mouse: whether it picked the unit
    /// up, the second click in a row on it. A gate is not held: it is deleted, whole, and its
    /// class armed for its owner, as from the unit list (`EESEUnit::UpdateMouse` 0058c4f1).
    pub(super) fn pick_up(&mut self, brush: &mut Brush, under: Option<u32>) -> bool {
        if !picks_up(brush, under) {
            return false;
        }
        let Some(id) = under.filter(|id| self.is_gate(*id)) else { return true };
        let Some(unit) = self.unit_entry(id) else { return true };
        brush.moving = None;
        if self.delete_chosen(brush, &[id]) {
            brush.owner = u8::try_from(unit.owner).unwrap_or(brush.owner);
            brush.placing = u16::try_from(unit.class_id).ok();
            (brush.builder, brush.wall_start) = (super::placing::Builder::Gate, None);
        }
        assert!(brush.moving.is_none(), "a gate is not held");
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        true
    }

    /// Where `unit` goes with the mouse on `mouse` and `under` the unit there
    /// (00597826's record and `Execute`'s pose).
    fn site_of(
        &mut self,
        unit: &scenario::players::Unit,
        (mouse, under): ((i32, i32), Option<u32>),
    ) -> Option<Down> {
        let class = u16::try_from(unit.class_id).ok()?;
        let owner = u8::try_from(unit.owner).ok()?;
        let old = unit.transform.unwrap_or_default();
        let table = std::mem::take(&mut self.live.table);
        let down = self.with_world(|world| {
            let site = super::placing::site(world, &table, (owner, class), (mouse, under))?;
            let kind = world.kind(owner, class);
            let flies = game::physics::model(kind.unit_class) == game::physics::Model::Helicopter;
            let yaw = old[4].atan2(old[0]);
            let pitch = if kind.tilts.0 && !flies && site.carrier.is_none() {
                world.ground_climb(site.point, yaw)
            } else {
                0.0
            };
            let ground = world.map().height_at(site.point.0, site.point.1).unwrap_or(0.0);
            let z = if flies { kind.flight.height } else { ground };
            let off = f32::from(i16::try_from(scenario::players::OFF_MAP).expect("small"));
            let at = site.carrier.map_or([site.point.0, site.point.1, z], |_| [off, off, z]);
            let rows = game::models::oriented(yaw, pitch, 0.0, at);
            let place = Place { tile: site.tile, rows, holder: site.carrier };
            Some(Down { place, population: kind.population })
        });
        self.live.table = table;
        let down = down.ok().flatten()?;
        assert!(down.place.rows.iter().all(|v| v.is_finite()), "a finite pose");
        assert!(down.place.holder.is_none_or(|h| Some(h) == under), "the carrier under the mouse");
        Some(down)
    }

    /// Draws the units of `chain` where the players chunk has them now, and no longer those
    /// off the map.
    fn redraw(&mut self, chain: &[u32]) {
        for part in chain {
            let (Some(unit), Some(at)) = (self.unit_entry(*part), self.drawn(*part)) else {
                continue;
            };
            if unit.tile_x == scenario::players::OFF_MAP {
                self.placed.remove(at);
                self.ids.remove(at);
                continue;
            }
            #[allow(clippy::cast_precision_loss, reason = "small maps")]
            let centre = (unit.tile_x as f32 + 0.5, unit.tile_y as f32 + 0.5);
            (self.placed[at].x, self.placed[at].y) = centre;
            if let Some(t) = unit.transform {
                (self.placed[at].x, self.placed[at].y) = (t[3], t[7]);
                self.placed[at].rotation = [t[0], t[1], t[2], t[4], t[5], t[6], t[8], t[9], t[10]];
            }
        }
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
    }
}

/// Where a chained `part` goes when the unit it follows goes from `head`'s entry to `place`: as
/// far from it as it stood, turned as it was.
fn shifted(
    part: &scenario::players::Unit,
    (head, place): (&scenario::players::Unit, &Place),
) -> Place {
    let (old, mut rows) = (part.transform.unwrap_or_default(), [0.0f32; 12]);
    rows.copy_from_slice(&old[..12]);
    let from = head.transform.unwrap_or_default();
    (rows[3], rows[7]) = (old[3] + (place.rows[3] - from[3]), old[7] + (place.rows[7] - from[7]));
    let moved = (place.tile.0 - head.tile_x, place.tile.1 - head.tile_y);
    let tile = (part.tile_x + moved.0, part.tile_y + moved.1);
    assert!(rows.iter().all(|v| v.is_finite()), "a finite place");
    assert!(place.holder.is_none(), "only single units board");
    Place { tile, rows, holder: None }
}

/// Forgets the unit clicked too long ago for another click to be its second: asked before the
/// new click looks for its unit, so that a slow search does not part the two.
pub(super) fn forget_old_click(brush: &mut Brush) {
    let recent = |clock: &platform::Clock| clock.elapsed().as_millis() < DOUBLE_MILLISECONDS;
    let kept = brush.clicked.as_ref().is_some_and(|(_, clock)| recent(clock));
    if !kept {
        brush.clicked = None;
    }
    assert_eq!(kept, brush.clicked.is_some(), "kept while recent");
    assert!(brush.clicked.as_ref().is_none_or(|(id, _)| id >> 24 < 17), "an id");
}

/// Whether a click on `under`, the unit under the mouse, is the second in a row on it.
pub(super) fn clicked_twice(brush: &mut Brush, under: Option<u32>) -> bool {
    let double = brush.clicked.as_ref().zip(under).is_some_and(|((before, _), id)| *before == id);
    brush.clicked = if double { None } else { under.map(|id| (id, crate::session::clock())) };
    assert!(!double || under.is_some(), "a unit clicked");
    assert!(!double || brush.clicked.is_none(), "the next click starts again");
    double
}

/// The click of the units tab on `under`, the unit under the mouse: the second in a row on one
/// unit picks it up, which this answers.
pub(super) fn picks_up(brush: &mut Brush, under: Option<u32>) -> bool {
    let double = clicked_twice(brush, under);
    if double {
        brush.moving = Some(under);
    }
    assert!(!double || under.is_some(), "a unit picked up");
    assert!(!double || brush.moving.is_some(), "held");
    double
}

#[cfg(test)]
mod tests {
    use super::super::tests::{saved_chunks, waterloo};
    use super::super::{Brush, Tab, Words};

    /// With the user's data, a unit moved stands on its new tile level at its own yaw, a
    /// click where its ghost is not placeable keeps it where it stood and held, its own tile
    /// is free for it, and one step back puts it back byte for byte (00597826, 00597472).
    #[test]
    fn a_unit_moves_only_where_its_ghost_is_placeable() {
        let Some((mut editing, copy)) = waterloo("move-placeable") else { return };
        let side = editing.world.map().unwrap().side();
        let id = editing
            .ids
            .iter()
            .copied()
            .find(|id| {
                editing.turns(*id)
                    && editing.chain_of(*id).is_some_and(|c| c.len() == 1)
                    && editing.unit_entry(*id).is_some_and(|u| !editing.carries(u.unit_id))
            })
            .unwrap();
        let before = editing.players.clone();
        let old = editing.unit_entry(id).unwrap();
        let home = (u32::try_from(old.tile_x).unwrap(), u32::try_from(old.tile_y).unwrap());
        let ghost = editing.moving_ghost(id, (home, None)).expect("a ghost");
        assert!(ghost.clear, "its own tile is free for it");
        let at = editing.drawn(id).unwrap();
        let stands = editing.placed[at];
        let held = ghost.model.expect("its model");
        assert_eq!((held.model, held.frame), (stands.model, stands.frame), "as it is drawn");
        assert_eq!(held.rotation, stands.rotation, "and turned");
        // Another frame, as a wall's piece or a worn building stands on, goes with the ghost.
        editing.placed[at].frame = stands.frame + 1;
        let other =
            editing.moving_ghost(id, (home, None)).and_then(|g| g.model).expect("its model");
        assert_eq!(other.frame, stands.frame + 1, "the unit's own frame");
        editing.placed[at].frame = stands.frame;
        assert_eq!(editing.players, before, "a ghost changes nothing");
        // One world for the whole sweep: making one for each tile's ghost takes minutes.
        let what = (u8::try_from(old.owner).unwrap(), u16::try_from(old.class_id).unwrap());
        let sweep = |world: &mut game::world::World<'_>, clear: bool| {
            let tiles = (0..side * side).step_by(3).map(|t| (t % side, t / side));
            tiles.filter(|t| *t != home).find(|(x, y)| {
                let at = (i32::try_from(*x).unwrap(), i32::try_from(*y).unwrap());
                super::super::placing::site(world, &[], what, (at, None)).is_some() == clear
            })
        };
        let refused = editing.with_world(|w| sweep(w, false)).unwrap();
        let taken = editing.with_world(|w| sweep(w, true)).unwrap();
        let refused = refused.expect("a tile it cannot take");
        assert_eq!(editing.put_unit_down(id, (refused, None)), None, "not there");
        assert_eq!(editing.players, before, "and it stands where it stood");
        let target = taken.expect("a tile it can take");
        let at = (i32::try_from(target.0).unwrap(), i32::try_from(target.1).unwrap());
        let site = |w: &mut game::world::World<'_>| {
            super::super::placing::site(w, &[], what, (at, None)).map(|s| s.tile)
        };
        let stands = editing.with_world(site).unwrap().unwrap();
        editing.checkpoint();
        assert_eq!(editing.put_unit_down(id, (target, None)), Some(None), "on the ground");
        let now = editing.unit_entry(id).unwrap();
        assert_eq!((now.tile_x, now.tile_y), stands, "its footprint's corner");
        let (was, is) = (old.transform.unwrap(), now.transform.unwrap());
        // The same direction, to the few digits the file keeps of it.
        let turn = was[4].atan2(was[0]) - is[4].atan2(is[0]);
        assert!(turn.sin().abs() < 1e-4 && turn.cos() > 0.0, "its own yaw: {was:?} {is:?}");
        let drawn = editing.placed[editing.drawn(id).unwrap()];
        assert_eq!((drawn.x, drawn.y), (is[3], is[7]), "drawn where it stands");
        assert_eq!(editing.with_world(|w| w.unit(id).map(|u| u.x)).unwrap(), Some(is[3]));
        assert!(editing.step_back(), "one edit");
        assert_eq!(editing.players, before, "as it was");
        let _ = saved_chunks(&editing, &copy);
    }

    /// With the user's data, a building moved onto uneven ground levels it in the map the
    /// scenario saves and stands a hundredth above the level, and one step back gives the
    /// ground back (00597472, 0061d80b). A gate picked up is deleted and its class armed for
    /// its owner (0058c4f1).
    #[test]
    fn a_building_levels_the_ground_it_is_put_on() {
        let Some((mut editing, copy)) = waterloo("move-level") else { return };
        let side = editing.world.map().unwrap().side();
        let levels = |w: &mut game::world::World<'_>, class: u32| {
            let class = u16::try_from(class).unwrap();
            let kind = w.class(class).map(|c| (c.unit_class, c.tile_size));
            kind.filter(|(unit, size)| game::units::levels_ground(class, *unit, *size))
        };
        let ids = editing.ids.clone();
        // One world for the whole search: making one for each unit or tile takes minutes.
        let links = editing.chain_links();
        let units: Vec<(u32, u8, u16)> = ids
            .iter()
            .filter_map(|id| {
                let unit = editing.unit_entry(*id)?;
                Some((*id, u8::try_from(unit.owner).ok()?, u16::try_from(unit.class_id).ok()?))
            })
            .collect();
        let gate_class = |w: &game::world::World<'_>, class: u16| {
            w.class(class).is_some_and(|c| c.unit_class == super::GATE_UNIT_CLASS)
        };
        let uneven = |w: &game::world::World<'_>, (x, y): (i32, i32), span: u32| {
            let at = (u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
            let low = w.map().vertex_height(at.0, at.1);
            let mut all = (0..=span).flat_map(|j| (0..=span).map(move |i| (at.0 + i, at.1 + j)));
            all.clone().all(|(i, j)| w.map().vertex_height(i, j).is_some_and(|h| h >= 0.0))
                && all.any(|(i, j)| w.map().vertex_height(i, j) != low)
        };
        let (found, gate) = editing
            .with_world(|w| {
                let gate = units.iter().find(|u| gate_class(w, u.2)).map(|u| u.0);
                // A building of each class, for a dock takes no uneven ground.
                let mut seen: Vec<u16> = Vec::new();
                let found = units.iter().find_map(|(id, owner, class)| {
                    let mut parts = 0;
                    let link = |at: u32| links.get(&at).copied();
                    let _ = scenario::delete::chained_after(*id, &link, &mut |_| parts += 1);
                    if parts != 1 || gate_class(w, *class) || seen.contains(class) {
                        return None;
                    }
                    let (_, span) = levels(w, u32::from(*class))?;
                    seen.push(*class);
                    let mut tiles = (0..side * side).step_by(7).map(|t| (t % side, t / side));
                    tiles.find_map(|(x, y)| {
                        let at = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
                        let site =
                            super::super::placing::site(w, &[], (*owner, *class), (at, None))?;
                        uneven(w, site.tile, span).then_some((*id, span, (x, y), site.tile))
                    })
                });
                (found, gate)
            })
            .unwrap();
        let (id, span, target, corner) = found.expect("a building and uneven ground it can take");
        let before = editing.world.map_chunk_mut().to_vec();
        editing.checkpoint();
        assert_eq!(editing.put_unit_down(id, (target, None)), Some(None), "put down");
        assert!(editing.levelled, "the map is drawn again");
        let height = editing.unit_entry(id).unwrap().transform.unwrap()[11];
        let map = editing.world.map().unwrap();
        for at in 0..(span + 1) * (span + 1) {
            let (x, y) = (u32::try_from(corner.0).unwrap(), u32::try_from(corner.1).unwrap());
            let vertex = map.vertex_height(x + at % (span + 1), y + at / (span + 1)).unwrap();
            assert!((vertex + game::units::BUILDING_LIFT - height).abs() < 1e-4, "level");
        }
        assert!(editing.step_back(), "one edit");
        assert!(editing.world.map_chunk_mut() == before, "the ground as it was");
        let words = Words::load(&super::super::tests::root(), editing.world.colours.len());
        let mut brush = Brush::new(&editing, &words);
        if let Some(gate) = gate {
            let unit = editing.unit_entry(gate).unwrap();
            assert!(!editing.pick_up(&mut brush, Some(gate)), "the first click");
            assert!(editing.pick_up(&mut brush, Some(gate)), "the second");
            assert!(editing.unit_entry(gate).is_none(), "deleted");
            assert_eq!(brush.placing.map(u32::from), Some(unit.class_id), "its class armed");
            assert_eq!(u32::from(brush.owner), unit.owner, "for its owner");
        }
        let _ = std::fs::remove_file(copy);
    }

    /// Two clicks on one unit in a row pick it up; a click on another or on none does not.
    #[test]
    fn a_double_click_picks_a_unit_up() {
        let Some((editing, copy)) = waterloo("move-double") else { return };
        let words = Words::load(&super::super::tests::root(), editing.world.colours.len());
        let mut brush = Brush::new(&editing, &words);
        brush.tab = Tab::Units;
        assert!(!super::picks_up(&mut brush, Some(5)), "the first");
        assert!(!super::picks_up(&mut brush, Some(6)), "another");
        assert!(!super::picks_up(&mut brush, None), "none");
        assert!(!super::picks_up(&mut brush, Some(6)), "after none");
        assert!(super::picks_up(&mut brush, Some(6)), "the second on it");
        assert_eq!(brush.moving, Some(Some(6)), "held");
        assert_eq!(super::DOUBLE_MILLISECONDS, 250, "the input system's double press");
        let _ = saved_chunks(&editing, &copy);
    }
}

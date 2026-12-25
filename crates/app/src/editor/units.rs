//! The units tab's edits on the editor's selection (`selection`), and the terrain tab's
//! Bulldozer: deleting the chosen units or those on the brushed tiles
//! (`scenario::delete`), turning every chosen unit that turns, and choosing units by click and
//! by lasso (`notes/scenario-editor.md` 3).

use super::selection::{Click, Lasso};
use super::{Brush, Editing};

/// The path point's object, which no click reaches.
const PATH_POINT: u16 = 0xdf;
/// The Citizen and the Female Citizen (`dbobjects` 0x20 and 0x1e0), which a double click on
/// either takes together (0050f45a).
const CITIZEN: u32 = 0x20;
const FEMALE_CITIZEN: u32 = 0x1e0;

/// The unit classes a lasso passes over (0050f45a).
const UNLASSOED: [i32; 3] = [9, 11, 12];

impl Editing {
    /// Which `dbobjects` classes the rotation turns: those whose angular acceleration
    /// (`class+0x43c`) is above 0.0 (`DAT_00824e64`), as `EESEARotateUnits::Execute` (0059a63f)
    /// and `EEUIFSEBRotation::RotateSelectedUnits` (0058a5b5) test; and which have room for
    /// others (`class+0x54c`). None without the database.
    pub(super) fn load_kinds(root: &std::path::Path) -> Vec<(bool, bool)> {
        use db::generated::dbobjects::{RECORD_BYTES, Row};
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbobjects.dat")) else {
            return Vec::new();
        };
        let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
        let kinds: Vec<(bool, bool)> = (0..table.count())
            .map(|position| {
                let row = table.record(position).and_then(Row::new);
                row.map_or((false, false), |row| {
                    (row.angular_acceleration() > 0.0, row.transport_capacity() > 0)
                })
            })
            .collect();
        assert_eq!(kinds.len(), table.count() as usize, "two flags per class");
        kinds
    }

    /// Every unit's chain links, container then next (`+0x1cc`, `+0x1d0`), by id.
    pub(super) fn chain_links(&self) -> std::collections::BTreeMap<u32, (u32, u32)> {
        let mut links = std::collections::BTreeMap::new();
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            links.insert(u.unit_id, (u.links.container, u.links.next));
        });
        assert!(links.len() < usize::MAX, "a map of the units");
        links
    }

    /// Whether choosing unit `id` shows the cargo list: a complex unit with occupants, or with
    /// room for some (`AddToSelection` 0058e1e7 tests the room left, `+0x2a4`, then the occupant
    /// list), so an empty transport shows an empty list.
    pub(super) fn carries(&self, id: u32) -> bool {
        let mut carries = false;
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            if u.unit_id == id {
                let kind = self.kinds.get(u.class_id as usize);
                let room = kind.is_some_and(|(_, room)| *room);
                carries = u.complex && (u.links.occupant_count > 0 || room);
            }
        });
        assert!(id >> 24 < 17, "an owner's number in the top byte");
        assert!(!carries || !self.players.is_empty(), "read from the chunk");
        carries
    }

    /// The outermost unit that holds unit `id` (`+0x1d8` followed up, 00401fa1), itself when
    /// none does or its chain is a damaged file's loop.
    pub(super) fn holder(&self, id: u32) -> u32 {
        let mut holders = std::collections::BTreeMap::new();
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            holders.insert(u.unit_id, (u.links.holder, u32::MAX));
        });
        let holder = scenario::delete::outermost(id, &|unit| holders.get(&unit).copied());
        assert!(!holders.is_empty() || holder == Ok(id), "nobody holds it");
        holder.unwrap_or(id)
    }

    /// Drawn unit `id`'s place among the drawn units.
    pub(super) fn drawn(&self, id: u32) -> Option<usize> {
        let at = self.ids.iter().position(|drawn| *drawn == id);
        assert!(at.is_none_or(|at| at < self.placed.len()), "every scenario unit is drawn");
        at
    }

    /// Deletes units `ids` from the scenario (`scenario::delete::delete_units`: each with its
    /// occupants, each out of its holder's list) and from the drawing; how many were deleted.
    pub(super) fn delete(&mut self, ids: &[u32]) -> u32 {
        let mut out = vec![0u8; self.players.len()];
        let mut gone = Vec::new();
        let deleted =
            scenario::delete::delete_units(&self.players, ids, &mut out, &mut |id| gone.push(id));
        let Ok(length) = deleted else { return 0 };
        out.truncate(length as usize);
        self.players = out;
        for id in &gone {
            if let Some(at) = self.drawn(*id) {
                self.placed.remove(at);
                self.ids.remove(at);
            }
        }
        assert!(gone.iter().all(|id| !self.ids.contains(id)), "out of the drawing");
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        u32::try_from(gone.len()).unwrap_or(u32::MAX)
    }

    /// The Bulldozer (`EESEAPaintMoutains::PaintArea` 005986cb queues the brush's square,
    /// `Execute` 005984e0 deletes every unit standing on it); whether any was.
    pub(super) fn bulldoze(&mut self, (x, y): (u32, u32), radius: u32) -> bool {
        assert!(radius <= 64, "a small brush");
        let (Ok(x), Ok(y), Ok(r)) = (i32::try_from(x), i32::try_from(y), i32::try_from(radius))
        else {
            return false;
        };
        let mut found = Vec::new();
        let rectangle = (x - r, y - r, x + r, y + r);
        let listed = scenario::delete::units_on_tiles(&self.players, rectangle, &mut |id| {
            found.push(id);
        });
        if listed.is_err() || found.is_empty() {
            return false;
        }
        // Each unit up its container chain to the outermost, which is what is killed and
        // deleted: a gate's middle part for any of its parts. Its kill kills the unit chained
        // after it, and so on down the chain (`EEComplexUnit::Kill` 005ed43f ends with slot 24 on
        // `+0x1d0`), each entering Dead, which queues it for deletion: the whole gate goes
        // (`notes/scenario-editor.md` 2).
        let links = self.chain_links();
        let lookup = |id: u32| links.get(&id).copied();
        let mut heads: Vec<u32> = Vec::new();
        // A unit whose chain is past the bound (a damaged file) is left as it stands.
        for id in found {
            let Ok(head) = scenario::delete::outermost(id, &lookup) else { continue };
            if !heads.contains(&head) {
                heads.push(head);
            }
        }
        let mut chained: Vec<u32> = Vec::new();
        for head in &heads {
            let _ = scenario::delete::chained_after(*head, &lookup, &mut |part| {
                if !chained.contains(&part) {
                    chained.push(part);
                }
            });
        }
        let deleted = self.delete(&chained);
        assert!(chained.len() >= heads.len(), "each head and its chain");
        assert!(deleted as usize >= heads.len(), "each found unit, and its occupants");
        deleted > 0
    }

    /// Delete (`EESEUnit::UpdateKeys` 0058c780 queues `EESEADeleteUnit` for the selection, the
    /// whole of it with Shift (`gISKeyboard` 0xe1) held, else its first unit;
    /// `EESEADeleteUnit::Execute` 00596990 takes them out of the selection and deletes them);
    /// whether any was.
    pub(super) fn delete_selection(&mut self, brush: &mut Brush, all: bool) -> bool {
        let chosen: Vec<u32> = if all {
            let chosen = brush.selection.ids().to_vec();
            brush.selection.clear();
            chosen
        } else {
            let carries = |id: u32| self.carries(id);
            brush.selection.remove_first(&carries).into_iter().collect()
        };
        if chosen.is_empty() {
            return false;
        }
        let deleted = self.delete_chosen(brush, &chosen);
        assert!(!all || brush.selection.ids().is_empty(), "all chosen are gone");
        deleted
    }

    /// Deletes units `chosen` (`EESEADeleteUnit::Execute` 00596990, for the selection or for the
    /// one unit the action was made with), as one edit, out of the selection too.
    pub(super) fn delete_chosen(&mut self, brush: &mut Brush, chosen: &[u32]) -> bool {
        assert!(!chosen.is_empty(), "a unit to delete");
        // Each chosen unit takes the units chained after it with it (`DeleteComplexUnit`
        // 00596913 then deletes `+0x1d0`'s): a gate's middle part, the whole gate.
        let links = self.chain_links();
        let lookup = |id: u32| links.get(&id).copied();
        let mut chained: Vec<u32> = Vec::new();
        // A chain past the bound (a damaged file) deletes nothing of it.
        for id in chosen {
            let _ = scenario::delete::chained_after(*id, &lookup, &mut |part| {
                if !chained.contains(&part) {
                    chained.push(part);
                }
            });
        }
        self.checkpoint();
        let deleted = self.delete(&chained);
        // An occupant deleted with its holder leaves the selection too.
        for id in brush.selection.ids().to_vec() {
            if self.drawn(id).is_none() {
                brush.selection.remove(id, false);
            }
        }
        assert!(deleted as usize >= chosen.len() || deleted == 0, "the chosen and their cargo");
        deleted > 0
    }

    /// The rotate button (`EEUIFSEBRotation::ButtonUp` 0058a2e5): the facing steps by `step`,
    /// wrapping through the eight, and every chosen complex unit whose class turns turns to it
    /// (`RotateSelectedUnits` 0058a5b5); as one edit.
    pub(super) fn rotate_selection(&mut self, brush: &mut Brush, step: i32) {
        brush.facing =
            u32::try_from((i64::from(brush.facing) + i64::from(step)).rem_euclid(8)).unwrap_or(0);
        let facing = brush.facing;
        if brush.placing.is_some() {
            // Units waiting to be placed turn instead (`RotatePlacementUnits` 0058a434): the
            // ghost and what it places take the facing (`placing`).
            return;
        }
        let chosen = brush.selection.ids().to_vec();
        self.edit(|e| {
            let mut turned = false;
            for id in chosen {
                let Some(at) = e.drawn(id) else { continue };
                if e.turns(id) {
                    turned |= e.rotate(at, facing);
                }
            }
            turned
        });
        assert!(brush.facing < 8, "one of eight facings");
        assert!(step.unsigned_abs() <= 8, "a step");
    }

    /// Whether unit `id`'s class turns (see [`Editing::load_kinds`]).
    pub(super) fn turns(&self, id: u32) -> bool {
        let mut class = None;
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            if u.unit_id == id && u.complex {
                class = Some(u.class_id);
            }
        });
        let turns = class.and_then(|c| self.kinds.get(c as usize)).is_some_and(|(turns, _)| *turns);
        assert!(!turns || class.is_some(), "a complex unit");
        turns
    }

    /// The scenario's unit under frame point `at`, as every click of the editor finds it
    /// (`FUN_0050ec37` with its flag 0, `crate::picker`): the cursor's ray against each unit's
    /// model in the game's world, its box a fifth larger at most, and the outermost unit of
    /// the one hit's chain; none when the ray meets no model, however near one stands. In the
    /// editor the picker lists every object but the path point, ambient ones too
    /// (`AddUnitToPickList_0050f6e2` with the editor's flag `DAT_0091986c`). The
    /// person is the first player and has nothing selected in the game itself: the editor keeps
    /// a selection of its own (`+0x21c`) **[likely]**.
    pub(super) fn unit_under(
        &mut self,
        camera: &view::scene::Camera,
        at: (i32, i32),
    ) -> Option<u32> {
        let (size, at) = (self.view.size(), self.view.pixel(at));
        let person = crate::picker::Person { player: 1, ..Default::default() };
        let picked = self.with_world(|world| {
            crate::picker::under(world, (camera, size), at, person, |u| {
                u.class != PATH_POINT && world.class(u.class).is_some_and(|c| c.present)
            })
        });
        let found = picked.ok().flatten().filter(|id| self.drawn(*id).is_some());
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        assert!(found.is_none_or(|id| id >> 24 < 17), "an id with an owner's byte");
        found
    }

    /// A click on the map in the units tab (`EESEAMouseClick::Execute` 005972db): `under`, the
    /// unit under the mouse, if any, becomes the selection, or with Shift held joins or leaves
    /// it.
    pub(super) fn click_unit(&self, brush: &mut Brush, under: Option<u32>) {
        let picked = under.map(|id| (id, self.carries(id)));
        let kind = if brush.shift { Click::Toggle } else { Click::Select };
        brush.selection.click(kind, picked);
        assert!(brush.shift || brush.selection.ids().len() <= 1, "a plain click picks one");
        assert!(picked.is_none_or(|(id, _)| id >> 24 < 17), "an id");
    }

    /// The units a rectangle of the frame holds, each with whether it carries others, for the
    /// editor (`CollectUnitsOfClassInFrustum_0050f45a`): from the last to the first, those on
    /// the map `wanted` keeps and not of unit classes 9, 11 or 12, whose model lies in the
    /// rectangle's frustum ([`crate::frustum`]; one without models by its place on the ground),
    /// each as the outermost of its chain (a gate's head for its wings).
    fn held_in(
        &mut self,
        camera: &view::scene::Camera,
        (left, top, right, bottom): (f32, f32, f32, f32),
        wanted: &dyn Fn(u32) -> bool,
    ) -> Vec<(u32, bool)> {
        let size = self.view.size();
        let projector = camera.projector(size.0, size.1);
        let frustum = crate::frustum::Frustum::new(camera, size, (left, top, right, bottom));
        let held = self.with_world(|world| {
            let mut held = Vec::new();
            let listed = crate::picker::drawn_order(world, |u| u.alive && wanted(u.id));
            for unit in listed.iter().rev().filter_map(|slot| world.units().get(*slot as usize)) {
                let Some(class) = world.class(unit.class).filter(|c| c.present) else { continue };
                if UNLASSOED.contains(&class.unit_class) || unit.class == PATH_POINT {
                    continue;
                }
                let inside = frustum.as_ref().and_then(|f| f.holds(world, unit.id));
                let inside = inside.unwrap_or_else(|| {
                    let z = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
                    projector.project([unit.x, unit.y, z]).is_some_and(|(px, py)| {
                        (left..=right).contains(&px) && (top..=bottom).contains(&py)
                    })
                });
                if inside {
                    held.push(world.outermost(unit.id));
                }
            }
            held
        });
        let drawn = |id: &u32| self.drawn(*id).is_some();
        let held: Vec<u32> = held.unwrap_or_default().into_iter().filter(drawn).collect();
        assert!(left <= right && top <= bottom, "a rectangle");
        assert!(held.iter().all(|id| id >> 24 < 17), "ids with an owner's byte");
        held.into_iter().map(|id| (id, self.carries(id))).collect()
    }

    /// The units the box `(left, top, right, bottom)` on the map's view holds, which are shown
    /// marked while it is dragged (`BuildObjectRenderQueues_00503b83`).
    pub(super) fn boxed(
        &mut self,
        camera: &view::scene::Camera,
        (left, top, right, bottom): (i32, i32, i32, i32),
    ) -> Vec<u32> {
        assert!(left <= right && top <= bottom, "a rectangle");
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let held = (left as f32, top as f32, right as f32, bottom as f32);
        let found: Vec<u32> =
            self.held_in(camera, held, &|_| true).into_iter().map(|(id, _)| id).collect();
        assert!(found.iter().all(|id| self.drawn(*id).is_some()), "drawn units");
        found
    }

    /// A lasso from `a` to `b` on the frame (`EESEALasso::Execute` 0059724d): the units whose
    /// models the rectangle holds, read in the map's view, become the selection, or with Shift
    /// held join it.
    pub(super) fn lasso(
        &mut self,
        brush: &mut Brush,
        camera: &view::scene::Camera,
        (a, b): ((i32, i32), (i32, i32)),
    ) {
        let (a, b) = (self.view.pixel(a), self.view.inside(b));
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (left, right) = (a.0.min(b.0) as f32, a.0.max(b.0) as f32);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (top, bottom) = (a.1.min(b.1) as f32, a.1.max(b.1) as f32);
        let found = self.held_in(camera, (left, top, right, bottom), &|_| true);
        let kind = if brush.shift { Lasso::Add } else { Lasso::Select };
        brush.selection.lasso(kind, &found);
        assert!(left <= right && top <= bottom, "a rectangle");
        assert!(found.iter().all(|(id, _)| self.drawn(*id).is_some()), "drawn units");
    }

    /// A double click on unit `id` in the trigger screen's map mode
    /// (`EESEUICTriggerSelectUnits::MouseLButtonDoublePressed` 005871b2): every unit of its
    /// class and owner on the map in view, above the screen, joins the selection
    /// (`FUN_0040337d` with the whole view, the class and the owner: message 0x4f).
    pub(super) fn choose_alike(
        &mut self,
        brush: &mut Brush,
        camera: &view::scene::Camera,
        id: u32,
    ) -> u32 {
        let size = self.view.size();
        let classes = self.unit_classes();
        // A Citizen and a Female Citizen count as one (`CollectUnitsOfClassInFrustum_0050f45a`:
        // 0x20 and 0x1e0 together).
        let kind =
            |unit: u32| classes.get(&unit).map(|c| if *c == FEMALE_CITIZEN { CITIZEN } else { *c });
        let alike = |other: u32| other >> 24 == id >> 24 && kind(other) == kind(id);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (wide, tall) = (size.0 as f32, size.1 as f32);
        // The whole view, which ends above the trigger screen (`map_view`).
        let found = self.held_in(camera, (0.0, 0.0, wide, tall), &alike);
        brush.selection.lasso(Lasso::Add, &found);
        assert!(found.len() <= self.ids.len(), "drawn units");
        assert!(found.iter().all(|(other, _)| other >> 24 == id >> 24), "of one owner");
        u32::try_from(found.len()).unwrap_or(u32::MAX)
    }

    /// The units tab's description of the selection: its first unit, and how many are chosen.
    pub(super) fn describe_selection(&self, brush: &Brush) -> Option<String> {
        let first = brush.selection.first()?;
        let at = self.drawn(first)?;
        let mut text = self.describe(at)?;
        let count = brush.selection.ids().len();
        if count > 1 {
            text.push_str(&format!(" (and {} more)", count - 1));
        }
        if brush.selection.cargo_shown() {
            text.push_str(", carrying");
        }
        assert!(text.starts_with("Unit"), "a unit described");
        assert!(count >= 1, "a unit chosen");
        Some(text)
    }
}

/// The mouse let go on the map in the units tab with nothing armed: a lasso when it moved
/// since it was pressed, else a click; whether it was a lasso.
pub(super) fn release(
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
    at: (i32, i32),
) -> bool {
    let Some(from) = brush.lasso.take() else { return false };
    if !core::mem::take(&mut brush.dragging) && !crate::presses::dragged(from, at) {
        return false;
    }
    editing.lasso(brush, camera, (from, at));
    assert!(brush.lasso.is_none(), "the lasso ends");
    assert!(!brush.dragging, "and its drag");
    true
}

/// The unit chosen first, by its place among the drawn units: what Move and Copy act on.
pub(super) fn first_drawn(editing: &Editing, brush: &Brush) -> Option<usize> {
    let at = brush.selection.first().and_then(|id| editing.drawn(id));
    assert!(at.is_none_or(|at| at < editing.ids.len()), "a unit of the scenario");
    assert!(at.is_none_or(|at| at < editing.placed.len()), "drawn");
    at
}

//! Walls and gates in the editor (`notes/scenario-editor.md` 3.6). `EESEUnit::StartPlacement`
//! (0058c025) starts a builder of its own for the two kinds the unit list offers that are not
//! placed one by one: a class built by a wall tech (tech kind 6) draws a wall from a first click
//! to a second (`EEUIBuildWall::Update` 0063fe56, `EESEAPlaceWall` 0059a050 and 00599f78), and a
//! gate class (unit class 25) goes over five of the owner's wall pieces in a line
//! (`EEUIBuildGate::Update` 0063fbf4, `EESEAPlaceGate::Execute` 00598e97). Both builders run on
//! the game's world under the editor (`live`), and what they made and killed is written back
//! into the players chunk.

use super::Editing;
use super::live::graphic_index;
use game::chains::GATE_PARTS;

/// A standing piece the wall builder reshaped: its id and class, its animation (its graphic's
/// index) and frame, and its new turn when it was turned.
type Reshaped = ((u32, u16), (u32, u32), Option<(f32, f32)>);

/// What the ghosts of a wall being drawn were found for: its owner and class, its two ends, and
/// how many edits could be undone (the scenario's state).
pub(super) type WallKey = ((u8, u16), ((u32, u32), (u32, u32)), usize);
/// A ghost's pose: its tile's centre, its animation (its graphic's index) and frame, and its yaw.
type Pose = ((f32, f32), (u32, u32), f32);

impl Editing {
    /// A click of the gate placement on `tile` for `owner` (`EEUIBuildGate::Update` 0063fbf4,
    /// then `EESEAPlaceGate::Execute` 00598e97): the owner's wall piece on the tile over which
    /// a gate fits, marked when the builder starts, is taken with its orientation
    /// (`World::mark_gate_pieces`, `World::gate_mark_at`), and the gate of
    /// `class` is built over the five pieces (`FUN_006022e3`, `World::build_gate`). The pieces
    /// leave the players chunk and the five parts join it with the ids, links, actions and
    /// facings the build gave them. Returns the parts' ids, part 0 first, or `None` when no
    /// gate goes there, which leaves the scenario as it was.
    pub(super) fn place_gate(
        &mut self,
        (owner, class): (u8, u16),
        tile: (u32, u32),
    ) -> Option<[u32; GATE_PARTS]> {
        let at = (u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?);
        let table = std::mem::take(&mut self.live.table);
        let built = self.with_world(|world| {
            // The builder marks the owner's pieces of the gate tech's wall when it starts
            // (`StartPlacement`'s `+0x50`, `FUN_0060331e`); the click takes the marked piece.
            let wall = world.gate_wall(world.kind(owner, class).tech_id)?;
            let mut marks = vec![game::chains::GateMark::default(); world.units().len()];
            let count = world.mark_gate_pieces(owner, wall, &mut marks);
            let orientation = world.gate_mark_at(at, &marks[..count])?;
            let alive: Vec<u32> = world.units().iter().filter(|u| u.alive).map(|u| u.id).collect();
            let centre = (i32::from(at.0), i32::from(at.1));
            let parts = world.build_gate(owner, class, centre, orientation).ok()?;
            let gone = |id: &u32| world.unit(*id).is_none_or(|u| !u.alive);
            let killed: Vec<u32> = alive.into_iter().filter(gone).collect();
            let mut made = Vec::with_capacity(GATE_PARTS);
            for id in parts {
                let fresh = super::live::fresh_as_made(world, &table, id, &|link| link)?;
                let (x, y) = world.unit(id)?.tile();
                made.push((fresh, (i32::try_from(x).ok()?, i32::try_from(y).ok()?), id));
            }
            Some((killed, made, parts))
        });
        self.live.table = table;
        let (killed, made, parts) = built.ok().flatten()?;
        assert_eq!(killed.len(), GATE_PARTS, "the five pieces the parts replace");
        let kept = (self.players.clone(), self.placed.clone(), self.ids.clone());
        self.delete(&killed);
        for (fresh, tile, id) in &made {
            if self.place_new_as(owner, fresh, (*tile, Some(*id))) != Some(*id) {
                (self.players, self.placed, self.ids) = kept;
                return None;
            }
        }
        assert!(parts.windows(2).all(|w| w[0] < w[1]), "ids in part order");
        Some(parts)
    }

    /// The gate placement's three ghosts for `class` and `owner` with the mouse on `tile`
    /// (`EESEUnit::Update` 0058b9f4, branch `+0x13e`): when the owner's marked wall piece stands
    /// on the tile (`FUN_00603069`, here `World::gate_mark_at` over the marks the builder made
    /// when it started), `CreateGatePlacementGhosts_005f47f4` makes three `EEGhostUnit`s of the
    /// gate's class and `FUN_005f5224` stands them on tiles 0, 2 and 4 of the five the gate
    /// takes (`EEGetWallGateTiles` 00602b38, each at the tile's centre, `+0.5`), turned as the
    /// built gate's parts are (`game::chains::gate_ghost`) and on their animations, each with its
    /// own model (`game::chains::gate_look`, `SetWallPiece` 005f4db7); off a marked piece the
    /// ghosts are cleared and none stand. Each is translucent like the unit ghost.
    pub(super) fn gate_ghosts(
        &mut self,
        (owner, class): (u8, u16),
        tile: (u32, u32),
    ) -> Vec<crate::scene::Placed> {
        let posed = self.gate_ghost_poses((owner, class), tile);
        let ghosts = self.ghosts((owner, class), &posed);
        assert!(ghosts.len() <= GATE_PARTS - 2, "three ghosts at most");
        ghosts
    }

    /// A translucent ghost of `class` for `owner` at each of `poses`; none for a class with no
    /// model.
    fn ghosts(&self, (owner, class): (u8, u16), poses: &[Pose]) -> Vec<crate::scene::Placed> {
        let Ok(table) = db::Table::parse(&self.live.table, db::generated::dbobjects::RECORD_BYTES)
        else {
            return Vec::new();
        };
        let drawn = (&table, &self.live.by_class);
        let ghosts: Vec<crate::scene::Placed> = poses
            .iter()
            .filter_map(|&(centre, look, yaw)| {
                let mut ghost = crate::scene::placed_new(drawn, (class, owner), centre)?;
                ghost.opacity = super::placing::GHOST_OPACITY;
                ghost.rotation = view::model::yaw_rotation(yaw);
                self.live.pose(class, look, &mut ghost);
                Some(ghost)
            })
            .collect();
        assert!(ghosts.is_empty() || ghosts.len() == poses.len(), "a ghost a pose");
        assert!(owner < 17, "a player slot");
        ghosts
    }

    /// Where the gate's three ghosts stand and how (`gate_ghosts`); none off a marked piece.
    pub(super) fn gate_ghost_poses(
        &mut self,
        (owner, class): (u8, u16),
        tile: (u32, u32),
    ) -> Vec<Pose> {
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else {
            return Vec::new();
        };
        let at = (x, y);
        let posed = self
            .with_world(|world| {
                let wall = world.gate_wall(world.kind(owner, class).tech_id)?;
                let mut marks = vec![game::chains::GateMark::default(); world.units().len()];
                let count = world.mark_gate_pieces(owner, wall, &mut marks);
                let orientation = world.gate_mark_at(at, &marks[..count])?;
                let ghost = game::chains::gate_ghost(at, orientation)?;
                let kind = world.class(class)?;
                let mut part = 0;
                Some(ghost.map(|(centre, yaw)| {
                    let look = game::chains::gate_look(part != 1, orientation);
                    part += 1;
                    let start = kind.animations[usize::from(look)].start;
                    (centre, (graphic_index(look), u32::from(start)), yaw)
                }))
            })
            .ok()
            .flatten();
        posed.map_or_else(Vec::new, |p| p.to_vec())
    }

    /// The ghosts of a wall of `class` for `owner` from `start` to `end`
    /// (`CreateWallPlacementGhosts_005f4a1c` makes an `EEGhostUnit` for each tile of the line,
    /// `ListTilesOnLine_0063580c`), each on the animation, with its model, and turned as the
    /// shape of its tile asks (`EEShapeWall` 006383e9, `World::wall_ghost_pieces`), translucent
    /// like the unit ghost. Found again only when the wall or the scenario changes, since the
    /// shapes ask the world.
    pub(super) fn wall_ghosts(
        &mut self,
        (owner, class): (u8, u16),
        (start, end): ((u32, u32), (u32, u32)),
    ) -> Vec<crate::scene::Placed> {
        let key = ((owner, class), (start, end), self.undo.len());
        if let Some((_, kept)) = self.live.wall_ghosts.as_ref().filter(|(k, _)| *k == key) {
            return kept.clone();
        }
        let tile =
            |t: (u32, u32)| (i32::try_from(t.0).unwrap_or(0), i32::try_from(t.1).unwrap_or(0));
        let mut line = Box::new(game::wall_lines::Line::EMPTY);
        game::wall_lines::line_tiles(tile(start), tile(end), &mut line);
        let mut pieces = vec![(0u8, 0u16, None); line.tiles().len()];
        let shaped =
            self.with_world(|world| world.wall_ghost_pieces(class, line.tiles(), &mut pieces));
        if shaped != Ok(line.tiles().len()) {
            return Vec::new();
        }
        let poses: Vec<Pose> = line
            .tiles()
            .iter()
            .zip(pieces)
            .map(|(&(x, y), (animation, frame, yaw))| {
                #[allow(clippy::cast_precision_loss, reason = "a small map")]
                let centre = (x as f32 + 0.5, y as f32 + 0.5);
                (centre, (graphic_index(animation), u32::from(frame)), yaw.unwrap_or(0.0))
            })
            .collect();
        let ghosts = self.ghosts((owner, class), &poses);
        assert!(ghosts.len() <= line.tiles().len(), "a ghost a tile at most");
        self.live.wall_ghosts = Some((key, ghosts.clone()));
        ghosts
    }

    /// A wall of `class` for `owner` from `start` to `end` (`EESEUnit::PlaceWall` 0058b97f,
    /// `EESEAPlaceWall::Execute` 00599f78, then `EEBuildWall` 00629ddb with finished pieces and
    /// the placement test unchecked; `World::build_wall`): each piece made joins the players
    /// chunk with the id, graphic and turn the world gave it, and each standing piece the
    /// builder reshaped is patched in place (`scenario::fresh::reshape`). Returns how many
    /// pieces were made.
    pub(super) fn place_wall(
        &mut self,
        (owner, class): (u8, u16),
        (start, end): ((u32, u32), (u32, u32)),
    ) -> u32 {
        let signed = |(x, y): (u32, u32)| Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?));
        let (Some(start), Some(end)) = (signed(start), signed(end)) else { return 0 };
        let table = std::mem::take(&mut self.live.table);
        let built = self.with_world(|world| {
            let before: Vec<(u32, u8, f32)> = world
                .units()
                .iter()
                .filter(|u| u.alive)
                .map(|u| (u.id, u.animation, u.yaw))
                .collect();
            let mut built = Box::new(game::wall_lines::Built::EMPTY);
            world.build_wall((owner, class), (start, end), &mut built).ok()?;
            let mut made = Vec::with_capacity(built.made().len());
            for &id in built.made() {
                let fresh = super::live::fresh_as_made(world, &table, id, &|link| link)?;
                let (x, y) = world.unit(id)?.tile();
                made.push((fresh, (i32::try_from(x).ok()?, i32::try_from(y).ok()?), id));
            }
            let mut reshaped: Vec<Reshaped> = Vec::new();
            for (id, animation, yaw) in before {
                let Some(now) = world.unit(id) else { continue };
                if now.animation != animation || now.yaw.to_bits() != yaw.to_bits() {
                    let turn = (now.yaw.to_bits() != yaw.to_bits())
                        .then(|| (now.yaw.cos(), now.yaw.sin()));
                    let animation = (graphic_index(now.animation), u32::from(now.frame));
                    reshaped.push(((id, now.class), animation, turn));
                }
            }
            Some((made, reshaped))
        });
        self.live.table = table;
        let Some((made, reshaped)) = built.ok().flatten() else { return 0 };
        let kept = (self.players.clone(), self.placed.clone(), self.ids.clone());
        for (fresh, tile, id) in &made {
            if self.place_new_as(owner, fresh, (*tile, Some(*id))) != Some(*id) {
                (self.players, self.placed, self.ids) = kept;
                return 0;
            }
        }
        for ((id, class), animation, turn) in &reshaped {
            let patched = scenario::fresh::reshape(&mut self.players, *id, *animation, *turn);
            let (Ok(true), Some(at)) = (patched, self.drawn(*id)) else { continue };
            self.live.pose(*class, *animation, &mut self.placed[at]);
            if let Some((c, s)) = turn {
                self.placed[at].rotation = [*c, -*s, 0.0, *s, *c, 0.0, 0.0, 0.0, 1.0];
            }
        }
        let count = u32::try_from(made.len()).expect("a line's pieces");
        assert!(made.iter().all(|(_, _, id)| id >> 24 == u32::from(owner)), "the owner's");
        count
    }
}

#[cfg(test)]
mod tests {
    use super::super::Editing;
    use super::super::placing::{self, Builder};
    use super::super::tests::{root, saved_chunks, waterloo};

    /// The players' classes the unit list arms as walls and as gates, with the user's data.
    fn builders() -> (Vec<u16>, Vec<u16>) {
        let table = std::fs::read(root().join("game/data/db/dbobjects.dat")).unwrap();
        let techs = std::fs::read(root().join("game/data/db/dbtechtree.dat")).unwrap();
        let walls = placing::wall_techs(&techs);
        let list = placing::unit_list(&table, &|c| format!("{c}"));
        let of = |b: Builder| {
            list.iter().filter(|l| l.players && l.builder(&walls) == b).map(|l| l.class).collect()
        };
        (of(Builder::Wall), of(Builder::Gate))
    }

    /// With the user's data, on Waterloo: the unit list arms wall classes and gate classes; a
    /// wall of seven tiles drawn for player 1 where every tile takes a piece makes seven pieces
    /// in a row, the ends posts and the middle straight, saved; then a gate placed on the wall's
    /// middle replaces five of the pieces with five parts linked from the middle (2, 1, 3, 0, 4)
    /// as `FUN_006022e3` links them, saved with their links.
    #[test]
    fn a_wall_and_a_gate_are_placed_and_saved() {
        let Some((mut editing, copy)) = waterloo("walls") else { return };
        let (walls, gates) = builders();
        assert!(!walls.is_empty() && !gates.is_empty(), "walls and gates are listed");
        let side = editing.world.map().unwrap().side();
        // The walls some gate goes over: each gate tech's first producer (`World::gate_wall`).
        let gate_walls: Vec<u16> = editing
            .with_world(|w| {
                gates.iter().filter_map(|g| w.gate_wall(w.kind(1, *g).tech_id)).collect()
            })
            .unwrap();
        let mut drawn = None;
        'search: for &wall in walls.iter().filter(|w| gate_walls.contains(w)).take(2) {
            for y in (side / 4..side * 3 / 4).step_by(3) {
                for x in (side / 4..side * 3 / 4).step_by(9) {
                    let kept =
                        (editing.players.clone(), editing.placed.clone(), editing.ids.clone());
                    if editing.place_wall((1, wall), ((x, y), (x + 6, y))) == 7 {
                        drawn = Some((wall, (x, y)));
                        break 'search;
                    }
                    (editing.players, editing.placed, editing.ids) = kept;
                }
            }
        }
        let (wall, (x, y)) = drawn.expect("a row of seven open tiles");
        // The gate's ghosts (`CreateGatePlacementGhosts_005f47f4`, `FUN_005f5224`): three, on
        // tiles 0, 2 and 4 of the gate's line (centres, two apart), where a marked piece
        // stands; none off the wall (`EESEUnit::Update` 0058b9f4 clears them).
        let (tx, ty) = (x + 3, y);
        let posed = gates
            .iter()
            .map(|&c| editing.gate_ghost_poses((1, c), (tx, ty)))
            .find(|g| !g.is_empty())
            .expect("a gate's ghosts over the wall");
        assert_eq!(posed.len(), 3, "three ghosts");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let (cx, cy) = (tx as f32 + 0.5, ty as f32 + 0.5);
        assert_eq!(posed[1].0, (cx, cy), "the middle on the tile");
        assert_eq!(posed[0].0, (cx - 2.0, cy), "part 0 two tiles back");
        assert_eq!(posed[2].0, (cx + 2.0, cy), "part 4 two tiles on");
        let off = editing.gate_ghost_poses((1, gates[0]), (tx, ty + 8));
        assert!(off.is_empty(), "no ghosts off the wall");
        let mut gate = None;
        for &class in &gates {
            if let Some(parts) = editing.place_gate((1, class), (x + 3, y)) {
                gate = Some((class, parts));
                break;
            }
        }
        let (_, players, _) = saved_chunks(&editing, &copy);
        let mut saved = std::collections::BTreeMap::new();
        scenario::players::read(&players, &mut |_| {}, &mut |u| {
            if u.owner == 1 && u.tile_y == i32::try_from(y).unwrap() {
                saved.insert(u.tile_x, u);
            }
        })
        .unwrap();
        let x = i32::try_from(x).unwrap();
        for column in x..x + 7 {
            assert!(saved.contains_key(&column), "a unit on column {column}");
        }
        let (class, parts) = gate.expect("a gate over the wall");
        for (part, id) in parts.iter().enumerate() {
            let unit = &saved[&(x + 1 + i32::try_from(part).unwrap())];
            assert_eq!((unit.unit_id, unit.class_id), (*id, u32::from(class)), "part {part}");
        }
        let links = |part: usize| {
            let unit = &saved[&(x + 1 + i32::try_from(part).unwrap())];
            (unit.links.container, unit.links.next)
        };
        assert_eq!(links(2), (u32::MAX, parts[1]), "the head");
        assert_eq!(links(1), (parts[2], parts[3]));
        assert_eq!(links(3), (parts[1], parts[0]));
        assert_eq!(links(0), (parts[3], parts[4]));
        assert_eq!(links(4), (parts[0], u32::MAX), "the last");
        assert_eq!(saved[&x].class_id, u32::from(wall), "the wall's ends stay");
    }

    /// With the user's data, on a new map: the ghosts of a wall run each of the four ways, the
    /// wall the second click places, and every gate over it, its ghosts and its parts, are all
    /// drawn as the game draws them built there, the wall opened again from its file too.
    #[test]
    fn walls_gates_and_their_ghosts_are_drawn_as_the_games() {
        use crate::ghosts::tests::{WAYS, assert_same, standing};
        if !root().join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        // Blank players: the editor draws a class's own model, whatever its owner's epoch.
        let copy = std::path::PathBuf::from(crate::gallery::flat_map(66).unwrap());
        // Opened as the editor opens: with the models of the classes it places, not only of those
        // the scenario has.
        let (walls, gates) = builders();
        let (path, extra) = (copy.to_str().unwrap(), [walls, gates.clone()].concat());
        let units = crate::scene::Units::from_path_with(&root(), path, &extra).unwrap();
        let world = crate::scene::World::load(&root(), path).unwrap();
        let mut editing = Editing::open(world, &units, (&root(), path)).unwrap();
        let over: Vec<(u16, u16)> = editing
            .with_world(|w| {
                let wall = |g: &u16| Some((*g, w.gate_wall(w.kind(1, *g).tech_id)?));
                gates.iter().filter_map(wall).collect()
            })
            .unwrap();
        assert!(!over.is_empty(), "gates over walls");
        let (map, seen) = (editing.world.map_chunk().to_vec(), units.by_class.len());
        assert!(!map.is_empty() && seen > 0, "a map and models");
        for (gate, wall) in over {
            for (way, at) in WAYS.into_iter().zip([(40, 60), (60, 40), (60, 60), (75, 75)]) {
                let what = format!("wall {wall}, gate {gate}, way {way:?}");
                let blank = (editing.players.clone(), editing.placed.clone(), editing.ids.clone());
                let unsigned = |v: i32| u32::try_from(v).unwrap();
                let start = (unsigned(at.0), unsigned(at.1));
                let end = (unsigned(at.0 + way.0), unsigned(at.1 + way.1));
                let ghosts = editing.wall_ghosts((1, wall), (start, end));
                assert_eq!(editing.place_wall((1, wall), (start, end)) as usize, ghosts.len());
                let compare = |editing: &mut Editing, base: u16, ids: &[u32], ghosts: &[_]| {
                    let at = |id: &u32| editing.placed[editing.drawn(*id).unwrap()];
                    let placed: Vec<crate::scene::Placed> = ids.iter().map(at).collect();
                    let base = units.by_class[&base].0;
                    editing
                        .with_world(|world| {
                            let built = standing(world, &units, ids);
                            let map = world.map();
                            assert_same(map, (&units, base), (ghosts, &built), &what);
                            assert_same(map, (&units, base), (&placed, &built), &what);
                        })
                        .unwrap();
                };
                let ids = editing.ids.clone();
                compare(&mut editing, wall, &ids, &ghosts);
                let middle = (unsigned(at.0 + way.0 / 2), unsigned(at.1 + way.1 / 2));
                let ghosts = editing.gate_ghosts((1, gate), middle);
                assert_eq!(ghosts.len(), 3, "{what}: the gate fits");
                let parts = editing.place_gate((1, gate), middle).expect("a gate");
                compare(&mut editing, gate, &[parts[0], parts[2], parts[4]], &ghosts);

                // Opened again, each unit stands as it was saved.
                let saved = super::super::save(&editing, copy.to_str().unwrap()).unwrap();
                let opened = crate::scene::Units::from_path_with(&root(), &saved, &extra).unwrap();
                let frames = |p: &[crate::scene::Placed]| -> Vec<u32> {
                    p.iter().map(|p| p.frame).collect()
                };
                assert_eq!(opened.ids, editing.ids, "{what}: every unit saved");
                assert_eq!(frames(&opened.placed), frames(&editing.placed), "{what}: frames");
                let own = opened.by_class[&wall].0;
                assert!(opened.placed.iter().any(|p| p.model != own), "{what}: posts and doors");
                std::fs::remove_file(saved).unwrap();
                (editing.players, editing.placed, editing.ids) = blank;
            }
        }
        std::fs::remove_file(copy).unwrap();
    }
}

//! The minimap's picture kept between frames: the ground texture the original lays the map on,
//! and over it the 64 × 64 layer of fog and unit markers (`view::minimap_cells`,
//! `notes/rendering.md` 10.10). The picture is the ground texture's 128 × 128 pixels, each under
//! the cell of the layer it lies in, both stretched over the same square as the original's
//! `EEUIMiniMap::DrawPolygons` (0065e5a6) stretches its two textures, in the fixed diamond
//! `MiniMapSetupTransform_00514536` lays the map in.

use game::world::World;
use view::minimap_cells::{CELLS, Cells, Entry, Marker, Placement, Sample, TEXTURE, over, pack};

/// A unit's marker where it stands: the unit's id, the marker's cell and the marker.
type Standing = (u32, u32, Marker);

/// A tile no cell holds (off the layer).
const NO_CELL: u16 = u16::MAX;
/// Markers standing at once: one a unit, as many as a world holds. The trees plot too, and a
/// large map has more than 8,192 of them (Waterloo): while the pool held that many, the
/// trees took it whole and no player's unit showed.
const MARKERS_MAX: usize = game::units::UNIT_COUNT_MAX as usize;

/// The cells across the layer of a map of `dimensions`: 64, or the shorter of the map's two sides
/// where that is less (`SetupForMap_0065ec44`'s texture coordinates), as
/// [`Placement::cell_at`] lays them out. The map's sides, not the grid's its diamond stands in,
/// which is as long as both: while the port took that one, a map under 64 tiles filled a part of
/// its minimap and showed its units beside where they stood.
fn cells_across((width, height): (u32, u32)) -> u32 {
    let across = width.min(height).min(view::minimap_cells::GRID);
    assert!(across > 0, "a map with both sides");
    assert!(across <= view::minimap_cells::GRID, "a layer of cells");
    across
}

/// How the minimap plots one class's units (`MiniMapAddUnitMarker` 00513eea).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mark {
    /// The class plots no marker at all: its colour index is 0x44, the colour table's `Nocolor`
    /// (every tree and the like).
    pub(crate) hidden: bool,
    /// The marker nature's units (owner 0) wear where they stand: the colour table's minimap
    /// colour for the class's colour index (class `+0x5ac`, the record's word at `+0x334`;
    /// `MiniMapCategoryColorAlt_00516a1e`), packed to 4 bits a channel.
    pub(crate) nature: u16,
    /// The marker they wear as the person remembers them: that colour times 0.6
    /// (`FUN_004d0508`, `MiniMapCategoryColor_005169f5`).
    pub(crate) nature_remembered: u16,
    /// The marker's flag: a resource (class kind 1) that is object 0x37 or a stone, gold or
    /// iron source (resource type 4 to 6, class `+0x568`).
    pub(crate) flagged: bool,
}

/// The colour index `Nocolor` takes in `dbcolortable`, which a class plots nothing for.
const NO_COLOUR: i32 = 0x44;
/// The scale `FUN_004d0508` gives a colour table entry's minimap colour (`_DAT_008257cc`).
const MINIMAP_SCALE: f32 = 0.6;

impl Mark {
    /// The marks of every `dbobjects` class under `root`, by class position, from the user's
    /// files; none (every class plotted as before) without them.
    pub(crate) fn load(root: &std::path::Path) -> Vec<Mark> {
        let db = root.join("game/data/db");
        let read = |name: &str| std::fs::read(db.join(name)).unwrap_or_default();
        let (colours, objects) = (read("dbcolortable.dat"), read("dbobjects.dat"));
        let Ok(colours) = db::Table::parse(&colours, db::generated::dbcolortable::RECORD_BYTES)
        else {
            return Vec::new();
        };
        let Ok(objects) = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES) else {
            return Vec::new();
        };
        let minimap = |index: i32| -> ([f32; 3], [f32; 3]) {
            let row = u32::try_from(index)
                .ok()
                .and_then(|n| colours.record(n))
                .and_then(db::generated::dbcolortable::Row::new);
            // An index past the table is `DAT_008cfa60`, white, in both colours.
            row.map_or(([1.0; 3], [1.0; 3]), |c| {
                let full = [c.minimap_red(), c.minimap_green(), c.minimap_blue()];
                (full, full.map(|v| v * MINIMAP_SCALE))
            })
        };
        let marks: Vec<Mark> = (0..objects.count())
            .map(|n| {
                let Some(record) = objects.record(n) else { return Mark::default() };
                let Some(class) = db::generated::dbobjects::Row::new(record) else {
                    return Mark::default();
                };
                let index = record.array(0x334).map_or(0, i32::from_le_bytes);
                let resource = class.unit_class() == 1
                    && (class.object_id() == 0x37 || (4..=6).contains(&class.resource_type()));
                let (full, dark) = minimap(index);
                Mark {
                    hidden: index == NO_COLOUR,
                    nature: pack(full),
                    nature_remembered: pack(dark),
                    flagged: resource,
                }
            })
            .collect();
        assert_eq!(marks.len(), objects.count() as usize, "a mark for each class");
        marks
    }
}

/// What the minimap keeps for one map.
pub(crate) struct Layer {
    /// How each class is plotted, by class position.
    marks: Vec<Mark>,
    /// The map's side the rest was made for; 0 before any.
    side: u32,
    placement: Option<Placement>,
    /// The ground texture, `TEXTURE` squared.
    ground: Vec<[u8; 3]>,
    /// The layer's cells across and down: 64, or the map's side where that is less
    /// (`MiniMapSetupTransform_00514536`; `SetupForMap_0065ec44` draws that share of the layer's
    /// texture, `side / 64`).
    across: u32,
    /// Each tile's cell, or `NO_CELL`.
    tile_cell: Vec<u16>,
    sight: Vec<u16>,
    heads: Vec<u32>,
    pool: Vec<Entry>,
    free: u32,
    /// The marker each unit stands as, with its cell, for the diff from tick to tick, by the
    /// unit's id, in the ids' order.
    standing: Vec<Standing>,
}

impl Layer {
    pub(crate) fn new(marks: Vec<Mark>) -> Layer {
        Layer {
            marks,
            side: 0,
            placement: None,
            ground: Vec::new(),
            across: 0,
            tile_cell: Vec::new(),
            sight: Vec::new(),
            heads: Vec::new(),
            pool: Vec::new(),
            free: 0,
            standing: Vec::new(),
        }
    }

    /// How many markers stand on the layer.
    #[cfg(test)]
    pub(crate) fn markers(&self) -> usize {
        self.standing.len()
    }

    /// The ground texture, row by row.
    #[cfg(test)]
    pub(crate) fn ground_texture(&self) -> &[[u8; 3]] {
        &self.ground
    }

    /// The ground texture's pixel at `(x, y)`, once laid out.
    #[cfg(test)]
    pub(crate) fn ground(&self, (x, y): (u32, u32)) -> Option<[u8; 3]> {
        self.ground.get((y * TEXTURE + x) as usize).copied()
    }

    /// Has the next [`Layer::tiles`] lay the ground out again (the map or its tints changed).
    pub(crate) fn forget(&mut self) {
        self.side = 0;
    }

    /// Lays the ground and the tile-to-cell table out for `world`'s map.
    fn lay_out(&mut self, world: &World<'_>, palette: view::Palette<'_>) {
        let map = world.map();
        let side = map.side();
        let row = side + 1;
        let mut samples: Vec<Option<Sample>> = vec![None; (row * row) as usize];
        self.ground = vec![[0u8; 3]; (TEXTURE * TEXTURE) as usize];
        let placement =
            view::minimap_cells::ground_image(map, palette, &mut samples, &mut self.ground);
        let count = (side * side) as usize;
        self.tile_cell = vec![NO_CELL; count];
        self.across = cells_across(map.dimensions());
        for y in 0..side {
            for x in 0..side {
                if map.tile(x, y).is_none() {
                    continue;
                }
                #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
                let centre = (x as f32 + 0.5, y as f32 + 0.5);
                let at = (y * side + x) as usize;
                self.tile_cell[at] = placement
                    .cell_at(centre)
                    .and_then(|c| u16::try_from(c).ok())
                    .unwrap_or(NO_CELL);
            }
        }
        self.sight = vec![0; CELLS as usize];
        self.heads = vec![0; CELLS as usize];
        self.pool = vec![Entry::EMPTY; MARKERS_MAX];
        let cells = Cells::new(&mut self.sight, &mut self.heads, &mut self.pool);
        self.free = cells.free_head();
        self.standing.clear();
        self.side = side;
        self.placement = Some(placement);
        assert_eq!(self.tile_cell.len(), count, "a cell for each tile");
    }

    /// The minimap as `player` sees `world` now, [`TEXTURE`] pixels square in rows: each ground
    /// pixel under the layer's cell it lies in, the cell showing its first marker or its fog.
    /// The layer's `across` cells span the texture's 128 pixels, two a cell on a map of 64 tiles
    /// or more; on a smaller map a pixel takes the cell its corner falls in **[port: the
    /// original's two textures are filtered by the card]**.
    pub(crate) fn picture(
        &mut self,
        (world, player, memory): (&World<'_>, u8, &[game::remembered::Remembered]),
        palette: view::Palette<'_>,
    ) -> Vec<[u8; 3]> {
        let side = world.map().side();
        if self.side != side || self.tile_cell.is_empty() {
            self.lay_out(world, palette);
        }
        self.look(world, player);
        self.mark(world, player, palette);
        let remembered = self.remembered(world, (player, memory), palette);
        let whole = world.sees_all(player);
        // `TileIsVisibleToPlayer_0044e46e`: a count of 2 or more, or the player's see-all.
        let seen = |(x, y): (u16, u16)| {
            whole || world.map().visibility(u32::from(player), x.into(), y.into()) >= 2
        };
        let cells = Cells::resume(&mut self.sight, &mut self.heads, &mut self.pool, self.free);
        let words: Vec<u16> =
            (0..CELLS).map(|c| cells.value_seen(c, &seen, remembered[c as usize])).collect();
        let across = self.across;
        let image: Vec<[u8; 3]> = (0..TEXTURE * TEXTURE)
            .map(|at| {
                let (x, y) = (at % TEXTURE, at / TEXTURE);
                // The cell's column is the texture's x and its row the y: the layer's word
                // for cell `c · 64 + r` lies at `(c, r)` (`UpdateCellPixel_005154d9`).
                let (column, row) = (x * across / TEXTURE, y * across / TEXTURE);
                let word = words[(column * view::minimap_cells::GRID + row) as usize];
                over(self.ground[at as usize], word)
            })
            .collect();
        assert_eq!(image.len(), (TEXTURE * TEXTURE) as usize, "the texture's pixels");
        assert!((1..=view::minimap_cells::GRID).contains(&across), "a layer of cells");
        image
    }

    /// The marker a unit of `class` owned by `owner` wears, `None` for a class that plots none.
    /// Where it stands (the second list, `MiniMapMoveUnitMarker_00515d68`) it wears its full
    /// colour: the player's (`RTSPlayer+0x438`), or for nature's its class's minimap colour. As
    /// the person remembers it (the first list, `MiniMapAddUnitMarker_00513eea`) it wears the
    /// dark one (`+0x444`), so units in sight stand out from those remembered; `Recolor`
    /// 00515404 repaints each list from the same pair.
    fn marker(
        &self,
        (owner, class, remembered): (u8, u16, bool),
        palette: view::Palette<'_>,
    ) -> Option<Marker> {
        let mark = self.marks.get(usize::from(class)).copied();
        if mark.is_some_and(|m| m.hidden) {
            return None;
        }
        let colour = match mark {
            Some(m) if owner == 0 && remembered => m.nature_remembered,
            Some(m) if owner == 0 => m.nature,
            _ if owner == 0 => pack(view::WORLD_COLOR.map(|c| f32::from(c) / 255.0)),
            _ => player_marker(palette.players[usize::from(owner)], remembered),
        };
        let flagged = mark.is_some_and(|m| m.flagged);
        assert!(usize::from(owner) < palette.players.len().max(1), "a player's colour");
        Some(Marker { player: u16::from(owner), colour, flagged, tile: (0, 0) })
    }

    /// The head of each cell's first list (`+0x15c`): the colour of the first flagged unit (a
    /// mine) `player` remembered there, else of the last (`game::remembered`, the doppelgangers
    /// whose making and loss feed the list, `FUN_0040e41e`, `FUN_0040e70f`, `FUN_0040e85e`,
    /// `FUN_0040e926`), on each square of its footprint and runway.
    fn remembered(
        &self,
        world: &World<'_>,
        (player, memory): (u8, &[game::remembered::Remembered]),
        palette: view::Palette<'_>,
    ) -> Vec<Option<u16>> {
        let placement = self.placement.expect("laid out before marking");
        let mut heads: Vec<Option<Marker>> = vec![None; CELLS as usize];
        for kept in memory.iter().filter(|r| r.player == player) {
            let Some(marker) = self.marker((kept.owner, kept.class, true), palette) else {
                continue;
            };
            let size = u32::from(kept.size).clamp(1, 16);
            for corner in squares_at(kept.corner(), size, kept.runway).into_iter().flatten() {
                #[allow(clippy::cast_precision_loss, reason = "a tile and a size")]
                let centre =
                    (corner.0 as f32 + size as f32 * 0.5, corner.1 as f32 + size as f32 * 0.5);
                if let Some(cell) = placement.cell_at(centre) {
                    // `MiniMapAddUnitMarker_00513eea` links it behind a flagged first marker.
                    let head = &mut heads[cell as usize];
                    if !head.is_some_and(|first| first.flagged) {
                        *head = Some(marker);
                    }
                }
            }
        }
        assert_eq!(heads.len(), CELLS as usize, "a head a cell");
        assert!(world.map().side() == self.side, "laid out for this map");
        heads.into_iter().map(|head| head.map(|marker| marker.colour)).collect()
    }

    /// Sets every cell's sight from the tiles under it: `1 + n` for `n` tiles in sight, 1 for
    /// ground seen before, 0 for none; what the original's see and unsee events leave
    /// (`FUN_0051426e`, `FUN_005141e9`).
    fn look(&mut self, world: &World<'_>, player: u8) {
        let side = world.map().side();
        assert_eq!(self.tile_cell.len(), (side * side) as usize, "laid out for this map");
        let whole = world.sees_all(player);
        let mut seen = vec![0u16; CELLS as usize];
        let mut explored = vec![false; CELLS as usize];
        for y in 0..side {
            let counters = world.map().counters_row(u32::from(player), y);
            let row = &self.tile_cell[(y * side) as usize..][..side as usize];
            for (cell, counter) in row.iter().zip(counters) {
                if *cell == NO_CELL {
                    continue;
                }
                let count = counter & 0xff; // As `Map::visibility` reads it.
                let cell = usize::from(*cell);
                seen[cell] += u16::from(whole || count >= 2);
                explored[cell] |= whole || count != 0;
            }
        }
        let mut cells = Cells::resume(&mut self.sight, &mut self.heads, &mut self.pool, self.free);
        for cell in 0..CELLS {
            let at = cell as usize;
            let count = if seen[at] > 0 { 1 + seen[at] } else { u16::from(explored[at]) };
            cells.set_sight(cell, count);
        }
        assert!(self.sight.len() == CELLS as usize, "a count for each cell");
    }

    /// Moves the markers to where the units stand now (the second list, `FUN_00515d68`): every
    /// unit on the map whose class plots one, but another player's cloaked unit hidden from the
    /// person and another's foundation still waiting to begin (slot 22, `+0x58`), which
    /// `EEComplexUnit::PartFinished` (005ec237) marks as it begins; a unit whose tile changed
    /// moves its marker ([`Layer::move_markers`]), one that left the map or died loses it.
    fn mark(&mut self, world: &World<'_>, player: u8, palette: view::Palette<'_>) {
        let side = world.map().side();
        let placement = self.placement.expect("laid out before marking");
        assert!(side > 0, "a map to mark");
        let mut now = Vec::with_capacity(self.standing.len());
        for unit in world.living().filter(|u| !u.held) {
            let (x, y) = unit.tile();
            let unseen =
                world.hidden_from(unit, player) || crate::scene::waits_unseen(unit, player);
            if x >= side || y >= side || unseen {
                continue;
            }
            let Some(mut marker) = self.marker((unit.owner, unit.class, false), palette) else {
                continue;
            };
            let size = world.class(unit.class).map_or(1, |c| c.tile_size).clamp(1, 16);
            // The footprint's low corner (`+0x1c`, `+0x20`): its tile, or for a footprint of 2 or
            // more the corner its centre less half the size floors to.
            let corner = if size < 2 {
                (x, y)
            } else {
                game::units::footprint_corner((unit.x, unit.y), size)
            };
            // The tile the marker is seen by is that corner (the entry's `+8`, `+0xc`).
            let near = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
            marker.tile = (near(corner.0), near(corner.1));
            #[allow(clippy::cast_precision_loss, reason = "a tile and a size")]
            let centre = (corner.0 as f32 + size as f32 * 0.5, corner.1 as f32 + size as f32 * 0.5);
            if let Some(cell) = placement.cell_at(centre) {
                now.push((unit.id, cell, marker));
            }
        }
        // By the units' ids, each its own; the table's order is nearly that already.
        now.sort_unstable_by_key(|(id, ..)| *id);
        assert!(now.len() <= world.units().len(), "at most a marker a unit");
        self.move_markers(now);
    }

    /// Moves the markers from where they stood to `now` (`MiniMapMoveUnitMarker_00515d68`): one
    /// that only stepped to another tile of its cell, or whose player took a new colour
    /// (`EEMiniMap::Recolor` 00515404), keeps its place in the list; any other that changed
    /// leaves its old cell by its player, colour and tile, and enters the new one
    /// ([`Cells::add`]). First every unit gone leaves, then each one here moves, both by id:
    /// `now` and what stands are in that order, so one walk of the two together finds each.
    fn move_markers(&mut self, mut now: Vec<Standing>) {
        assert!(now.windows(2).all(|pair| pair[0].0 < pair[1].0), "each unit once, by id");
        let mut cells = Cells::resume(&mut self.sight, &mut self.heads, &mut self.pool, self.free);
        let mut here = now.iter().map(|(id, ..)| *id).peekable();
        for (id, cell, marker) in &self.standing {
            while here.next_if(|other| other < id).is_some() {}
            if here.peek() != Some(id) {
                cells.remove(*cell, marker);
            }
        }
        let mut before = self.standing.iter().peekable();
        now.retain(|&(id, cell, marker)| {
            while before.next_if(|other| other.0 < id).is_some() {}
            if let Some(&(_, old_cell, old)) = before.next_if(|other| other.0 == id) {
                if (old_cell, old) == (cell, marker) {
                    return true;
                }
                let stays = old_cell == cell
                    && (old.player, old.flagged) == (marker.player, marker.flagged);
                if stays && cells.rewrite(cell, &old, &marker) {
                    return true;
                }
                cells.remove(old_cell, &old);
            }
            cells.add(cell, marker)
        });
        self.free = cells.free_head();
        self.standing = now;
        assert!(self.standing.len() <= MARKERS_MAX, "within the pool");
        assert!(self.standing.iter().all(|(_, cell, _)| *cell < CELLS), "cells of the layer");
    }
}

/// The squares a remembered unit marks (`MiniMapAddUnitMarker` 00513eea, from its callers
/// 0040e70f and 0040e41e): its footprint at `corner` of `size` tiles, and for an Airport (object
/// 0x42, the callers' flag) three more, one, two and three sizes along its runway's `layout` (the
/// complex part's `+0x26c`: 0 +y, 1 −y, 2 +x, 3 −x), for the memory of an Airport stands for its
/// whole chain. On the map each runway piece is a unit with a marker of its own
/// (`MiniMapMoveUnitMarker_00515d68` plots one for each unit). A square off the grid's low edges
/// is none.
fn squares_at(corner: (u32, u32), size: u32, layout: Option<u8>) -> [Option<(u32, u32)>; 4] {
    assert!((1..=16).contains(&size), "a bounded footprint");
    let mut found = [Some(corner), None, None, None];
    if let Some(layout) = layout {
        let (dx, dy): (i64, i64) = match layout {
            0 => (0, 1),
            1 => (0, -1),
            2 => (1, 0),
            _ => (-1, 0),
        };
        for (step, slot) in found.iter_mut().enumerate().skip(1) {
            #[allow(clippy::cast_possible_wrap, reason = "1 to 3")]
            let reach = i64::from(size) * step as i64;
            let x = u32::try_from(i64::from(corner.0) + dx * reach).ok();
            let y = u32::try_from(i64::from(corner.1) + dy * reach).ok();
            *slot = x.zip(y);
        }
    }
    assert!(found[0].is_some(), "the unit's own square");
    assert!(found[1].is_none() || layout.is_some(), "only a runway adds");
    found
}

/// A player's minimap marker colour from its colour's bytes: the colour itself (`RTSPlayer`
/// `+0x438`) for a unit where it stands; for a remembered one the dark colour kept at `+0x444`
/// (each channel times `_DAT_008257cc`, 0.6, as `SetColor` 00526b3a and `Load` 0055fc01 store
/// it); packed.
fn player_marker(colour: [u8; 3], remembered: bool) -> u16 {
    let scale = if remembered { MINIMAP_SCALE } else { 1.0 };
    let worn = colour.map(|c| f32::from(c) / 255.0 * scale);
    let word = pack(worn);
    assert!(worn.iter().all(|c| (0.0..=scale).contains(c)), "no brighter than the colour");
    assert!(word >> 12 == 15, "opaque");
    word
}

#[cfg(test)]
mod tests {
    use super::{MINIMAP_SCALE, Mark, player_marker};
    use view::minimap_cells::pack;

    /// The marks read from the user's databases as `MiniMapAddUnitMarker` (00513eea) reads
    /// them: the trees (colour index 0x44, `Nocolor`) plot nothing; a gold source (resource
    /// type 5, colour index 62, `Gold`) plots the table's minimap colour (1, 0.745, 0) times
    /// 0.6 packed to 4 bits and is flagged; a citizen (kind 5, colour index 0) is neither.
    /// Skipped without the user's files.
    #[test]
    fn marks_follow_the_colour_table_and_the_resource_kinds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbobjects.dat").exists() {
            return;
        }
        let marks = Mark::load(&root);
        assert!(marks.len() > 600, "a mark for each class: {}", marks.len());
        let gold = pack([1.0 * MINIMAP_SCALE, 0.745_098_05 * MINIMAP_SCALE, 0.0]);
        let sources: Vec<&Mark> = marks.iter().filter(|m| m.nature_remembered == gold).collect();
        let bright = pack([1.0, 0.745_098_05, 0.0]);
        assert!(sources.iter().all(|m| m.nature == bright), "in sight it is the full colour");
        assert!(!sources.is_empty(), "something is gold on the minimap");
        assert!(sources.iter().all(|m| m.flagged && !m.hidden), "gold is flagged and plotted");
        let hidden = marks.iter().filter(|m| m.hidden).count();
        assert!(hidden > 100, "trees and the like are not plotted: {hidden}");
        assert!(
            marks.iter().filter(|m| m.hidden).all(|m| !m.flagged),
            "hidden ones are not flagged"
        );
        let flagged = marks.iter().filter(|m| m.flagged).count();
        assert!((10..100).contains(&flagged), "mines and the like are flagged: {flagged}");
        // The packed colour of white stone: 0.6 × 15 + 0.5 is 9.5 and a bit, which `pack` cuts to 9.
        let stone = pack([MINIMAP_SCALE; 3]);
        assert_eq!(stone, 0xf999, "stone is a light grey");
        assert!(
            marks.iter().any(|m| m.nature_remembered == stone && m.flagged),
            "stone is flagged"
        );
    }

    /// A player's units in sight wear its colour (`RTSPlayer+0x438`) and its remembered ones the
    /// dark colour (`+0x444`, times 0.6): full red packs to 15 of 15, and to 9 (0.6 × 15 + 0.5
    /// cut); black stays black.
    #[test]
    fn players_wear_their_colour_and_their_dark_one_remembered() {
        assert_eq!(player_marker([255, 0, 0], false), 0xff00);
        assert_eq!(player_marker([255, 0, 0], true), 0xf900);
        assert_eq!(player_marker([255, 255, 255], true), pack([MINIMAP_SCALE; 3]));
        assert_eq!(player_marker([0, 0, 0], false), 0xf000);
    }
}

#[cfg(test)]
mod layer_tests {
    use super::{Layer, Mark, TEXTURE};

    /// A layer with the user's marks, as the HUD makes one.
    fn fresh() -> Layer {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        Layer::new(Mark::load(&root))
    }

    /// Runs `check` with Waterloo's world, its drawn colours and a palette, or skips without
    /// the user's game data.
    fn with_waterloo(check: impl FnOnce(&game::world::World<'_>, view::Palette<'_>)) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let drawn = crate::scene::World::load(&root, path).unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let players = crate::scene::player_palette(&[]);
        let palette = view::Palette { terrain: &drawn.colours, players: &players, tints: &[] };
        check(&world, palette);
    }

    /// The layer drawn is the layer laid out, on small maps too: the cells of a map's far corner
    /// are the last ones across, so the map fills its minimap.
    #[test]
    fn the_layer_spans_the_map_on_small_maps() {
        let grid = view::minimap_cells::GRID;
        for side in [20u32, 43, 63, 64, 100, 200] {
            let across = super::cells_across((side, side));
            let placement = super::Placement::new(side, side);
            #[allow(clippy::cast_precision_loss, reason = "a map side")]
            let far = (2.0 * side as f32 - 0.5, side as f32 - 0.5);
            let cell = placement.cell_at(far).expect("the far corner is on the layer");
            let (column, row) = (cell / grid, cell % grid);
            assert!(column < across && row < across, "{side}: inside what is drawn");
            assert!(column + 3 >= across && row + 3 >= across, "{side}: {column} {row} {across}");
        }
    }

    /// The markers move as the original's do: a citizen entering a mine's cell stays behind the
    /// mine, two units of one player in a cell are told apart by their tiles, and a step inside
    /// a cell brings no unit in front of another's.
    #[test]
    fn markers_move_as_units_do() {
        use super::{CELLS, Cells, Entry, MARKERS_MAX, Marker};
        let mut layer = Layer::new(Vec::new());
        layer.sight = vec![0; CELLS as usize];
        layer.heads = vec![0; CELLS as usize];
        layer.pool = vec![Entry::EMPTY; MARKERS_MAX];
        layer.free = Cells::new(&mut layer.sight, &mut layer.heads, &mut layer.pool).free_head();
        let gold = Marker { player: 0, colour: 0xffb0, flagged: true, tile: (4, 4) };
        let unit = |player, tile| Marker { player, colour: 0xf000 | player, flagged: false, tile };
        let mut run = |now: &[(u32, u32, Marker)]| {
            layer.move_markers(now.to_vec());
            let pool = (&mut layer.sight, &mut layer.heads, &mut layer.pool);
            let cells = Cells::resume(pool.0, pool.1, pool.2, layer.free);
            (cells.head(1), cells.value_seen(2, &|tile| tile == (9, 8), None))
        };
        let (one, two) = (unit(1, (8, 8)), unit(2, (9, 9)));
        run(&[(1, 1, gold), (2, 2, one), (3, 2, two)]);
        // The citizen walks onto the mine's cell from the next one.
        let (front, _) = run(&[(1, 1, gold), (2, 1, unit(1, (5, 4))), (3, 2, two)]);
        assert_eq!(front, Some(gold), "the gold stays on show");
        // Player 2's unit steps to the tile in sight, then another of its own leaves the cell.
        let (_, seen) = run(&[(1, 1, gold), (3, 2, unit(2, (9, 8))), (4, 2, unit(2, (8, 9)))]);
        assert_eq!(seen, 0xf002, "its new tile is in sight");
        let (_, seen) = run(&[(1, 1, gold), (3, 2, unit(2, (9, 8)))]);
        assert_eq!(seen, 0xf002, "the other's marker left, not this one's");
        // Two players' units in one cell: the first, stepping, does not come in front.
        let both = unit(1, (9, 7));
        run(&[(3, 1, unit(2, (6, 6))), (5, 1, both)]);
        let (front, _) = run(&[(3, 1, unit(2, (6, 7))), (5, 1, both)]);
        assert_eq!(front, Some(both), "the last to enter still leads");
    }

    /// Every cell's list after random ticks (units made, gone, stepping within a cell and out of
    /// it, mines among them, and a pool too small for them all) is the one that moving them
    /// through a map by id gives, unit by unit, the gone first.
    #[test]
    fn markers_move_as_through_a_map_by_id() {
        use super::{CELLS, Cells, Entry, Marker, Standing};
        let mut seed = 7u32;
        let small = |drawn: u32| u16::try_from(drawn).expect("a small draw");
        let mut draw = |limit: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % limit
        };
        let mut layer = Layer::new(Vec::new());
        layer.sight = vec![0; CELLS as usize];
        layer.heads = vec![0; CELLS as usize];
        layer.pool = vec![Entry::EMPTY; 40];
        layer.free = Cells::new(&mut layer.sight, &mut layer.heads, &mut layer.pool).free_head();
        let (mut sight, mut heads, mut pool) =
            (layer.sight.clone(), layer.heads.clone(), layer.pool.clone());
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        let mut standing = std::collections::BTreeMap::<u32, (u32, Marker)>::new();
        let (mut now, mut refused) = (Vec::<Standing>::new(), 0u32);
        for _ in 0..400 {
            now.retain(|_| draw(9) > 0);
            for (_, cell, marker) in &mut now {
                if draw(3) == 0 {
                    (*cell, marker.tile) = (draw(6), (small(draw(5)), small(draw(5))));
                }
            }
            for _ in 0..draw(12) {
                let (id, player) = (draw(4000), small(draw(3)));
                let tile = (small(draw(5)), small(draw(5)));
                let marker = Marker { player, colour: player, flagged: draw(8) == 0, tile };
                if now.iter().all(|other| other.0 != id) {
                    now.push((id, draw(6), marker));
                }
            }
            now.sort_unstable_by_key(|(id, ..)| *id);
            layer.move_markers(now.clone());
            // The same tick through a map: the gone leave, then each one here moves.
            let gone = |id: &u32| now.iter().all(|other| other.0 != *id);
            let left: Vec<u32> = standing.keys().copied().filter(gone).collect();
            for id in left {
                let (cell, marker) = standing.remove(&id).unwrap();
                cells.remove(cell, &marker);
            }
            for &(id, cell, marker) in &now {
                if let Some((old_cell, old)) = standing.remove(&id) {
                    let stays = old_cell == cell
                        && (old.player, old.flagged) == (marker.player, marker.flagged);
                    let same = (old_cell, old) == (cell, marker);
                    if same || stays && cells.rewrite(cell, &old, &marker) {
                        standing.insert(id, (cell, marker));
                        continue;
                    }
                    cells.remove(old_cell, &old);
                }
                if cells.add(cell, marker) {
                    standing.insert(id, (cell, marker));
                } else {
                    refused += 1;
                }
            }
            let expected: Vec<Standing> = standing.iter().map(|(id, s)| (*id, s.0, s.1)).collect();
            assert_eq!(layer.standing, expected, "the same units stand");
            let moved =
                Cells::resume(&mut layer.sight, &mut layer.heads, &mut layer.pool, layer.free);
            for (cell, tile) in (0..6).flat_map(|c| (0..5).map(move |x| (c, x))) {
                let seen = |at: (u16, u16)| at.0 == tile;
                assert_eq!(moved.head(cell), cells.head(cell), "the same leads");
                assert_eq!(
                    moved.value_seen(cell, &seen, None),
                    cells.value_seen(cell, &seen, None)
                );
            }
        }
        assert!(refused > 0, "the pool was full at times");
    }

    /// The layer's picture is the ground texture's pixels, in row order, and a layer asked
    /// again with nothing changed gives the same picture and the same markers: the diff from
    /// tick to tick adds and removes nothing for units that stood still.
    #[test]
    fn an_unchanged_world_gives_the_same_picture() {
        with_waterloo(|world, palette| {
            let side = world.map().side();
            let mut layer = fresh();
            let first = layer.picture((world, 1, &[]), palette);
            assert_eq!(first.len(), (TEXTURE * TEXTURE) as usize);
            assert!(side > 0, "a map");
            let markers = layer.markers();
            assert!(markers > 8192, "Waterloo's trees alone are more");
            let owned = |u: &&game::units::Unit| u.alive && !u.held && u.owner != 0;
            let standing = world.units().iter().filter(owned);
            assert!(standing.clone().next().is_some(), "Waterloo has players' units");
            let missing = standing
                .filter(|u| layer.standing.binary_search_by_key(&u.id, |s| s.0).is_err())
                .count();
            assert!(missing < 64, "players' units stand on the layer, not the trees alone");
            let second = layer.picture((world, 1, &[]), palette);
            assert_eq!(first, second, "nothing changed");
            assert_eq!(layer.markers(), markers, "no marker came or went");
        });
    }

    /// `forget` has the next call lay the ground out again, to the same picture: a layer made
    /// afresh and one made to forget agree.
    #[test]
    fn forgetting_lays_the_same_ground_out_again() {
        with_waterloo(|world, palette| {
            let mut layer = fresh();
            let first = layer.picture((world, 1, &[]), palette);
            let ground = layer.ground_texture().to_vec();
            layer.forget();
            let again = layer.picture((world, 1, &[]), palette);
            assert_eq!(first, again);
            assert_eq!(layer.ground_texture(), ground.as_slice());
            assert_eq!(fresh().picture((world, 1, &[]), palette), first, "a fresh layer agrees");
        });
    }

    /// Each person sees their own picture: the units a person owns always show (the person's
    /// own are in sight), so two opposing players' layers hold markers and differ from each
    /// other, while a fresh layer for the same person always agrees with itself.
    #[test]
    fn each_player_sees_their_own_picture() {
        with_waterloo(|world, palette| {
            let (mut one, mut two) = (fresh(), fresh());
            let seen_by_one = one.picture((world, 1, &[]), palette);
            let seen_by_two = two.picture((world, 2, &[]), palette);
            assert!(one.markers() > 0 && two.markers() > 0);
            assert_ne!(seen_by_one, seen_by_two, "opposing players see different things");
            assert_eq!(seen_by_one, fresh().picture((world, 1, &[]), palette));
        });
    }

    /// The markers are for the units on the map the person sees: never more than the world's
    /// units, and a viewer who sees all has a marker for every living unit placed on a tile of
    /// the layer.
    #[test]
    fn markers_never_exceed_the_units() {
        with_waterloo(|world, palette| {
            let mut layer = fresh();
            layer.picture((world, 1, &[]), palette);
            let units = world.units().iter().filter(|u| u.alive && !u.held).count();
            assert!(layer.markers() <= units, "{} markers for {units} units", layer.markers());
        });
    }
}

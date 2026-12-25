//! The units tab's unit list and the units waiting to be placed (`notes/scenario-editor.md`
//! 3.5): `EESEUnit::RefreshUnitList_0058c2f5` lists the classes the editor offers,
//! `EESEUnit::StartPlacement_0058c025` arms the chosen class for the owner chosen, and each
//! click on the map places one (`EESEAPlaceUnit::Execute` 005994ef) where the editor's
//! placement test lets it (`game::placement_test`, `FUN_00638fb3`), turned to the rotation's
//! facing (`RotatePlacementUnits_0058a434`).

use super::Editing;

/// One class of the unit list: its `dbobjects` position, its name, the filter it shows under
/// and the layers that list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) class: u16,
    pub(super) name: String,
    pub(super) filter: u8,
    /// Listed for the world (`class+0x609`, `dbobjects+0x245`) and for the players
    /// (`class+0x60c`, `dbobjects+0x244`).
    pub(super) world: bool,
    pub(super) players: bool,
    /// The tech that makes it (`class+0x4e0`, `dbobjects` `tech_id`): a wall tech (kind 6)
    /// starts the wall builder (`EESEUnit::StartPlacement_0058c025`).
    pub(super) tech: i32,
    /// A gate class (unit class 25, `class+0x4b4`), which starts the gate builder.
    pub(super) gate: bool,
    /// The class's family (`class+0x4c4`, `dbobjects` 0x68) and epoch (`class+0x508`), which the
    /// sort modes 2 and 1 order by; `unit_list` has the record's own epoch, [`apply_techs`]
    /// the tech's.
    pub(super) family: i32,
    pub(super) epoch: i32,
}

/// The sort modes the units tab's radios choose (`EESEUnit::GetSortMode` 0058befb): by name,
/// by epoch and by family.
pub(super) const SORTS: u8 = 3;

/// What arming a line starts (`EESEUnit::StartPlacement_0058c025`): a wall tech's class draws a
/// wall (`+0x13d`, the builder at `+0x1c`), else a gate class goes over wall pieces (`+0x13e`,
/// the builder at `+0x3c`), else units wait to be placed one a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Builder {
    Unit,
    Wall,
    Gate,
}

impl Listed {
    /// The builder this line's class starts, given the ids of the wall techs.
    pub(super) fn builder(&self, wall_techs: &std::collections::BTreeSet<i32>) -> Builder {
        let builder = if wall_techs.contains(&self.tech) {
            Builder::Wall
        } else if self.gate {
            Builder::Gate
        } else {
            Builder::Unit
        };
        assert!(builder != Builder::Gate || self.gate, "a gate class");
        assert!(builder != Builder::Wall || self.tech > 0, "a wall tech");
        builder
    }

    /// The line the list shows (`InsertUnitTypeInList_005899bc`): the name, in sort modes 1 and
    /// 2 after the epoch plus one or the family and `": "` (`DAT_008add48`, `%d: `).
    pub(super) fn line(&self, sort: u8) -> String {
        let line = match sort {
            0 => self.name.clone(),
            1 => format!("{}: {}", self.epoch + 1, self.name),
            _ => format!("{}: {}", self.family, self.name),
        };
        assert!(line.ends_with(&self.name), "the name is shown");
        line
    }
}

/// Gives each class its tech's epoch when `tech_ids` holds the tech (`EEUnitClass::EEUnitClass`
/// 0061c35b: an epoch's id is the epoch, any other tech's is `id / 1000 - 1`), else the record's
/// own, which `unit_list` set.
pub(super) fn apply_techs(list: &mut [Listed], tech_ids: &std::collections::BTreeSet<i32>) {
    for line in list.iter_mut() {
        let epoch = if (0..=13).contains(&line.tech) { line.tech } else { line.tech / 1000 - 1 };
        if (0..14).contains(&epoch) && tech_ids.contains(&line.tech) {
            line.epoch = epoch;
        }
    }
    assert!(list.iter().all(|l| l.epoch >= -1 || l.tech > 0), "a record's epoch");
}

/// The ids of the wall techs (`dbtechtree` kind 6) in `table`, a `dbtechtree.dat`.
pub(super) fn wall_techs(table: &[u8]) -> std::collections::BTreeSet<i32> {
    const WALL_KIND: i32 = 6;
    let mut walls = std::collections::BTreeSet::new();
    let _ = db::variable::frame("dbtechtree.dat", table, &mut |piece| {
        if piece.kind != "tech" {
            return;
        }
        let Some(row) = db::generated::dbtechtree_tech::Row::new(piece.record) else { return };
        if row.tech_id() > 0 && row.kind() == WALL_KIND {
            walls.insert(row.tech_id());
        }
    });
    assert!(walls.len() < 1 << 16, "a bounded table");
    assert!(!walls.contains(&0), "empty slots are skipped");
    walls
}

/// The unit list's filters (`EESEUnit::RefreshUnitList_0058c2f5`'s `DAT_00919e68`, 0 to 5).
pub(super) const FILTERS: u8 = 6;

/// Every class the editor lists (`class+0x5f8`, `dbobjects` `editor_listed`), with its filter:
/// 4 for unit kind 27 or unit class 23; else 1 for unit classes 3, 7, 17, 26 and 28; else 3
/// for a building; else 0 for unit classes 5, 6, 13, 16 and 23 (and 2 for object 0x43); else 2
/// for unit classes 4, 8, 10, 14, 18, 21, 22 and 27; else 5 (the constructor's flags at
/// `class+0x5d4`). Sorted by name as the list inserts them (sort mode 0, a byte compare), equal
/// names in table order.
pub(super) fn unit_list(table: &[u8], name: &dyn Fn(u32) -> String) -> Vec<Listed> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut listed = Vec::new();
    for position in 0..table.count().min(1 << 16) {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        if !row.editor_listed() || row.object_id() == -1 {
            continue;
        }
        let class = u16::try_from(position).expect("bounded above");
        let unit_class = row.unit_class();
        let filter = if row.unit_kind() == 0x1b || unit_class == 0x17 {
            4
        } else if [3, 7, 0x11, 0x1a, 0x1c].contains(&unit_class) {
            1
        } else if building_class(unit_class) {
            3
        } else if [5, 6, 0xd, 0x10, 0x17].contains(&unit_class)
            || (unit_class == 2 && class == 0x43)
        {
            0
        } else if [4, 0x16, 8, 10, 0xe, 0x12, 0x15, 0x1b].contains(&unit_class) {
            2
        } else {
            5
        };
        listed.push(Listed {
            class,
            name: name(position),
            filter,
            world: row.editor_world_placeable(),
            players: row.editor_player_placeable(),
            tech: row.tech_id(),
            gate: unit_class == game::behavior::gates::GATE_CLASS,
            family: row.family(),
            epoch: row.epoch(),
        });
    }
    listed.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    assert!(listed.iter().all(|l| l.filter < FILTERS), "a filter of six");
    assert!(listed.windows(2).all(|w| w[0].name <= w[1].name), "sorted by name");
    listed
}

/// Whether units of `unit_class` are buildings (class slot 21, `game::units::is_building`).
pub(crate) fn building_class(unit_class: i32) -> bool {
    let class = game::classes::Class { unit_class, ..game::classes::Class::default() };
    let building = game::units::is_building(&class);
    assert!(!building || unit_class >= 2, "resources and ambients are not buildings");
    building
}

/// The classes the list shows for `owner` (the world's layer for 0, the players' else) under
/// `filter`.
/// Sorted by the mode's comparator (`SetSortMode` 00589b13): mode 1 puts the lower epoch
/// (`class+0x508`, signed) first, mode 2 the lower family (`class+0x4c4`, unsigned), and a tie,
/// as the default comparator does, by name; the list inserts each class before the first line
/// it sorts before, so the classes tied in both stay in table order.
pub(super) fn shown(list: &[Listed], owner: u8, filter: u8, sort: u8) -> Vec<&Listed> {
    let layer = |l: &&Listed| if owner == 0 { l.world } else { l.players };
    let mut shown: Vec<&Listed> =
        list.iter().filter(layer).filter(|l| l.filter == filter).collect();
    match sort {
        1 => shown.sort_by_key(|l| l.epoch),
        2 => shown.sort_by_key(|l| u32::from_ne_bytes(l.family.to_ne_bytes())),
        _ => {}
    }
    assert!(shown.len() <= list.len(), "a part of the list");
    assert!(filter < FILTERS && sort < SORTS, "a filter of six, a sort of three");
    shown
}

/// The lines of the unit list box in view: `rows` of the `count` lines, starting one before the
/// line `chosen` (so the line before it shows) and held to the list's end. A list box keeps
/// its chosen line in view; the port's box shows a window of it **[port]**.
pub(super) fn window(count: usize, chosen: usize, rows: usize) -> std::ops::Range<usize> {
    assert!(rows > 0, "a box of at least one row");
    let first = chosen.saturating_sub(1).min(count.saturating_sub(rows));
    let range = first..(first + rows).min(count);
    assert!(range.len() <= rows, "no more than the box holds");
    assert!(count == 0 || chosen >= count || range.contains(&chosen), "the chosen line is in view");
    range
}

/// Where `PlacePendingUnits_0059972a` records a waiting unit: the tile the file keeps, the
/// point it stands at, and the carrier it boards, if any.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Site {
    pub(super) tile: (i32, i32),
    pub(super) point: (f32, f32),
    pub(super) carrier: Option<u32>,
}

/// The class flags `CanBeCarriedBy_0061e3e7` reads beyond the four fits: carried by a unit of
/// unit kind 15 (`class+0x611`, `dbobjects` 0x380) and by the Airport (`class+0x610`, 0x37f),
/// the bytes the class's constructor copies (0061cbf6, 0061cc02).
fn carried_by_kind_and_airport(table: &[u8], class: u16) -> (bool, bool) {
    let table = db::Table::parse(table, db::generated::dbobjects::RECORD_BYTES).ok();
    let record = table.as_ref().and_then(|t| t.record(u32::from(class)));
    let row = record.and_then(db::generated::dbobjects::Row::new);
    let flags = row.map_or((false, false), |r| (r.carried_by_carrier(), r.carried_by_airport()));
    assert!(record.is_none() || row.is_some(), "a whole record");
    assert!(usize::from(class) < 1 << 16, "a position");
    flags
}

/// The Airport's object, which carries airplanes (`CanBeCarriedBy_0061e3e7`'s last test).
const AIRPORT: u16 = 0x42;
/// The unit kind of carriers (`class+0x4cc` 15).
const CARRIER_KIND: i32 = 15;

/// `PlacePendingUnits_0059972a`'s carrier: `under`, the unit under the mouse, when it is a
/// complex unit of `owner`'s whose class carries (`class+0x54c` above 0), has room for the
/// class (`+0x2a4` at least `class+0x558`) and may carry it (`CanBeCarriedBy_0061e3e7`).
fn carrier_under(
    world: &game::world::World<'_>,
    table: &[u8],
    (owner, class): (u8, u16),
    under: Option<u32>,
) -> Option<u32> {
    let carrier = world.unit(under?)?;
    let host = world.kind(carrier.owner, carrier.class);
    if carrier.owner != owner || !game::units::is_complex(host, carrier.class) {
        return None;
    }
    let passenger = world.kind(owner, class);
    let room = host.transport_capacity.saturating_sub(world.aboard(carrier.id).1);
    let fits = game::transport::KINDS
        .iter()
        .position(|k| *k == host.unit_class)
        .is_some_and(|kind| passenger.fits[kind]);
    let (by_kind, by_airport) = carried_by_kind_and_airport(table, class);
    let may = fits
        || (by_kind && host.unit_kind == CARRIER_KIND)
        || (by_airport && carrier.class == AIRPORT);
    let boards = host.transport_capacity > 0 && room >= passenger.population && may;
    assert!(!boards || carrier.owner == owner, "the owner's carrier");
    assert!(room <= host.transport_capacity, "room within the capacity");
    boards.then_some(carrier.id)
}

/// The site the original records for a waiting unit of `class` by `owner` under the mouse at
/// `tile` (`PlacePendingUnits_0059972a`, after the ghost's test `UpdatePlacementGhostValidity_
/// 005f4189` and `FUN_005f4dda`): a class of tile size below 2 that is not a building stands at
/// the tile's centre and is tested there; any other has its footprint's low corner at the tile
/// less `size / 2` and every footprint tile tested, standing at the footprint's centre, a dock
/// with its shore too (`game::ghost_sites`). Aboard a
/// carrier the editor's test skips the ground (`FUN_00638fb3`'s second step) and only the tile
/// and its four neighbours must be on the map. `None` when the ghost is not placeable.
pub(super) fn site(
    world: &game::world::World<'_>,
    table: &[u8],
    (owner, class): (u8, u16),
    ((x, y), under): ((i32, i32), Option<u32>),
) -> Option<Site> {
    let Footprint { corner, size, large, point } = footprint(world, (owner, class), (x, y));
    if let Some(carrier) = carrier_under(world, table, (owner, class), under) {
        let on = |(a, b): (i32, i32)| {
            u32::try_from(a)
                .ok()
                .zip(u32::try_from(b).ok())
                .and_then(|(a, b)| world.map().tile(a, b))
        };
        let around = [(x, y), (x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
        let placeable = around.iter().all(|t| on(*t).is_some());
        let off = scenario::players::OFF_MAP;
        return placeable.then_some(Site { tile: (off, off), point, carrier: Some(carrier) });
    }
    let footprint = if large { size } else { 1 };
    for tx in corner.0..corner.0 + footprint {
        for ty in corner.1..corner.1 + footprint {
            if !world.editor_can_place(owner, class, (tx, ty), point) {
                return None;
            }
        }
    }
    if !world.shore_ghost_fits(class, (x, y)) {
        return None;
    }
    assert!(footprint <= 16, "a bounded footprint");
    assert!(!large || point.0 >= corner.0 as f32, "the centre past the corner");
    Some(Site { tile: corner, point, carrier: None })
}

/// Where a class stands with the mouse on tile `(x, y)` and what it covers
/// (`UpdatePlacementGhostValidity_005f4189`'s footprint): a class of tile size 2 and more, or a
/// building, has its low corner `size / 2` below the tile and stands at its footprint's centre;
/// any other stands at the tile's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Footprint {
    corner: (i32, i32),
    size: i32,
    large: bool,
    point: (f32, f32),
}

fn footprint(
    world: &game::world::World<'_>,
    (owner, class): (u8, u16),
    (x, y): (i32, i32),
) -> Footprint {
    let kind = world.kind(owner, class);
    let size = i32::try_from(kind.tile_size.clamp(1, 16)).expect("small");
    let large = size >= 2 || game::units::is_building(kind);
    let half = if large { size / 2 } else { 0 };
    let corner = (x - half, y - half);
    #[allow(clippy::cast_precision_loss, reason = "small maps")]
    let point = if large {
        let middle = size as f32 * 0.5;
        (corner.0 as f32 + middle, corner.1 as f32 + middle)
    } else {
        (x as f32 + 0.5, y as f32 + 0.5)
    };
    assert!((1..=16).contains(&size), "a bounded footprint");
    Footprint { corner, size, large, point }
}

/// The placement ghost the units tab shows under the mouse while a class is armed
/// (`EEGhostUnit` made by `ShowPlacementGhost_005f4608`, moved by `FUN_005f4dda`): the
/// footprint's low corner, its side and whether every tile of it takes the class
/// (`UpdatePlacementGhostValidity_005f4189`, which the editor tests with `FUN_00638fb3`)
/// **[port: drawn as the footprint's outline, green or red, and with the class's model, at the
/// footprint's centre and translucent (`GHOST_OPACITY`), in the owner's colours: the original's
/// ghost is a unit object (`EEGhostUnit`, 0x334 bytes) drawn as one; its tint is not read]**.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ghost {
    pub(super) corner: (i32, i32),
    pub(super) side: i32,
    pub(super) clear: bool,
    /// The class's model standing at the footprint's centre, when the class has one loaded.
    pub(super) model: Option<crate::scene::Placed>,
}

/// How opaque the ghost's model is drawn **[likely: not read]**.
pub(super) const GHOST_OPACITY: f32 = 0.5;

/// Where the model of a ghost with its footprint at `corner` and `side` stands: the footprint's
/// centre.
pub(super) fn ghost_centre(corner: (i32, i32), side: i32) -> (f32, f32) {
    assert!((1..=16).contains(&side), "a bounded footprint");
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let centre = (corner.0 as f32 + side as f32 / 2.0, corner.1 as f32 + side as f32 / 2.0);
    assert!(centre.0 >= 0.5 || corner.0 < 0, "inside the map");
    centre
}

/// Draws the rectangle of tiles `[x0, x1) × [y0, y1)` on the ground as four lines in
/// `colour`; the pixels drawn.
pub(super) fn draw_outline(
    map: &rts_engine::map::Map<'_>,
    camera: &view::scene::Camera,
    ((x0, y0), (x1, y1)): ((i32, i32), (i32, i32)),
    (colour, size, pixels): (u32, (u32, u32), &mut [u32]),
) -> u32 {
    assert!(x0 < x1 && y0 < y1, "a rectangle with tiles");
    #[allow(clippy::cast_precision_loss, reason = "small maps")]
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| (x as f32, y as f32));
    let projector = camera.projector(size.0, size.1);
    let on_screen =
        corners.map(|(x, y)| projector.project([x, y, map.height_at(x, y).unwrap_or(0.0)]));
    let mut canvas = view::interface::Canvas::new(pixels);
    let mut drawn = 0;
    for k in 0..corners.len() {
        if let (Some(from), Some(to)) = (on_screen[k], on_screen[(k + 1) % corners.len()]) {
            drawn += crate::select::line(&mut canvas, size, (from, to), colour);
        }
    }
    assert!(drawn <= 4 * 4097, "four lines at most");
    drawn
}

/// The pose `EESEAPlaceUnit::Execute` gives the unit it makes: `SetOrientationYPR(yaw, pitch,
/// 0)` on the waiting unit's transformation, the pitch the ground's climb along the facing
/// (`TerrainTiltAngleAlongY_0051216a`) for a class with `class+0x5f3`, else 0 **[likely: the
/// level turn is written as the facing's exact cosine and sine, as the rotation does]**.
/// Aboard a carrier the unit stands at −10000 (`_DAT_0082c730`).
fn pose(
    world: &game::world::World<'_>,
    complex: &mut scenario::fresh::FreshComplex,
    (class, owner): (u16, u8),
    (site, facing): (Site, u32),
) {
    let yaw = scenario::facing::ANGLES[facing as usize % 8];
    let at = [site.point.0, site.point.1, complex.transform[11]];
    if world.kind(owner, class).tilts.0 {
        let pitch = world.ground_climb(site.point, yaw);
        let rows = game::models::oriented(yaw, pitch, 0.0, at);
        complex.transform[..12].copy_from_slice(&rows);
    }
    if let Some(carrier) = site.carrier {
        let off = f32::from(i16::try_from(scenario::players::OFF_MAP).expect("small"));
        (complex.transform[3], complex.transform[7]) = (off, off);
        complex.holder = carrier;
    }
    assert!(complex.transform.iter().all(|v| v.is_finite()), "a finite pose");
    assert!(facing < 8, "one of eight facings");
}

impl Editing {
    /// The ghost of a unit of `class` by `owner` with the mouse on `tile`: its footprint, and
    /// whether it may be placed there ([`site`]): every tile of it passes the editor's placement
    /// test, or `under`, the unit under the mouse, is a carrier it may board. `None` for a class
    /// the rules lack.
    pub(super) fn ghost(
        &mut self,
        (owner, class): (u8, u16),
        (tile, under): ((u32, u32), Option<u32>),
    ) -> Option<Ghost> {
        let (Ok(x), Ok(y)) = (i32::try_from(tile.0), i32::try_from(tile.1)) else { return None };
        let table = std::mem::take(&mut self.live.table);
        let ghost = self
            .with_world(|world| {
                if !world.class(class).is_some_and(|c| c.present) {
                    return None;
                }
                let Footprint { corner, size, large, .. } =
                    footprint(world, (owner, class), (x, y));
                let side = if large { size } else { 1 };
                let clear = site(world, &table, (owner, class), ((x, y), under)).is_some();
                Some(Ghost { corner, side, clear, model: None })
            })
            .ok()
            .flatten();
        self.live.table = table;
        let ghost =
            ghost.map(|ghost| Ghost { model: self.ghost_model((owner, class), &ghost), ..ghost });
        assert!(ghost.is_none_or(|g| (1..=16).contains(&g.side)), "a bounded footprint");
        ghost
    }

    /// The class's model for `ghost`: standing at the footprint's centre, translucent.
    fn ghost_model(
        &self,
        (owner, class): (u8, u16),
        ghost: &Ghost,
    ) -> Option<crate::scene::Placed> {
        let table =
            db::Table::parse(&self.live.table, db::generated::dbobjects::RECORD_BYTES).ok()?;
        let centre = ghost_centre(ghost.corner, ghost.side);
        assert!(ghost.side >= 1, "a footprint of a tile at least");
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a place");
        let mut model =
            crate::scene::placed_new((&table, &self.live.by_class), (class, owner), centre)?;
        model.opacity = GHOST_OPACITY;
        Some(model)
    }

    /// A click placing class `class` for `owner` at `tile` (`PlacePendingUnits_0059972a`): the
    /// units waiting are the class's ghost and those `ShowPlacementGhost_005f4608` made after it
    /// (`game::placed_with`): an Airport's three runway pieces, a granary's eight farms. They are
    /// walked in that order (the list at `DAT_00918cc0`), each placeable one placed
    /// ([`Editing::place_waiting`]); an unplaceable granary with others waiting (`FUN_004dd727`,
    /// the same list's count) places none of them, and the Airport ends the walk once placed,
    /// its pieces not placed. A runway piece that may not stand clears the Airport's flag
    /// (`UpdatePlacementGhosts_005f4dda`), so then nothing is placed. The first unit placed and
    /// its carrier, or `None` when nothing was.
    pub(super) fn place_pending(
        &mut self,
        (owner, class): (u8, u16),
        (tile, under): ((u32, u32), Option<u32>),
        facing: u32,
    ) -> Option<(u32, Option<u32>)> {
        let at = (u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?);
        let table = std::mem::take(&mut self.live.table);
        let besides = self.with_world(|world| {
            let (beside, _) = world.placed_with(class, at);
            let beside = beside?;
            let tiles = &beside.tiles[..beside.count as usize];
            let clear = tiles
                .iter()
                .map(|t| site(world, &table, (owner, beside.class), (*t, None)).is_some());
            Some((beside.class, beside.needed, tiles.to_vec(), clear.collect::<Vec<bool>>()))
        });
        self.live.table = table;
        let besides = besides.ok().flatten();
        if let Some((_, true, _, clear)) = &besides {
            if clear.iter().any(|c| !c) {
                return None;
            }
        }
        let first = self.place_waiting((owner, class), (tile, under), facing);
        let Some((piece, _, tiles, clear)) = besides.filter(|b| !b.1) else { return first };
        // An unplaceable granary with its farms waiting places none of them.
        first?;
        for (farm, clear) in tiles.iter().zip(&clear) {
            let farm = (u32::try_from(farm.0), u32::try_from(farm.1));
            if let (true, (Ok(x), Ok(y))) = (*clear, farm) {
                let _ = self.place_waiting((owner, piece), ((x, y), None), facing);
            }
        }
        assert!(tiles.len() <= game::placed_with::GHOSTS_MAX, "a bounded list");
        assert!(first.is_some(), "the granary first");
        first
    }

    /// `EESEAPlaceUnit::Execute` for one waiting unit of `class` by `owner` under the mouse at
    /// `tile`, turned to `facing`, with `under` the unit under the mouse: the site
    /// `PlacePendingUnits_0059972a` records ([`site`]), then the unit made by its class
    /// (`World::spawn_made`) and written as the class makes it (`scenario::fresh`), posed
    /// ([`pose`]) and, aboard a carrier, loaded into it
    /// (`EEComplexUnit::LoadOccupant_005e8715`, `scenario::board`). Its id and its carrier, or
    /// `None` when the ghost is not placeable.
    pub(super) fn place_waiting(
        &mut self,
        (owner, class): (u8, u16),
        (tile, under): ((u32, u32), Option<u32>),
        facing: u32,
    ) -> Option<(u32, Option<u32>)> {
        let (Ok(x), Ok(y)) = (i32::try_from(tile.0), i32::try_from(tile.1)) else { return None };
        let table = std::mem::take(&mut self.live.table);
        let made = self.with_world(|world| {
            let present = world.class(class).is_some_and(|c| c.present);
            if !present {
                return None;
            }
            let site = site(world, &table, (owner, class), ((x, y), under))?;
            let id = world.spawn_made(owner, class, site.point).ok()?;
            // Finished at once (`SetConstructionFinished(1, 0, 1)`): a building moves the units
            // on its footprint off it (`game::eviction`).
            world.gain_finished(id);
            let mut fresh = super::live::fresh_of(world, &table, (id, facing))?;
            if let Some(complex) = fresh.complex.as_mut() {
                pose(world, complex, (class, owner), (site, facing));
            }
            let population = world.kind(owner, class).population;
            Some((fresh, site, population))
        });
        self.live.table = table;
        let (fresh, site, population) = made.ok().flatten()?;
        let id = match site.carrier {
            // The world it was made in levelled its own ground; the map saved is levelled here.
            None => {
                let id = self.place_new(owner, &fresh, site.tile)?;
                let _ = self.level_ground(class, site.tile);
                id
            }
            Some(carrier) => self.place_aboard(owner, &fresh, (carrier, population))?,
        };
        assert!(id >> 24 == u32::from(owner), "the owner's unit");
        assert!(facing < 8, "one of eight facings");
        Some((id, site.carrier))
    }

    /// Writes `fresh`, made aboard `carrier`, into the players chunk off the map and loads it
    /// into the carrier (`scenario::board`); not drawn. Its id.
    fn place_aboard(
        &mut self,
        owner: u8,
        fresh: &scenario::fresh::Fresh,
        (carrier, population): (u32, u32),
    ) -> Option<u32> {
        let off = scenario::players::OFF_MAP;
        let mut out = vec![0u8; self.players.len() + 4096];
        let added = scenario::fresh::add_new_unit(
            &self.players,
            (u32::from(owner), fresh),
            (off, off),
            &mut out,
        )
        .ok()??;
        out.truncate(added.length as usize);
        let mut boarded = vec![0u8; out.len() + 4];
        let length =
            scenario::board::board(&out, (carrier, added.unit_id), population, &mut boarded)
                .ok()??;
        boarded.truncate(length as usize);
        self.players = boarded;
        assert!(added.unit_id >> 24 == u32::from(owner), "the owner's unit");
        assert!(self.players.len() == out.len() + 4, "the carrier's list grew");
        Some(added.unit_id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{saved_chunks, waterloo};
    use super::{Listed, shown, window};

    /// With the user's data, a Granary placed on Waterloo's bare ground brings its farms
    /// (`ShowPlacementGhost_005f4608`, `PlacePendingUnits_0059972a`): the granary and up to eight
    /// Farms round it, in one step of the history; where the granary may not stand nothing is
    /// placed.
    #[test]
    fn a_granary_is_placed_with_its_farms() {
        use game::units::{FARM, GRANARIES};
        let Some((mut editing, copy)) = waterloo("granary") else { return };
        std::fs::remove_file(&copy).unwrap();
        let farms = |e: &mut super::Editing| {
            e.with_world(|w| w.units().iter().filter(|u| u.alive && u.class == FARM).count())
                .unwrap()
        };
        let (before, count) = (farms(&mut editing), editing.ids.len());
        let side = editing.world.map().unwrap().side();
        let spots = (20..side - 20)
            .step_by(3)
            .flat_map(|y| (20..side - 20).step_by(3).map(move |x| (x, y)));
        let mut placed = None;
        for spot in spots {
            editing.checkpoint();
            placed = editing.place_pending((1, GRANARIES[0]), (spot, None), 0);
            if placed.is_some() && farms(&mut editing) > before {
                break;
            }
            let _ = editing.step_back();
        }
        let (granary, _) = placed.expect("bare ground for a granary and its farms");
        let added = farms(&mut editing) - before;
        assert!((1..=8).contains(&added), "its farms: {added}");
        assert_eq!(editing.ids.len(), count + 1 + added, "the granary and its farms");
        assert!(editing.drawn(granary).is_some(), "the granary drawn");
        assert!(editing.step_back(), "one step");
        assert_eq!(editing.ids.len(), count, "all of them gone with it");
    }

    /// The unit list box shows a window of its lines that keeps the chosen one in view and
    /// stays inside the list.
    #[test]
    fn the_unit_list_window_keeps_the_chosen_line_in_view() {
        assert_eq!(window(0, 0, 4), 0..0, "an empty list shows nothing");
        assert_eq!(window(3, 2, 4), 0..3, "a short list shows all");
        assert_eq!(window(10, 0, 4), 0..4, "the first line at the top");
        assert_eq!(window(10, 5, 4), 4..8, "one line above the chosen");
        assert_eq!(window(10, 9, 4), 6..10, "held to the end");
        for chosen in 0..10 {
            assert!(window(10, chosen, 4).contains(&chosen), "line {chosen} in view");
        }
    }

    fn line(name: &str, epoch: i32, family: i32) -> Listed {
        Listed {
            class: 0,
            name: name.to_owned(),
            filter: 0,
            world: true,
            players: true,
            tech: 0,
            gate: false,
            family,
            epoch,
        }
    }

    /// The sort modes order as `SetSortMode`'s comparators do: mode 1 by epoch (signed) with a
    /// tie by name, mode 2 by family (unsigned, so -1 sorts last) with a tie by name, and the
    /// list shows `epoch + 1: ` or `family: ` before the name in those modes only.
    #[test]
    fn the_sort_modes_order_by_epoch_and_by_family() {
        let list = [line("Axe", 3, 2), line("Bow", 1, 9), line("Cart", 3, 1), line("Dart", 0, -1)];
        let names = |sort| -> Vec<&str> {
            shown(&list, 1, 0, sort).iter().map(|l| l.name.as_str()).collect()
        };
        assert_eq!(names(0), ["Axe", "Bow", "Cart", "Dart"], "by name as listed");
        assert_eq!(names(1), ["Dart", "Bow", "Axe", "Cart"], "by epoch, ties in name order");
        assert_eq!(names(2), ["Cart", "Axe", "Bow", "Dart"], "by family, -1 last");
        assert_eq!(list[1].line(0), "Bow");
        assert_eq!(list[1].line(1), "2: Bow");
        assert_eq!(list[1].line(2), "9: Bow");
    }

    /// The players' classes Waterloo has no unit of, from the unit list.
    fn new_classes(editing: &super::Editing) -> Vec<u16> {
        let root = super::super::tests::root();
        let table = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        let list = super::unit_list(&table, &|c| format!("{c}"));
        let mut present = std::collections::BTreeSet::new();
        scenario::players::read(&editing.players, &mut |_| {}, &mut |u| {
            present.insert(u.class_id);
        })
        .unwrap();
        list.iter()
            .filter(|l| l.players && !present.contains(&u32::from(l.class)))
            .map(|l| l.class)
            .collect()
    }

    /// With the user's data, a class Waterloo has no unit of is placed for player 1 through the
    /// game's world (the editor's placement test, then the class factory) on the first tile of
    /// a sweep the test lets it: the saved players chunk holds it with a fresh entry (561 or 574
    /// bytes for a complex unit, 37 for a simple one) whose tile is that tile, and the world
    /// built from the saved chunks has it.
    #[test]
    fn a_class_the_scenario_lacks_is_placed_and_saved() {
        let Some((mut editing, copy)) = waterloo("place") else { return };
        let classes = new_classes(&editing);
        assert!(!classes.is_empty(), "the unit list offers classes Waterloo lacks");
        let side = editing.world.map().unwrap().side();
        let mut placed = None;
        'search: for class in classes.iter().take(40) {
            for y in (side / 4..side * 3 / 4).step_by(5) {
                for x in (side / 4..side * 3 / 4).step_by(5) {
                    if let Some((id, _)) = editing.place_waiting((1, *class), ((x, y), None), 1) {
                        placed = Some((id, *class, (x, y)));
                        break 'search;
                    }
                }
            }
        }
        let (id, class, tile) = placed.expect("some class placed somewhere");
        assert_eq!(id >> 24, 1, "player 1's unit");
        let in_world = editing.with_world(|w| w.unit(id).map(|u| u.class)).unwrap();
        assert_eq!(in_world, Some(class), "the world built from the chunks has it");
        let (_, players, _) = saved_chunks(&editing, &copy);
        let mut found = None;
        scenario::players::read(&players, &mut |_| {}, &mut |u| {
            if u.unit_id == id {
                found = Some(u);
            }
        })
        .unwrap();
        let unit = found.expect("saved");
        assert_eq!(u32::from(class), unit.class_id);
        let (tx, ty) = (i32::try_from(tile.0).unwrap(), i32::try_from(tile.1).unwrap());
        let half = editing.with_world(|w| half_footprint(w, class)).unwrap();
        assert_eq!((unit.tile_x, unit.tile_y), (tx - half, ty - half), "on the tile placed");
        let length = unit.record.1 - unit.record.0;
        if unit.complex {
            assert!(length >= 561 && (length - 548) % 13 <= 4 * 4, "a fresh entry: {length}");
            assert_eq!(unit.goal_count, 0, "no goals");
        } else {
            assert_eq!(length, 37, "a simple entry");
        }
    }

    /// Half the footprint `PlacePendingUnits_0059972a` takes off the tile for `class`: `size / 2`
    /// for a building or a class of tile size 2 and more, else 0.
    fn half_footprint(world: &game::world::World<'_>, class: u16) -> i32 {
        let kind = world.kind(1, class);
        let size = i32::try_from(kind.tile_size.clamp(1, 16)).unwrap();
        if size >= 2 || game::units::is_building(kind) { size / 2 } else { 0 }
    }

    /// A class placed, the tile under the mouse, and the id and carrier placed.
    type Placement = (u16, (u32, u32), (u32, Option<u32>));

    /// Places the first class of `classes` that some tile of a sweep over Waterloo's middle
    /// takes, with `under` the unit under the mouse; the class, the tile and what was placed.
    fn place_somewhere(
        editing: &mut super::Editing,
        classes: &[u16],
        under: Option<u32>,
    ) -> Option<Placement> {
        let side = editing.world.map().unwrap().side();
        for class in classes {
            for y in (side / 4..side * 3 / 4).step_by(3) {
                for x in (side / 4..side * 3 / 4).step_by(3) {
                    if let Some(placed) = editing.place_waiting((1, *class), ((x, y), under), 1) {
                        return Some((*class, (x, y), placed));
                    }
                }
            }
        }
        None
    }

    /// With the user's data, a building of tile size 2 or more placed on Waterloo stands on its
    /// footprint as the original's ghost shows it (`FUN_005f4dda`, `UpdatePlacementGhostValidity_
    /// 005f4189`, `PlacePendingUnits_0059972a`): the saved tile is the footprint's low corner,
    /// the tile less `size / 2`, and the transformation's translation the footprint's centre,
    /// the corner plus `size / 2` (as the campaigns' buildings stand: 2979 of 2998 checked).
    #[test]
    fn a_large_building_centres_on_its_footprint() {
        let Some((mut editing, copy)) = waterloo("footprint") else { return };
        let all = new_classes(&editing);
        let classes: Vec<u16> = editing
            .with_world(|w| {
                let large = |c: &&u16| {
                    let k = w.kind(1, **c);
                    k.tile_size >= 2 && game::units::is_building(k)
                };
                all.iter().filter(large).copied().collect()
            })
            .unwrap();
        let (class, tile, (id, carrier)) =
            place_somewhere(&mut editing, &classes, None).expect("a building placed");
        assert_eq!(carrier, None, "on the ground");
        let size = editing.with_world(|w| w.kind(1, class).tile_size).unwrap();
        let (_, players, _) = saved_chunks(&editing, &copy);
        let mut found = None;
        scenario::players::read(&players, &mut |_| {}, &mut |u| {
            if u.unit_id == id {
                found = Some(u);
            }
        })
        .unwrap();
        let unit = found.expect("saved");
        let half = i32::try_from(size / 2).unwrap();
        let corner = (i32::try_from(tile.0).unwrap() - half, i32::try_from(tile.1).unwrap() - half);
        assert_eq!((unit.tile_x, unit.tile_y), corner, "the footprint's corner");
        let transform = unit.transform.expect("a building is complex");
        #[allow(clippy::cast_precision_loss, reason = "small numbers")]
        let centre = (corner.0 as f32 + size as f32 * 0.5, corner.1 as f32 + size as f32 * 0.5);
        assert_eq!((transform[3], transform[7]), centre, "at the footprint's centre");
    }

    /// With the user's data, a passenger placed with the mouse on a carrier of its owner's that
    /// may carry it goes aboard (`PlacePendingUnits_0059972a`, `EESEAPlaceUnit::Execute`,
    /// `LoadOccupant_005e8715`): its entry is off the map and names the carrier as holder, the
    /// carrier's occupant list holds it, and the world built from the saved chunks holds it off
    /// the map. The empty carrier already shows the cargo list when chosen. A unit placed with
    /// the mouse on a unit that carries nothing stays on the ground.
    #[test]
    fn a_unit_placed_on_a_carrier_goes_aboard() {
        let Some((mut editing, copy)) = waterloo("aboard") else { return };
        let classes = new_classes(&editing);
        let kinds = editing
            .with_world(|w| classes.iter().map(|c| (*c, *w.kind(1, *c))).collect::<Vec<_>>())
            .unwrap();
        let carriers: Vec<u16> = kinds
            .iter()
            .filter(|(_, k)| {
                k.transport_capacity > 0 && game::transport::KINDS.contains(&k.unit_class)
            })
            .map(|(c, _)| *c)
            .collect();
        let (_, tile, (carrier, _)) =
            place_somewhere(&mut editing, &carriers, None).expect("a carrier placed");
        assert!(editing.carries(carrier), "room enough shows the cargo list (0058e1e7)");
        let host = editing.with_world(|w| *w.kind(1, w.unit(carrier).unwrap().class)).unwrap();
        let kind = game::transport::KINDS.iter().position(|k| *k == host.unit_class).unwrap();
        let riders: Vec<u16> = kinds
            .iter()
            .filter(|(_, k)| k.fits[kind] && k.population <= host.transport_capacity)
            .map(|(c, _)| *c)
            .collect();
        let rider = riders.iter().find_map(|class| {
            let ghost =
                |e: &mut super::Editing, under| e.ghost((1, *class), (tile, under)).unwrap();
            let clear = ghost(&mut editing, Some(carrier)).clear;
            assert!(clear, "its ghost is clear over the carrier");
            assert!(!ghost(&mut editing, None).clear, "but not on the carrier's tile");
            editing.place_waiting((1, *class), (tile, Some(carrier)), 1).map(|p| (*class, p))
        });
        let (_, (id, aboard)) = rider.expect("a passenger boards");
        assert_eq!(aboard, Some(carrier), "aboard the carrier under the mouse");
        // The port's world holds a scenario's carried units off the map (`World::spawn_held`).
        let in_world = editing.with_world(|w| w.unit(id).is_some_and(|u| u.held)).unwrap();
        assert!(in_world, "the world built from the chunks holds it off the map");
        let (_, players, _) = saved_chunks(&editing, &copy);
        let mut seen = Vec::new();
        scenario::players::read(&players, &mut |_| {}, &mut |u| seen.push(u)).unwrap();
        let passenger = seen.iter().find(|u| u.unit_id == id).expect("saved");
        let off = scenario::players::OFF_MAP;
        assert_eq!((passenger.tile_x, passenger.tile_y), (off, off), "off the map");
        assert_eq!(passenger.links.holder, carrier, "held by the carrier");
        let host = seen.iter().find(|u| u.unit_id == carrier).expect("the carrier saved");
        assert_eq!(host.links.occupant_count, 1, "the carrier lists one occupant");
    }
}

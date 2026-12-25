//! What each player remembers of units it saw and lost to the fog: the original's
//! doppelgangers (`EEDoppelganger`, `EEComplexDoppelganger`, `notes/world.md` 4.4).
//!
//! When a player stops seeing a tile (`EEPlayer::UnseeTile` 00555ef7, its counter below 2),
//! `CreateDoppelgangersOnUnseenTile_0040e41e` gives the player a doppelganger of each unit on
//! the tile it would keep: an ambient or a resource, a unit of family 0x12, or a building with
//! hit points (a site not yet begun only for its owner), never objects 0xdf and 0x104 or a
//! scenario flare (dbunitset 138, class `+0x626`), once a unit and player, and only when the
//! whole footprint of its chain is out of the player's sight and the chain's head is not a
//! wonder (`IsUnitFootprintUnseenByPlayer_0040e5f4`). It is laid on every tile of the unit's
//! footprint, an airport's runway squares too (`ForEachTileUnderUnitAddDoppelganger_0040e2ab`).
//! Whenever the player sees one of those tiles (`EEPlayer::SeeTile` 00559153, `AddOwnSight`
//! 00559241) its doppelgangers there go (`RemovePlayerDoppelgangersOnTile_0040e85e`), and a
//! dying unit takes its owner's on its tile with it (`EEUnit::Kill` 00616c31). A foundation laid
//! where its owner does not see it is remembered by the owner at once
//! (`CreateDoppelgangerForUnit_0040e70f`).
//!
//! A complex doppelganger (a unit with a complex part, or a footprint of two tiles or more)
//! keeps what the unit looked like (`EEComplexDoppelganger::Attach` 004065dc): its graphic (a
//! site's foundation graphic while it waits, `FUN_0062c5c3`), hit points or a resource's amount,
//! animation and frame, scale, place and turn, and whether it was waiting. A plain one only holds
//! the unit, which the view draws as it is.
//!
//! The port **[port]** keeps the memory beside the world, not in its tiles, and brings it up to
//! date once a tick ([`Memory::update`], where the original does it in `SeeTile_00559153` and
//! `UnseeTile_00555ef7` themselves) from the counters' state before and after: a footprint
//! that left a player's sight in the tick is a fall, one any of whose tiles is in sight again a
//! sight. A tile that falls and rises within one tick leaves nothing, as in the original; one
//! that rises and falls keeps the older snapshot. Nothing here is hashed or read by the
//! simulation: the original reads doppelgangers only to draw, to select and for a rally click
//! in the fog, which the port answers from masks of its own (`crate::fog_images`), and the tile
//! checksum that adds their units' ids is outside the lockstep's flags (`notes/world.md` 4.4). Restoring the
//! original's saved doppelgangers and the port's own saves of the memory are
//! `crate::remembered_saves`'s.

use crate::behavior::airports::runway_layout;
use crate::runway_ground::AIRPORT;
use crate::sight::waiting_to_begin;
use crate::units::{Unit, is_building, is_complex};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The objects never remembered (`0040e41e`: class `+0x4b8` 0xdf and 0x104).
const NEVER: [u16; 2] = [0xdf, 0x104];
/// The family whose units are remembered whatever their kind (`0040e41e`: class `+0x4c4`).
const KEPT_FAMILY: i32 = 0x12;
/// The unit kinds always remembered (`class+0x4b4`): ambients and resources.
const AMBIENT: i32 = 0;
const RESOURCE: i32 = 1;
/// The bit `EEComplexDoppelganger::Attach` sets on `+0x5c`: on a resource's amount, and on the
/// hit points of a unit that is not a site being built (no complex part, or its
/// construction-finished byte `+0x340` set). The view reads it clear as a remembered foundation
/// (`FUN_005035ad`, slot 8 at 00406a7d), which rises with those hit points.
pub const AMOUNT_BIT: u32 = 0x8000_0000;
/// The objects whose graphic a waiting site of a footprint of 1, 2, or 3 and 4 tiles shows
/// (`FUN_0062c5c3`): 0x136, 0x132, 0x133.
const SITE_OBJECTS: [u16; 3] = [0x136, 0x132, 0x133];
/// The player slots, as a player number.
#[allow(clippy::cast_possible_truncation, reason = "checked below")]
const PLAYERS: u8 = PLAYER_COUNT_MAX as u8;
const _: () = assert!(PLAYERS as usize == PLAYER_COUNT_MAX);
/// Players as a bit mask.
const _: () = assert!(PLAYER_COUNT_MAX <= 32, "a player a bit of a u32");

/// One player's memory of one unit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Remembered {
    /// The unit remembered, by id, and the player remembering it.
    pub id: u32,
    pub player: u8,
    pub owner: u8,
    pub class: u16,
    /// The graphic it showed (`+0x50`).
    pub graphic: i32,
    /// Hit points, or a resource's amount, with [`AMOUNT_BIT`] unless a site being built
    /// (`+0x5c`).
    pub health: u32,
    pub animation: u8,
    pub frame: u16,
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    /// A site not yet begun (`+0x6c`, slot 22).
    pub waiting: bool,
    /// Complex: drawn as kept; plain: drawn as the unit is, while it is.
    pub complex: bool,
    /// The footprint's low corner (`+0x60`, `+0x64`) and side, and an airport's layout, whose
    /// runway squares it covers too.
    pub tile: (u16, u16),
    pub size: u8,
    pub runway: Option<u8>,
}

impl Remembered {
    /// The footprint's low corner.
    pub fn corner(&self) -> (u32, u32) {
        let corner = (u32::from(self.tile.0), u32::from(self.tile.1));
        assert!(corner.0 <= u32::from(u16::MAX), "a tile coordinate");
        assert!(corner.1 <= u32::from(u16::MAX), "a tile coordinate");
        corner
    }

    /// Every tile its doppelgangers lie on: its footprint's and an airport's runway squares'
    /// (`0040e2ab`), some of which may be off the map.
    pub fn tiles(&self, found: &mut dyn FnMut(u32, u32)) {
        let size = u32::from(self.size);
        assert!((1..=16).contains(&size), "a bounded footprint");
        let mut count = 0u32;
        for (corner_x, corner_y) in squares(self.corner(), size, self.runway).into_iter().flatten()
        {
            for x in corner_x..corner_x + size {
                for y in corner_y..corner_y + size {
                    found(x, y);
                    count += 1;
                }
            }
        }
        assert!(count >= size * size, "its own square at least");
    }
}

/// What the memory knew of a unit slot after the last update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub id: u32,
    /// The players that saw some tile of its footprint, a bit each.
    pub seen: u32,
    pub alive: bool,
    /// Whether the record holds a unit yet.
    pub known: bool,
}

/// Every player's remembered units, over caller-provided tables: `entries` bounds how many are
/// kept (a full table forgets the newest), `slots` has one record a unit slot of the world.
#[derive(Debug)]
pub struct Memory<'a> {
    pub(crate) entries: &'a mut [Remembered],
    pub(crate) count: u32,
    pub(crate) slots: &'a mut [Slot],
}

impl<'a> Memory<'a> {
    pub fn new(entries: &'a mut [Remembered], slots: &'a mut [Slot]) -> Memory<'a> {
        assert!(entries.len() <= u32::MAX as usize, "counted in u32");
        assert!(slots.len() <= u32::MAX as usize, "counted in u32");
        slots.fill(Slot::default());
        Memory { entries, count: 0, slots }
    }

    /// The memory kept in `entries` (its first `count`) and `slots` by an earlier
    /// [`Memory::count`], as a caller that owns the tables between updates takes it up again.
    pub fn resume(entries: &'a mut [Remembered], slots: &'a mut [Slot], count: u32) -> Memory<'a> {
        assert!(count as usize <= entries.len(), "within the table");
        assert!(slots.len() <= u32::MAX as usize, "counted in u32");
        Memory { entries, count, slots }
    }

    /// How many memories are kept, the first of the entries table.
    pub fn count(&self) -> u32 {
        assert!(self.count as usize <= self.entries.len(), "within the table");
        assert!(self.entries.len() <= u32::MAX as usize, "counted in u32");
        self.count
    }

    /// Forgets everything (`RemoveAllPlayerDoppelgangers_0040e926` for every player).
    pub fn clear(&mut self) {
        self.count = 0;
        self.slots.fill(Slot::default());
        assert!(self.remembered().is_empty(), "nothing kept");
        assert!(self.slots.iter().all(|s| !s.known), "no unit known");
    }

    /// Everything remembered, in the order it was learnt.
    pub fn remembered(&self) -> &[Remembered] {
        let kept = &self.entries[..crate::map::index(self.count)];
        assert!(self.count as usize <= self.entries.len(), "within the table");
        assert!(kept.iter().all(|e| usize::from(e.player) < PLAYER_COUNT_MAX), "a player's");
        kept
    }

    /// Whether `player` remembers unit `id` (`FUN_0040e1b5`).
    pub fn remembers(&self, player: u8, id: u32) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(self.count as usize <= self.entries.len(), "within the table");
        self.remembered().iter().any(|e| e.player == player && e.id == id)
    }
}

impl Memory<'_> {
    /// Brings the memory up to date with `world` after a tick: what fell out of each player's
    /// sight is learnt, what is in sight again forgotten, and a plain memory follows its unit.
    pub fn update(&mut self, world: &World<'_>) {
        let units = world.units();
        assert!(units.len() <= self.slots.len(), "a record a unit slot");
        let players = present(world);
        self.forget_seen(world);
        for (index, unit) in units.iter().enumerate() {
            let slot = self.slots[index];
            let now = if candidate(world, unit) { seen_by(world, unit, players) } else { 0 };
            self.slots[index] = Slot { id: unit.id, seen: now, alive: unit.alive, known: true };
            if !slot.known || slot.id != unit.id {
                self.site(world, unit, now);
                continue;
            }
            // `EEUnit::Kill` (00616c31): a dying site its owner remembers takes the owner's
            // memories on its tile with it.
            if slot.alive && !unit.alive && waiting_to_begin(unit) {
                self.forget_on_tile(unit.owner, world.anchor(unit));
            }
            let fell = slot.seen & !now & players;
            for player in 0..PLAYERS {
                if fell & 1 << player != 0 {
                    self.learn(world, unit, player);
                }
            }
        }
        self.follow(world);
        assert!(self.count as usize <= self.entries.len(), "within the table");
        assert!(self.slots[..units.len()].iter().zip(units).all(|(s, u)| s.id == u.id), "known");
    }

    /// Every memory whose player sees any tile of its footprint again goes
    /// (`RemovePlayerDoppelgangersOnTile_0040e85e` from `EEPlayer::SeeTile`), the order of the
    /// rest kept.
    fn forget_seen(&mut self, world: &World<'_>) {
        assert!(crate::map::index(self.count) <= self.entries.len(), "a count within the entries");
        let before = self.count;
        let mut kept = 0u32;
        for at in 0..self.count {
            let entry = self.entries[crate::map::index(at)];
            let tiles = squares(entry.corner(), u32::from(entry.size), entry.runway);
            if !any_seen(world, entry.player, &tiles, u32::from(entry.size)) {
                self.entries[crate::map::index(kept)] = entry;
                kept += 1;
            }
        }
        self.count = kept;
        assert!(self.count <= before, "only forgets");
    }

    /// `player`'s memories laid on `tile` go (`0040e85e`), each from its whole footprint.
    fn forget_on_tile(&mut self, player: u8, tile: (u32, u32)) {
        assert!(crate::map::index(self.count) <= self.entries.len(), "a count within the entries");
        let before = self.count;
        let mut kept = 0u32;
        for at in 0..self.count {
            let entry = self.entries[crate::map::index(at)];
            let on = entry.player == player
                && squares(entry.corner(), u32::from(entry.size), entry.runway)
                    .iter()
                    .flatten()
                    .any(|corner| covers(*corner, u32::from(entry.size), tile));
            if !on {
                self.entries[crate::map::index(kept)] = entry;
                kept += 1;
            }
        }
        self.count = kept;
        assert!(self.count <= before, "only forgets");
    }

    /// A foundation laid where its owner does not see it (`CreateDoppelgangerForUnit_0040e70f`,
    /// from `CreateBuildingFoundation_0062ef8a`): the owner forgets what it remembered on its
    /// tile and remembers the site itself, alone of its chain.
    fn site(&mut self, world: &World<'_>, unit: &Unit, seen: u32) {
        let class = world.class_of(unit);
        let site = unit.foundation && waiting_to_begin(unit) && unit.alive;
        if !site || seen & 1 << unit.owner != 0 || !is_building(class) || unit.hit_points < 1 {
            return;
        }
        if is_never(world, unit) || class.model_scale == 0.0 {
            return;
        }
        self.forget_on_tile(unit.owner, world.anchor(unit));
        let entry = snapshot(world, unit, unit.owner);
        self.push(entry);
        assert!(entry.waiting, "a site waiting to begin");
        assert!(entry.player == unit.owner, "its owner's");
    }

    /// `player` lost `unit`'s footprint from sight this tick (`0040e41e`): it remembers the
    /// unit's chain when it keeps such units, does not yet remember it, and sees nothing of the
    /// chain's footprint; each unit of the chain from its head, an airport alone with its runway.
    fn learn(&mut self, world: &World<'_>, unit: &Unit, player: u8) {
        if !keeps(world, unit, player) || self.remembers(player, unit.id) {
            return;
        }
        let Some(chain) = hidden_chain(world, unit, player) else { return };
        for at in chain.iter().flatten() {
            let part = world.units()[crate::map::index(*at)];
            if part.held || world.class_of(&part).model_scale == 0.0 {
                continue;
            }
            if part.id == unit.id || !self.remembers(player, part.id) {
                self.push(snapshot(world, &part, player));
            }
        }
        assert!(chain[0].is_some(), "a chain has a head");
    }

    /// A plain memory draws its unit as the unit is, while the unit is.
    fn follow(&mut self, world: &World<'_>) {
        assert!(crate::map::index(self.count) <= self.entries.len(), "a count within the entries");
        let mut followed = 0u32;
        for entry in &mut self.entries[..crate::map::index(self.count)] {
            if entry.complex {
                continue;
            }
            if let Some(unit) = world.unit(entry.id) {
                let health = health(world, unit);
                (entry.x, entry.y, entry.z, entry.yaw) = (unit.x, unit.y, unit.z, unit.yaw);
                (entry.animation, entry.frame, entry.health) = (unit.animation, unit.frame, health);
                followed += 1;
            }
        }
        assert!(followed <= self.count, "a plain memory at most once");
    }

    pub(crate) fn push(&mut self, entry: Remembered) {
        assert!(entry.size >= 1, "a footprint");
        assert!(usize::from(entry.player) < PLAYER_COUNT_MAX, "a player's");
        if (self.count as usize) < self.entries.len() {
            self.entries[crate::map::index(self.count)] = entry;
            self.count += 1;
        }
    }
}

/// The players present, a bit each.
pub(crate) fn present(world: &World<'_>) -> u32 {
    let mut players = 0u32;
    for player in 0..PLAYERS {
        if u32::from(player) < world.map().players() && world.player(player).is_some() {
            players |= 1 << player;
        }
    }
    assert!(players.count_ones() as usize <= PLAYER_COUNT_MAX, "a bit a player");
    players
}

/// Whether `unit` is an object never remembered, or a scenario flare.
fn is_never(world: &World<'_>, unit: &Unit) -> bool {
    let never = NEVER.contains(&unit.class)
        || world.rules.catalog.in_set(crate::conversion::FLARE_SET, unit.class);
    assert!(!NEVER.contains(&unit.class) || never, "the listed objects");
    never
}

/// Whether some player could remember `unit` (`0040e41e`'s tests that do not name the player).
fn candidate(world: &World<'_>, unit: &Unit) -> bool {
    if unit.held || is_never(world, unit) {
        return false;
    }
    let class = world.class_of(unit);
    let kept = matches!(class.unit_class, AMBIENT | RESOURCE) || class.family == KEPT_FAMILY;
    kept || is_building(class)
}

/// Whether the simulation keeps who holds an image of `unit` (`crate::fog_images`): what a
/// player could remember other than the ambients and resources.
pub(crate) fn tracked(world: &World<'_>, unit: &Unit) -> bool {
    let class = world.class_of(unit);
    let tracked = !matches!(class.unit_class, AMBIENT | RESOURCE) && candidate(world, unit);
    assert!(!tracked || !unit.held, "on the map");
    assert!(!tracked || is_building(class) || class.family == KEPT_FAMILY, "a building or kept");
    tracked
}

/// The citizens' unit classes, whose load of food shows nobody in the fog (`005008b8`).
const CITIZENS: [i32; 2] = [6, 0x16];
/// Food, a unit's resource type (`+0x38`).
const FOOD: i32 = 2;

/// Whether nature's `unit` still shows on explored ground out of sight: one of a kind every
/// player remembers ([`candidate`]: the trees, mines and bushes, the ambients and the
/// buildings), or a complex unit, no citizen, with food on it (`ShouldDrawUnit` 005008b8, its
/// resource type `+0x38` and amount `+0x40`), an animal. Nature's soldiers and citizens show
/// only in sight. **[port]** The remembered kinds are drawn here from the unit, not from the
/// image the tile keeps.
pub fn nature_shows_in_fog(world: &World<'_>, unit: &Unit) -> bool {
    assert_eq!(unit.owner, 0, "nature's");
    let class = world.class_of(unit);
    let carrier = class.carry_capacity > 0.0;
    let kind = if carrier { i32::from(unit.load_type) } else { world.resource_type_of(unit) };
    let food = kind == FOOD && (if carrier { unit.load } else { unit.amount }) > 0;
    let animal = food && is_complex(class, unit.class) && !CITIZENS.contains(&class.unit_class);
    assert!(!animal || !CITIZENS.contains(&class.unit_class), "no citizen");
    animal || candidate(world, unit)
}

/// Whether `player` keeps `unit` when its tile leaves the player's sight (`0040e41e`): an
/// ambient, a resource or family 0x12, or a building with hit points whose site has begun or
/// is the player's own.
pub(crate) fn keeps(world: &World<'_>, unit: &Unit, player: u8) -> bool {
    if !candidate(world, unit) {
        return false;
    }
    let class = world.class_of(unit);
    let kept = matches!(class.unit_class, AMBIENT | RESOURCE) || class.family == KEPT_FAMILY;
    let building = unit.hit_points > 0 && (!waiting_to_begin(unit) || unit.owner == player);
    assert!(kept || is_building(class), "a candidate is kept or a building");
    kept || building
}

/// Whether `player` holds a fog image of `unit` (`HasEntryForPlayerAndId_0040e1b5` on its
/// tile): a building's is kept as its sight comes and goes (`crate::fog_images`), an ambient's
/// or a resource's is told from the ground ([`dark_image`]).
pub(crate) fn fog_image(world: &World<'_>, unit: &Unit, player: u8) -> bool {
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player");
    if tracked(world, unit) {
        return unit.fog.images & 1 << player != 0;
    }
    let image = dark_image(world, unit, player);
    assert!(!image || !unit.held, "only of a unit on the map");
    image
}

/// Whether the ground alone suggests `player` holds an image of `unit`: a unit it would keep
/// ([`keeps`]) whose model shows, its whole chain out of the player's sight ([`hidden_chain`])
/// on explored ground. The original's images say when the sight was lost; here a unit placed
/// since on a tile already dark counts as remembered too **[port]**, which a person cannot
/// click either, as it is not drawn.
pub(crate) fn dark_image(world: &World<'_>, unit: &Unit, player: u8) -> bool {
    if !keeps(world, unit, player) || world.class_of(unit).model_scale == 0.0 {
        return false;
    }
    let (corner, _, _) = footprint(world, unit);
    let explored = world.map().visibility(u32::from(player), corner.0, corner.1) == 1;
    let image = explored && hidden_chain(world, unit, player).is_some();
    assert!(!image || explored, "only of explored ground");
    assert!(!image || !unit.held, "only of a unit on the map");
    image
}

/// Whether any player holds a fog image of `unit` ([`fog_image`]): the walk of every image on its
/// tile that a rally click on an enemy's unit out of sight makes (004be161 to 004be1aa).
pub(crate) fn imaged(world: &World<'_>, unit: &Unit) -> bool {
    let imaged = (0..PLAYERS).any(|player| fog_image(world, unit, player));
    assert!(!imaged || !unit.held, "only of a unit on the map");
    // No sight lost leaves one of a wonder ([`hidden_chain`]); its owner's of a site it laid out
    // of its sight is made whatever the site is of (`CreateDoppelgangerForUnit_0040e70f`).
    let others = unit.fog.images & !(1 << unit.owner);
    assert!(others == 0 || !world.is_wonder(unit), "of a wonder, only its owner's of the site");
    imaged
}

/// `unit`'s chain from its head ([`chain`]) when `player` sees none of its footprints and its
/// head is no wonder (`IsUnitFootprintUnseenByPlayer_0040e5f4`), else none.
pub(crate) fn hidden_chain(world: &World<'_>, unit: &Unit, player: u8) -> Option<[Option<u32>; 8]> {
    let index = world.index_of(unit.id)?;
    let complex = is_complex(world.class_of(unit), unit.class);
    let head = if complex { world.chain_head(index) } else { index };
    if complex && world.is_wonder(&world.units()[crate::map::index(head)]) {
        return None;
    }
    let chain = chain(world, head, complex);
    let hidden = chain.iter().flatten().all(|at| {
        let part = &world.units()[crate::map::index(*at)];
        let (corner, size, runway) = footprint(world, part);
        all_hidden(world, player, &squares(corner, size, runway), size)
    });
    assert!(chain[0] == Some(head), "from its head");
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player");
    hidden.then_some(chain)
}

/// The players that see some tile of `unit`'s own footprint, among `players`.
pub(crate) fn seen_by(world: &World<'_>, unit: &Unit, players: u32) -> u32 {
    let (corner, size, runway) = footprint(world, unit);
    let mut seen = 0u32;
    if runway.is_none() {
        seen = world.map().seen_among(corner, size, players);
    } else {
        for square in squares(corner, size, runway).into_iter().flatten() {
            seen |= world.map().seen_among(square, size, players & !seen);
        }
    }
    assert!(seen & !players == 0, "only present players");
    seen
}

/// `unit`'s footprint: its low corner and side, as its sight takes them, and an airport's
/// runway layout (`+0x26c`, `FacingTowardMapCentre_00600e64`).
pub(crate) fn footprint(world: &World<'_>, unit: &Unit) -> ((u32, u32), u32, Option<u8>) {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    let corner = if size < 2 { unit.tile() } else { unit.corner(size) };
    let runway = (unit.class == AIRPORT).then(|| runway_layout(world.map().side(), corner));
    assert!((1..=16).contains(&size), "a bounded footprint");
    assert!(corner.0 < world.map().side() && corner.1 < world.map().side(), "on the grid");
    (corner, size, runway)
}

/// The corners of a footprint's squares: its own, and an airport's three runway squares `n`,
/// `2n` and `3n` tiles out along its layout (`0040e2ab`); a square below the grid is none.
fn squares(corner: (u32, u32), size: u32, runway: Option<u8>) -> [Option<(u32, u32)>; 4] {
    assert!((1..=16).contains(&size), "a bounded footprint");
    let mut squares = [None; 4];
    squares[0] = Some(corner);
    if let Some(layout) = runway {
        let (dx, dy) = match layout {
            crate::behavior::airports::layout::NORTH => (0, 1),
            crate::behavior::airports::layout::SOUTH => (0, -1),
            crate::behavior::airports::layout::EAST => (1, 0),
            _ => (-1, 0),
        };
        for step in 1..=3i32 {
            #[allow(clippy::cast_possible_wrap, reason = "a grid under 512 and a side to 16")]
            let (n, x, y) = (size as i32 * step, corner.0 as i32, corner.1 as i32);
            let (x, y) = (x + dx * n, y + dy * n);
            squares[crate::map::index(step.unsigned_abs())] =
                u32::try_from(x).ok().zip(u32::try_from(y).ok());
        }
    }
    assert!(squares[0] == Some(corner), "the footprint's own square");
    assert!(runway.is_some() || squares[1..].iter().all(Option::is_none), "runway squares only");
    squares
}

/// Whether the square from `corner` of side `size` covers `tile`.
fn covers(corner: (u32, u32), size: u32, tile: (u32, u32)) -> bool {
    let inside = |at: u32, from: u32| at >= from && at - from < size;
    inside(tile.0, corner.0) && inside(tile.1, corner.1)
}

/// Whether `player` sees some tile of the squares (a counter of 2 or more).
fn any_seen(world: &World<'_>, player: u8, squares: &[Option<(u32, u32)>; 4], size: u32) -> bool {
    let map = world.map();
    let side = map.side();
    for (cx, cy) in squares.iter().flatten().copied() {
        for x in cx..cx.saturating_add(size).min(side) {
            for y in cy..cy.saturating_add(size).min(side) {
                if map.tile(x, y).is_some() && map.visibility(u32::from(player), x, y) >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Whether every tile of the squares is on the map and out of `player`'s sight
/// (`IsUnitFootprintUnseenByPlayer_0040e5f4`: a tile off the map counts as seen).
fn all_hidden(world: &World<'_>, player: u8, squares: &[Option<(u32, u32)>; 4], size: u32) -> bool {
    let map = world.map();
    for (cx, cy) in squares.iter().flatten().copied() {
        for x in cx..cx.saturating_add(size) {
            for y in cy..cy.saturating_add(size) {
                if map.tile(x, y).is_none() || map.visibility(u32::from(player), x, y) >= 2 {
                    return false;
                }
            }
        }
    }
    assert!(squares[0].is_some(), "a footprint");
    true
}

/// The units of the chain from `head` (`+0x1d0` in turn), the head alone for a simple unit or
/// an airport, whose runway pieces its footprint stands for.
fn chain(world: &World<'_>, head: u32, complex: bool) -> [Option<u32>; 8] {
    let mut chain = [None; 8];
    chain[0] = Some(head);
    let airport = world.units()[crate::map::index(head)].class == AIRPORT;
    if complex && !airport {
        let mut at = head;
        for slot in chain.iter_mut().skip(1) {
            let Some(next) = world.chain_next(at) else { break };
            *slot = Some(next);
            at = next;
        }
    }
    assert!(chain[0] == Some(head), "from the head");
    assert!(!airport || chain[1].is_none(), "an airport alone");
    chain
}

/// Hit points, or a resource's amount (`004065dc`, `+0x5c`), marked by [`AMOUNT_BIT`] for a
/// resource and for anything but a site being built: the bit is set when the unit has no complex
/// part, or when its part's construction is finished (`+0x340`; the port's `!foundation`).
fn health(world: &World<'_>, unit: &Unit) -> u32 {
    let class = world.class_of(unit);
    let health = if class.unit_class == RESOURCE {
        unit.amount | AMOUNT_BIT
    } else if !is_complex(class, unit.class) || !unit.foundation {
        unit.hit_points | AMOUNT_BIT
    } else {
        unit.hit_points
    };
    assert!(health & AMOUNT_BIT != 0 || unit.foundation, "only a site keeps the bit clear");
    health
}

impl Remembered {
    /// A remembered site being built, and its hit points (`FUN_005035ad`: slot 8 of the
    /// doppelganger, the [`AMOUNT_BIT`], clear; slot 15, the word without it): the view raises
    /// it by those over its owner's maximum and puts its scaffolding over it.
    pub fn building(&self) -> Option<u32> {
        let building = self.health & AMOUNT_BIT == 0;
        assert!(building || self.health >= AMOUNT_BIT, "the bit decides");
        building.then_some(self.health)
    }
}

/// What `player` keeps of `unit` (`EEComplexDoppelganger::Attach` 004065dc): a unit with no
/// complex part is kept at the centre of its footprint on the ground, unturned.
pub(crate) fn snapshot(world: &World<'_>, unit: &Unit, player: u8) -> Remembered {
    let class = world.class_of(unit);
    let (corner, size, runway) = footprint(world, unit);
    let complex_part = is_complex(class, unit.class);
    let waiting = complex_part && waiting_to_begin(unit);
    let own = world.kind(unit.owner, unit.class).graphic;
    let site = SITE_OBJECTS.get(crate::map::index(size.min(4).saturating_sub(1).min(2)));
    let graphic = match site {
        Some(object) if waiting && size <= 4 && unit.class != AIRPORT => {
            world.class(*object).map_or(own, |_| world.kind(unit.owner, *object).graphic)
        }
        _ => own,
    };
    #[allow(clippy::cast_possible_truncation, reason = "a grid under 512 and a side to 16")]
    let mut entry = Remembered {
        id: unit.id,
        player,
        owner: unit.owner,
        class: unit.class,
        graphic,
        health: health(world, unit),
        animation: unit.animation,
        frame: unit.frame,
        scale: class.model_scale,
        x: unit.x,
        y: unit.y,
        z: unit.z,
        yaw: unit.yaw,
        waiting,
        complex: complex_part || size >= 2,
        tile: (corner.0 as u16, corner.1 as u16),
        size: size as u8,
        runway,
    };
    if !complex_part {
        let half = size as f32 * 0.5;
        let (x, y) = (corner.0 as f32 + half, corner.1 as f32 + half);
        let z = world.map().height_at(x, y).unwrap_or(0.0);
        (entry.x, entry.y, entry.z, entry.yaw, entry.animation, entry.frame) = (x, y, z, 0.0, 0, 0);
    }
    assert!(entry.size >= 1, "a footprint");
    assert!(!entry.waiting || entry.complex, "a site is complex");
    entry
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{AMOUNT_BIT, Memory, Remembered, Slot, nature_shows_in_fog};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec;

    /// A fixture with a scout (class 1, sight 3), a tree (class 3, an ambient holding 20) and a
    /// building three tiles wide (class 4), every one drawn at scale 1.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(40);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 2.0;
        for class in &mut fixture.classes[1..] {
            class.model_scale = 1.0;
        }
        fixture
    }

    /// Player `player`'s memory of unit `id`.
    fn of(memory: &Memory<'_>, player: u8, id: u32) -> Option<Remembered> {
        memory.remembered().iter().copied().find(|e| e.player == player && e.id == id)
    }

    /// Moves unit `id` to `(x, y)` in steps of a tile, as a walk moves its sight.
    fn walk(world: &mut World<'_>, id: u32, (x, y): (f32, f32)) {
        let index = world.index_of(id).expect("a unit");
        for _ in 0..64 {
            let unit = world.units()[crate::map::index(index)];
            let (dx, dy) = ((x - unit.x).clamp(-1.0, 1.0), (y - unit.y).clamp(-1.0, 1.0));
            if dx == 0.0 && dy == 0.0 {
                break;
            }
            world.relocate(index, unit.x + dx, unit.y + dy);
        }
    }

    /// Out of sight nature's tree and building show on explored ground, and so does an animal
    /// while it has food; its soldier does not, nor a citizen of its with a load of food
    /// (`ShouldDrawUnit` 005008b8).
    #[test]
    fn natures_soldiers_do_not_show_in_the_fog() {
        let mut fixture = fixture();
        fixture.classes[2] = fixture.classes[1];
        fixture.classes[2].resource_type = 2;
        fixture.classes[2].carry_capacity = 0.0;
        let mut world = fixture.world(2);
        let soldier = world.spawn(0, 1, 38.5, 38.5, None).expect("a soldier");
        let tree = world.spawn(0, 3, 40.5, 38.5, None).expect("a tree");
        let building = world.spawn(0, 4, 48.5, 48.5, None).expect("a building");
        let animal = world.spawn(0, 2, 42.5, 38.5, None).expect("an animal");
        let index = world.index_of(animal).expect("an animal");
        world.unit_mut(index).amount = 30;
        let shows = |world: &World<'_>, id| nature_shows_in_fog(world, world.unit(id).unwrap());
        assert!(shows(&world, tree) && shows(&world, building), "remembered kinds");
        assert!(shows(&world, animal), "food on it");
        assert!(!shows(&world, soldier), "in sight alone");
        let index = world.index_of(animal).expect("an animal");
        world.unit_mut(index).amount = 0;
        assert!(!shows(&world, animal), "its food gone");
        for (unit_class, shown) in [(6, false), (0x16, false), (5, true)] {
            let mut fixture = self::fixture();
            (fixture.classes[1].unit_class, fixture.classes[1].carry_capacity) = (unit_class, 10.0);
            let mut world = fixture.world(2);
            let carrier = world.spawn(0, 1, 38.5, 38.5, None).expect("a carrier");
            let index = world.index_of(carrier).expect("a carrier");
            (world.unit_mut(index).load, world.unit_mut(index).load_type) = (5, 2);
            assert_eq!(shows(&world, carrier), shown, "unit class {unit_class}");
        }
    }

    /// A scout that sees an enemy's building and walks off leaves its player remembering the
    /// building as it was (`CreateDoppelgangersOnUnseenTile_0040e41e`): its hit points stay
    /// those it had when the last of its tiles left sight, though it is hurt and then destroyed
    /// in the fog; the enemy remembers nothing, and the memory goes when the scout comes back
    /// and sees a tile of it (`RemovePlayerDoppelgangersOnTile_0040e85e`).
    #[test]
    fn a_building_lost_to_the_fog_is_remembered_as_it_was() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let building = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        let scout = world.spawn(1, 1, 36.5, 40.5, None).expect("a scout");
        let (mut entries, mut slots) = (vec![Remembered::default(); 64], vec![Slot::default(); 64]);
        let mut memory = Memory::new(&mut entries, &mut slots);
        memory.update(&world);
        assert!(memory.remembered().is_empty(), "nothing out of sight yet");
        walk(&mut world, scout, (20.5, 40.5));
        memory.update(&world);
        let kept = of(&memory, 1, building).expect("the building is remembered");
        let full = world.unit(building).unwrap().hit_points;
        let marked = full | AMOUNT_BIT;
        assert_eq!((kept.health, kept.tile, kept.size), (marked, (39, 39), 3), "as it was seen");
        assert_eq!(kept.building(), None, "finished: no site's rise");
        assert!(kept.complex && !kept.waiting, "a complex memory of a finished building");
        assert!(of(&memory, 2, building).is_none(), "its owner sees it");
        let index = world.index_of(building).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        world.unit_mut(index).corpse = 0;
        world.delete_queued();
        memory.update(&world);
        assert!(!world.unit(building).is_some_and(|u| u.alive), "destroyed in the fog");
        assert_eq!(of(&memory, 1, building).unwrap().health, marked, "still remembered whole");
        walk(&mut world, scout, (37.5, 40.5));
        memory.update(&world);
        assert!(of(&memory, 1, building).is_none(), "seen again, forgotten");
    }

    /// A rally click on an enemy's building the sender lost to the fog makes an attack goal, as
    /// its fog image counts as seeing it (004be161), and on an enemy's soldier in the same fog,
    /// which leaves no image, a walk.
    #[test]
    fn a_rally_attacks_a_building_remembered_in_the_fog() {
        use crate::command::{Action, Command};
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        world.set_war(2, 1, true);
        let hall = world.spawn(1, 4, 10.5, 40.5, None).expect("a hall");
        let building = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        let soldier = world.spawn(2, 1, 39.5, 37.5, None).expect("a soldier");
        let scout = world.spawn(1, 1, 37.5, 40.5, None).expect("a scout");
        world.update_fog_images();
        walk(&mut world, scout, (20.5, 40.5));
        world.update_fog_images();
        world.selection_add(1, hall);
        for (target, attacks) in [(building, true), (soldier, false)] {
            let action = Action::SetRally { building: hall, tile: (40, 40), target };
            world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
            let rally = world.unit(hall).unwrap().rally.first().expect("a rally");
            let attack =
                matches!(rally, crate::rally::Rally::Attack { target: id, .. } if id == target);
            assert_eq!(attack, attacks, "{rally:?}");
        }
    }

    /// A tree is an ambient, kept plain: its memory follows the tree as it is, its hit points
    /// marked as anything's but a site's are; a unit of the scout's own kind is
    /// never remembered.
    #[test]
    fn a_tree_is_remembered_plainly_and_a_walker_not_at_all() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let tree = world.spawn(0, 3, 38.5, 42.5, None).expect("a tree");
        let walker = world.spawn(2, 1, 38.5, 38.5, None).expect("an enemy");
        let scout = world.spawn(1, 1, 38.5, 40.5, None).expect("a scout");
        let (mut entries, mut slots) = (vec![Remembered::default(); 64], vec![Slot::default(); 64]);
        let mut memory = Memory::new(&mut entries, &mut slots);
        memory.update(&world);
        walk(&mut world, scout, (20.5, 40.5));
        memory.update(&world);
        let kept = of(&memory, 1, tree).expect("the tree is remembered");
        assert!(!kept.complex, "a simple unit one tile wide is kept plain");
        assert_ne!(kept.health & AMOUNT_BIT, 0, "no complex part: marked, not a site");
        assert!(of(&memory, 1, walker).is_none(), "a land unit is not remembered");
        let index = world.index_of(tree).unwrap();
        world.unit_mut(index).hit_points = 7;
        memory.update(&world);
        let followed = of(&memory, 1, tree).unwrap().health;
        assert_eq!(followed, 7 | AMOUNT_BIT, "a plain memory follows its unit");
    }

    /// A foundation laid where its owner does not see it is remembered by its owner at once
    /// (`CreateDoppelgangerForUnit_0040e70f`), waiting, with no hit points of its own needed
    /// beyond one; an enemy losing sight of a waiting site does not remember it.
    #[test]
    fn a_site_laid_in_the_fog_is_remembered_by_its_owner() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let (mut entries, mut slots) = (vec![Remembered::default(); 64], vec![Slot::default(); 64]);
        let mut memory = Memory::new(&mut entries, &mut slots);
        memory.update(&world);
        let site = world.spawn_foundation(1, 4, (46.5, 46.5)).expect("a site");
        let index = world.index_of(site).unwrap();
        world.unit_mut(index).hit_points = 1;
        memory.update(&world);
        let kept = of(&memory, 1, site).expect("its owner remembers it");
        assert!(kept.waiting && kept.complex, "a waiting site");
        assert_eq!(kept.building(), Some(1), "a site being built, its one hit point unmarked");
        let enemy = world.spawn_foundation(2, 4, (40.5, 40.5)).expect("an enemy site");
        let enemy_index = world.index_of(enemy).unwrap();
        world.unit_mut(enemy_index).hit_points = 1;
        let scout = world.spawn(1, 1, 37.5, 40.5, None).expect("a scout");
        memory.update(&world);
        walk(&mut world, scout, (20.5, 40.5));
        memory.update(&world);
        assert!(of(&memory, 1, enemy).is_none(), "an enemy's waiting site is not kept");
        memory.clear();
        assert!(memory.remembered().is_empty(), "cleared");
    }
}

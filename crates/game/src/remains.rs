//! Projectiles as the complex units the original makes of them (`notes/combat.md` 2.5.5): their
//! ids, their place in the lockstep checksum, and what is left of a ground shot after its
//! impact until it is deleted.
//!
//! Every projectile is a complex unit (`LaunchProjectile_0062028b`, an explosion's
//! `FUN_006238f3`, both through `NewComplexUnit_005ea105`), so it takes its owner's next
//! serial when the tick's end adds it (`RTSPlayer::AddPendingUnits` 0055f8bb), and from its
//! making until its deletion it adds its hit points and tile to the checksum
//! (`EEComplexUnit::GetChecksum` 005ec507, `notes/parity.md` 2.1). The port keeps projectiles
//! outside its unit table (`crate::shots`), so a shot takes its serial as it is made
//! ([`World::take_id`], in the order made, as the drain numbers them) and the checksum adds
//! each shot's term and each remains' ([`World::projectiles_term`]).
//!
//! **The impact** is the projectile entering Dying (6000) from Advance. Its entry
//! (`EEUCProjectile::EnterAction` 00607b11, `EEUCMissile::EnterAction` 00605e9b) fires the
//! weapon; a ballistic projectile (an arrow, a shell, a bomb, an explosion) sets its hit points
//! to 0 (`SetHitPoints_00616f30(0)`), a missile keeps its own. Under an attack goal (goal type
//! 2: the shot has a unit target) the entry then enters Dead (6003), so the projectile is
//! deleted at the tick's end, and the port drops the shot as it lands. Under a ground goal
//! (a ground shot, or a ballistic shot whose target died, `target_no_longer_valid`, or that
//! missed and met the ground or the water, or a missile that met the water and a torpedo that ran
//! aground, `World::ground_goal`) it stays,
//! and the port keeps its **remains**: Generic Death, one transition a tick as the script
//! steps (`TickUnit_00547e0e`), both classes answering 6000 to 6002 by the base
//! evaluator (0061b677) for any goal but type 2 (`EEUCProjectile::EvaluateCondition` 00607f80,
//! `EEUCMissile::EvaluateCondition` 0060619b):
//!
//! - **Dying** until DyingAnimationFinished: its held flag, or its death animation (graphic 4,
//!   started unheld at the impact) one frame long. A projectile's update never advances its
//!   animation, so a longer death animation would keep it dying; the data's projectiles have
//!   none, so they all leave Dying on the next update.
//! - **ResourcesRotting** (the base entry 0061ad41: the rot timer `u+0x2a8` at 0) until
//!   ResourcesRottedAway, its resource word at 0, which a projectile never holds.
//! - **UnitRotting** (entry: `u+0x2a8` = the class's rot time, `class+0x548`, 00607b11's 6002
//!   branch) until UnitRottedAway, the timer at 0. Both updates count it down after the script
//!   by the tick's milliseconds, floored at 0, only in this action.
//! - **Dead**: queued for delete, so it leaves at the tick's end, before the checksum.
//!
//! **Sinking** (`EEPMProjectile::UpdateFalling_005508bc`, the physics model's slot 12). Dying's
//! entry sets physics action 2, so the update of a turn that ends in Dying runs that slot
//! (`RunPhysicsAction` 00549f82, after the turn's transition), the impact's own turn too: a
//! ballistic projectile at height 0 or below and still above the ground under it, so one that
//! fell in water, goes on along its course at a tenth of its speed, nosing down ([`sink`]). It
//! keeps the speed its flight started with (`+0x238`; `StopMoving` 005e9770 only drops
//! waypoints), and the step commits its tile. The entry of ResourcesRotting (0061ad41) sets
//! physics action 6 (`+0x264`), which moves nothing, and UnitRotting's (00607b11) leaves it: a
//! projectile whose death is one frame long sinks a single step and lies there while it rots. A
//! missile's slot 12 is empty (0054a4c7): its remains stay where it struck.
//!
//! **Hanging in the air**: a game saved between the death of a projectile's target and the
//! projectile's next update writes the goal's target as -1 (`EEUGAttackUnit::Save` 0060b4b6), and
//! the load, which finds no such unit, empties the queue and puts the projectile in Idle (5000)
//! with physics action 3 (`ResolveReferences` 005e6024). projectile.tai has no transition from
//! Idle, so there it stays for the rest of the game, a complex unit of the checksum. The port
//! keeps it here with that action ([`HANGING`]); its turn does nothing.
//!
//! A remains stands where the projectile struck or has sunk to, on that tile, and nothing else
//! reads it.
//! Deviations **[port]**: remains are kept in a table of their own outside the unit table and
//! the owners' unit lists, updated together at the start of the units' turns rather than each
//! at its place on the active list (no remains reads or writes what another unit does); past
//! the table's room the game stops.

use crate::scalar::{HALF_PI, X87};
use crate::shots::{GROUND, Shot};
use crate::world::World;
use rts_engine::transformation::{
    Rows, apply_vector, normalize_vector, position, set_orientation_ypr, translate,
};
use rts_engine::trig::{arc_cos, arc_tan2, cos};

/// Remains kept at once. The original drops none, and each counts in the checksum until it is
/// deleted, so there is room for every shot in flight at its limit, and past it the game stops. The walk sorts them on the stack (`World::remains_order`), 16 KiB at this size.
pub const REMAINS_MAX: usize = 2048;
/// The missile classes (`EEUCMissile` 12, `EEUCTorpedo` 20), whose impact keeps their hit
/// points; every other projectile's sets them to 0.
const MISSILE_KINDS: [i32; 2] = [crate::missiles::MISSILE_KIND, crate::missiles::TORPEDO_KIND];
/// The share of its speed a projectile keeps in the water (`DAT_008254f0`).
const SINKING_SHARE: f32 = 0.1;
/// The share of its class's acceleration that noses it down there (`DAT_008254ec`).
const NOSING_SHARE: f32 = 0.2;
/// The action of a projectile a load left hanging in the air: Idle, which it never leaves.
pub const HANGING: u16 = crate::behavior::action::IDLE;
/// Words a remains takes in a save.
pub const REMAINS_WORDS: usize = 20;

const _: () = assert!(REMAINS_MAX >= crate::shots::SHOTS_MAX, "room for every shot's remains");

/// A projectile on a tile's list, as [`World::each_projectile_on`] gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    /// Its unit id (`+0x24`).
    pub id: u32,
    /// When it came onto the tile ([`crate::unit_list::UnitList::stamp`]).
    pub stamp: u32,
    pub owner: u8,
    pub class: u16,
    /// Whether it has hit points left (`+0x3c`).
    pub standing: bool,
    /// Whether its physics action (`+0x264`) is 0, as it is until it strikes.
    pub flying: bool,
}

/// The projectiles the units' walk ended (one that reached Dead, or struck a unit), each with its
/// tile. The original only queues them for delete, so until the tick's deletions
/// (`DeleteQueuedUnits` 0055f947) they are on their tiles' lists, where the players, who step
/// after the walk, meet them; and on their owners' lists, whose walks ask for them by id
/// ([`World::projectile_listed`]). Nothing is kept between ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Leaving {
    listed: [Left; LEAVING_MAX],
    count: u16,
    /// Whether a unit may name a projectile as its waypoint's blocker (`Unit::blocker`), so that
    /// the deletions look for who does ([`World::projectiles_leave_tiles`]). Kept between ticks;
    /// true after a load, which the first projectile to go corrects.
    named: bool,
}

/// One projectile the walk ended: how it is listed, its hit points (`+0x3c`)
/// and its tile (`+0x1c`, `+0x20`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Left {
    listed: Listed,
    hit_points: i32,
    tile: (i32, i32),
}

impl Left {
    const NONE: Left = Left {
        listed: Listed { id: 0, stamp: 0, owner: 0, class: 0, standing: false, flying: false },
        hit_points: 0,
        tile: (0, 0),
    };
}

/// Leaving projectiles kept in a tick: as many as can fly. Past them the
/// game stops.
const LEAVING_MAX: usize = crate::shots::SHOTS_MAX;
const _: () = assert!(LEAVING_MAX <= u16::MAX as usize, "counted in a u16");

impl Leaving {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const NONE: Leaving =
        Leaving { listed: [Left::NONE; LEAVING_MAX], count: 0, named: false };

    fn all(&self) -> &[Left] {
        assert!(usize::from(self.count) <= LEAVING_MAX, "a bounded table");
        &self.listed[..usize::from(self.count)]
    }

    fn push(&mut self, left: Left) {
        assert!(!left.listed.flying, "it has struck");
        assert_eq!(left.listed.standing, left.hit_points != 0, "standing by its hit points");
        let at = crate::room::place("projectiles leaving", usize::from(self.count), LEAVING_MAX);
        self.listed[at] = left;
        self.count += 1;
        assert!(usize::from(self.count) <= LEAVING_MAX, "a bounded table");
    }

    /// A unit may name a projectile ([`Leaving::named`]).
    pub(crate) fn name(&mut self) {
        self.named = true;
        assert!(usize::from(self.count) <= LEAVING_MAX, "a bounded table");
    }

    /// The tick's deletions take them off their tiles.
    pub(crate) fn clear(&mut self) {
        self.count = 0;
        assert!(self.all().is_empty(), "none between ticks");
    }
}

/// What is left of a ground shot after its impact, until it is deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Remains {
    /// The projectile's unit id.
    pub id: u32,
    pub owner: u8,
    /// The projectile's class.
    pub class: u16,
    /// Its hit points (`+0x3c`): 0 for a ballistic projectile, a missile's own.
    pub hit_points: i32,
    /// The tile it is on (`+0x1c`, `+0x20`).
    pub tile: (i32, i32),
    /// Its death action: Dying, ResourcesRotting or UnitRotting (`crate::death`), or [`HANGING`].
    pub action: u16,
    /// The rot timer (`+0x2a8`), in milliseconds.
    pub rot: i32,
    /// The projectile's attack goals that end with it (`crate::shots::Shot::war`): none since a
    /// ground goal ends the one it takes the place of; an older save's remains can hold one.
    pub war: u8,
    /// Its transformation (`+0x130`) and the speed it keeps (`+0x238`), which take it on
    /// through water ([`sink`]); both zero for a missile's, which stays where it is.
    pub rows: Rows,
    pub speed: f32,
    /// The projectile's place on the world's list, taken over from its shot
    /// (`crate::unit_list`), and 1; 0 for none.
    pub list_place: u16,
    /// Its place on the active list, the shot's stamp (`crate::active`): the projectile is a
    /// unit there, and takes its turn in that place (`crate::tick`). Saved beside its words,
    /// not among them.
    pub activation: u32,
    /// Reached Dead in this tick's walk: it leaves the table once the walk is over.
    pub gone: bool,
    /// The shot as it landed, whose launch, course and goal the projectile's record in the
    /// original's format keeps (`crate::shot_entries`); no rule reads it.
    pub landed: Shot,
}

impl Remains {
    /// Whether its action is one that remains have: a death action, or [`HANGING`].
    pub fn lasts(&self) -> bool {
        self.action == HANGING || crate::death::in_family(self.action)
    }

    /// The remains' words, as saves and the world's digest keep them.
    pub fn words(&self) -> [u32; REMAINS_WORDS] {
        let mut words = [0u32; REMAINS_WORDS];
        #[allow(clippy::cast_sign_loss, reason = "the bits of the original's i32 fields")]
        words[..7].copy_from_slice(&[
            self.id,
            u32::from(self.owner) | u32::from(self.class) << 8 | u32::from(self.war) << 24,
            self.hit_points as u32,
            self.tile.0 as u32,
            self.tile.1 as u32,
            u32::from(self.action),
            self.rot as u32,
        ]);
        words[7] = self.speed.to_bits();
        for (word, value) in words[8..].iter_mut().zip(&self.rows) {
            *word = value.to_bits();
        }
        assert!(self.lasts(), "a death action, or hanging");
        assert!(self.rot >= 0, "a timer counts down to 0");
        words
    }

    /// The remains from `words`, `None` when they cannot be a projectile's remains.
    pub fn from_words(words: [u32; REMAINS_WORDS]) -> Option<Self> {
        let owner = u8::try_from(words[1] & 0xff).ok()?;
        let class = u16::try_from((words[1] >> 8) & 0xffff).ok()?;
        let war = u8::try_from(words[1] >> 24).ok()?;
        let action = u16::try_from(words[5]).ok()?;
        let float = |at: usize| Some(f32::from_bits(words[at])).filter(|v| v.is_finite());
        let mut rows: Rows = [0.0; 12];
        for (at, value) in rows.iter_mut().enumerate() {
            *value = float(8 + at)?;
        }
        let remains = Self {
            id: words[0],
            owner,
            class,
            hit_points: i32::from_ne_bytes(words[2].to_ne_bytes()),
            tile: (
                i32::from_ne_bytes(words[3].to_ne_bytes()),
                i32::from_ne_bytes(words[4].to_ne_bytes()),
            ),
            action,
            rot: i32::from_ne_bytes(words[6].to_ne_bytes()),
            war,
            rows,
            speed: float(7)?,
            list_place: 0,
            activation: 0,
            gone: false,
            landed: Shot::default(),
        };
        let dying = [
            crate::death::DYING,
            crate::death::RESOURCES_ROTTING,
            crate::death::UNIT_ROTTING,
            HANGING,
        ];
        let goals = crate::shots::WAR_LAUNCHED | crate::shots::WAR_CROSSED;
        if !dying.contains(&action) || remains.rot < 0 || remains.hit_points < 0 || war > goals {
            return None;
        }
        assert_eq!(remains.words(), words, "the words round-trip");
        Some(remains)
    }
}

/// The checksum term of a complex unit: its hit points and tile, wrapping (`notes/parity.md`
/// 2.1).
fn term(hit_points: i32, tile: (i32, i32)) -> u32 {
    let sum = hit_points.wrapping_add(tile.1).wrapping_add(tile.0);
    let term = crate::parity::unit_term(hit_points, tile);
    assert_eq!(term, u32::from_ne_bytes(sum.to_ne_bytes()), "a wrapping sum");
    term
}

impl World<'_> {
    /// The remains now kept, oldest first.
    pub fn remains(&self) -> &[Remains] {
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
        let remains = &self.remains[..self.remains_count];
        assert!(remains.iter().all(Remains::lasts), "dying, or hanging");
        remains
    }

    /// The tile a projectile at `(x, y)` stands on (`FUN_0063854f`): its class's footprint corner
    /// on the map; off it the map's nearest (`RTSMap::TileAtPosition_005185ca`), and where that
    /// too lies off the grid, beyond a map's width, the grid's edge **[port]**.
    fn projectile_tile(&self, class: u16, (x, y): (f32, f32)) -> (i32, i32) {
        let size = self.class(class).map_or(1, |c| c.tile_size.clamp(1, 16));
        let (x, y) = if x.is_finite() && y.is_finite() { (x, y) } else { (0.0, 0.0) };
        let over = self.tile_over((x, y));
        let nearest = if over.is_none() { self.nearest_tile((x, y)) } else { None };
        let (tile_x, tile_y) =
            nearest.unwrap_or_else(|| crate::units::footprint_corner((x, y), size));
        let tile =
            (i32::try_from(tile_x).unwrap_or(i32::MAX), i32::try_from(tile_y).unwrap_or(i32::MAX));
        assert!(tile.0 >= 0 && tile.1 >= 0, "on the grid's side of zero");
        assert!(size >= 1, "a footprint");
        tile
    }

    /// The projectile `id`, in flight or its remains: its class (its owner's stats for it), hit
    /// points (`+0x3c`) and tile (`+0x1c`, `+0x20`). A projectile is a unit on its owner's list
    /// (`crate::owner_lists`), so a walk there that asks only these can find one, and one that
    /// died in this tick too, until the tick's deletions ([`Leaving`]).
    pub(crate) fn projectile_listed(&self, id: u32) -> Option<(u16, i32, (i32, i32))> {
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        if let Some(shot) = self.shots().iter().find(|shot| shot.id == id) {
            let stats = self.kind(shot.source.owner, shot.projectile);
            let hit_points = i32::try_from(stats.hit_points).unwrap_or(i32::MAX);
            return Some((shot.projectile, hit_points, self.shot_tile(shot)));
        }
        if let Some(left) = self.remains().iter().find(|remains| remains.id == id) {
            return Some((left.class, left.hit_points, left.tile));
        }
        let left = self.leaving.all().iter().find(|left| left.listed.id == id)?;
        assert!(!left.listed.flying, "it has struck");
        Some((left.listed.class, left.hit_points, left.tile))
    }

    /// The tile shot `shot` stands on now (`+0x1c`, `+0x20`): its class's footprint corner
    /// under its flight's place.
    ///
    /// A torpedo put back on the water (`EEUCTorpedo::UpdateUnit` 00608ce9, height 0 exactly) is
    /// committed a second time, by `CommitTransformation_005f043b` itself, which takes the floors
    /// of its place whether or not a tile of the map is there, where the move's own commit
    /// (`FUN_0063854f`) took the map's nearest. One past the map's edge so stands on no tile's
    /// list, and its floors count in the checksum **[port: held at the grid's edge below 0]**.
    pub(crate) fn shot_tile(&self, shot: &Shot) -> (i32, i32) {
        let class = &self.rules.classes[usize::from(shot.projectile)];
        let torpedo = class.unit_class == crate::missiles::TORPEDO_KIND;
        let put_back = torpedo && shot.missile.is_some_and(|m| m.position()[2] == 0.0);
        let place = Self::shot_place(shot);
        let tile = if put_back && place.0.is_finite() && place.1.is_finite() {
            let (x, y) = crate::units::footprint_corner(place, class.tile_size.clamp(1, 16));
            (i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX))
        } else {
            self.projectile_tile(shot.projectile, place)
        };
        assert!(tile.0 >= 0 && tile.1 >= 0, "on the grid's side of zero");
        assert!(shot.missile.is_none() || shot.ballistic.is_none(), "one kind of flight");
        tile
    }

    /// Where the projectile `id` is, in flight or lying (`+0x124`, `+0x128`): a missile's remains
    /// lie where it struck, a shell's where it has sunk to.
    pub(crate) fn projectile_place(&self, id: u32) -> Option<(f32, f32)> {
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        if let Some(shot) = self.shots().iter().find(|shot| shot.id == id) {
            return Some(Self::shot_place(shot));
        }
        let left = self.remains().iter().find(|remains| remains.id == id)?;
        assert!(left.id == id, "the one asked for");
        let sank = left.landed.missile.is_none();
        Some(if sank { (left.rows[3], left.rows[7]) } else { Self::shot_place(&left.landed) })
    }

    /// Where shot `shot` is now: its flight's place, or for an explosion where it was made.
    fn shot_place(shot: &Shot) -> (f32, f32) {
        let place = if let Some(missile) = shot.missile {
            let [x, y, _] = missile.position();
            (x, y)
        } else if let Some(flight) = shot.ballistic {
            (flight.rows[3], flight.rows[7])
        } else {
            (shot.source.x, shot.source.y)
        };
        assert!(shot.missile.is_none() || shot.ballistic.is_none(), "one kind of flight");
        assert!(!place.0.is_nan() || shot.missile.is_some() || shot.ballistic.is_some());
        place
    }

    /// The checksum terms of every projectile in flight and every remains (`notes/parity.md`
    /// 2.1): a shot's class hit points and the tile it is over, a remains' own.
    pub(crate) fn projectiles_term(&self) -> u32 {
        let mut sum = 0u32;
        // One launched by a message waits for a physics tick's end (`crate::communications`).
        let listed = |shot: &&Shot| shot.activation != crate::active::WAITING;
        for shot in self.shots[..self.shot_count].iter().filter(listed) {
            let hit_points = self.kind(shot.source.owner, shot.projectile).hit_points;
            let hit_points = i32::try_from(hit_points).unwrap_or(i32::MAX);
            let tile = self.shot_tile(shot);
            sum = sum.wrapping_add(term(hit_points, tile));
        }
        for remains in self.remains() {
            sum = sum.wrapping_add(term(remains.hit_points, remains.tile));
        }
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
        sum
    }

    /// How many of the complex units the port keeps outside its unit table are listed on tile
    /// `(x, y)`: the projectiles (each on its anchor tile, `EEUnitClass`'s slot 33, 00621259,
    /// `notes/world.md` 3.3.1), what remains of them, and the patrols' points. A tile's list
    /// (`+0x08`) holds them as it does any unit, so whoever counts the list, or asks whether it
    /// is empty, counts them too. A town point killed in the flush that made it is one of them for
    /// good: the next flush lists it, and nothing takes it off (`crate::town_patrols`; **[sure,
    /// `cargo oracle`]**: hunt seed 87011, tick 9,762, where the citizen a place given up wakes
    /// turned on it). A shot is on it from the end of the tick it was made in until
    /// it is deleted, at the end of the one it struck in **[port: not the points of the groups
    /// the port has released, whose places it no longer has]**.
    pub(crate) fn apart_on(&self, (x, y): (u32, u32)) -> u32 {
        let count = self.projectiles_on((x, y)) + self.points_on((x, y), 0);
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
        count
    }

    /// Calls `visit` with the tile, the listing stamp and the id of every patrol point on a
    /// tile's list ([`World::apart_on`]): the towns', those the tick's end takes away or that
    /// were left behind, then the other groups'.
    fn each_point(&self, visit: &mut dyn FnMut((u16, u16), u32, u32)) {
        let listed = self.town_points().iter().filter(|p| !p.waiting);
        let gone = self.town_lists.dropped_points().iter().chain(self.town_lists.leaving_points());
        for point in listed.chain(gone) {
            visit(point.tile, point.listed, point.id);
        }
        for (.., points) in self.patrols.live().filter(|(_, group, _)| !group.town) {
            points.iter().for_each(|point| visit(point.tile, point.listed, point.id));
        }
        assert!(self.town_points().len() <= crate::start::TOWN_POINTS_MAX, "a bounded table");
        assert!(self.patrols.len() <= crate::patrol::GROUPS_MAX, "a bounded table");
    }

    /// How many of the patrols' points on tile `(x, y)`'s list ([`World::apart_on`]) come before
    /// a unit there whose listing stamp is `stamp`: those listed since the unit was. All of them
    /// for 0.
    pub(crate) fn points_on(&self, (x, y): (u32, u32), stamp: u32) -> u32 {
        let mut count = 0u32;
        self.each_point(&mut |tile, listed, _| {
            let here = (u32::from(tile.0), u32::from(tile.1)) == (x, y);
            count += u32::from(here && listed >= stamp);
        });
        assert!(x < 512 && y < 512, "a tile of the largest map");
        assert!(count < u32::MAX, "a bounded count");
        count
    }

    /// The oldest patrol point on tile `(x, y)`'s list, the last of them a walk of the list
    /// meets: its listing stamp and its id.
    pub(crate) fn oldest_point_on(&self, (x, y): (u32, u32)) -> Option<(u32, u32)> {
        let mut oldest: Option<(u32, u32)> = None;
        self.each_point(&mut |tile, listed, id| {
            let here = (u32::from(tile.0), u32::from(tile.1)) == (x, y);
            if here && oldest.is_none_or(|(stamp, _)| listed < stamp) {
                oldest = Some((listed, id));
            }
        });
        assert!(x < 512 && y < 512, "a tile of the largest map");
        assert_eq!(oldest.is_some(), self.points_on((x, y), 0) > 0, "one when there are any");
        oldest
    }

    /// The tile patrol point `id` stands on.
    pub(crate) fn point_tile(&self, id: u32) -> Option<(u16, u16)> {
        let mut found = None;
        self.each_point(&mut |tile, _, point| {
            if point == id {
                found = Some(tile);
            }
        });
        assert!(found.is_none() || self.unit(id).is_none(), "a point is no unit");
        found
    }

    /// How many projectiles, in flight or lying where they fell, are on tile `(x, y)`'s list:
    /// [`World::apart_on`] without the patrols' points.
    pub(crate) fn projectiles_on(&self, tile: (u32, u32)) -> u32 {
        let mut count = 0u32;
        self.each_projectile_on(tile, &mut |_| count += 1);
        assert!(count as usize <= crate::shots::SHOTS_MAX + REMAINS_MAX, "no more than there are");
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
        count
    }

    /// The projectile that came onto tile `(x, y)` first of those on its list, for a walk that
    /// ends at the list's last object: its stamp and its id.
    pub(crate) fn oldest_projectile_on(&self, tile: (u32, u32)) -> Option<(u32, u32)> {
        let mut oldest: Option<(u32, u32)> = None;
        self.each_projectile_on(tile, &mut |listed| {
            if oldest.is_none_or(|(least, _)| listed.stamp < least) {
                oldest = Some((listed.stamp, listed.id));
            }
        });
        assert_eq!(oldest.is_some(), self.projectiles_on(tile) > 0, "one when there are any");
        assert!(oldest.is_none_or(|(_, id)| self.unit(id).is_none()), "a projectile, not a unit");
        oldest
    }

    /// The projectiles struck or dead in the tick are deleted ([`Leaving`]), and a unit whose
    /// waypoint's blocker is one of them keeps the tile it stood on: the unit's counted reference
    /// (005eff37) keeps the object, whose tile (`+0x1c`, `+0x20`) no step of its deletion
    /// changes (0055f947, 0061637d, 00628b8e), for the repath to avoid (00622e49).
    pub(crate) fn projectiles_leave_tiles(&mut self) {
        if self.leaving.named && self.leaving.count > 0 {
            let mut named = false;
            for index in 0..self.unit_count {
                let at = crate::map::index(index);
                let Some(id) = self.units[at].blocker else { continue };
                if let Some(left) = self.leaving.all().iter().find(|left| left.listed.id == id) {
                    let (x, y) = left.tile;
                    let tile = u16::try_from(x).ok().zip(u16::try_from(y).ok());
                    self.units[at].blocker_tile = tile;
                } else {
                    named |= self.projectile_listed(id).is_some();
                }
            }
            self.leaving.named = named;
        }
        self.leaving.clear();
        assert!(self.leaving.all().is_empty(), "off their tiles");
    }

    /// Gives `visit` each projectile on tile `(x, y)`'s list, in flight or lying where it fell.
    pub(crate) fn each_projectile_on(&self, (x, y): (u32, u32), visit: &mut dyn FnMut(Listed)) {
        let on = |tile: (i32, i32)| {
            (i64::from(tile.0), i64::from(tile.1)) == (i64::from(x), i64::from(y))
        };
        let left = |shot: &Shot| self.remains().iter().any(|r| r.id == shot.id);
        let placed = |shot: &&Shot| match shot.activation {
            0 => !left(shot),
            stamp => stamp <= self.joined,
        };
        for shot in self.shots[..self.shot_count].iter().filter(placed) {
            if on(self.shot_tile(shot)) {
                // One that struck this tick has entered Dying: a ballistic one's hit points
                // are 0 (00607b11), a missile keeps its own (00605e9b).
                let flying = shot.activation != 0;
                let kind = self.kind(shot.source.owner, shot.projectile);
                let standing = flying || MISSILE_KINDS.contains(&kind.unit_class);
                visit(Listed {
                    id: shot.id,
                    stamp: self.unit_list.stamp(shot.list_place),
                    owner: shot.source.owner,
                    class: shot.projectile,
                    standing,
                    flying,
                });
            }
        }
        for remains in self.remains().iter().filter(|r| on(r.tile)) {
            visit(Listed {
                id: remains.id,
                stamp: self.unit_list.stamp(remains.list_place),
                owner: remains.owner,
                class: remains.class,
                standing: remains.hit_points != 0,
                flying: false,
            });
        }
        // Those the units' walk ended, until the tick's deletions.
        self.leaving.all().iter().filter(|l| on(l.tile)).for_each(|l| visit(l.listed));
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
    }

    /// Shot `at` has just struck at `(x, y)`, its stamp (`activation`, which the remains keep)
    /// cleared: under a ground goal its
    /// remains enter Dying there (`EEUCProjectile::EnterAction` 00607b11 with goal type other
    /// than 2); under an attack goal it is Dead and leaves with the tick.
    pub(crate) fn leave_remains(&mut self, at: usize, (x, y): (f32, f32), activation: u32) {
        assert!(at < self.shot_count, "a shot of the sky");
        assert_eq!(self.shots[at].activation, 0, "a shot that has struck");
        let shot = self.shots[at];
        if shot.target != GROUND {
            return;
        }
        let kind = self.kind(shot.source.owner, shot.projectile);
        let missile = MISSILE_KINDS.contains(&kind.unit_class);
        let hit_points =
            if missile { i32::try_from(kind.hit_points).unwrap_or(i32::MAX) } else { 0 };
        // A missile lies on the tile it struck on, no move having set another.
        let tile = if missile && shot.missile.is_some() {
            self.shot_tile(&shot)
        } else {
            self.projectile_tile(shot.projectile, (x, y))
        };
        // The projectile's own speed, set at its launch or kept from its record.
        let (rows, speed) = shot
            .ballistic
            .filter(|_| !missile)
            .map_or(([0.0; 12], 0.0), |f| (crate::ballistic::struck(&f).0, shot.kept.speed));
        let mut remains = Remains {
            id: shot.id,
            owner: shot.source.owner,
            class: shot.projectile,
            hit_points,
            tile,
            action: crate::death::DYING,
            rot: 0,
            war: shot.war,
            rows,
            speed,
            list_place: shot.list_place,
            activation,
            gone: false,
            // Its places and goals are the remains' own from here.
            landed: Shot { list_place: 0, war: 0, activation: 0, ..shot },
        };
        // Its goals and its place on the world's list now go with the remains, not with the
        // shot's leaving.
        (self.shots[at].war, self.shots[at].list_place) = (0, 0);
        self.projectile_moved(remains.list_place, tile);
        // The impact's own turn goes on to the update, which sinks it a first step.
        let gravity = self.rules.classes[usize::from(shot.projectile)].acceleration;
        self.sink_remains(&mut remains, gravity);
        self.remains[crate::room::place("remains", self.remains_count, REMAINS_MAX)] = remains;
        self.remains_count += 1;
        assert!(self.remains_count <= REMAINS_MAX, "a bounded table");
    }

    /// The remains in their places on the active list, as `(stamp, id)` from the front, into
    /// `into`; returns how many. Those made later in the tick are not walked this tick.
    pub(crate) fn remains_order(&self, into: &mut [(u32, u32); REMAINS_MAX]) -> usize {
        let count = self.remains_count;
        for (slot, remains) in into.iter_mut().zip(&self.remains[..count]) {
            *slot = (remains.activation, remains.id);
        }
        into[..count].sort_unstable();
        assert!(count <= REMAINS_MAX, "a bounded table");
        assert!(into[..count].windows(2).all(|w| w[0] <= w[1]), "front to back");
        count
    }

    /// One remains' turn (`TickUnit_00547e0e`), in its place on the active list: one transition
    /// of Generic Death, then its update (`EEUCProjectile::UpdateUnit` 0060811b,
    /// `EEUCMissile::UpdateUnit` 00606302): it sinks, and the rot timer counts down in
    /// UnitRotting. One that reaches Dead ends its goals and leaves
    /// the world's list now, and the table once the walk is over ([`World::clear_gone_remains`]).
    /// Remains the table dropped since the walk began take no turn, and one hanging in the air
    /// does nothing in its own.
    pub(crate) fn remains_turn(&mut self, id: u32) {
        let count = self.remains_count;
        let Some(at) = self.remains[..count].iter().position(|r| r.id == id && !r.gone) else {
            return;
        };
        if self.remains[at].action == HANGING {
            return;
        }
        let step = self.step_milliseconds_signed();
        let mut remains = self.remains[at];
        let class = self.class(remains.class).copied().unwrap_or_default();
        if let Some(next) = next_action(&remains, &class) {
            remains.action = next.0;
            remains.rot = next.1;
            // ResourcesRotting's entry (0061ad41) sets physics action 6, which moves nothing.
            if remains.action == crate::death::DYING {
                self.sink_remains(&mut remains, class.acceleration);
            }
            if remains.action == crate::death::UNIT_ROTTING {
                remains.rot = (remains.rot - step).max(0);
            }
        } else {
            // Dead: deleted at the tick's end, its goals with it (`crate::war`), and it
            // leaves the world's list then.
            self.projectile_goals_queued(remains.owner, remains.war);
            self.projectile_gone(remains.id, remains.list_place);
            remains.gone = true;
        }
        self.remains[at] = remains;
        assert!(remains.rot >= 0, "timers floored at 0");
        assert_eq!(self.remains_count, count, "a turn makes no remains");
    }

    /// Shot `at`, which has struck a unit, leaves the table; until the tick's deletions it is on
    /// its tile still ([`Leaving`]). One that lies as remains is there by them.
    pub(crate) fn shot_leaves(&mut self, shot: &Shot) {
        assert!(shot.activation == 0, "it has struck");
        if self.remains().iter().any(|remains| remains.id == shot.id) {
            return;
        }
        let kind = self.kind(shot.source.owner, shot.projectile);
        // A missile keeps its hit points (00605e9b), a ballistic one has none (00607b11).
        let missile = MISSILE_KINDS.contains(&kind.unit_class);
        let kept = i32::try_from(kind.hit_points).unwrap_or(i32::MAX);
        let hit_points = if missile { kept } else { 0 };
        let (owner, class) = (shot.source.owner, shot.projectile);
        let id = shot.id;
        let stamp = self.unit_list.stamp(shot.list_place);
        let standing = hit_points != 0;
        let listed = Listed { id, stamp, owner, class, standing, flying: false };
        let tile = self.shot_tile(shot);
        self.leaving.push(Left { listed, hit_points, tile });
        assert!(self.leaving.count > 0, "at least this one");
    }

    /// The remains that reached Dead in the walk leave the table, the rest keeping their
    /// order. Until the tick's deletions they are on their tiles still ([`Leaving`]).
    pub(crate) fn clear_gone_remains(&mut self) {
        let count = self.remains_count;
        let mut kept = 0usize;
        for at in 0..count {
            if !self.remains[at].gone {
                self.remains[kept] = self.remains[at];
                kept += 1;
            } else {
                let Remains { id, owner, class, hit_points, tile, .. } = self.remains[at];
                let standing = hit_points != 0;
                let stamp = self.unit_list.stamp(self.remains[at].list_place);
                let listed = Listed { id, stamp, owner, class, standing, flying: false };
                self.leaving.push(Left { listed, hit_points, tile });
            }
        }
        self.remains_count = kept;
        assert!(kept <= count, "remains only leave");
        assert!(self.remains().iter().all(|r| !r.gone), "the gone are gone");
    }

    /// The physics of `remains`' update (`RunPhysicsAction` 00549f82, action 2): a ballistic
    /// projectile in water sinks a step ([`sink`]) and takes the tile it comes to
    /// (`FUN_0063854f`). Off the grid the ground stands at its own height
    /// (`PointWithTerrainHeight_004c0201`), so it stays.
    fn sink_remains(&mut self, remains: &mut Remains, gravity: f32) {
        // A missile's, or an explosion's that flew nowhere (its speed 0 moves it nowhere).
        if remains.speed == 0.0 {
            return;
        }
        let [x, y, z] = position(&remains.rows);
        let ground = self.ground_under([x, y, z]);
        // `z <= DAT_00824e64` (0.0), and the ground below it.
        if z > 0.0 || ground >= z {
            return;
        }
        let seconds = self.time_step().seconds;
        let Some(rows) = sink(&remains.rows, remains.speed, gravity, seconds) else { return };
        remains.rows = rows;
        remains.tile = self.projectile_tile(remains.class, (rows[3], rows[7]));
        self.projectile_moved(remains.list_place, remains.tile);
        assert!(seconds > 0.0, "a step that advances");
        assert!(remains.rows[11].is_finite(), "somewhere in the water");
    }
}

/// One step of a projectile through water (`EEPMProjectile::UpdateFalling_005508bc`), read from
/// the disassembly: its forward axis gives its pitch `UMArcCos(−z) − π/2` and yaw
/// `UMArcTan2(−x, y)`, each stored; its way is that axis times `speed / UMCos(pitch) · 0.1`,
/// stored, through its rotation, and each component times `seconds`, stored, is added to its
/// place; then the way's height loses `seconds · gravity · 0.2`, the way is normalized, and its
/// pitch (the old one taken off and added back on the stack, then stored) is the projectile's
/// new one, its yaw kept. `None` for one pointing straight down by the table's cosine, whose
/// division the original lets go to infinity **[port]**.
pub fn sink(rows: &Rows, speed: f32, gravity: f32, seconds: f32) -> Option<Rows> {
    assert!(seconds > 0.0 && gravity.is_finite(), "a step and a weight");
    let forward = apply_vector(rows, [0.0, 1.0, 0.0]);
    let pitch = (arc_cos(-forward[2]) - HALF_PI).store();
    let yaw = arc_tan2(-forward[0], forward[1]).store();
    let level = cos(pitch);
    if level == 0.0 {
        return None;
    }
    let along = (X87::load(speed) / level * SINKING_SHARE).store();
    let mut way = apply_vector(rows, [0.0, along, 0.0]);
    let mut sunk = *rows;
    translate(&mut sunk, way.map(|w| (X87::load(w) * seconds).store()));
    way[2] = (X87::load(way[2]) - X87::load(seconds) * gravity * NOSING_SHARE).store();
    let way = normalize_vector(way);
    let nosed = (arc_cos(-way[2]) - HALF_PI - pitch + pitch).store();
    set_orientation_ypr(&mut sunk, yaw, nosed, 0.0);
    assert!(nosed.abs() <= HALF_PI + 1.0e-5, "at most straight down");
    assert!(sunk.iter().all(|v| v.is_finite()), "a finite place");
    Some(sunk)
}

/// The action and rot timer `remains` of `class` takes this update: one transition of Generic
/// Death (`FUN_00619ff5`), `None` when it enters Dead.
fn next_action(remains: &Remains, class: &crate::classes::Class) -> Option<(u16, i32)> {
    let (action, rot) = (remains.action, remains.rot);
    let next = match action {
        crate::death::DYING => {
            let dying = class.animations[usize::from(crate::animation::DIE)];
            let frames = u32::from(dying.end).wrapping_sub(u32::from(dying.start)).wrapping_add(1);
            if frames == 1 { (crate::death::RESOURCES_ROTTING, 0) } else { (action, rot) }
        }
        crate::death::RESOURCES_ROTTING if crate::units::made_amount(class) == 0 => {
            (crate::death::UNIT_ROTTING, class.rot_milliseconds.max(0))
        }
        crate::death::UNIT_ROTTING if rot == 0 => return None,
        _ => (action, rot),
    };
    assert!(crate::death::in_family(next.0), "the death family keeps it");
    assert!(next.1 >= 0, "a timer at or above 0");
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A projectile class with a one-frame death and `rot` milliseconds of rot.
    fn class(rot: i32) -> crate::classes::Class {
        crate::classes::Class { rot_milliseconds: rot, ..Default::default() }
    }

    /// Generic Death on a projectile's remains, one transition an update: Dying to
    /// ResourcesRotting (a one-frame death), to UnitRotting with the class's rot time, held
    /// there until the timer is 0, then Dead.
    #[test]
    fn remains_rot_one_transition_an_update() {
        let class = class(1000);
        let dying = Remains { action: crate::death::DYING, ..Default::default() };
        let next = next_action(&dying, &class).unwrap();
        assert_eq!(next, (crate::death::RESOURCES_ROTTING, 0));
        let rotting = Remains { action: next.0, rot: next.1, ..dying };
        assert_eq!(next_action(&rotting, &class), Some((crate::death::UNIT_ROTTING, 1000)));
        let timed = Remains { action: crate::death::UNIT_ROTTING, rot: 50, ..dying };
        assert_eq!(next_action(&timed, &class), Some((crate::death::UNIT_ROTTING, 50)));
        let done = Remains { rot: 0, ..timed };
        assert_eq!(next_action(&done, &class), None, "UnitRottedAway: Dead");
    }

    /// A death animation longer than one frame never ends, as the projectile's update never
    /// advances it; a class that holds a resource never rots it away.
    #[test]
    fn a_long_death_or_a_resource_keeps_them() {
        let mut long = class(0);
        long.animations[usize::from(crate::animation::DIE)].end = 3;
        let dying = Remains { action: crate::death::DYING, ..Default::default() };
        assert_eq!(next_action(&dying, &long), Some((crate::death::DYING, 0)));
        let rotting = Remains { action: crate::death::RESOURCES_ROTTING, ..dying };
        let holding = crate::classes::Class {
            unit_class: 1,
            resource_type: 1,
            resource_amount: 5,
            ..class(0)
        };
        assert_eq!(crate::units::made_amount(&holding), 5, "made holding it");
        assert_eq!(next_action(&rotting, &holding), Some((crate::death::RESOURCES_ROTTING, 0)));
    }

    /// Remains take their turns in their places on the active list, back to front (a landed
    /// projectile is still a unit on `UpdateActiveUnits_00547aad`'s list): the walk's order
    /// lists them by their shots' stamps, whatever order the table holds them in, and a step
    /// gives each one turn, the one reaching Dead leaving the table after the walk.
    #[test]
    fn remains_take_their_turns_in_their_places() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let dying = Remains { class: 1, action: crate::death::DYING, ..Remains::default() };
        let newer = Remains { id: 7, activation: 9, ..dying };
        let older = Remains { id: 8, activation: 3, ..dying };
        world.remains[..2].copy_from_slice(&[newer, older]);
        world.remains_count = 2;
        let mut order = [(0, 0); REMAINS_MAX];
        assert_eq!(world.remains_order(&mut order), 2);
        assert_eq!(order[..2], [(3, 8), (9, 7)], "front to back by stamp");
        world.step();
        assert!(world.remains().iter().all(|r| r.action != crate::death::DYING), "each moved on");
        assert!(world.remains().iter().all(|r| !r.gone), "none left marked");
    }

    /// A torpedo aground that reaches Dead in the units' walk is only queued for delete: until
    /// the tick's deletions (`DeleteQueuedUnits` 0055f947) it is on its tile, its hit point
    /// left, where 0062e5d2 answers "stays" to a computer player's building. Party game 7077
    /// parted at tick 39,521: the port put a guard tower on a tile where the original's search
    /// (00466ed4) met such a torpedo and went on to the next.
    #[test]
    fn a_dead_torpedo_holds_its_tile_until_the_tick_s_deletions() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(2);
        // At war: a friend's would count as able to move aside.
        world.set_war(1, 2, true);
        let tile = (6, 6);
        let rotted = Remains {
            id: 2 << 24 | 9,
            owner: 2,
            class: 1,
            hit_points: 1,
            tile,
            action: crate::death::UNIT_ROTTING,
            activation: 3,
            ..Remains::default()
        };
        world.remains[0] = rotted;
        world.remains[1] = Remains { id: 2 << 24 | 10, hit_points: 0, ..rotted };
        world.remains_count = 2;
        let blocked = |world: &World<'_>| world.tile_blocked((6, 6), (1, 4), false);
        assert!(blocked(&world), "it lies there, not under way");
        world.remains_turn(rotted.id);
        world.remains_turn(2 << 24 | 10);
        world.clear_gone_remains();
        assert!(world.remains().is_empty(), "both Dead");
        assert_eq!(world.projectiles_on((6, 6)), 2, "and on the tile's list");
        assert!(blocked(&world), "the one with a hit point in the way");
        world.delete_queued();
        assert_eq!(world.projectiles_on((6, 6)), 0, "deleted");
        assert!(!blocked(&world), "the tile is free");
    }

    /// A projectile a load left hanging (its target saved dead) stays where it is, tick after
    /// tick, and counts in the checksum with its hit points and tile, as neoee-31-auto's two do;
    /// its words round-trip.
    #[test]
    fn a_hanging_projectile_stays_in_the_checksum() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let without = world.projectiles_term();
        let hanging = Remains {
            id: 0x0200_02b7,
            owner: 1,
            class: 1,
            hit_points: 1,
            tile: (3, 4),
            action: HANGING,
            rot: 750,
            rows: crate::models::oriented(0.5, -0.25, 0.0, [3.5, 4.5, 0.5]),
            speed: 2.08,
            activation: 5,
            ..Remains::default()
        };
        (world.remains[0], world.remains_count) = (hanging, 1);
        (0..50).for_each(|_| world.step());
        assert_eq!(world.remains(), [hanging], "nothing of it changes");
        assert_eq!(world.projectiles_term().wrapping_sub(without), 1 + 3 + 4);
        let read = Remains::from_words(hanging.words()).expect("remains");
        assert_eq!((read.action, read.rot, read.speed), (HANGING, 750, 2.08));
    }

    /// The words round-trip, and words that are no remains' are refused.
    #[test]
    fn remains_words_round_trip() {
        let remains = Remains {
            id: 0x0200_0031,
            owner: 2,
            class: 98,
            hit_points: 0,
            tile: (14, 9),
            action: crate::death::UNIT_ROTTING,
            rot: 750,
            war: crate::shots::WAR_LAUNCHED,
            rows: crate::models::oriented(0.5, -0.25, 0.0, [14.5, 9.5, -0.5]),
            speed: 2.5,
            list_place: 0,
            activation: 0,
            gone: false,
            landed: Shot::default(),
        };
        assert_eq!(Remains::from_words(remains.words()), Some(remains));
        let mut too_many = remains.words();
        too_many[1] |= 4 << 24;
        assert_eq!(Remains::from_words(too_many), None, "two goals at most");
        let mut dead = remains.words();
        dead[5] = u32::from(crate::death::DEAD);
        assert_eq!(Remains::from_words(dead), None, "Dead leaves nothing");
        let mut nowhere = remains.words();
        nowhere[11] = f32::NAN.to_bits();
        assert_eq!(Remains::from_words(nowhere), None, "a place is a number");
    }

    /// A step through water (005508bc) of a level projectile heading +y at 10 tiles a second
    /// goes a tenth of that, 0.05 tiles in 50 ms, at its height, and noses down by the arc
    /// tangent of `0.05 · gravity · 0.2` over its way of 1; the next step so goes down too, at
    /// the same share of its level speed.
    #[test]
    fn a_projectile_in_water_goes_on_and_noses_down() {
        let rows = crate::models::oriented(0.0, 0.0, 0.0, [4.5, 4.5, -0.1]);
        let first = sink(&rows, 10.0, 10.0, 0.05).unwrap();
        assert!((first[7] - 4.55).abs() < 1.0e-5 && first[3] == 4.5, "{first:?}");
        assert!((first[11] + 0.1).abs() < 1.0e-5, "level for the first step: {first:?}");
        let forward = apply_vector(&first, [0.0, 1.0, 0.0]);
        assert!((forward[2] + 0.0995).abs() < 1.0e-3, "a slope of a tenth: {forward:?}");
        let second = sink(&first, 10.0, 10.0, 0.05).unwrap();
        assert!((second[7] - 4.6).abs() < 1.0e-4, "its level speed kept: {second:?}");
        assert!((second[11] + 0.105).abs() < 1.0e-4, "and down its slope: {second:?}");
        // Straight down, its level speed is spread over a cosine near 0 or at it.
        let down = crate::models::oriented(0.0, -HALF_PI, 0.0, [4.5, 4.5, -0.1]);
        assert!(sink(&down, 0.0, 10.0, 0.05).is_none_or(|r| r[7] == 4.5), "nowhere at 0");
    }

    /// Only Dying sinks: an arrow's remains in water, whose one-frame death leaves Dying at
    /// their next turn, stand still from then on, as ResourcesRotting's entry (0061ad41) sets a
    /// physics action that moves nothing.
    #[test]
    fn remains_that_rot_no_longer_sink() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.shape(|_, _| -2.0);
        fixture.classes[3].acceleration = 4.0;
        fixture.classes[3].rot_milliseconds = 10_000;
        fixture.classes[3].resource_amount = 0;
        let mut world = fixture.world(7);
        let rows = crate::models::oriented(0.0, -0.1, 0.0, [4.5, 4.9, -0.1]);
        let action = crate::death::DYING;
        let fallen = Remains {
            id: 1,
            class: 3,
            action,
            tile: (4, 4),
            rows,
            speed: 8.0,
            ..Remains::default()
        };
        (world.remains[0], world.remains_count) = (fallen, 1);
        for _ in 0..5 {
            world.step();
            let left = world.remains()[0];
            assert_ne!(left.action, crate::death::DYING, "a death of one frame");
            assert_eq!((left.rows, left.tile), (rows, (4, 4)), "where it lay");
        }
        assert_eq!(world.remains()[0].action, crate::death::UNIT_ROTTING);
    }

    /// In play, a death long enough to go on: the remains of an arrow that fell in water one
    /// tile deep move on under it and take the next tile, and stop at the bottom; on dry ground,
    /// at the same height, they stay; a missile's stay too. A save taken while they sink loads
    /// into a world that runs the same.
    #[test]
    fn remains_sink_until_the_bottom() {
        extern crate std;
        let sea = || {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.shape(|_, _| -0.2);
            fixture.classes[3].acceleration = 4.0;
            fixture.classes[3].rot_milliseconds = 10_000;
            fixture.classes[3].animations[usize::from(crate::animation::DIE)].end = 3;
            fixture
        };
        let mut fixture = sea();
        let mut world = fixture.world(7);
        let place = |z: f32| crate::models::oriented(0.0, -0.1, 0.0, [4.5, 4.9, z]);
        let sinking = Remains {
            id: 1,
            class: 3,
            action: crate::death::DYING,
            rot: 0,
            tile: (4, 4),
            rows: place(0.0),
            speed: 8.0,
            ..Remains::default()
        };
        let aground = Remains { id: 2, rows: place(-0.2), ..sinking };
        let missile = Remains { id: 3, rows: [0.0; 12], speed: 0.0, ..sinking };
        world.remains[..3].copy_from_slice(&[sinking, aground, missile]);
        world.remains_count = 3;
        for _ in 0..4 {
            world.step();
        }
        assert_eq!(world.remains()[0].tile, (4, 5), "carried on to the next tile");
        assert!(world.remains()[0].rows[11] < 0.0, "and under");
        assert_eq!(world.remains()[1], Remains { rot: world.remains()[1].rot, ..aground });
        assert_eq!(world.remains()[2].tile, (4, 4), "a missile's slot is empty");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        for _ in 0..60 {
            world.step();
        }
        let rested = world.remains()[0].rows;
        assert!(rested[11] <= -0.2, "met the bottom: {rested:?}");
        world.step();
        assert_eq!(world.remains()[0].rows, rested, "and stays");
        let mut other = sea();
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for _ in 0..61 {
            loaded.step();
        }
        crate::digest::assert_alike(&loaded, &world);
    }

    /// A projectile more than can fly in a tick stops the game: left out, it would be off its
    /// tile and its owner's list before the tick's deletions.
    #[test]
    #[should_panic(expected = "the projectiles leaving are full")]
    fn a_projectile_leaving_past_the_last_place_stops_the_game() {
        let mut leaving = Leaving::NONE;
        for _ in 0..=LEAVING_MAX {
            leaving.push(Left::NONE);
        }
    }
}

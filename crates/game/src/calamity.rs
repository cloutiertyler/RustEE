//! Calamities (`EECalamityManager`, `notes/calamities.md`): powers a prophet casts on a place,
//! paid from its power, each living for a while and acting every tick. The earthquake and the
//! famine so far.
//!
//! A cast is an ordered command naming a caster, the power's tech and a tile. The first unit of
//! the player's selection that may cast it (`World::casters`) does: alive, a producer of the
//! tech, holding the power's cost, for a tile and target the class accepts. The cost is paid at
//! the cast.
//!
//! The earthquake (`EECCEarthquake`, `notes/calamities.md` 4.2) starts once its first shock
//! reaches the place (the caster's distance over the second graphic's lifetime × 0.01 tiles a
//! second), then lays its cracks (two draws each, `crate::calamity_quake`), and grows from
//! nothing to the first graphic's radius over that graphic's lifetime, its reach each tick the
//! one before it. Each time its pulse accumulator passes the pulse it damages every living unit
//! of its affected set within the radius by `trunc(variant factor × damage × pulses)`, sparing
//! those an area effect makes immune to calamities. Its shake draws once a tick from the cast
//! but the first tick. It ends when the radius's growth is over.
//!
//! The famine (`EECCLeprosy`, `notes/calamities.md` 4.7) makes two draws for each tile within its
//! radius when cast, waits out its first graphic's lifetime, then infects the living units of
//! its set within the radius (sparing immune ones). Its damage clock (`FUN_004a8017`) adds each
//! tick's milliseconds and takes off whole periods rounded to nearest, so a blow lands half a
//! period early; each blow takes `min(damage × periods, hit points − 1)` from every infected
//! unit when that is more than 1: famine never kills. It ends at its record's duration.
//!
//! The plague (`EECCPlague`, `notes/calamities.md` 4.6, 5) is cast on a unit, which it infects.
//! Every second it tries to spread: for each infected unit, in order, each unit of its set in
//! the square of its spread radius around it costs one draw, and is caught when the draw is at
//! most the chance (the chance per second × the seconds since the last try) and it lies within
//! the radius; the caught are then infected unless immune. Its damage clock works as the
//! famine's, and each blow takes `damage × periods` from every infected unit: plague kills.
//! It ends at its record's duration.
//!
//! Fire (`EECCFire`, `notes/calamities.md` 4.5) is a contagion like the plague, cast on a unit,
//! with three differences: each unit it catches takes at once its share of its maximum hit
//! points (half, rounded); it tries to spread on its damage period (4000 ms); and it never
//! spreads to a unit hostile to the burning one.
//!
//! The hurricane and the anti-matter storm (`EECCHurricane`, `notes/calamities.md` 4.3) are cast
//! on a place (the hurricane on water only). After their first graphic they spawn their storm
//! unit there for the caster's player; the storm moves by its own behavior, and the calamity
//! follows it. Each time its pulse accumulator reaches the pulse, every unit of its set within
//! the damage radius plus the unit's own radius, owned by a player the caster is at war with
//! and not by nature, loses `damage × pulses` unless immune. At its duration the storm is
//! killed.
//!
//! The Shield Battery (`EECCMorale`, `notes/calamities.md` 4.8) is cast on a unit: after its
//! first graphic it raises the unit's morale counter until it ends, and a unit so held loses
//! 80% of the damage it takes. Battle cries and the Ion Pulse Cannon (`EECCAEExtraDamage`) are
//! cast on a place: after their graphics, every unit of their set standing within their radius
//! in tiles of the place's tile, owned by a player the caster is at war with, has its morale
//! lowered until the cry ends, and takes 60% more damage. A unit that dies is let go.
//!
//! A unit may cast a power when its object is one of the power's tech's producers
//! (`UnitMayCast_005befcb`, read from the disassembly: a find of the object id in the node's
//! producer list, as the cast commands call it); only a prophet adds its own range to the
//! power's.
//!
//! The prophets' calamity damage is the original's kind 2, which skips morale; the mech
//! powers' is kind 3, which goes through it (`notes/calamities.md` 6).
//!
//! The volcano (`EECCVolcano`, `notes/calamities.md` 4.4) is cast on a place whose footprint
//! lies on the map. After its first graphic's delay it raises the volcano object there for the
//! caster's player and moves the mobile units on the footprint off it; the volcano object then
//! throws lava by its own script (`ChooseRandomVolcanoTarget`, [`World::choose_lava_target`]):
//! a point two draws away, between its inner and outer radius, and an ordinary shot there that
//! spares units immune to calamities. At its duration the volcano is killed.
//!
//! The Resonator (`EECCAreaEffect`, `notes/calamities.md` 4.8) is cast on a place: after its
//! first graphic it afflicts the hostile units of its set within its square, as a battle cry
//! does, and each time its damage clock passes a period each of them loses its own attack ×
//! the record's factor × the periods, rounded, when that is more than 1.
//!
//! Teleport (`EECCTeleport`, `notes/calamities.md` 4.9) is cast on a place: the caster stands
//! frozen while its first graphic plays, then leaves the map; at the duration less that time it
//! comes back on the first free tile within the record's radius of the place (or else of where it
//! left), keeping the record's share of its hit points (at least 1), or dies with no room. Time
//! Warp (`EECCTimeWarp`) is cast on a unit: it freezes the unit and records its tile, lifts it
//! off the map after its second graphic, puts it back near that tile at the duration less that
//! time (or kills it with no room), and at its end lets it go idle. Either ends early when its
//! unit dies.
//!
//! A cast by a scripted caster goes through its cast goal (`crate::behavior::casts`): it walks
//! into range, faces and casts. An unscripted caster casts at once when in range and is refused
//! otherwise, and the cast does not come from the player's selection. A building's garrison is
//! not hit separately.

use crate::group_move::MEMBERS_MAX;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The most calamities alive at once: the original's list grows without a bound
/// (`EEPCalamityHelper`), so past this one the game stops. The recorded games have three at most,
/// and a unit counts those that hold it in a byte.
pub const CALAMITIES_MAX: usize = 128;
/// The most `dbcalamity` records.
pub const CALAMITY_CLASSES_MAX: usize = 32;
/// The kind `EECalamityManager` builds an earthquake for.
pub const KIND_EARTHQUAKE: i32 = 3;
/// The kind it builds a famine (`EECCLeprosy`) for.
pub const KIND_FAMINE: i32 = 8;
/// The kind it builds a plague (`EECCPlague`) for.
pub const KIND_PLAGUE: i32 = 7;
/// The kind it builds a fire (`EECCFire`) for.
pub const KIND_FIRE: i32 = 10;
/// The kind it builds a hurricane (`EECCHurricane`) for: the hurricane and the anti-matter storm.
pub const KIND_HURRICANE: i32 = 4;
/// The kind it builds a Shield Battery (`EECCMorale`) for.
pub const KIND_MORALE: i32 = 13;
/// The kind it builds battle cries and the Ion Pulse Cannon (`EECCAEExtraDamage`) for.
pub const KIND_EXTRA_DAMAGE: i32 = 17;
/// The kind it builds a volcano (`EECCVolcano`) for.
pub const KIND_VOLCANO: i32 = 9;
/// The kind it builds the Resonator (`EECCAreaEffect`) for.
pub const KIND_AREA_EFFECT: i32 = 16;
/// The kind it builds Time Warp (`EECCTimeWarp`) for.
pub const KIND_TIME_WARP: i32 = 14;
/// The kind it builds Teleport (`EECCTeleport`) for.
pub const KIND_TELEPORT: i32 = 15;
/// Teleport's tech, which every selected caster casts (`EEMCastCalamity::Execute` 004b455d).
const TELEPORT_TECH: i32 = 0x77c;
/// Teleport's wait without a first graphic (`EECCTeleport` init 004ac22b sets `+0x40` to 2000).
const TELEPORT_WAIT_MILLISECONDS: u32 = 2000;
/// Time Warp's wait without a second graphic (`EECCTimeWarp` init 004aca28 sets `+0x48` to 3000).
const TIME_WARP_WAIT_MILLISECONDS: u32 = 3000;
/// The volcano's lava (`dbobjects` 367, "Volcano - Projectile"): its hits spare units immune
/// to calamities (`EEUnitClass_cpp_0061de61`, `EEUnitClass_cpp_0061dae6`).
pub const LAVA_OBJECT: i32 = 367;
/// An area effect with no first graphic infects at 600 ms (`EECCAreaEffect::InitializeFromData`
/// 004a9bb2).
const AREA_EFFECT_WAIT_MILLISECONDS: u32 = 600;
/// The most tries for a lava point on the map; the original retries without a bound.
const LAVA_TRIES_MAX: u32 = 64;
/// Milliseconds to seconds (`DAT_00826808`).
const SECONDS: f32 = 0.001;
/// How often a plague tries to spread (its functor's slot 6).
pub const PLAGUE_SPREAD_MILLISECONDS: u32 = 1000;
/// The most units one calamity afflicts at once: the original's list is a vector, so past this
/// the game stops. A plague in the user's saves holds 110, and one can pass over every unit of a
/// crowded map.
pub const INFECTED_MAX: usize = 2048;
/// The prophets' unit set: a power cast from one of them reaches as far as its own range.
pub const PROPHET_SET: i32 = 145;

/// One `dbcalamity` record as the port runs it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Class {
    /// The class the original builds (3 earthquake, 8 famine); 0 for a record the port does
    /// not run.
    pub kind: i32,
    /// Power taken from the caster.
    pub cost: u32,
    /// The units it affects (a `dbunitset` position).
    pub unit_set: i32,
    /// Its own reach in tiles, added to a prophet's range.
    pub range: f32,
    /// Whether units an area effect makes immune are spared.
    pub respects_immunity: bool,
    /// Damage per pulse.
    pub damage: f32,
    /// The game variant's factor on the earthquake's damage (`calamity_damage_factor`),
    /// multiplied with the damage and the pulses on the stack (004aa748); 0 for other kinds.
    pub damage_factor: f32,
    pub pulse_milliseconds: u32,
    pub cracks: u32,
    /// How far it reaches in tiles: the earthquake's first graphic's radius, the famine's own.
    pub radius: f32,
    /// How long the earthquake grows: its first graphic's lifetime (ms).
    pub growth_milliseconds: u32,
    /// The second graphic's lifetime: its first shock travels lifetime × 0.01 tiles a second.
    pub travel_lifetime: u32,
    /// The famine's life (the record's duration) and its wait before it strikes (its first
    /// graphic's lifetime), in ms.
    pub duration_milliseconds: u32,
    pub wait_milliseconds: u32,
    /// The plague's spread: its radius in tiles and its chance per second.
    pub spread_radius: f32,
    pub spread_chance: f32,
    /// A contagion's spread period (ms), the percentage of a unit's maximum hit points it takes
    /// when caught (fire's 50), and whether it spares units hostile to the source (fire).
    pub spread_milliseconds: u32,
    pub infection_percent: i32,
    pub spare_hostile: bool,
    /// The unit a hurricane spawns (a `dbobjects` position, -1 for none), and whether it must
    /// be cast on water.
    pub object: i32,
    pub water_only: bool,
    /// Whether a morale calamity raises its unit's morale (record byte 0xcd, the Shield
    /// Battery's 1) rather than lowering it.
    pub raises_morale: bool,
    /// The volcano's lava lands between this many tiles (record 0xc0) and `radius` (0xc4).
    pub inner_radius: f32,
    /// The share of its hit points a teleported unit keeps (record 0x64, `+0x38`).
    pub hit_point_share: f32,
    /// Whether the record names a first graphic (class `+0x28`), without which an area
    /// effect's `Begin` fails.
    pub first_graphic: bool,
    /// The hurricane's map margin (record `amount_6`, class `+0x40`): the half-side whose
    /// half-diagonal must stay on the map around the cast tile (`crate::calamity_sites`).
    pub margin_tiles: u32,
    /// The earthquake's shake period in seconds (`+0x4c`,
    /// [`crate::calamity_quake::shake_period`]).
    pub shake_period: f32,
    /// The radius of the graphic whose height `Begin` lifts the calamity by (the graphic's
    /// `+0x18`, `dbgfxeffects` 0x7c): the hurricane's second graphic's (`EECCHurricane::Begin`
    /// 004aad1c), the volcano's first's (`EECCVolcano::Begin` 004ad79f); 0 for the others.
    pub begin_height: f32,
}

/// A calamity in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calamity {
    /// Its `dbcalamity` position.
    pub class: u8,
    /// Its identity for the game: how many calamities began before it (`World::calamity_serial`
    /// when it was added), so no other calamity in play shares it. The original tells its
    /// instances apart by their addresses; the view keys a calamity's sounds and graphics by
    /// this, as a hurricane's point moves with its storm **[port]**.
    pub serial: u32,
    pub player: u8,
    pub caster: u32,
    pub x: f32,
    pub y: f32,
    /// Milliseconds since the cast (`+0x68`), the step's `f32` milliseconds (`EEPhysics+0x98`)
    /// summed, each sum stored; and the **seconds** before an earthquake's first shock arrives
    /// (`+0x60`); for Time Warp the yaw its unit was lifted with, which is there too
    /// (`crate::displace`).
    pub elapsed: f32,
    pub delay: f32,
    /// The damage pulse's accumulator, in whole milliseconds (`+0x78`).
    pub pulse: i32,
    /// The earthquake has laid its cracks; the famine has struck.
    pub cracked: bool,
    /// The famine's damage clock in ms (`+0x70`): negative after a blow that landed early.
    pub clock: f32,
    /// The units it afflicts, in the order they were struck.
    pub infected: [u32; INFECTED_MAX],
    pub infected_count: u16,
    /// The plague's spread clock and the milliseconds since it last tried (`+0x20`, `+0x24`).
    pub spread_clock: f32,
    pub since_spread: f32,
    /// The hurricane's storm unit or the volcano, once spawned (`u32::MAX` before or without
    /// one).
    pub storm: u32,
    /// Where Teleport's caster left the map (`body+0xdc`, `+0xe0`), the tile Time Warp's unit
    /// stood on when cast (`+0x3c`, `+0x40`), or where the earthquake's caster stood as it cast,
    /// whence `Begin` (004a9fb6) sends its second graphic to the point.
    pub home: (f32, f32),
    /// Teleport's caster or Time Warp's unit is back on the map (flag `+0x8d`).
    pub returned: bool,
    /// Ended before its duration: its unit died or was gone (`+0x7c` = -1, `Update` returning
    /// 7).
    pub ended: bool,
    /// The earthquake's cracks and shake ([`crate::calamity_quake`]).
    pub quake: crate::calamity_quake::Quake,
    /// The height `Begin` records (`+0x64`): the hurricane's storm rises that high above its
    /// point (`SpawnStormUnit_004aad83`) and its casting graphic is drawn there; the volcano's
    /// is the highest ground around it plus its rising graphic's radius ([`World::begin`]). For
    /// Time Warp, how high above the ground its unit stood as it was lifted (`+0x5c`,
    /// `crate::displace`).
    pub height: f32,
}

impl Default for Calamity {
    fn default() -> Calamity {
        let calamity = Calamity {
            class: 0,
            serial: 0,
            player: 0,
            caster: 0,
            x: 0.0,
            y: 0.0,
            elapsed: 0.0,
            delay: 0.0,
            pulse: 0,
            cracked: false,
            clock: 0.0,
            infected: [0; INFECTED_MAX],
            infected_count: 0,
            spread_clock: 0.0,
            since_spread: 0.0,
            storm: u32::MAX,
            home: (0.0, 0.0),
            returned: false,
            ended: false,
            quake: crate::calamity_quake::Quake::NONE,
            height: 0.0,
        };
        assert!(calamity.afflicted().is_empty(), "nothing afflicted yet");
        assert_eq!(calamity.storm, u32::MAX, "no storm before its wait");
        calamity
    }
}

impl Class {
    /// How fast an earthquake grows in tiles a second (`+0x60`) and for how many seconds
    /// (`+0x44`), as `EECCEarthquake::InitializeFromData` (004aa312) keeps them: the lifetime ×
    /// 0.001 stored, and the radius over that product still on the stack.
    fn growth(&self) -> (f32, f32) {
        let seconds = X87::load_double(f64::from(self.growth_milliseconds.max(1))) * SECONDS;
        let speed = (X87::load(self.radius) / seconds).store();
        assert!(speed.is_finite() && speed >= 0.0, "it grows or stands");
        assert!(seconds > 0.0, "a growth of some time");
        (speed, seconds.store())
    }

    /// Whether it is cast on a unit (class slot 5 returning 3): the plague, fire and the
    /// Shield Battery; the others are cast on a place.
    pub fn on_unit(&self) -> bool {
        let on_unit = matches!(self.kind, KIND_PLAGUE | KIND_FIRE | KIND_MORALE | KIND_TIME_WARP);
        assert!(!on_unit || self.kind != 0, "a ported class");
        assert!(!on_unit || !self.water_only, "a unit is not a stretch of water");
        on_unit
    }
}

impl Calamity {
    /// How far it reaches now, in tiles: from nothing at the first shock to the class's radius.
    pub fn radius(&self, class: &Class) -> f32 {
        let radius = self.radius_at(self.elapsed, class);
        assert!(radius <= class.radius, "never past the full reach");
        assert!(radius >= 0.0, "nothing before the first shock");
        radius
    }

    /// How far it reached when `elapsed` milliseconds had passed since the cast
    /// (`EECCEarthquake::Update` 004aa638): the seconds past the delay on the stack times the
    /// class's `+0x60` (the radius over the growth's seconds, stored), held from nothing to the
    /// radius and stored.
    pub fn radius_at(&self, elapsed: f32, class: &Class) -> f32 {
        let (speed, _) = class.growth();
        let grown = (X87::load(elapsed) * SECONDS - self.delay) * speed;
        let radius = if grown >= class.radius { class.radius } else { grown.store().max(0.0) };
        assert!(radius >= 0.0 && radius <= class.radius, "between nothing and the full reach");
        assert!(radius.is_finite(), "a reach");
        radius
    }

    /// Adds a tick of `milliseconds` to the time since the cast, the sum stored
    /// (`AdvanceElapsedTime` 004a8815).
    pub(crate) fn advance(&mut self, milliseconds: f32) {
        assert!(milliseconds > 0.0, "time runs forward");
        self.elapsed = (X87::load(self.elapsed) + milliseconds).store();
        assert!(self.elapsed > 0.0, "time has passed");
    }

    /// Whether at least `milliseconds` have passed since the cast.
    pub(crate) fn reached(&self, milliseconds: u32) -> bool {
        assert!(self.elapsed >= 0.0, "time since the cast");
        f64::from(self.elapsed) >= f64::from(milliseconds)
    }

    /// The whole milliseconds since the cast, for the view.
    pub fn elapsed_milliseconds(&self) -> u32 {
        assert!(self.elapsed >= 0.0 && self.elapsed.is_finite(), "time since the cast");
        u32::try_from(X87::load(self.elapsed).truncate()).expect("not negative")
    }

    /// Afflicts unit `id`, the last of its list.
    fn infect(&mut self, id: u32) {
        let held = usize::from(self.infected_count);
        self.infected[crate::room::place("units a calamity afflicts", held, INFECTED_MAX)] = id;
        self.infected_count += 1;
        assert_eq!(self.afflicted().last(), Some(&id), "at the end");
    }

    /// The units it afflicts.
    pub fn afflicted(&self) -> &[u32] {
        assert!(usize::from(self.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(self.storm == u32::MAX || self.cracked, "a storm or volcano comes after its wait");
        &self.infected[..usize::from(self.infected_count)]
    }

    /// Whether it is over: the earthquake when its own update has said so ([`World::quake`]),
    /// every other class at its record's duration (`AdvanceElapsedTime` 004a8815).
    pub fn over(&self, class: &Class) -> bool {
        assert!(class.kind != 0, "a ported class");
        assert!(self.elapsed >= 0.0, "time since the cast");
        if self.ended || class.kind == KIND_EARTHQUAKE {
            return self.ended;
        }
        if class.kind == KIND_VOLCANO {
            // `EECCVolcano::Update` (004ade18) ends once elapsed time is past the duration.
            return f64::from(self.elapsed) > f64::from(class.duration_milliseconds);
        }
        self.reached(class.duration_milliseconds)
    }
}

/// The class's pulse in whole milliseconds, at least one **[port: 0 divides in the original]**.
fn whole_pulse(class: &Class) -> i32 {
    let pulse = i32::try_from(class.pulse_milliseconds.clamp(1, 1_000_000)).expect("clamped");
    assert!(pulse >= 1, "it divides");
    assert!(pulse <= 1_000_000, "a bounded pulse");
    pulse
}

/// A hurricane's accumulator after a tick, and the pulses that fall (004ab0f0 to 004ab2f6):
/// `held` whole milliseconds and the tick's `f32` are summed and stored; at `pulse` or past,
/// as many pulses fall as the stored quotient rounds to, and the rest is rounded back.
fn storm_pulse((held, tick): (i32, f32), pulse: i32) -> (i32, u32) {
    assert!(pulse >= 1 && tick > 0.0, "a pulse and a tick");
    #[allow(clippy::cast_precision_loss, reason = "under a million")]
    let (held, period) = (held as f32, pulse as f32);
    let sum = (X87::load(held) + tick).store();
    if sum < period {
        return (crate::scalar::round_ties_even(sum).min(pulse - 1), 0);
    }
    let pulses = crate::scalar::round_ties_even((X87::load(sum) / period).store());
    #[allow(clippy::cast_precision_loss, reason = "a few pulses")]
    let rest = -(X87::load(period) * pulses as f32 - sum);
    let rest = crate::scalar::round_ties_even(rest.store());
    assert!(rest < pulse, "the remainder");
    (rest, u32::try_from(pulses).expect("past a pulse"))
}

/// An earthquake's blow for `pulses` pulses (`EECCEarthquake::Update` 004aa748 to 004aa752):
/// `fld` the variant's factor, `fimul` the damage, `fimul` the pulses, `_ftol` of the
/// unrounded product. Held under a million, as every blow is.
fn quake_blow(class: &Class, pulses: u32) -> u32 {
    assert!(class.damage_factor >= 0.0 && class.damage >= 0.0, "nothing negative");
    let product =
        X87::load(class.damage_factor) * class.damage * X87::load_double(f64::from(pulses));
    let blow = if product < 1_000_000.0 { product.truncate() } else { 1_000_000 };
    assert!((0..=1_000_000).contains(&blow), "a bounded blow");
    u32::try_from(blow).expect("not negative")
}

/// The blow of a contagion that takes `percent` of the maximum hit points of a unit of class
/// `kind` as it catches it (`EEFireFunctor`'s slot 10, 004af9a3 to 004af9c5): the percentage
/// times 0.01 stays on the stack, times the maximum, stored once and rounded to nearest.
fn infection_blow(percent: i32, kind: &crate::classes::Class) -> u32 {
    assert!((0..=100).contains(&percent), "a percentage");
    let maximum = X87::load_double(f64::from(kind.hit_points));
    let blow = (X87::load_double(f64::from(percent)) * 0.01f32 * maximum).store();
    let blow = crate::scalar::round_ties_even(blow.clamp(0.0, 1.0e6));
    assert!(blow >= 0, "a blow takes hit points");
    u32::try_from(blow).expect("clamped to a positive range")
}

/// The whole periods a contagion's damage clock has passed this tick (the functors' clocks,
/// `AccumulateDamageTime_004a7547`, `EEFireFunctor::AdvanceDamageClock` 004af8e4,
/// `EELeprosyFunctor::AdvanceDamageClock` 004afab6, then `FUN_004a8017`): it sets the period,
/// adds the tick and takes off the periods rounded to nearest, so a blow lands half a period
/// early and the clock can go negative. With a period of 0 it counts none and leaves the clock
/// to run on. The clock, the quotient and the remainder are each stored as an `f32`.
fn damage_periods(calamity: &mut Calamity, class: &Class, tick: f32) -> u32 {
    calamity.clock = (X87::load(tick) + calamity.clock).store();
    if class.pulse_milliseconds == 0 {
        assert!(tick >= 0.0, "time runs forward");
        return 0;
    }
    #[allow(clippy::cast_precision_loss, reason = "held under 2^24, so exact")]
    let period = class.pulse_milliseconds.min(1_000_000) as f32;
    let periods = crate::scalar::round_ties_even((X87::load(calamity.clock) / period).store());
    #[allow(clippy::cast_precision_loss, reason = "a few periods")]
    let taken = X87::load(periods as f32) * period;
    calamity.clock = (-(taken - calamity.clock)).store();
    assert!(periods >= 0, "time runs forward");
    assert!(calamity.clock.abs() <= period, "within a period");
    u32::try_from(periods).expect("not negative")
}

/// The first shock's delay in seconds over `distance` tiles: `BeginEarthquake_004a9fb6` divides
/// the distance, still on the stack, by the class's `+0x64` (the second graphic's lifetime ×
/// 0.01, stored by `InitializeFromData` 004aa312) into `+0x60`; none without a speed.
fn delay_seconds(distance: X87, travel_lifetime: u32) -> f32 {
    assert!(distance.double().is_finite() && distance >= 0.0, "a distance on the map");
    if travel_lifetime == 0 {
        return 0.0;
    }
    let speed = (X87::load_double(f64::from(travel_lifetime)) * 0.01_f32).store();
    let delay = (distance / speed).store();
    assert!(delay.is_finite() && delay >= 0.0, "a time");
    delay
}

/// A corner of the square `UnitsInSquareAroundUnit_004aeba5` asks for: `floor` of each
/// coordinate plus `offset`, as the original takes it (the value rounded to nearest, stepped
/// down when above), the sum exact in double as on the x87 stack.
fn square_corner(x: f32, y: f32, offset: f32) -> (i32, i32) {
    assert!(x.is_finite() && y.is_finite(), "a position");
    assert!(offset.abs() <= 16.0, "a spread radius of a few tiles");
    let floor = |at: f32| {
        let sum = f64::from(at) + f64::from(offset);
        #[allow(clippy::cast_possible_truncation, reason = "positions on a map under 512 tiles")]
        let toward_zero = sum as i32;
        if f64::from(toward_zero) > sum { toward_zero - 1 } else { toward_zero }
    };
    let corner = (floor(x), floor(y));
    assert!(f64::from(corner.0) <= f64::from(x) + f64::from(offset), "the floor");
    corner
}

/// `GE3DPoint::DistanceToSquared` (`lle` 10001dac) between two units' positions:
/// `(dx² + dy²) + dz²` on the stack, unrounded.
fn distance_squared(a: &Unit, b: &Unit) -> X87 {
    let (dx, dy, dz) = (X87::load(a.x) - b.x, X87::load(a.y) - b.y, X87::load(a.z) - b.z);
    let squared = dx * dx + dy * dy + dz * dz;
    assert!(squared.double() >= 0.0, "a square");
    assert!(squared.double() >= (dx * dx).double(), "at least the x part");
    squared
}

/// The bit a calamity of kind `kind` marks a unit with (its class's `+0x0c`): plague 1, famine
/// 2, fire 4, battle cries and the Ion Pulse Cannon 0x40, the others none.
fn affliction_bit(kind: i32) -> u8 {
    let bit: u8 = match kind {
        KIND_PLAGUE => 1,
        KIND_FAMINE => 2,
        KIND_FIRE => 4,
        KIND_EXTRA_DAMAGE => 0x40,
        _ => 0,
    };
    assert!(bit & !0x47 == 0, "one of the four");
    assert!(bit == 0 || bit.is_power_of_two(), "a bit of its own");
    bit
}

impl World<'_> {
    /// The calamities in progress, in casting order.
    pub fn calamities(&self) -> &[Calamity] {
        assert!(self.calamity_count <= CALAMITIES_MAX, "a bounded list");
        let live = &self.calamities[..self.calamity_count];
        assert!(live.iter().all(|c| usize::from(c.class) < CALAMITY_CLASSES_MAX), "known classes");
        live
    }

    /// Unit `id`'s affliction bits (the body's `+0x250`): each contagion ORs its class's bit
    /// ([`affliction_bit`]) into a unit as it takes it (`FUN_004aea34`) and clears it as it lets
    /// the unit go (`ContagionReleaseInfected_004aee1a`, from its update and its destructor). It
    /// is one field, not a count: of two plagues on a unit, the first to let it go clears the
    /// mark, though the other still holds it (004aee38). And a unit made from another takes its
    /// marks (`EEComplexUnit::CopyFrom` 005e979b): a sick unit that is converted leaves them to
    /// the new one, which no contagion may hold and nothing then clears.
    pub fn afflictions(&self, id: u32) -> u32 {
        let bits = self.unit(id).map_or(0, |unit| u32::from(unit.afflictions));
        assert!(bits & !0x47 == 0, "the four contagions' bits");
        assert!(bits == 0 || self.unit(id).is_some(), "only a unit is marked");
        bits
    }

    /// A contagion of kind `kind` has taken unit `id` (004aeaa2).
    pub(crate) fn mark_afflicted(&mut self, id: u32, kind: i32) {
        let Some(index) = self.index_of(id) else { return };
        let unit = &mut self.units[crate::map::index(index)];
        unit.afflictions |= affliction_bit(kind);
        assert!(unit.afflictions & affliction_bit(kind) == affliction_bit(kind), "marked");
        assert!(unit.id == id, "the unit named");
    }

    /// A contagion of kind `kind` has let unit `id` go (004aee38).
    pub(crate) fn unmark_afflicted(&mut self, id: u32, kind: i32) {
        let Some(index) = self.index_of(id) else { return };
        let unit = &mut self.units[crate::map::index(index)];
        unit.afflictions &= !affliction_bit(kind);
        assert!(unit.afflictions & affliction_bit(kind) == 0, "whoever else holds it");
        assert!(unit.id == id, "the unit named");
    }

    /// Marks every unit the calamities hold, as a load does: the original's saves keep no marks,
    /// and each contagion marks its own again (`FUN_004aee76`).
    pub(crate) fn mark_all_afflicted(&mut self) {
        for at in 0..self.calamity_count {
            let calamity = self.calamities[at];
            let kind = self.calamity_class(calamity.class).map_or(0, |c| c.kind);
            for id in calamity.afflicted() {
                self.mark_afflicted(*id, kind);
            }
        }
        assert!(self.calamity_count <= CALAMITIES_MAX, "a bounded list");
        assert!(self.calamity_count > 0 || self.calamities().is_empty(), "none marks nobody");
    }

    /// The class of the calamity at `dbcalamity` position `class`.
    pub fn calamity_class(&self, class: u8) -> Option<&Class> {
        let found = self.rules.catalog.calamities.get(usize::from(class));
        assert!(found.is_none_or(|c| c.radius >= 0.0), "reaches are not negative");
        assert!(found.is_none_or(|c| c.inner_radius <= c.radius), "lava lands inside its reach");
        assert!(found.is_none_or(|c| !c.water_only || !c.on_unit()), "water is a place");
        found
    }

    /// The caster and power of a cast, when the caster is the player's living unit that may
    /// cast it (`UnitMayCast_005befcb`: the tech's node lists the unit's object among its
    /// producers, as prophets their calamities and heroes their battle cries), the tech grants a
    /// calamity the port runs, and the caster holds its cost: the caster's
    /// index, and the class's position and class. Nothing asks whether the player has
    /// researched the tech: `Execute` (004b455d) reads only the node's producers (004019a1), the
    /// caster's hit points and power, and `CanCast` (004a8952). No player ever has it
    /// researched, since a node's research (005bf335) refuses a power (kind 5); whether the
    /// panel offers it (`World::available`) is the sender's test.
    fn ready_power(&self, player: u8, unit: u32, tech_id: i32) -> Option<(u32, u8, Class)> {
        let index = self.owned(player, unit)?;
        let position = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id).ok()?;
        let tech = self.rules.techs[position];
        let class_position = u8::try_from(tech.calamity).ok()?;
        let class = *self.calamity_class(class_position)?;
        let caster = self.units[crate::map::index(index)];
        let ready = class.kind != 0 && caster.mana >= class.cost && tech.produced_by(caster.class);
        assert!(caster.alive && caster.owner == player, "owned means the player's living unit");
        assert!(position < self.rules.techs.len(), "a tech of the rules");
        ready.then_some((index, class_position, class))
    }

    /// The tile tests of `CanCast` (004a8952) for a tile on the map: refused (1) when `player`
    /// has not explored it (`FUN_00404a8a`, whole-map sight counting), and blocked (2) when the
    /// class respects calamity immunity and an immunity area refuses the caster there
    /// (`FUN_00663cba(3, x, y, player)`, [`World::immune_at`]). Whether neither holds.
    pub(crate) fn cast_allowed(&self, player: u8, class: &Class, tile: (u16, u16)) -> bool {
        let explored = self.explored(player, (u32::from(tile.0), u32::from(tile.1)));
        let blocked = explored && class.respects_immunity && self.immune_at(tile, player);
        assert!(!blocked || class.respects_immunity, "only a class that respects it");
        assert!(!blocked || explored, "the explored test comes first");
        explored && !blocked
    }

    /// How far `caster` casts `class` (`EEUGCastCalamity` condition 2013): the class's range,
    /// rounded when it was loaded (`+0x1c`), plus a prophet's (`dbunitset` 145) own range,
    /// rounded.
    pub(crate) fn cast_reach(&self, caster: &Unit, class: &Class) -> f32 {
        let round = |v: f32| crate::scalar::round_ties_even(v.clamp(0.0, 100_000.0));
        let prophet = self.rules.catalog.in_set(PROPHET_SET, caster.class);
        let own = if prophet { round(self.kind(caster.owner, caster.class).range) } else { 0 };
        #[allow(clippy::cast_precision_loss, reason = "a reach of at most 200,000 tiles")]
        let reach = (round(class.range) + own) as f32;
        assert!(reach >= 0.0, "a reach is not negative");
        assert!(own == 0 || prophet, "only a prophet adds its own");
        reach
    }

    /// Starts `calamity` for the caster at `index`, paying the class's cost.
    fn start(&mut self, index: u32, calamity: Calamity, class: &Class) {
        let before = self.units[crate::map::index(index)].mana;
        assert!(before >= class.cost, "the power was checked");
        self.units[crate::map::index(index)].mana -= class.cost;
        self.append_calamity(calamity);
        assert_eq!(self.calamities().last().map(|c| c.class), Some(calamity.class), "appended");
    }

    /// Appends `calamity` to the calamities in play, last in casting order, with the next
    /// serial (`Calamity::serial`).
    pub(crate) fn append_calamity(&mut self, mut calamity: Calamity) {
        crate::room::place("calamities", self.calamity_count, CALAMITIES_MAX);
        let serial = self.calamity_serial;
        assert!(self.calamities().iter().all(|c| c.serial < serial), "serials only grow");
        calamity.serial = serial;
        self.calamity_serial = serial.wrapping_add(1);
        self.calamities[self.calamity_count] = calamity;
        self.calamity_count += 1;
        let kind = self.calamity_class(calamity.class).map_or(0, |c| c.kind);
        for id in calamity.afflicted() {
            self.mark_afflicted(*id, kind);
        }
        assert_eq!(self.calamities().last().map(|c| c.serial), Some(serial), "appended last");
    }

    /// Why `player`'s order for `unit` to cast the power of tech `tech_id` on `tile` would be
    /// ignored ([`World::order_cast`]'s tests, read without changing anything): the caster and
    /// the power as `ready_power` tests them, then the tile as the order does. `None` when the
    /// order is taken (a caster out of reach that is not scripted still does nothing).
    pub fn cast_refusal(
        &self,
        player: u8,
        unit: u32,
        tech_id: i32,
        tile: (u16, u16),
    ) -> Option<crate::refusals::Refused> {
        use crate::refusals::Refused;
        let Some(index) = self.owned(player, unit) else { return Some(Refused::NotOwned) };
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return Some(Refused::Unknown);
        };
        let tech = self.rules.techs[position];
        let found = u8::try_from(tech.calamity).ok().and_then(|p| self.calamity_class(p));
        let Some(class) = found.copied() else { return Some(Refused::Unknown) };
        let caster = self.units[crate::map::index(index)];
        let side = self.map.side();
        let refused = if class.kind == 0 {
            Some(Refused::Unknown)
        } else if caster.mana < class.cost {
            Some(Refused::NoMana)
        } else if !tech.produced_by(caster.class) {
            Some(Refused::NotProduced)
        } else if class.on_unit() {
            Some(Refused::CastOnUnit)
        } else if u32::from(tile.0) >= side || u32::from(tile.1) >= side {
            Some(Refused::OffGrid)
        } else if !self.explored(player, (u32::from(tile.0), u32::from(tile.1))) {
            Some(Refused::NotExplored)
        } else if !self.cast_allowed(player, &class, tile) {
            Some(Refused::Immune)
        } else if !self.calamity_place_fits(player, &class, tile) {
            Some(Refused::PowerSite)
        } else {
            None
        };
        assert!(caster.owner == player && caster.alive, "the sender's own living caster");
        assert!(refused.is_some() || self.ready_power(player, unit, tech_id).is_some());
        refused
    }

    /// The units an order to cast asks, in order, into `out` (`EEMCastCalamity::Execute`
    /// 004b455d): the sender's whole selection, whichever unit `named` is, as long as that one
    /// lives. With nothing selected nobody casts, though the message names a caster (oracle seed
    /// 91005, tick 4392; until 2026-12-22 the port asked the named unit).
    fn casters(&self, player: u8, named: u32, out: &mut [u32; MEMBERS_MAX]) -> usize {
        if self.unit(named).is_none_or(|unit| unit.hit_points == 0) {
            return 0;
        }
        let selected = self.moves.selected.of(usize::from(player));
        assert!(selected.len() <= MEMBERS_MAX, "a bounded selection");
        out[..selected.len()].copy_from_slice(selected);
        assert!(out[..selected.len()] == *selected, "in the selection's order");
        selected.len()
    }

    /// A command from `player`, its unit `unit` named, to cast the power that tech `tech_id`
    /// grants on `tile` (`EEMCastCalamity::Execute` 004b455d): the first selected unit that may
    /// and can casts it, so the next prophet does when the first has no power left; Teleport is
    /// cast by every one that can, each for itself. The casters then join the order's own new group
    /// ([`World::casters_join`]).
    pub(crate) fn order_cast(&mut self, player: u8, unit: u32, tech_id: i32, tile: (u16, u16)) {
        let mut asked = [0u32; MEMBERS_MAX];
        let count = self.casters(player, unit, &mut asked);
        let mut ordered = 0usize;
        for at in 0..count {
            let caster = asked[at];
            if !self.cast_by(player, caster, tech_id, tile) {
                continue;
            }
            // Those that took it gather at the front, which the loop has passed.
            asked[ordered] = caster;
            ordered += 1;
            if tech_id != TELEPORT_TECH {
                break;
            }
        }
        self.casters_join(player, &asked[..ordered]);
        assert!(ordered <= count, "each unit once");
        assert!(ordered <= 1 || tech_id == TELEPORT_TECH, "one caster but for Teleport");
    }

    /// `player`'s units `casters`, given their cast goals, in a new group of the order's own
    /// (`EEMCastCalamity::Execute` 004b455d makes an `EEActiveGroup` and moves each caster into it,
    /// `MoveUnitIntoGroup_005db455`), which keeps no formation: their goals' points are claimed
    /// in it, so a caster that boards next is refused the standing tile it has claimed (oracle
    /// mixed seed 320, tick 10,653; until 2026-12-22 the port left them in no group).
    fn casters_join(&mut self, player: u8, casters: &[u32]) {
        let mut members = [0u32; MEMBERS_MAX];
        let mut count = 0usize;
        for index in casters.iter().filter_map(|&id| self.index_of(id)) {
            assert_eq!(self.units[crate::map::index(index)].owner, player, "the player's own");
            members[count] = index;
            count += 1;
        }
        if count > 0 {
            self.group_build(player, &members[..count]);
        }
        assert!(count <= casters.len(), "each caster once");
    }

    /// [`World::order_cast`] for the one unit `unit`; whether it took the order. Refused for a
    /// tile off the map or one the class's slot 19 refuses (`crate::calamity_sites`: a
    /// hurricane's on land, near the map's edge or near a storm; a volcano's footprint off the
    /// map, on an edge or in the way). A scripted caster takes the cast goal; another casts at
    /// once when within reach.
    fn cast_by(&mut self, player: u8, unit: u32, tech_id: i32, tile: (u16, u16)) -> bool {
        let Some((index, class_position, class)) = self.ready_power(player, unit, tech_id) else {
            return false;
        };
        assert_eq!(self.units[crate::map::index(index)].owner, player, "the player's own caster");
        assert_ne!(class.kind, 0, "a ready power is one the port runs");
        let side = self.map.side();
        let (x, y) = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        // `CanCast` (004a8952), then the class's slot 19 (`FUN_004afb76`).
        let usable = !class.on_unit()
            && u32::from(tile.0) < side
            && u32::from(tile.1) < side
            && self.cast_allowed(player, &class, tile)
            && self.calamity_place_fits(player, &class, tile);
        if !usable {
            return false;
        }
        self.drop_errand(player, unit);
        self.set_pace(player, unit, 0);
        let goal = crate::behavior::casts::NO_TARGET;
        if self.order_cast_goal(index, goal, tile, class_position) {
            return true;
        }
        let caster = self.units[crate::map::index(index)];
        let (dx, dy) = (x - caster.x, y - caster.y);
        let reach = self.cast_reach(&caster, &class);
        if dx * dx + dy * dy <= reach * reach {
            self.cast_at(index, class_position, tile);
        }
        true
    }

    /// Caster `index` casts the place power at `dbcalamity` position `power` on `tile`
    /// (`Cast_0060e411`, `StartCalamityAtTile_004a8e46`): at the tile's centre, for the caster's
    /// player, paying its cost. Nothing happens without the cost or a tile on the map.
    pub(crate) fn cast_at(&mut self, index: u32, power: u8, tile: (u16, u16)) {
        let Some(class) = self.calamity_class(power).copied() else { return };
        let caster = self.units[crate::map::index(index)];
        // No record for the tile, off the grid or in its corners beyond the diamond, and the cast
        // ends before it is paid for (004a8eb0).
        let on_map = self.map.tile(u32::from(tile.0), u32::from(tile.1)).is_some();
        if !on_map || caster.mana < class.cost {
            return;
        }
        if class.kind == KIND_AREA_EFFECT && !class.first_graphic {
            // An area effect's `Begin` (004a98ed) fails without its first graphic, so
            // `BeginAndAdd` (004a9130) keeps nothing; `StartCalamityAtTile_004a8e46` returns 1
            // once the class and tile are found, whatever `Begin` said, so `Cast_0060e411`
            // spends the power **[sure]**.
            self.units[crate::map::index(index)].mana -= class.cost;
            return;
        }
        let (x, y) = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        // In space, from the caster's height to the point's (`GE3DPoint::DistanceTo` at
        // 004aa09a), the tile's lowest corner ([`World::calamity_point_height`]).
        let (column, row) = (u32::from(tile.0), u32::from(tile.1));
        let point = (x, y, self.map.lowest(column, row));
        let distance = crate::flight::distance((caster.x, caster.y, caster.z), point);
        let delay = delay_seconds(distance, class.travel_lifetime);
        let (player, caster_id) = (caster.owner, caster.id);
        let calamity = Calamity {
            class: power,
            player,
            caster: caster_id,
            x,
            y,
            delay,
            home: (caster.x, caster.y),
            ..Calamity::default()
        };
        let calamity = self.begin(calamity, &class);
        self.start(index, calamity, &class);
        if class.kind == KIND_FAMINE {
            self.lay_famine(tile, class.radius);
        }
        // Teleport's `Begin` cannot fail here: the caster is alive.
        if class.kind == KIND_TELEPORT {
            assert!(self.begin_teleport(self.calamity_count - 1), "a living caster");
        }
        assert!(self.units[crate::map::index(index)].mana < caster.mana || class.cost == 0);
    }

    /// A command from `player`, its unit `unit` named, to cast the power that tech `tech_id`
    /// grants on a unit (`aim`: its id and its tile when the order was given): the first
    /// selected unit that may and can, as [`World::order_cast`].
    pub(crate) fn order_cast_on(
        &mut self,
        player: u8,
        unit: u32,
        tech_id: i32,
        aim: (u32, (u16, u16)),
    ) {
        let mut asked = [0u32; MEMBERS_MAX];
        let count = self.casters(player, unit, &mut asked);
        let mut took = false;
        for &caster in &asked[..count] {
            took = self.cast_on_by(player, caster, tech_id, aim);
            if took {
                self.casters_join(player, &[caster]);
                break;
            }
        }
        assert!(count <= MEMBERS_MAX, "a bounded selection");
        assert!(!took || count > 0, "one of those asked");
    }

    /// [`World::order_cast_on`] for the one unit `unit` (`EECalamityManager_cpp_004a8f05`): a
    /// plague or fire, which infects the target first, a Shield Battery, which holds it, or Time
    /// Warp; whether it took the order. Refused for a target no longer listed or not of the
    /// class's set, and for a `tile` unexplored or under a calamity immunity the class respects.
    /// A scripted caster takes the cast goal; another casts at once when within reach.
    ///
    /// A target that has died but is still listed is taken: `EEMCastCalamity::Execute` (004b455d)
    /// looks it up by its id and `CanCastOnUnit_004afd31` asks its class alone, never its hit
    /// points (004aac7c). The caster turns to its goal and, finding the target destroyed, is Idle
    /// a tick later, nothing spent (LAN game of 2026-12-23, after tick 55,075: a Plague on a
    /// unit just killed).
    fn cast_on_by(
        &mut self,
        player: u8,
        unit: u32,
        tech_id: i32,
        (target, tile): (u32, (u16, u16)),
    ) -> bool {
        let Some((index, class_position, class)) = self.ready_power(player, unit, tech_id) else {
            return false;
        };
        let listed = self.unit(target).filter(|unit| !unit.deleted);
        let Some(victim) = listed.copied() else { return false };
        let side = self.map.side();
        // `CanCast` (004a8952) asks about the message's tile, wherever the target is by now,
        // then the class's slot 19 about the target.
        let usable = u32::from(tile.0) < side
            && u32::from(tile.1) < side
            && self.cast_allowed(player, &class, tile)
            && self.unit_power_takes(&class, unit, &victim);
        if !usable {
            return false;
        }
        self.drop_errand(player, unit);
        self.set_pace(player, unit, 0);
        if self.order_cast_goal(index, target, tile, class_position) {
            return true;
        }
        let caster = self.units[crate::map::index(index)];
        let (dx, dy) = (victim.x - caster.x, victim.y - caster.y);
        let reach = self.cast_reach(&caster, &class);
        if dx * dx + dy * dy <= reach * reach {
            self.cast_on(index, class_position, target);
        }
        assert_eq!(victim.id, target, "the unit named");
        assert_eq!(caster.owner, player, "the player's own caster");
        true
    }

    /// Whether unit power `class` is offered on `victim` (the unit class's slot 19 and, for the
    /// interface and the triggers **[port]**, a living victim, which the slot does not ask): a power cast on a unit, a living victim of the class's
    /// set, and for Time Warp not the caster itself (004ad25c). Whether it is immune is the
    /// tile's question (`World::cast_allowed`), not the unit's.
    pub(crate) fn unit_power_fits(&self, class: &Class, caster: u32, victim: &Unit) -> bool {
        let fits = victim.alive && self.unit_power_takes(class, caster, victim);
        assert!(!fits || victim.alive, "only the living are cast on");
        assert!(!fits || class.kind != 0, "a power the port runs");
        fits
    }

    /// [`World::unit_power_fits`] of a victim dead or alive, as the unit class's slot 19 itself
    /// asks it (004aac7c, the class's set alone; Time Warp's 004ad25c): what a computer player's
    /// caster asks of the target it already aims at.
    pub(crate) fn unit_power_takes(&self, class: &Class, caster: u32, victim: &Unit) -> bool {
        let takes = class.on_unit()
            && !(class.kind == KIND_TIME_WARP && victim.id == caster)
            && self.rules.catalog.in_set(class.unit_set, victim.class);
        assert!(!takes || class.on_unit(), "a power cast on units");
        assert!(!takes || class.kind != 0, "a power the port runs");
        takes
    }

    /// Caster `index` casts the unit power at `dbcalamity` position `power` on unit `target`
    /// (`Cast_0060e411`, `StartCalamityOnUnit_004a8f05`), paying its cost. Nothing happens
    /// without the cost, or for a target that has left the world. One that died during
    /// the cast but is still listed (`FUN_0053b889` asks no hit points) has the power spent on it
    /// all the same: a fire or plague starts with nobody ill, since infecting asks for hit points
    /// (004aea34), and Time Warp does not start.
    pub(crate) fn cast_on(&mut self, index: u32, power: u8, target: u32) {
        let Some(class) = self.calamity_class(power).copied() else { return };
        let Some(victim) = self.unit(target).copied() else { return };
        let caster = self.units[crate::map::index(index)];
        if !class.on_unit() || caster.mana < class.cost {
            return;
        }
        let healthy = victim.alive && victim.hit_points > 0;
        if class.kind == KIND_TIME_WARP && (victim.held || !healthy) {
            // `PrepareInstance` finds no living unit on the map and `Begin` fails, but
            // `StartCalamityOnUnit_004a8f05` returns true once both units are found, whatever
            // `BeginAndAdd` (004a9130) kept, so `Cast_0060e411` spends the power **[sure]**.
            self.units[crate::map::index(index)].mana -= class.cost;
            return;
        }
        let (player, caster_id) = (caster.owner, caster.id);
        let (x, y) = self.unit_calamity_point(&victim);
        let mut calamity =
            Calamity { class: power, player, caster: caster_id, x, y, ..Calamity::default() };
        calamity.infected[0] = target;
        calamity.infected_count = u16::from(healthy || class.kind == KIND_MORALE);
        assert!(!healthy || calamity.afflicted() == [target], "the target first, alone");
        self.start(index, calamity, &class);
        self.catch(target, &class, caster_id);
        if class.kind == KIND_TIME_WARP {
            assert!(self.begin_warp(self.calamity_count - 1), "a living unit on the map");
        }
        assert!(self.calamities().last().is_some_and(|c| c.caster == caster_id), "appended last");
        assert!(self.units[crate::map::index(index)].mana < caster.mana || class.cost == 0);
    }

    /// The tile an order to cast on the unit `target` names (`SendCastCalamity_00401b59`: the
    /// unit's `+0x1c`, `+0x20`, its footprint's corner), or `None` for one off the map.
    pub fn cast_tile(&self, target: u32) -> Option<(u16, u16)> {
        let unit = self.unit(target).filter(|unit| !unit.held)?;
        let (x, y) = unit.corner(self.class_of(unit).tile_size.clamp(1, 16));
        assert!(x < 512 && y < 512, "a tile of the largest map");
        assert!(unit.id == target, "the unit asked about");
        Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
    }

    /// Where a calamity cast on `unit` stands (`EEUnitCalamityClass::CreateCalamity` 004afca6):
    /// the unit's tile (`+0x1c`, `+0x20`, its footprint's corner) as whole floats, not its
    /// centre, at height 0. Only the view and the saved point read it: a contagion spreads from
    /// its units.
    pub(crate) fn unit_calamity_point(&self, unit: &Unit) -> (f32, f32) {
        let side = self.rules.classes[usize::from(unit.class)].tile_size.clamp(1, 16);
        let (x, y) = unit.corner(side);
        assert!(x < 512 && y < 512, "a tile of the largest map");
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512")]
        let point = (x as f32, y as f32);
        let below = point.0 <= unit.x.max(0.0) && point.1 <= unit.y.max(0.0);
        assert!(below || unit.off_map.is_some(), "the corner");
        point
    }

    /// The cast goal's cast (`EEUGCastCalamity::Cast_0060e411`, CastCalamity's entry): on its
    /// target unit for a unit power, else on its tile.
    pub(crate) fn cast_from_goal(&mut self, index: u32, target: u32, tile: (u16, u16), power: u8) {
        let Some(class) = self.calamity_class(power).copied() else { return };
        assert!(self.units[crate::map::index(index)].alive, "the living cast");
        assert!(class.kind != 0, "a goal names a power the port runs");
        // Counted whether or not the calamity starts (`Cast_0060e411`).
        let owner = self.units[crate::map::index(index)].owner;
        self.raise_statistic(owner, crate::statistics::CALAMITIES, 1);
        if class.on_unit() {
            if target != crate::behavior::casts::NO_TARGET {
                self.cast_on(index, power, target);
            }
        } else {
            self.cast_at(index, power, tile);
        }
    }

    /// Starts calamity `class` (a `dbcalamity` position) for a scenario trigger, with no caster
    /// and no cost: at `tile`, or on `unit` for a calamity cast on a unit. The calamity belongs to
    /// the world's slot 0: the trigger effect (`EESMEffect::Execute` 005ad29b, game kind 2)
    /// passes caster −1 and player 0 to `StartCalamityAtTile_004a8e46` and
    /// `StartCalamityOnUnit_004a8f05`, which store it at `+0x88` **[sure]**. Ignored for a class
    /// the port does not run, or without the unit such a class needs.
    pub(crate) fn trigger_calamity(&mut self, class: u8, tile: (u32, u32), unit: Option<u32>) {
        let Some(found) = self.calamity_class(class).copied() else { return };
        // An area effect's `Begin` (004a98ed) and Teleport's (004ac171) fail without a caster:
        // a trigger's never starts.
        if found.kind == KIND_AREA_EFFECT || found.kind == KIND_TELEPORT {
            return;
        }
        let on_unit = found.kind != 0 && found.on_unit();
        let target = unit.filter(|_| on_unit).and_then(|u| self.unit(u)).copied();
        // A place's needs a record for its tile (004a8eb0); a unit's never looks at it (004a8f05).
        if found.kind == 0
            || (on_unit && target.is_none())
            || (!on_unit && self.map.tile(tile.0, tile.1).is_none())
        {
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "tiles")]
        let point = target.map(|t| self.unit_calamity_point(&t));
        let (x, y) = point.unwrap_or((tile.0 as f32 + 0.5, tile.1 as f32 + 0.5));
        let mut calamity =
            Calamity { class, player: 0, caster: u32::MAX, x, y, ..Calamity::default() };
        if let Some(t) = target {
            // A dead unit still listed serves (004a8f05), but nobody falls ill (`cast_on`).
            calamity.infected[0] = t.id;
            let healthy = t.alive && t.hit_points > 0;
            calamity.infected_count = u16::from(healthy || found.kind == KIND_MORALE);
        }
        let calamity = self.begin(calamity, &found);
        self.append_calamity(calamity);
        if found.kind == KIND_FAMINE {
            let at = (
                u16::try_from(tile.0).expect("on the map"),
                u16::try_from(tile.1).expect("on the map"),
            );
            self.lay_famine(at, found.radius);
        }
        if let Some(t) = target {
            self.catch(t.id, &found, u32::MAX);
        }
        // Time Warp's `Begin` (004ac886) fails for a unit off the map: it is not kept.
        if found.kind == KIND_TIME_WARP && !self.begin_warp(self.calamity_count - 1) {
            self.calamity_count -= 1;
            return;
        }
        assert!(self.calamity_count <= CALAMITIES_MAX, "room was checked");
        assert!(!on_unit || target.is_some(), "a unit calamity has its unit");
        let started = self.calamities[self.calamity_count - 1];
        assert_eq!(started.caster, u32::MAX, "a trigger's calamity has no caster");
        assert_eq!(started.elapsed, 0.0, "it starts now");
        assert!(!on_unit || started.infected_count <= 1, "its unit afflicted first");
    }

    /// One tick of every calamity in casting order (`FUN_004a920d`); finished ones leave the
    /// list, keeping the order of the rest.
    pub(crate) fn update_calamities(&mut self) {
        let mut kept = 0;
        for at in 0..self.calamity_count {
            let mut calamity = self.calamities[at];
            let Some(class) = self.calamity_class(calamity.class).copied() else { continue };
            match class.kind {
                KIND_FAMINE => self.famine(&mut calamity, &class),
                KIND_PLAGUE | KIND_FIRE => self.contagion(&mut calamity, &class),
                KIND_HURRICANE => self.hurricane(&mut calamity, &class),
                KIND_MORALE => self.hearten(&mut calamity, &class),
                KIND_EXTRA_DAMAGE => self.cry(&mut calamity, &class),
                KIND_VOLCANO => self.erupt(&mut calamity, &class),
                KIND_AREA_EFFECT => self.resonate(&mut calamity, &class),
                KIND_TELEPORT => self.teleport(&mut calamity, &class),
                KIND_TIME_WARP => self.warp(&mut calamity, &class),
                _ => self.quake(&mut calamity, &class),
            }
            if calamity.over(&class) {
                self.end_calamity(&calamity, &class);
            } else {
                self.calamities[kept] = calamity;
                kept += 1;
            }
        }
        assert!(kept <= self.calamity_count, "none is added by a tick");
        assert!(kept <= CALAMITIES_MAX, "a bounded list");
        self.calamity_count = kept;
        assert!(self.calamities().iter().all(|c| c.elapsed > 0.0), "every one has run");
    }

    /// One tick of an earthquake (`EECCEarthquake::Update` 004aa638): the reach from the time
    /// before this tick, the cracks once the first shock has arrived, the blows after them,
    /// then the shake, whose draw comes every tick from the cast but the first
    /// ([`crate::calamity_quake`]).
    fn quake(&mut self, calamity: &mut Calamity, class: &Class) {
        // It compares in seconds: the time before this tick on the stack, the tick's seconds
        // stored, and their sum stored (004aa680 to 004aa6ab).
        let tick = self.time_step().milliseconds;
        let before = calamity.elapsed;
        let seconds = (X87::load(tick) * SECONDS).store();
        let now = (X87::load(before) * SECONDS + seconds).store();
        calamity.advance(tick);
        assert!(calamity.elapsed > before, "time moves on");
        assert!(usize::from(calamity.player) < crate::world::PLAYER_COUNT_MAX, "a player's cast");
        if !calamity.cracked && now >= calamity.delay {
            self.lay_cracks(calamity, class);
            calamity.cracked = true;
        }
        if calamity.cracked {
            calamity.pulse = calamity.pulse.saturating_add(self.step_milliseconds_signed());
            let pulse = whole_pulse(class);
            if calamity.pulse > pulse {
                let pulses = u32::try_from(calamity.pulse / pulse).expect("past a pulse");
                calamity.pulse %= pulse;
                let radius = calamity.radius_at(before, class);
                self.shake_down(calamity, class, (pulses, radius));
            }
            assert!(calamity.pulse <= pulse, "the remainder stays");
        }
        self.quake_shake(calamity, class, seconds);
        // Over once the sum of the delay and the growth, on the stack, is past (004aa930).
        let (_, growth) = class.growth();
        calamity.ended = X87::load(calamity.delay) + growth < X87::load(now);
        assert!(calamity.cracked || now < calamity.delay, "cracked at the shock");
    }

    /// The famine's graphics (`FUN_004ab812`) on each tile `EECCLeprosy::CollectTilesAroundSource`
    /// (004ab5df) lists: the square of half-side the class's radius (`+0x3c`, record 0xb4 kept
    /// as an integer) around the point's tile, both ends included (`ListTilesInSquare_006355cc`
    /// with its flag 1: x outer, y inner), keeping the tiles on the map: one in the grid's corners,
    /// off the diamond, has no record there and is left out as one off the grid is (004ab69d).
    /// Two draws a tile, for the graphic's jitter, in that order.
    fn lay_famine(&mut self, tile: (u16, u16), radius: f32) {
        #[allow(clippy::cast_possible_truncation, reason = "the record's integer, a few tiles")]
        let reach = radius.clamp(0.0, 16.0) as i32;
        let side = i32::try_from(self.map.side()).expect("a map side");
        assert!(i32::from(tile.0) < side && i32::from(tile.1) < side, "the cast checked the tile");
        let mut tiles = 0u32;
        for x in i32::from(tile.0) - reach..=i32::from(tile.0) + reach {
            for y in i32::from(tile.1) - reach..=i32::from(tile.1) + reach {
                let on_grid = (0..side).contains(&x) && (0..side).contains(&y);
                if on_grid && self.map.tile(x.unsigned_abs(), y.unsigned_abs()).is_some() {
                    self.random_fraction();
                    self.random_fraction();
                    tiles += 1;
                }
            }
        }
        assert!(tiles <= 33 * 33, "a bounded patch");
        assert!((0..=16).contains(&reach), "a radius of a few tiles");
    }

    /// One tick of a famine: its damage clock, then, once its wait is over, its strike.
    fn famine(&mut self, calamity: &mut Calamity, class: &Class) {
        let tick = self.time_step().milliseconds;
        calamity.advance(tick);
        let periods = damage_periods(calamity, class, tick);
        self.starve(calamity, class, periods);
        if !calamity.cracked && calamity.reached(class.wait_milliseconds) {
            self.infect(calamity, class);
            calamity.cracked = true;
        }
        assert!(
            class.pulse_milliseconds == 0
                || f64::from(calamity.clock.abs()) <= f64::from(class.pulse_milliseconds),
            "within a period"
        );
        assert!(calamity.elapsed > 0.0, "time has passed");
        assert!(!calamity.cracked || calamity.reached(class.wait_milliseconds), "after its wait");
    }

    /// One tick of a plague or fire (`FUN_004af208`): its spread, then its damage clock and
    /// blows.
    fn contagion(&mut self, calamity: &mut Calamity, class: &Class) {
        // The functor's period (slot 6: the plague's 1000, fire's record value). Its slot 7
        // answers false for both (004b129f), so the helper always spreads by `FUN_004aef93`,
        // handing it the time since the last try before this tick's. A period of 0 spreads
        // every tick, the clock never losing it (`EEContagionHelper::Update` 004af208).
        #[allow(clippy::cast_precision_loss, reason = "a record's few seconds")]
        let period = class.spread_milliseconds.min(1_000_000) as f32;
        assert!(class.kind == KIND_PLAGUE || class.kind == KIND_FIRE, "a contagion");
        assert!(!class.spare_hostile || class.kind == KIND_FIRE, "only fire spares the hostile");
        let tick = self.time_step().milliseconds;
        calamity.advance(tick);
        // The sum stays on the stack for the compare and the subtraction (004af21f, 004af23b).
        let clock = X87::load(tick) + calamity.spread_clock;
        calamity.spread_clock = clock.store();
        if period != 0.0 && clock <= period {
            calamity.since_spread = (X87::load(tick) + calamity.since_spread).store();
        } else {
            calamity.spread_clock = (clock - period).store();
            self.spread(calamity, class);
            calamity.since_spread = 0.0;
        }
        let periods = damage_periods(calamity, class, tick);
        let mut kept = 0usize;
        for at in 0..usize::from(calamity.infected_count) {
            let id = calamity.infected[at];
            let Some(index) = self.still_ill(id) else {
                // Released with no hit points: its class's deletable byte back (004afa3a).
                self.hold_id_from_deletion(id, false);
                self.unmark_afflicted(id, class.kind);
                continue;
            };
            // Each tick's damage holds it from deletion (004af915, 004afc20).
            self.hold_from_deletion(index, true);
            calamity.infected[kept] = id;
            kept += 1;
            #[allow(clippy::cast_precision_loss, reason = "a few blows")]
            let blow = (class.damage * periods as f32).clamp(0.0, 1_000_000.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "exact: whole damage times whole periods, as the original's imul (004af915)"
            )]
            let blow = blow as u32;
            // Fire spares a burning unit inside a container: its outermost container
            // (`+0x1cc` followed to its end) is not itself, which holds whenever it has one
            // (`EEFireFunctor::ApplyDamage` 004af915): a held unit, or a chain's part after its
            // head (a gate's doors and posts).
            let burning = self.units[crate::map::index(index)];
            let contained = class.kind == KIND_FIRE && (burning.held || burning.container != 0);
            if blow > 0 && !contained {
                self.calamity_strike(index, blow, calamity.caster, class);
            }
        }
        calamity.infected_count = u16::try_from(kept).expect("at most INFECTED_MAX");
        assert!(period == 0.0 || calamity.spread_clock >= 0.0, "a period comes off past it");
        assert!(calamity.since_spread >= 0.0, "reset at each try");
        assert!(calamity.elapsed > 0.0, "time has passed");
        assert!(kept <= INFECTED_MAX, "a bounded list");
    }

    /// One spread try (`FUN_004aef93`, `notes/calamities.md` 5): for each infected unit in
    /// order, not held, the units of the square of half-side `r` around it
    /// (`UnitsInSquareAroundUnit_004aeba5`: tiles `floor(x - r) ..= floor(x + r)` each way,
    /// [`World::units_in_square`]) in that query's order; each of the set, and for fire not of
    /// a player hostile to the burning unit's, costs one draw, and is caught when the draw is at
    /// most the chance and its 3D squared distance at most `r²`. Those caught are infected
    /// afterwards, in that order, unless already ill or shielded.
    ///
    /// Neither the list nor the square asks whether a unit lives. One replaced this tick is in both
    /// until the tick's end, dead where it stood: it spreads and costs its draw like any other, and
    /// is never infected, having no hit points (004aea34).
    fn spread(&mut self, calamity: &mut Calamity, class: &Class) {
        // `fld` the seconds' milliseconds, `fmul` 0.001f, `fmul` the chance, `fstp` (4aefbd).
        let chance = (X87::load(calamity.since_spread) * SECONDS * class.spread_chance).store();
        let radius = class.spread_radius;
        let squared = radius * radius;
        let mut caught = [0u32; INFECTED_MAX];
        let mut count = 0usize;
        let mut found = [0u32; crate::regions::FOUND_MAX];
        for at in 0..usize::from(calamity.infected_count) {
            let Some(source) = self.unit_or_replaced(calamity.infected[at]) else { continue };
            if source.held {
                continue;
            }
            let (low, high) = (
                square_corner(source.x, source.y, -radius),
                square_corner(source.x, source.y, radius),
            );
            let listed = self.filed_in_square(low, high, &mut found);
            for entry in found[..listed].iter().copied() {
                let unit = self.filed_unit(entry).0;
                let hostile = class.spare_hostile
                    && unit.owner != source.owner
                    && self.at_war(unit.owner, source.owner);
                if !self.rules.catalog.in_set(class.unit_set, unit.class) || hostile {
                    continue;
                }
                let draw = self.random_quotient();
                let near = distance_squared(&source, &unit) <= X87::load(squared);
                // One caught twice, or ill already, joins once: kept out here, the list holds
                // every new one (the original's is a vector of them all).
                let known = || {
                    caught[..count].contains(&unit.id) || calamity.afflicted().contains(&unit.id)
                };
                let lives = unit.hit_points > 0;
                if draw <= chance && near && lives && !known() {
                    crate::room::push("units a calamity caught", &mut caught, &mut count, unit.id);
                }
            }
        }
        let shield = if class.respects_immunity { crate::areas::CALAMITY_IMMUNE } else { 0 };
        for id in &caught[..count] {
            let ill = calamity.afflicted().contains(id);
            let immune = self.unit(*id).is_none_or(|u| u.shielded & shield != 0);
            if !ill && !immune {
                calamity.infect(*id);
                self.mark_afflicted(*id, class.kind);
                self.catch(*id, class, calamity.caster);
            }
        }
        assert!(count <= INFECTED_MAX, "a bounded catch");
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(radius >= 0.0, "a spread radius");
        assert!(chance >= 0.0, "a chance");
    }

    /// The blow a unit takes when a contagion catches it (`EEFireFunctor::Infect` 004af994):
    /// its class's share of its maximum hit points, rounded, unless it is inside a container
    /// (its `+0x1cc` link set, as `ApplyDamage` spares it); none for the plague. Fire and the
    /// plague hold it from deletion first (004af994, 004afc69; `crate::deletion`).
    fn catch(&mut self, id: u32, class: &Class, caster: u32) {
        let Some(index) = self.still_ill(id) else { return };
        if class.kind == KIND_FIRE || class.kind == KIND_PLAGUE {
            self.hold_from_deletion(index, true);
        }
        let unit = self.units[crate::map::index(index)];
        if class.kind == KIND_FIRE && (unit.held || unit.container != 0) {
            return;
        }
        let blow = infection_blow(class.infection_percent, self.kind(unit.owner, unit.class));
        if blow > 0 {
            self.calamity_strike(index, blow, caster, class);
        }
        assert!((0..=100).contains(&class.infection_percent), "a percentage");
        assert!(blow == 0 || class.infection_percent > 0, "only a contagion with a share burns");
    }

    /// One tick of a hurricane (`EECCHurricane::Update` 004ab020): its storm spawned after the
    /// wait and followed, then its pulses, and last the tick added to its time
    /// (`AdvanceElapsedTime` at 004ab310), so the wait is held against the time before it.
    fn hurricane(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_HURRICANE, "a hurricane");
        let tick = self.time_step().milliseconds;
        self.blow_storm(calamity, class, tick);
        calamity.advance(tick);
        assert!(calamity.elapsed > 0.0, "time has passed");
    }

    /// The storm's part of a tick of `tick` milliseconds.
    fn blow_storm(&mut self, calamity: &mut Calamity, class: &Class, tick: f32) {
        if calamity.storm == u32::MAX && calamity.reached(class.wait_milliseconds) {
            calamity.cracked = true;
            calamity.storm = self.make_calamity_object(calamity, class);
            // The class's slot 11 after the spawn (004ab099, 004aaf1b): the pulses start over,
            // for the storm a loaded game makes anew too.
            calamity.pulse = 0;
            assert!(
                self.unit(calamity.storm).is_none_or(|s| s.owner == calamity.player),
                "the caster's storm"
            );
        }
        if calamity.storm == u32::MAX {
            return;
        }
        // The calamity holds its storm by reference (`SetTargetUnit_004a8577`), so one that died
        // or was deleted blows on from where it was, and no other is made (004ab08a).
        if let Some(storm) = self.unit(calamity.storm).copied() {
            // Every tick holds the storm from deletion (004ab020, `crate::deletion`).
            self.hold_id_from_deletion(storm.id, true);
            (calamity.x, calamity.y) = (storm.x, storm.y);
        }
        let (pulse, pulses) = storm_pulse((calamity.pulse, tick), whole_pulse(class));
        calamity.pulse = pulse;
        if pulses > 0 {
            self.blow(calamity, class, pulses);
        }
        assert!(calamity.pulse < whole_pulse(class), "the remainder stays");
        assert!(calamity.cracked, "a storm follows its spawning");
    }

    /// The hurricane's pulses on the hostile units around its storm (004ab14d on): those
    /// `FindUnitsInCircle_00635f39` lists within the class's radius of it, visited last to
    /// first. The original then asks whether each is nearer than the radius plus a share of
    /// the unit's own (`FacingAdjustedRange_00632d7b`, never less than a tenth of it), which
    /// every unit listed is; a unit outside the radius is not listed, however wide it is.
    fn blow(&mut self, calamity: &Calamity, class: &Class, pulses: u32) {
        assert_ne!(calamity.storm, u32::MAX, "blown from a spawned storm");
        #[allow(clippy::cast_precision_loss, reason = "a few pulses")]
        let damage = (class.damage * pulses as f32).clamp(0.0, 1_000_000.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "exact: the original multiplies integers (imul, 004ab16f)"
        )]
        let damage = damage as u32;
        let shield = if class.respects_immunity { crate::areas::CALAMITY_IMMUNE } else { 0 };
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_circle((calamity.x, calamity.y), class.radius, &mut found);
        for index in found[..count].iter().rev().copied() {
            let unit = self.units[crate::map::index(index)];
            let hit = unit.alive
                && unit.id != calamity.storm
                && unit.owner != 0
                && unit.hit_points > 0
                && unit.shielded & shield == 0
                && self.at_war(calamity.player, unit.owner)
                && self.rules.catalog.in_set(class.unit_set, unit.class);
            if hit && damage > 0 {
                self.calamity_strike(index, damage, calamity.storm, class);
            }
        }
        assert!(pulses > 0, "called for a pulse");
        assert!(damage <= 1_000_000, "a bounded blow");
    }

    /// What a calamity leaves when it ends (`End`): the hurricane's storm is killed, and the
    /// morale calamities let their units go.
    fn end_calamity(&mut self, calamity: &Calamity, class: &Class) {
        if class.kind == KIND_TELEPORT || class.kind == KIND_TIME_WARP {
            self.end_displacement(calamity, class);
            return;
        }
        if class.kind == KIND_MORALE || class.kind == KIND_EXTRA_DAMAGE {
            let raises = class.kind == KIND_MORALE && class.raises_morale;
            // A Shield Battery holds its unit only once its graphic has played.
            let held = if calamity.cracked { calamity.afflicted() } else { &[] };
            for id in held {
                self.release_morale(*id, raises);
            }
            for id in calamity.afflicted() {
                self.unmark_afflicted(*id, class.kind);
            }
            return;
        }
        if class.kind == KIND_FIRE || class.kind == KIND_PLAGUE {
            // The contagion's destructor lets each of its units go (`~EEContagionHelper`
            // 004ae9e7 through `ContagionReleaseInfected_004aee1a`): the class's deletable byte
            // back on each that still has a body (004afa3a).
            for id in calamity.afflicted() {
                self.hold_id_from_deletion(*id, false);
                self.unmark_afflicted(*id, class.kind);
            }
            return;
        }
        if class.kind == KIND_FAMINE {
            for id in calamity.afflicted() {
                self.unmark_afflicted(*id, class.kind);
            }
        }
        if class.kind != KIND_HURRICANE && class.kind != KIND_VOLCANO {
            return;
        }
        assert!(calamity.reached(class.duration_milliseconds), "a storm ends at its time");
        let storm =
            self.index_of(calamity.storm).filter(|i| self.units[crate::map::index(*i)].alive);
        if let Some(index) = storm {
            // Killed outright, whatever its hit points (`End` 004aae31).
            self.units[crate::map::index(index)].hit_points = 0;
            self.kill_as(index, crate::units::Killed::Gone);
        }
        assert!(self.unit(calamity.storm).is_none_or(|s| !s.alive), "the storm is gone");
    }

    /// One tick of a Shield Battery (`EECCMorale::Update` 004abc90): once its first graphic has
    /// played, it raises (or, for a record whose byte 0xcd is 0, lowers) its unit's morale
    /// counter, once; a unit dead by then is let go.
    fn hearten(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_MORALE, "a morale calamity");
        assert!(calamity.infected_count <= 1, "one unit at most");
        calamity.advance(self.time_step().milliseconds);
        if calamity.cracked || !calamity.reached(class.wait_milliseconds) {
            return;
        }
        calamity.cracked = true;
        let target = calamity.afflicted().first().copied();
        let index = target
            .and_then(|t| self.index_of(t))
            .filter(|i| self.units[crate::map::index(*i)].alive);
        let Some(index) = index else {
            calamity.infected_count = 0;
            return;
        };
        let unit = &mut self.units[crate::map::index(index)];
        let counter = if class.raises_morale { &mut unit.heartened } else { &mut unit.shaken };
        *counter = counter.saturating_add(1);
        assert!(*counter > 0, "held");
        assert_eq!(calamity.infected_count, 1, "its unit kept");
    }

    /// One tick of a battle cry or the Ion Pulse Cannon (`EECCAEExtraDamage::Update` 004a9754):
    /// the dead are let go (the contagion's tick), and once both graphics have played, the
    /// hostile units of its set within its radius have their morale lowered, once.
    fn cry(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_EXTRA_DAMAGE, "an extra damage calamity");
        calamity.advance(self.time_step().milliseconds);
        let mut kept = 0usize;
        for at in 0..usize::from(calamity.infected_count) {
            let id = calamity.infected[at];
            if self.still_ill(id).is_some() {
                calamity.infected[kept] = id;
                kept += 1;
            } else {
                self.release_morale(id, false);
                self.unmark_afflicted(id, class.kind);
            }
        }
        calamity.infected_count = u16::try_from(kept).expect("at most INFECTED_MAX");
        if !calamity.cracked && calamity.reached(class.wait_milliseconds) {
            calamity.cracked = true;
            self.shake_morale(calamity, class);
        }
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(calamity.elapsed > 0.0, "time has passed");
    }

    /// The units a cry reaches (`SelectUnitsInCalamitySquare_004a9db7`): those
    /// `QueryUnitsAroundPoint_00636262` lists around the place with the class's radius (`+0x44`,
    /// an integer), visited last to first, of its set, owned by another player than the
    /// caster's toward which the caster's player is hostile (`+0x9e4`); each joins the list
    /// (`ContagionAddInfected_004aea34`) and, for a cry, has its morale lowered
    /// (`EEAEExtraDamageFunctor` infect 004a73b3, whose hostility test the selection already
    /// passed). The Resonator takes its units the same way, its infection (004a7486) only a
    /// graphic. The tiles `DropImmuneTiles_004a9aa2` lists first are never read, so units under
    /// a calamity immunity are taken too.
    fn shake_morale(&mut self, calamity: &mut Calamity, class: &Class) {
        // Without a caster (`+0x48` null: a trigger's) the units
        // are taken for the world's player (`DAT_00918374`, `FUN_004a9db7`).
        let player = if calamity.caster == u32::MAX { 0 } else { calamity.player };
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_around_point((calamity.x, calamity.y), class.radius, &mut found);
        for index in found[..count].iter().rev().copied() {
            let unit = self.units[crate::map::index(index)];
            let reached = self.rules.catalog.in_set(class.unit_set, unit.class)
                && unit.owner != player
                && self.at_war(player, unit.owner);
            if reached
                && self.add_infected(calamity, class, index)
                && class.kind == KIND_EXTRA_DAMAGE
            {
                let shaken = &mut self.units[crate::map::index(index)].shaken;
                *shaken = shaken.saturating_add(1);
            }
        }
        assert!(class.kind == KIND_EXTRA_DAMAGE || class.kind == KIND_AREA_EFFECT, "a square");
        assert!(class.radius >= 0.0, "a radius");
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
    }

    /// Lets unit `id` go from a morale calamity (`EECCMorale::End` 004abba1, the extra damage
    /// functor's release 004a7418): its raised or lowered counter drops by one.
    fn release_morale(&mut self, id: u32, raises: bool) {
        let Some(index) = self.index_of(id) else { return };
        let unit = &mut self.units[crate::map::index(index)];
        let before = (unit.heartened, unit.shaken);
        let counter = if raises { &mut unit.heartened } else { &mut unit.shaken };
        *counter = counter.saturating_sub(1);
        assert!(unit.heartened <= before.0 && unit.shaken <= before.1, "only let go");
        assert!(raises || unit.heartened == before.0, "a lowered morale leaves the raised");
    }

    /// One tick of a volcano (`EECCVolcano::Update` 004ade18): once its first graphic's delay
    /// has passed, its object rises at the place for the caster's player and the mobile units
    /// on its footprint are moved off.
    fn erupt(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_VOLCANO, "a volcano");
        calamity.advance(self.time_step().milliseconds);
        let delayed = f64::from(calamity.elapsed) <= f64::from(class.wait_milliseconds);
        if calamity.cracked || delayed {
            return;
        }
        calamity.cracked = true;
        calamity.storm = self.make_calamity_object(calamity, class);
        if calamity.storm != u32::MAX {
            self.clear_footprint(calamity, class);
        }
        assert!(
            self.unit(calamity.storm).is_none_or(|v| v.owner == calamity.player),
            "the caster's volcano"
        );
        assert!(calamity.reached(class.wait_milliseconds), "after its delay");
    }

    /// Moves the units off the new volcano's footprint (`FUN_004ad9c5` then
    /// `MoveUnitsOffFootprint_004ad368`, `World::clear_volcano_footprint`): the square of the
    /// volcano object's size centred on the tile `(⌊x − 0.5⌋, ⌊y − 0.5⌋)` of the calamity's
    /// point. Returns how many units were moved.
    fn clear_footprint(&mut self, calamity: &Calamity, class: &Class) -> u32 {
        let size = usize::try_from(class.object)
            .ok()
            .and_then(|o| self.rules.classes.get(o))
            .map_or(1, |c| c.tile_size.clamp(1, 16));
        let floor = |at: f32| i32::try_from(crate::closest_tile::floor(at - 0.5)).unwrap_or(-1);
        let tile = (floor(calamity.x), floor(calamity.y));
        let size = i32::try_from(size).expect("at most 16");
        let moved = self.clear_volcano_footprint(tile, size);
        assert!(moved <= self.unit_count, "each unit once at most");
        assert!((1..=16).contains(&size), "a bounded footprint");
        moved
    }

    /// The volcano calamity whose object units of `class` are, if any.
    pub(crate) fn volcano_class_of(&self, class: u16) -> Option<Class> {
        let found = self
            .rules
            .catalog
            .calamities
            .iter()
            .find(|c| c.kind == KIND_VOLCANO && c.object == i32::from(class))
            .copied();
        assert!(found.is_none_or(|c| c.inner_radius <= c.radius), "an inner and an outer radius");
        assert!(found.is_none_or(|c| c.object >= 0), "a volcano object");
        found
    }

    /// `ChooseRandomVolcanoTarget` (condition 2030, `EEUCBuilding_cpp_00600c6c`): the volcano
    /// at `index` picks where its next lava lands (`PickLavaTarget_004adb20`) and takes it as
    /// its attack-ground goal. Two draws a try: an angle `u₁ · 2π − π` and a distance
    /// `u₂ · outer + (1 − u₂) · inner` tiles, tried again while the point is off the map.
    /// Always true for a volcano; false for any other unit.
    pub(crate) fn choose_lava_target(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let Some(class) = self.volcano_class_of(unit.class) else { return false };
        let target = self.pick_lava_target((unit.x, unit.y), &class);
        self.push_goal(index, crate::behavior::Goal { target, player: false, attempts: 0 }, false);
        assert!(matches!(target, crate::behavior::Target::Ground { .. }), "a place");
        assert_eq!(self.units[crate::map::index(index)].goal.target, target, "its goal");
        true
    }

    /// Where a volcano of `class` standing at `centre` throws next (`PickLavaTarget_004adb20`),
    /// as an attack-ground goal's target: the exact point, at the lowest corner of its tile
    /// (`RTSTile+0x10`), not the tile's centre. Each try stores the angle and the share, keeps
    /// the distance on the stack, stores the two products with it, and adds the volcano's
    /// position to them (`GE3DPoint::operator+=`); a point over no tile of the map is drawn
    /// again.
    fn pick_lava_target(&mut self, centre: (f32, f32), class: &Class) -> crate::behavior::Target {
        use crate::scalar::X87;
        assert!(centre.0 >= 0.0 && centre.1 >= 0.0, "a volcano on the map");
        assert!(class.inner_radius <= class.radius, "an inner and an outer radius");
        for _ in 0..LAVA_TRIES_MAX {
            // The angle is computed on the stack from the unstored draw and stored once (004adb42);
            // the share is stored as drawn (004adb5f).
            let angle =
                (self.random_quotient() * core::f32::consts::TAU - core::f32::consts::PI).store();
            let share = self.random_fraction();
            let distance = X87::load(share) * class.radius
                + (X87::load(1.0) - share) * X87::load(class.inner_radius);
            let x = (X87::load(crate::scalar::cos(angle)) * distance).store() + centre.0;
            let y = (X87::load(crate::scalar::sin(angle)) * distance).store() + centre.1;
            if x < 0.0 || y < 0.0 {
                continue;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "exact: floor (004adbb8) of a stored point no less than 0"
            )]
            let tile = (x as u32, y as u32);
            if self.map.tile(tile.0, tile.1).is_none() {
                continue;
            }
            return crate::behavior::Target::Ground {
                x: u16::try_from(tile.0).expect("on the map"),
                y: u16::try_from(tile.1).expect("on the map"),
                point: crate::behavior::Point::exact(x, y, self.map.lowest(tile.0, tile.1)),
            };
        }
        // Unreached with the game's radii: the volcano's own tile, always on the map.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "its tile")]
        let (x, y) = (centre.0 as u16, centre.1 as u16);
        crate::behavior::Target::Ground { x, y, point: crate::behavior::Point::Centre }
    }

    /// An unscripted volcano's tick: once reloaded, it picks its next lava point as its
    /// script would and fires there at once.
    pub(crate) fn throw_lava(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive && unit.action == 0, "a living unscripted volcano");
        if unit.reload_milliseconds != 0 || !self.choose_lava_target(index) {
            return;
        }
        let crate::behavior::Target::Ground { x, y, point } =
            self.units[crate::map::index(index)].goal.target
        else {
            unreachable!("the lava's point is its goal");
        };
        self.strike_ground(index, self.ground_goal_point((x, y), point));
        let reload = self.class_of(&unit).reload_milliseconds;
        let timer = self.units[crate::map::index(index)].reload_milliseconds;
        assert!(timer != 0 || reload == 0, "it reloads");
        assert!(u32::from(x) < self.map.side() && u32::from(y) < self.map.side(), "on the map");
    }

    /// One tick of the Resonator (`EECCAreaEffect::Update` 004a9cfa): its afflicted units'
    /// damage, once they are afflicted, then, once its first graphic has played, the hostile
    /// units of its set in its square are afflicted.
    fn resonate(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_AREA_EFFECT, "an area effect");
        calamity.advance(self.time_step().milliseconds);
        // `AdvanceElapsedTime` ticks the contagion only once there is one (flag `+0x8c`).
        if calamity.cracked {
            let periods = damage_periods(calamity, class, self.time_step().milliseconds);
            self.resonate_blows(calamity, class, periods);
        }
        if !calamity.cracked && calamity.reached(class.wait_milliseconds) {
            calamity.cracked = true;
            self.shake_morale(calamity, class);
        }
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(calamity.elapsed > 0.0, "time has passed");
    }

    /// The Resonator's blows (`EEAreaEffectFunctor::ApplyDamage` 004a7578): the dead are let
    /// go, and each living afflicted unit loses `round(its attack × factor × periods)` when
    /// that is more than 1, from the caster.
    fn resonate_blows(&mut self, calamity: &mut Calamity, class: &Class, periods: u32) {
        let mut kept = 0usize;
        for at in 0..usize::from(calamity.infected_count) {
            let id = calamity.infected[at];
            let Some(index) = self.still_ill(id) else { continue };
            calamity.infected[kept] = id;
            kept += 1;
            let unit = self.units[crate::map::index(index)];
            let attack = self.kind(unit.owner, unit.class).attack;
            #[allow(clippy::cast_precision_loss, reason = "a few periods")]
            let blow = attack * (class.damage * periods as f32);
            let blow = crate::scalar::round_ties_even(blow.clamp(0.0, 1_000_000.0));
            let blow = u32::try_from(blow).expect("clamped");
            if blow > 1 {
                self.calamity_strike(index, blow, calamity.caster, class);
            }
        }
        calamity.infected_count = u16::try_from(kept).expect("at most INFECTED_MAX");
        assert!(kept <= INFECTED_MAX, "a bounded list");
        assert!(class.damage >= 0.0, "a factor");
    }

    /// `damage` from a calamity to the unit at `index`: a prophet's (kind 2, respecting
    /// immunity) skips morale, a mech power's (kind 3) goes through it (`notes/calamities.md`
    /// 6).
    fn calamity_strike(&mut self, index: u32, damage: u32, attacker: u32, class: &Class) {
        assert!(self.units[crate::map::index(index)].alive, "a living victim");
        assert!(damage <= 1_000_000, "a bounded blow");
        if class.respects_immunity {
            self.harm(index, damage, attacker);
        } else {
            self.wound(index, damage, attacker);
        }
    }

    /// The famine's selection (`EECCLeprosy::InfectUnitsInRadius_004ab91b`): the units
    /// `QueryUnitsAroundPoint_00636262` lists around the calamity's point with the class's
    /// radius (`+0x3c`, an integer), visited last to first; each of the set, whatever its
    /// owner, is infected (`ContagionAddInfected_004aea34`: not already in the list, with hit
    /// points), unless the class respects immunity and the unit stands under a calamity
    /// immunity (`FindAreaEffectOfKind_005ec289(3)`), which only shows that effect's graphic.
    /// The tiles `CollectTilesAroundSource` (004ab5df) lists first are never read.
    fn infect(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_FAMINE, "only the famine infects so far");
        let shield = if class.respects_immunity { crate::areas::CALAMITY_IMMUNE } else { 0 };
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_around_point((calamity.x, calamity.y), class.radius, &mut found);
        for index in found[..count].iter().rev().copied() {
            let unit = self.units[crate::map::index(index)];
            let struck = self.rules.catalog.in_set(class.unit_set, unit.class)
                && unit.shielded & shield == 0;
            if struck {
                self.add_infected(calamity, class, index);
            }
        }
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(calamity.afflicted().iter().all(|id| self.unit(*id).is_some()), "units");
    }

    /// `ContagionAddInfected_004aea34`: unit `index` joins the calamity's list when it is not
    /// in it already and has hit points; returns whether it joined. The caller runs the
    /// functor's infection.
    fn add_infected(&mut self, calamity: &mut Calamity, class: &Class, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        let fresh = !calamity.afflicted().contains(&unit.id);
        let joins = fresh && unit.alive && unit.hit_points > 0;
        if joins {
            calamity.infect(unit.id);
            self.mark_afflicted(unit.id, class.kind);
        }
        assert!(usize::from(calamity.infected_count) <= INFECTED_MAX, "a bounded list");
        assert!(!joins || calamity.afflicted().last() == Some(&unit.id), "appended");
        joins
    }

    /// The unit named `id` while a contagion keeps it: its tick (`Update_004af208`) lets go each
    /// with less than 1 hit point before its functor's blow, one dead or one a change of owner
    /// left standing with none ([`Unit::spent`]), which none can catch either (004aea34).
    fn still_ill(&self, id: u32) -> Option<u32> {
        let found = self.index_of(id).filter(|at| {
            let unit = &self.units[crate::map::index(*at)];
            unit.alive && unit.hit_points > 0
        });
        assert!(found.is_none_or(|at| at < self.unit_count), "a unit of the table");
        assert!(found.is_none_or(|at| self.units[crate::map::index(at)].id == id), "the one named");
        found
    }

    /// The famine's blows: the dead are let go, each living one loses
    /// `min(damage × periods, hit points − 1)` when that is more than 1 (`004afae7`).
    fn starve(&mut self, calamity: &mut Calamity, class: &Class, periods: u32) {
        let mut kept = 0usize;
        for at in 0..usize::from(calamity.infected_count) {
            let id = calamity.infected[at];
            let Some(index) = self.still_ill(id) else {
                self.unmark_afflicted(id, class.kind);
                continue;
            };
            calamity.infected[kept] = id;
            kept += 1;
            #[allow(clippy::cast_precision_loss, reason = "a few blows")]
            let blow = (class.damage * periods as f32).clamp(0.0, 1_000_000.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "exact: the original's imul (004afaff)"
            )]
            let blow = (blow as u32).min(self.units[crate::map::index(index)].hit_points - 1);
            if blow > 1 {
                self.calamity_strike(index, blow, calamity.caster, class);
            }
            assert!(self.units[crate::map::index(index)].alive, "famine never kills");
        }
        calamity.infected_count = u16::try_from(kept).expect("at most INFECTED_MAX");
        assert!(
            calamity.afflicted().iter().all(|id| self.unit(*id).is_some_and(|u| u.alive)),
            "the dead are let go"
        );
        assert!(kept <= INFECTED_MAX, "a bounded list");
    }

    /// Damages every building within the earthquake's reach `radius` (its reach before this
    /// tick, as `Update` computes it), `pulses` times over (004aa785 to 004aa8f9): the units
    /// `FindUnitsInCircle_00635f39` lists, visited last to first, whose class is a building
    /// (slot 21) and that have hit points; the class's unit set is not asked. A unit under a
    /// calamity immunity is spared when it stands alone. The parts of a chain, a gate's or an
    /// airport's, are struck once between them, immune or not, since the blow goes to the head.
    fn shake_down(&mut self, calamity: &Calamity, class: &Class, (pulses, radius): (u32, f32)) {
        let damage = quake_blow(class, pulses);
        assert!(damage <= 1_000_000, "a bounded blow");
        assert!(radius >= 0.0, "a reach");
        let shield = if class.respects_immunity { crate::areas::CALAMITY_IMMUNE } else { 0 };
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_circle((calamity.x, calamity.y), radius, &mut found);
        let mut heads = [0u32; crate::regions::FOUND_MAX];
        let mut head_count = 0usize;
        for index in found[..count].iter().rev().copied() {
            let unit = self.units[crate::map::index(index)];
            let standing = unit.alive && unit.hit_points > 0;
            if !standing || !crate::units::is_building(self.class_of(&unit)) {
                continue;
            }
            if unit.container != 0 || unit.next != 0 {
                let head = self.chain_head(index);
                if heads[..head_count].contains(&head) {
                    continue;
                }
                heads[head_count] = head;
                head_count += 1;
            } else if unit.shielded & shield != 0 {
                continue;
            }
            if damage > 0 {
                self.calamity_strike(index, damage, calamity.caster, class);
            }
        }
        assert!(head_count <= count, "a head for each part at most");
        assert!(radius <= class.radius, "within its full reach");
        assert!(pulses > 0, "called for a pulse");
    }
}

/// Reads `dbcalamity` into `classes` by position, with each class's graphics from
/// `dbgfxeffects` (a graphic's radius and lifetime, `EEGraphicEffect +0x18` and `+0x74`) and the
/// earthquake's damage factor from the game variant's `calamity_damage_factor`. Records the port
/// does not run keep kind 0.
pub fn load_classes(
    (calamity_file, graphics_file): (&[u8], &[u8]),
    damage_factor: f32,
    classes: &mut [Class],
) -> Result<u32, crate::effects::CatalogError> {
    use crate::effects::CatalogError;
    use db::generated::{dbcalamity, dbgfxeffects};
    let table =
        db::Table::parse(calamity_file, dbcalamity::RECORD_BYTES).map_err(CatalogError::Table)?;
    let graphics =
        db::Table::parse(graphics_file, dbgfxeffects::RECORD_BYTES).map_err(CatalogError::Table)?;
    if crate::map::index(table.count()) > classes.len().min(CALAMITY_CLASSES_MAX) {
        return Err(CatalogError::TooMany);
    }
    let graphic = |reference: i32| {
        // Reference 0 is the table's "None" record: no graphic.
        let record =
            u32::try_from(reference).ok().filter(|p| *p > 0).and_then(|p| graphics.record(p));
        record.and_then(dbgfxeffects::Row::new).map_or(Graphic::default(), |row| {
            let radius = row.radius();
            let radius = if radius.is_finite() && radius > 0.0 { radius } else { 0.0 };
            let lifetime = u32::try_from(row.lifetime()).unwrap_or(0);
            Graphic {
                present: true,
                radius,
                lifetime,
                delay: u32::try_from(row.delay()).unwrap_or(0),
            }
        })
    };
    classes.fill(Class::default());
    let mut loaded = 0u32;
    for position in 0..table.count() {
        let row = dbcalamity::Row::new(table.record(position).expect("in range")).expect("whole");
        if row.index() < 0 {
            continue;
        }
        let Some(class) = class_of(&row, &graphic, damage_factor) else { continue };
        classes[crate::map::index(position)] = class;
        loaded += 1;
    }
    assert!(loaded <= table.count(), "a class per record at most");
    assert!(classes.iter().all(|c| c.radius >= 0.0 && c.damage >= 0.0), "nothing negative");
    assert!(classes.iter().all(|c| c.kind != 0 || c.cost == 0), "unported records stay empty");
    assert!(classes.iter().all(|c| c.cracks <= 64), "a bounded number of cracks");
    Ok(loaded)
}

/// What a calamity reads of a `dbgfxeffects` record (`EEGraphicEffect`): its radius (`+0x18`),
/// lifetime (`+0x74`) and delay (`+0x6c`), all 0 for the "None" record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Graphic {
    present: bool,
    radius: f32,
    lifetime: u32,
    delay: u32,
}

/// A volcano's or an area effect's record as a class, from its `common` fields.
/// `EECCVolcano::InitializeFromData` (004adc1e) lasts its first graphic's lifetime and delay
/// added, rises after the delay, and throws lava between 0xc0 and 0xc4 tiles;
/// `EECCAreaEffect::InitializeFromData` (004a9bb2) waits its first graphic's lifetime (600 ms
/// without one) and keeps 0xb4 as its square's half-side, 0xb8 as the factor and 0xbc as the
/// damage period.
fn place_class_of(
    row: &db::generated::dbcalamity::Row<'_>,
    graphic: &dyn Fn(i32) -> Graphic,
    common: Class,
) -> Class {
    assert!(common.kind == KIND_VOLCANO || common.kind == KIND_AREA_EFFECT, "a place's kind");
    let first = graphic(row.first_graphic_effect());
    #[allow(clippy::cast_precision_loss, reason = "radii and factors of a few tiles")]
    let class = if common.kind == KIND_VOLCANO {
        Class {
            object: row.calamity_object(),
            duration_milliseconds: first.lifetime.saturating_add(first.delay),
            wait_milliseconds: first.delay,
            inner_radius: row.amount_4().clamp(0, 32) as f32,
            radius: row.amount_5().clamp(0, 32) as f32,
            begin_height: first.radius,
            ..common
        }
    } else {
        let wait = if first.present { first.lifetime } else { AREA_EFFECT_WAIT_MILLISECONDS };
        Class {
            radius: row.amount_1().clamp(0, 16) as f32,
            margin_tiles: u32::try_from(row.amount_1()).unwrap_or(0).min(64),
            damage: row.amount_2().max(0) as f32,
            pulse_milliseconds: u32::try_from(row.amount_3()).unwrap_or(0),
            duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
            wait_milliseconds: wait,
            ..common
        }
    };
    assert!(class.radius <= 32.0 && class.inner_radius <= 32.0, "a few tiles");
    assert!(class.wait_milliseconds <= class.duration_milliseconds || common.kind != KIND_VOLCANO);
    class
}

/// The earthquake's record as a class, from its `common` fields: its damage as the record
/// holds it and the variant's factor kept apart, as `Update` multiplies them on the stack.
#[allow(clippy::cast_precision_loss, reason = "a damage of a few hundred")]
fn quake_class_of(
    row: &db::generated::dbcalamity::Row<'_>,
    graphic: &dyn Fn(i32) -> Graphic,
    common: Class,
    damage_factor: f32,
) -> Class {
    assert_eq!(common.kind, KIND_EARTHQUAKE, "an earthquake's record");
    let first = graphic(row.first_graphic_effect());
    let class = Class {
        damage: row.amount_2().max(0) as f32,
        damage_factor: damage_factor.clamp(0.0, 100.0),
        pulse_milliseconds: u32::try_from(row.amount_5()).unwrap_or(0),
        cracks: u32::try_from(row.amount_6()).unwrap_or(0).min(64),
        shake_period: crate::calamity_quake::shake_period(row.amount_4()),
        radius: first.radius,
        growth_milliseconds: first.lifetime,
        travel_lifetime: graphic(row.second_graphic_effect()).lifetime,
        ..common
    };
    assert!(class.damage_factor >= 0.0, "a factor");
    class
}

/// A morale calamity's record as a class, from its `common` fields.
/// `EECCMorale::InitializeFromData` (004abc07) waits the first graphic's lifetime and takes
/// byte 0xcd as raising the counter; `EECCAEExtraDamage::InitializeFromData` (004a9691) waits
/// both graphics' lifetimes, or none without a second graphic (its constructor's 0 stays).
fn morale_class_of(
    row: &db::generated::dbcalamity::Row<'_>,
    graphic: &dyn Fn(i32) -> Graphic,
    common: Class,
) -> Class {
    assert!(common.kind == KIND_MORALE || common.kind == KIND_EXTRA_DAMAGE, "a morale kind");
    let first = graphic(row.first_graphic_effect()).lifetime;
    let duration_milliseconds = u32::try_from(row.duration()).unwrap_or(0);
    let class = if common.kind == KIND_MORALE {
        Class {
            duration_milliseconds,
            wait_milliseconds: first,
            raises_morale: row.water_only(),
            ..common
        }
    } else {
        let second = row.second_graphic_effect();
        #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
        let radius = row.amount_1().clamp(0, 16) as f32;
        Class {
            radius,
            margin_tiles: u32::try_from(row.amount_1()).unwrap_or(0).min(64),
            duration_milliseconds,
            wait_milliseconds: if second > 0 {
                first.saturating_add(graphic(second).lifetime)
            } else {
                0
            },
            ..common
        }
    };
    assert!(class.radius <= 16.0, "a radius of a few tiles");
    assert!(!class.raises_morale || class.kind == KIND_MORALE, "only the battery raises");
    class
}

/// Teleport's or Time Warp's record as a class, from its `common` fields: the radius it comes
/// back within (0xb4) and its wait. Teleport's init (004ac22b) waits its first graphic's lifetime
/// (2000 ms without one) and keeps the share of hit points (0x64); Time Warp's (004aca28) waits
/// its second graphic's (3000 ms without one).
fn displacement_class_of(
    row: &db::generated::dbcalamity::Row<'_>,
    graphic: &dyn Fn(i32) -> Graphic,
    common: Class,
) -> Class {
    let teleport = common.kind == KIND_TELEPORT;
    assert!(teleport || common.kind == KIND_TIME_WARP, "a displacement's kind");
    let shown =
        graphic(if teleport { row.first_graphic_effect() } else { row.second_graphic_effect() });
    let wait = match (shown.present, teleport) {
        (true, _) => shown.lifetime,
        (false, true) => TELEPORT_WAIT_MILLISECONDS,
        (false, false) => TIME_WARP_WAIT_MILLISECONDS,
    };
    #[allow(clippy::cast_precision_loss, reason = "a radius of a few tiles")]
    let class = Class {
        radius: row.amount_1().clamp(0, 16) as f32,
        duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
        wait_milliseconds: wait,
        hit_point_share: if teleport { row.factor_1().clamp(0.0, 16.0) } else { 0.0 },
        ..common
    };
    assert!(class.radius <= 16.0, "a radius of a few tiles");
    assert!(class.hit_point_share >= 0.0, "a share");
    class
}

/// One record as a class the port runs, or `None` for a kind it does not; `graphic` gives a
/// `dbgfxeffects` position's radius and lifetime.
fn class_of(
    row: &db::generated::dbcalamity::Row<'_>,
    graphic: &dyn Fn(i32) -> Graphic,
    damage_factor: f32,
) -> Option<Class> {
    let kind = row.kind();
    let range = row.cast_range();
    let common = Class {
        kind,
        cost: u32::try_from(row.power_cost()).unwrap_or(0),
        unit_set: row.affected_unit_set(),
        range: if range.is_finite() && range > 0.0 { range } else { 0.0 },
        respects_immunity: row.respects_immunity(),
        first_graphic: graphic(row.first_graphic_effect()).present,
        ..Class::default()
    };
    let first = graphic(row.first_graphic_effect());
    #[allow(clippy::cast_precision_loss, reason = "damages and radii of a few hundred")]
    let class = match kind {
        KIND_EARTHQUAKE => quake_class_of(row, graphic, common, damage_factor),
        KIND_PLAGUE => Class {
            damage: row.amount_1().max(0) as f32,
            pulse_milliseconds: u32::try_from(row.amount_2()).unwrap_or(0),
            duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
            spread_radius: row.factor_1().clamp(0.0, 16.0),
            spread_chance: row.factor_2().clamp(0.0, 1.0),
            spread_milliseconds: PLAGUE_SPREAD_MILLISECONDS,
            ..common
        },
        KIND_FIRE => Class {
            damage: row.amount_3().max(0) as f32,
            pulse_milliseconds: u32::try_from(row.amount_4()).unwrap_or(0),
            duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
            spread_radius: row.factor_1().clamp(0.0, 16.0),
            spread_chance: row.factor_2().clamp(0.0, 1.0),
            spread_milliseconds: u32::try_from(row.amount_4()).unwrap_or(0),
            infection_percent: row.amount_2().clamp(0, 100),
            spare_hostile: true,
            ..common
        },
        KIND_HURRICANE => Class {
            damage: row.amount_1().max(0) as f32,
            pulse_milliseconds: u32::try_from(row.amount_2()).unwrap_or(0),
            radius: row.factor_1().clamp(0.0, 32.0),
            duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
            wait_milliseconds: first.lifetime,
            object: row.calamity_object(),
            water_only: row.water_only(),
            margin_tiles: u32::try_from(row.amount_6()).unwrap_or(0).min(64),
            begin_height: graphic(row.second_graphic_effect()).radius,
            ..common
        },
        KIND_MORALE | KIND_EXTRA_DAMAGE => morale_class_of(row, graphic, common),
        KIND_VOLCANO | KIND_AREA_EFFECT => place_class_of(row, graphic, common),
        KIND_TELEPORT | KIND_TIME_WARP => displacement_class_of(row, graphic, common),
        KIND_FAMINE => Class {
            radius: row.amount_1().clamp(0, 16) as f32,
            margin_tiles: u32::try_from(row.amount_1()).unwrap_or(0).min(64),
            damage: row.amount_2().max(0) as f32,
            pulse_milliseconds: u32::try_from(row.amount_3()).unwrap_or(0),
            duration_milliseconds: u32::try_from(row.duration()).unwrap_or(0),
            wait_milliseconds: first.lifetime,
            ..common
        },
        _ => return None,
    };
    assert!(class.radius >= 0.0 && class.damage >= 0.0, "nothing negative");
    assert!(class.kind == kind, "the record's kind");
    assert!(class.cracks <= 64, "a bounded number of cracks");
    assert!((0.0..=1.0).contains(&class.spread_chance), "a chance");
    Some(class)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec;

    /// A contagion's first blow (004af9a3 to 004af9c5), against `percent · 0.01f · maximum` done by
    /// hand in doubles and rounded once: 10% of 55 is 5.49999988, stored as 5.5 and so 6, and
    /// 30% of 25 is 7.49999983, stored as 7.5 and so 8, where a tenth and three tenths rounded
    /// first give 5 and 7. Half is exact.
    #[test]
    fn an_infection_takes_an_unrounded_percentage() {
        let blow = |percent: i32, hit_points: u32| {
            let kind = crate::classes::Class { hit_points, ..Default::default() };
            super::infection_blow(percent, &kind)
        };
        assert_eq!((blow(10, 55), blow(30, 25)), (6, 8));
        assert_eq!((blow(50, 1000), blow(0, 1000)), (500, 0));
    }

    /// A damage clock whose period is 0 counts no period and runs on (`FUN_004a8017` skips its
    /// division); with 1000 ms, 450 and a tick is a half, which rounds to even, none, and 500
    /// and a tick is one period, half of it early.
    #[test]
    fn a_damage_clock_without_a_period_counts_none() {
        let mut calamity = super::Calamity::default();
        let class = super::Class { pulse_milliseconds: 0, ..super::Class::default() };
        assert_eq!(super::damage_periods(&mut calamity, &class, 50.0), 0);
        assert_eq!(calamity.clock, 50.0, "it runs on");
        let class = super::Class { pulse_milliseconds: 1000, ..class };
        calamity.clock = 450.0;
        assert_eq!(super::damage_periods(&mut calamity, &class, 50.0), 0, "a half, to even");
        assert_eq!(calamity.clock, 500.0);
        assert_eq!(super::damage_periods(&mut calamity, &class, 50.0), 1, "past the half");
        assert_eq!(calamity.clock, -450.0, "early");
    }

    /// With a host's fractional steps (12.605 ms, rate 119 at speed 1.5) the clocks gain the
    /// fraction: 1000 ms are past at tick 80, where whole milliseconds (13) came to them at
    /// 77; and a storm's accumulator, rounded each tick, gives its pulse at tick 77.
    #[test]
    fn fractional_steps_are_summed_as_they_are() {
        let step = crate::time::Step::new(119, 1.5).milliseconds;
        let mut calamity = super::Calamity::default();
        let reached = (1..200).find(|_| {
            calamity.advance(step);
            calamity.reached(1000)
        });
        assert_eq!(reached, Some(80));
        let (mut held, mut ticks) = (0, 0);
        loop {
            let (rest, pulses) = super::storm_pulse((held, step), 1000);
            (held, ticks) = (rest, ticks + 1);
            if pulses > 0 {
                break;
            }
        }
        assert_eq!((ticks, held), (77, 1), "13 a tick: 988 and 12.605 is 1000.605");
    }

    /// A storm waits out its first graphic against the time before the tick (004ab066), so
    /// one of 600 ms is spawned on the 13th tick of 50 ms, not the 12th.
    #[test]
    fn a_storm_waits_by_the_time_before_the_tick() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let class = super::Class {
            kind: super::KIND_HURRICANE,
            object: -1,
            wait_milliseconds: 600,
            pulse_milliseconds: 1000,
            duration_milliseconds: 10_000,
            ..super::Class::default()
        };
        let mut storm = super::Calamity { caster: u32::MAX, ..super::Calamity::default() };
        let spawned = (1..40).find(|_| {
            world.hurricane(&mut storm, &class);
            storm.cracked
        });
        assert_eq!(spawned, Some(13));
    }

    /// An earthquake's blow is `_ftol` of factor × damage × pulses on the stack: 0.7f × 10 is
    /// 6.99999988, so 6, where the old scaled `f32` damage rounded it to 7 first; 2 × 30 × 3
    /// is 180 either way.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the old rule")]
    fn quake_blows_truncate_the_unrounded_product() {
        let class =
            |damage_factor| super::Class { damage: 10.0, damage_factor, ..Default::default() };
        assert_eq!(super::quake_blow(&class(0.7), 1), 6, "the stack's product");
        assert_eq!((10.0f32 * 0.7 * 1.0) as u32, 7, "the scaled damage rounded first");
        let doubled = super::Class { damage: 30.0, damage_factor: 2.0, ..Default::default() };
        assert_eq!(super::quake_blow(&doubled, 3), 180, "agreeing on whole products");
    }

    /// The first shock over 6 tiles at 3 tiles a second takes 2 s; at no speed, none.
    #[test]
    fn the_first_shock_travels() {
        assert_eq!(super::delay_seconds(super::X87::load(6.0), 300), 2.0);
        assert_eq!(super::delay_seconds(super::X87::load(6.0), 0), 0.0);
    }

    /// An earthquake grows from nothing at its first shock to its full radius, then ends.
    #[test]
    fn earthquakes_grow_then_end() {
        let class = super::Class {
            kind: super::KIND_EARTHQUAKE,
            radius: 7.0,
            growth_milliseconds: 1000,
            ..super::Class::default()
        };
        let mut quake = super::Calamity { delay: 0.5, ..super::Calamity::default() };
        quake.elapsed = 400.0;
        assert_eq!(quake.radius(&class), 0.0, "before the shock arrives");
        quake.elapsed = 1000.0;
        assert_eq!(quake.radius(&class), 3.5, "halfway grown");
        quake.elapsed = 1500.0;
        assert_eq!(quake.radius(&class), 7.0);
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        (quake.elapsed, quake.caster) = (1449.0, u32::MAX);
        world.quake(&mut quake, &class);
        assert!(!quake.over(&class), "not past 1.5 s");
        world.quake(&mut quake, &class);
        assert!(quake.over(&class));
    }

    /// A prophet (the fixture's fighter, given power, range and the prophets' set) casts an
    /// earthquake by tech 9900 two tiles from an enemy town center (in the struck set): the
    /// power's cost is paid, the building loses hit points once the quake's reach covers it,
    /// and the quake ends when its growth is over.
    #[test]
    fn earthquakes_shake_buildings() {
        use crate::command::{Action, Command};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].range = 6.0;
        fixture.classes[4].hit_points = 1000;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[101][0] = 1 << 4;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_EARTHQUAKE,
            cost: 50,
            unit_set: 101,
            respects_immunity: true,
            damage: 30.0,
            damage_factor: 1.0,
            pulse_milliseconds: 100,
            radius: 5.0,
            growth_milliseconds: 1000,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let position = fixture.techs.len() - 1;
        let mut world = fixture.world(3);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, prophet);
        let hall = world.spawn(0, 4, 7.5, 5.5, None).unwrap();
        let cast = |sequence| Command {
            tick: sequence,
            player: 1,
            sequence,
            action: Action::Cast { unit: prophet, tech: 9900, tile: (5, 5) },
        };
        assert!(!world.researched(1, u16::try_from(position).unwrap()), "a power never is");
        world.submit(cast(0)).unwrap();
        world.step();
        assert_eq!(world.calamities().len(), 1, "cast");
        assert_eq!(world.unit(prophet).unwrap().mana, 50, "the cost is paid");
        for _ in 0..25 {
            world.step();
        }
        let hurt = world.unit(hall).unwrap().hit_points;
        assert!(hurt < 1000, "the building shakes: {hurt}");
        for _ in 0..10 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over once grown");
    }

    /// The casters are the sender's selection (`EEMCastCalamity::Execute` 004b455d): two
    /// prophets with the power for one earthquake each, the first named both times, cast one
    /// each, the second once the first is spent; a third order finds nobody. Teleport's tech
    /// is cast by both at once.
    #[test]
    fn the_next_selected_prophet_casts() {
        for tech in [9900, super::TELEPORT_TECH] {
            let mut fixture = crate::world::tests::Fixture::sized(16);
            fixture.classes[1].mana_maximum = 50;
            fixture.classes[1].range = 20.0;
            let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
            sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
            fixture.sets = sets;
            let class =
                super::Class { kind: super::KIND_EARTHQUAKE, cost: 50, ..Default::default() };
            fixture.calamities = vec![class];
            let power = crate::techs::Tech {
                id: tech,
                kind: crate::techs::POWER_KIND,
                calamity: 0,
                producers: [1, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.push(power);
            fixture.techs.sort_by_key(|tech| tech.id);
            let mut world = fixture.world(3);
            world.set_sees_all(1, true);
            let first = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
            let second = world.spawn(1, 1, 18.5, 16.5, None).unwrap();
            world.order_cast(1, first, tech, (17, 18));
            assert!(world.calamities().is_empty(), "nobody selected, nobody casts");
            world.selection_add(1, first);
            world.selection_add(1, second);
            let mut left = vec![];
            for _ in 0..3 {
                world.order_cast(1, first, tech, (17, 18));
                left.push([first, second].map(|id| world.unit(id).unwrap().mana));
            }
            let every = tech == super::TELEPORT_TECH;
            assert_eq!(left[0], if every { [0, 0] } else { [0, 50] }, "the first, or all");
            assert_eq!(left[1], [0, 0], "then the next");
            assert_eq!(left[2], [0, 0], "then nobody");
            assert_eq!(world.calamities().len(), 2, "one each");
        }
    }

    /// A power whose target dies while it is being cast is spent all the same
    /// (`StartCalamityOnUnit_004a8f05` asks only that the unit is still listed): a fire starts
    /// with nobody burning and stays so, the Shield Battery keeps its unit, and Time Warp does
    /// not start (found in rich game 2105, tick 12,981: NeoEE's prophet had no power left for
    /// its next order). For a target no longer listed nothing is spent.
    #[test]
    fn a_power_cast_on_the_newly_dead_is_spent() {
        let kinds = [
            (super::KIND_FIRE, 1, 0),
            (super::KIND_PLAGUE, 1, 0),
            (super::KIND_MORALE, 1, 1),
            (super::KIND_TIME_WARP, 0, 0),
        ];
        for (kind, started, ill) in kinds {
            let mut fixture = crate::world::tests::Fixture::sized(16);
            fixture.classes[1].mana_maximum = 50;
            fixture.calamities = vec![super::Class {
                kind,
                cost: 50,
                infection_percent: 50,
                duration_milliseconds: 70_000,
                spread_milliseconds: 4000,
                pulse_milliseconds: 4000,
                ..Default::default()
            }];
            let mut world = fixture.world(3);
            let caster = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
            let victim = world.spawn(1, 1, 18.5, 16.5, None).unwrap();
            let index = world.index_of(caster).unwrap();
            world.cast_on(index, 0, 0x00ff_fff0);
            assert_eq!(world.unit(caster).unwrap().mana, 50, "nobody there, nothing spent");
            let dying = world.index_of(victim).unwrap();
            world.units[crate::map::index(dying)].hit_points = 0;
            world.kill_as(dying, crate::units::Killed::Dying);
            assert!(!world.unit(victim).unwrap().alive, "dead but listed");
            world.cast_on(index, 0, victim);
            assert_eq!(world.unit(caster).unwrap().mana, 0, "kind {kind}: spent");
            assert_eq!(world.calamities().len(), started, "kind {kind}: started");
            let afflicted: usize = world.calamities().iter().map(|c| c.afflicted().len()).sum();
            assert_eq!(afflicted, ill, "kind {kind}: whom it holds");
            world.update_calamities();
            assert_eq!(world.calamities().len(), started, "kind {kind}: runs on");
        }
    }

    /// A Cast's refusal is `None` exactly when the order starts the power: the earthquake of
    /// `earthquakes_shake_buildings`, refused off the map, on a
    /// tile the player has not explored, then cast twice, the second time with no power left.
    #[test]
    fn a_cast_refusal_matches_the_order() {
        use crate::command::{Action, Command};
        use crate::refusals::Refused;
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[1].mana_maximum = 50;
        fixture.classes[1].range = 6.0;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[101][0] = 1 << 4;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_EARTHQUAKE,
            cost: 50,
            unit_set: 101,
            radius: 5.0,
            growth_milliseconds: 1000,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        let prophet = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        world.selection_add(1, prophet);
        world.step();
        let far = (16u16, 28u16);
        assert!(!world.explored(1, (16, 28)), "the far tile is not explored");
        let mut refusals = vec![];
        let tries = [(200u16, 5u16), far, (18, 18), (18, 18)];
        for (sequence, tile) in (0u32..).zip(tries) {
            let refusal = world.cast_refusal(1, prophet, 9900, tile);
            let before = world.unit(prophet).unwrap().mana;
            let action = Action::Cast { unit: prophet, tech: 9900, tile };
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            world.step();
            let cast = world.unit(prophet).unwrap().mana < before;
            assert_eq!(cast, refusal.is_none(), "{tile:?}: cast exactly when not refused");
            refusals.push(refusal);
        }
        assert_eq!(refusals[0], Some(Refused::OffGrid), "off the map");
        assert_eq!(refusals[1], Some(Refused::NotExplored), "never seen");
        assert_eq!(refusals[2], None, "cast");
        assert_eq!(refusals[3], Some(Refused::NoMana), "the power is spent");
    }

    /// A famine of radius 2 lays a graphic on every map tile of the 5 × 5 square around its tile
    /// (`ListTilesInSquare_006355cc`, both ends), two draws each: 50 draws in the open.
    #[test]
    fn a_famine_draws_twice_for_each_tile_of_its_square() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        world.lay_famine((5, 5), 2.0);
        for _ in 0..50 {
            probe.generate();
        }
        assert_eq!(world.random_state(), probe.state(), "50 draws");
    }

    /// A famine at the diamond's edge draws for the tiles that lie on it alone (004ab69d): the
    /// corners of the grid beyond it hold no tile (deathmatch game 1111, tick 15,594: 24 of 25).
    #[test]
    fn a_famine_at_the_edge_of_the_diamond_leaves_out_the_corners() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        // The square around (16, 17) reaches past the edge x + y = 31 by its first corner:
        // (14, 15) and (14, 16), (15, 15) lie under it, the three tiles whose sum is below 31.
        let below = |x: u32, y: u32| world.map.tile(x, y).is_none();
        assert!(below(14, 15) && below(14, 16) && below(15, 15), "off the diamond");
        assert!(!below(14, 17) && !below(15, 16) && !below(16, 15), "on its edge");
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        world.lay_famine((16, 17), 2.0);
        for _ in 0..44 {
            probe.generate();
        }
        assert_eq!(world.random_state(), probe.state(), "22 of the 25 tiles");
    }

    /// A famine cast beside an enemy citizen (in the struck set) waits out its graphic (5000 ms),
    /// then strikes at its clock's next blow (5050 ms: its blows land at 1050, 3050, 5050) for its
    /// damage, never leaving fewer than 1 hit point, and ends at its duration. Its reach is the
    /// square `QueryUnitsAroundPoint_00636262` lists (004ab91b): from the tile centre 5.5 with
    /// radius 2, tiles 3 to 7 each way, so a citizen at the square's corner (2.8 tiles off) and
    /// the caster's own citizen starve too, and one at tile 8 is untouched.
    #[test]
    fn famines_starve_but_never_kill() {
        use crate::command::{Action, Command};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].mana_maximum = 200;
        fixture.classes[1].range = 6.0;
        fixture.classes[2].hit_points = 100;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[73][0] = 1 << 2;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_FAMINE,
            cost: 100,
            unit_set: 73,
            radius: 2.0,
            damage: 250.0,
            pulse_milliseconds: 2000,
            duration_milliseconds: 7000,
            wait_milliseconds: 5000,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, prophet);
        let near = world.spawn(0, 2, 6.5, 5.5, None).unwrap();
        let far = world.spawn(0, 2, 8.5, 6.5, None).unwrap();
        let corner = world.spawn(0, 2, 7.5, 7.5, None).unwrap();
        let own = world.spawn(1, 2, 3.2, 6.9, None).unwrap();
        let action = Action::Cast { unit: prophet, tech: 9900, tile: (5, 5) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..99 {
            world.step();
        }
        assert_eq!(world.unit(near).unwrap().hit_points, 100, "untouched before the strike");
        for _ in 0..51 {
            world.step();
        }
        assert_eq!(world.unit(near).unwrap().hit_points, 1, "250 capped to leave one");
        assert_eq!(world.unit(far).unwrap().hit_points, 100, "beyond its reach");
        assert_eq!(world.unit(corner).unwrap().hit_points, 1, "the square's corner");
        assert_eq!(world.unit(own).unwrap().hit_points, 1, "whatever its owner");
        assert_eq!(world.calamities().len(), 0, "over at 7 seconds");
    }

    /// A plague cast on an enemy citizen infects it, spreads to a citizen half a tile away
    /// (one second at a time, 0.5 a second here), and its blows kill both; a cast on a unit
    /// outside its set is refused.
    #[test]
    fn plagues_spread_and_kill() {
        use crate::command::{Action, Command};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].mana_maximum = 300;
        fixture.classes[1].range = 6.0;
        fixture.classes[2].hit_points = 30;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[72][0] = 1 << 2;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_PLAGUE,
            cost: 100,
            unit_set: 72,
            damage: 6.0,
            pulse_milliseconds: 3000,
            duration_milliseconds: 300_000,
            spread_radius: 0.9,
            spread_chance: 0.5,
            spread_milliseconds: 1000,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        crate::world::tests::form_keeping_stances(&mut world);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, prophet);
        let first = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
        let second = world.spawn(0, 2, 6.0, 5.5, None).unwrap();
        let cast = |sequence, target, tile| Command {
            tick: sequence,
            player: 1,
            sequence,
            action: Action::CastOn { unit: prophet, tech: 9900, target, tile },
        };
        world.submit(cast(0, prophet, (3, 3))).unwrap();
        world.step();
        assert!(world.calamities().is_empty(), "the prophet is not of the plague's set");
        world.submit(cast(1, first, (0, 0))).unwrap();
        world.step();
        assert!(world.calamities().is_empty(), "the order's tile is off the map (`CanCast`)");
        // The bit the last beat of an immunity area left is not the cast's question.
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].shielded = crate::areas::CALAMITY_IMMUNE;
        world.submit(cast(2, first, (5, 5))).unwrap();
        world.step();
        assert_eq!(world.calamities()[0].afflicted(), &[first], "the target first");
        assert_eq!(world.unit(prophet).unwrap().mana, 200, "the cost is paid");
        for _ in 0..400 {
            world.step();
        }
        assert!(world.unit(second).is_none_or(|u| !u.alive || u.hit_points < 30), "it spread");
        for _ in 0..400 {
            world.step();
        }
        assert!(world.unit(first).is_none_or(|u| !u.alive), "plague kills");
        assert!(world.unit(second).is_none_or(|u| !u.alive), "both");
    }

    /// Fire's blows (`EEFireFunctor::ApplyDamage` 004af915) spare a burning unit held inside a
    /// container, and strike it again once it stands free: 65 at the period's blow (2000 ms
    /// into a 4000 ms period, the clock rounding to nearest); a chain's part with a container
    /// is spared as well.
    #[test]
    fn fire_spares_the_contained() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].hit_points = 1000;
        let mut world = fixture.world(3);
        let burning = world.spawn(0, 2, 6.5, 6.5, None).unwrap();
        let index = world.index_of(burning).unwrap();
        let class = super::Class {
            kind: super::KIND_FIRE,
            damage: 65.0,
            pulse_milliseconds: 4000,
            spread_milliseconds: 4000,
            duration_milliseconds: 70_000,
            spare_hostile: true,
            ..super::Class::default()
        };
        let mut calamity = super::Calamity { caster: u32::MAX, ..super::Calamity::default() };
        calamity.infected[0] = burning;
        calamity.infected_count = 1;
        world.units[crate::map::index(index)].held = true;
        for _ in 0..80 {
            world.contagion(&mut calamity, &class);
        }
        assert_eq!(world.unit(burning).unwrap().hit_points, 1000, "held, it does not burn");
        world.units[crate::map::index(index)].held = false;
        for _ in 0..80 {
            world.contagion(&mut calamity, &class);
        }
        assert_eq!(world.unit(burning).unwrap().hit_points, 935, "free, it burns");
        // A part chained after its head (`+0x1cc` set) burns no more than a held unit.
        world.units[crate::map::index(index)].container = 99;
        for _ in 0..80 {
            world.contagion(&mut calamity, &class);
        }
        assert_eq!(world.unit(burning).unwrap().hit_points, 935, "a chained part is spared");
    }

    /// A contagion whose period is 0 tries to spread on every tick (`EEContagionHelper::Update`
    /// 004af208 skips the period test), its clock gaining every tick and never losing it, its
    /// time since the last try always 0; one with a period of 100 ms waits past it.
    #[test]
    fn a_contagion_of_period_zero_spreads_every_tick() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let class = super::Class {
            kind: super::KIND_PLAGUE,
            pulse_milliseconds: 1000,
            spread_milliseconds: 0,
            ..super::Class::default()
        };
        let mut calamity = super::Calamity { caster: u32::MAX, ..super::Calamity::default() };
        for _ in 0..3 {
            world.contagion(&mut calamity, &class);
        }
        assert_eq!((calamity.spread_clock, calamity.since_spread), (150.0, 0.0), "a try each tick");
        let class = super::Class { spread_milliseconds: 100, ..class };
        let mut calamity = super::Calamity { caster: u32::MAX, ..super::Calamity::default() };
        for _ in 0..2 {
            world.contagion(&mut calamity, &class);
        }
        assert_eq!((calamity.spread_clock, calamity.since_spread), (100.0, 100.0), "not past it");
        world.contagion(&mut calamity, &class);
        assert_eq!((calamity.spread_clock, calamity.since_spread), (50.0, 0.0), "tried");
    }

    /// A spread try (`FUN_004aef93`) draws once for every unit of the set in the square of
    /// tiles `floor(x ± r)` around each infected unit, the infected one itself included, and
    /// catches only those within `r`: here the source at (6.5, 6.5), a citizen at (7.4, 7.4)
    /// in the square but 1.27 off, and one 0.7 off cost three draws and catch the last; one on
    /// tile 9 is outside the square and costs none. A held source draws nothing.
    #[test]
    fn spreads_draw_over_the_square_and_catch_within_the_circle() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].hit_points = 30;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[72][0] = 1 << 2;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        let source = world.spawn(0, 2, 6.5, 6.5, None).unwrap();
        world.spawn(0, 2, 7.4, 7.4, None).unwrap();
        let near = world.spawn(0, 2, 6.5, 7.2, None).unwrap();
        world.spawn(0, 2, 9.5, 6.5, None).unwrap();
        let class = super::Class {
            kind: super::KIND_PLAGUE,
            unit_set: 72,
            spread_radius: 1.0,
            spread_chance: 1.0,
            ..super::Class::default()
        };
        let mut calamity = super::Calamity { since_spread: 1000.0, ..super::Calamity::default() };
        calamity.infected[0] = source;
        calamity.infected_count = 1;
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        world.spread(&mut calamity, &class);
        for _ in 0..3 {
            probe.generate();
        }
        assert_eq!(world.random_state(), probe.state(), "three draws");
        assert_eq!(calamity.afflicted(), &[source, near], "the near one caught");
        let index = world.index_of(source).unwrap();
        world.units[crate::map::index(index)].held = true;
        let before = world.random_state();
        world.spread(&mut calamity, &class);
        assert_ne!(world.random_state(), before, "the caught one still spreads");
        calamity.infected_count = 1;
        let before = world.random_state();
        world.spread(&mut calamity, &class);
        assert_eq!(world.random_state(), before, "a held source draws nothing");
    }

    /// Units replaced this tick are in the contagion's list and in their region cells until its
    /// end, and a try asks neither's life (004aef93): an infected one still spreads from where it
    /// stood, both cost their draws, and only the living unit beside them is caught (004aea34
    /// asks hit points). Their new ones, in no cell yet, cost nothing.
    #[test]
    fn units_replaced_this_tick_still_cost_a_spread_its_draws() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[2].hit_points = 30;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[72][0] = 1 << 2 | 1 << 1;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        let source = world.spawn(2, 2, 6.5, 6.5, None).unwrap();
        world.spawn(2, 2, 6.5, 7.2, None).unwrap();
        let living = world.spawn(1, 2, 7.2, 6.5, None).unwrap();
        world.step();
        world.added.ticking = true;
        world.convert_units(2, 2, 1);
        assert!(world.unit(source).is_none(), "rebuilt under a new id");
        let class = super::Class {
            kind: super::KIND_PLAGUE,
            unit_set: 72,
            spread_radius: 1.0,
            spread_chance: 1.0,
            ..super::Class::default()
        };
        let mut calamity = super::Calamity { since_spread: 1000.0, ..super::Calamity::default() };
        calamity.infected[0] = source;
        calamity.infected_count = 1;
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        world.spread(&mut calamity, &class);
        for _ in 0..3 {
            probe.generate();
        }
        assert_eq!(world.random_state(), probe.state(), "a draw for each of the three");
        assert_eq!(calamity.afflicted(), &[source, living], "the living one alone caught");
    }

    /// `ContagionAddInfected_004aea34` appends to a vector without a bound, and a try lists a
    /// unit once for each source that catches it: in a crowd of 300, two sources catch all the
    /// rest, each once, with a draw for every unit in both their squares, themselves too.
    #[test]
    fn a_crowd_is_caught_whole() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.make_room(400);
        fixture.classes[2].hit_points = 30;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[72][0] = 1 << 2;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        let ids: vec::Vec<u32> = (0..300)
            .map(|at| {
                let (column, row) = (f32::from(at % 20u16), f32::from(at / 20u16));
                world.spawn(0, 2, 6.0 + column * 0.05, 6.0 + row * 0.06, None).unwrap()
            })
            .collect();
        let class = super::Class {
            kind: super::KIND_PLAGUE,
            unit_set: 72,
            spread_radius: 3.0,
            spread_chance: 1.0,
            ..super::Class::default()
        };
        let mut calamity = super::Calamity { since_spread: 1000.0, ..super::Calamity::default() };
        calamity.infected[..2].copy_from_slice(&ids[..2]);
        calamity.infected_count = 2;
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        world.spread(&mut calamity, &class);
        (0..2 * 300).for_each(|_| {
            probe.generate();
        });
        assert_eq!(world.random_state(), probe.state(), "a draw for each unit of each square");
        let mut caught = calamity.afflicted().to_vec();
        caught.sort_unstable();
        assert_eq!(caught, ids, "every one, once");
    }

    /// Fire cast on an enemy building takes half its maximum hit points at once, spreads to
    /// the owner's building beside it (which also loses half at once), and not to a building of
    /// a player at war with the owner.
    #[test]
    fn fires_burn_and_spread_among_friends() {
        use crate::command::{Action, Command};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].range = 6.0;
        fixture.classes[4].hit_points = 1000;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[83][0] = 1 << 4;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_FIRE,
            cost: 75,
            unit_set: 83,
            damage: 65.0,
            pulse_milliseconds: 4000,
            duration_milliseconds: 70_000,
            spread_radius: 4.3,
            spread_chance: 1.0,
            spread_milliseconds: 4000,
            infection_percent: 50,
            spare_hostile: true,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        world.set_war(2, 0, true);
        world.set_war(0, 2, true);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, prophet);
        let hall = world.spawn(0, 4, 5.5, 5.5, None).unwrap();
        let beside = world.spawn(0, 4, 6.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 4, 5.5, 6.5, None).unwrap();
        let tile = world.cast_tile(hall).unwrap();
        let action = Action::CastOn { unit: prophet, tech: 9900, target: hall, tile };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert_eq!(world.unit(hall).unwrap().hit_points, 500, "half at once");
        assert!(world.unit(hall).unwrap().undeletable, "burning, it may not be deleted");
        assert_eq!(world.afflictions(hall), 4, "fire's bit");
        assert_eq!(world.afflictions(enemy), 0);
        for _ in 0..90 {
            world.step();
        }
        let afflicted = world.calamities()[0].afflicted();
        assert!(afflicted.contains(&beside), "it spread to the owner's building");
        assert!(!afflicted.contains(&enemy), "not to one hostile to it");
        assert!(world.unit(beside).unwrap().hit_points <= 500, "half at once again");
        assert_eq!(world.unit(enemy).unwrap().hit_points, 1000);
        assert!(!world.unit(enemy).unwrap().undeletable, "never burnt");
        for _ in 0..1400 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "burnt out at its duration");
        // Dead or alive, each was let go: as it died or at the end.
        let burnt = [hall, beside].map(|id| world.units().iter().find(|u| u.id == id).copied());
        assert!(burnt.iter().all(Option::is_some), "still in the table");
        assert!(burnt.iter().flatten().all(|u| !u.undeletable), "let go");
        assert_eq!(world.afflictions(beside), 0, "nothing afflicts it now");
    }

    /// Fire's first blow is stored once, from the percentage, 0.01 as an `f32` and the maximum
    /// together (004af994): 10% of 15 is 1.49999997 on the stack, 1.5 stored, 2 rounded to
    /// even, where a share stored first would give 1. The game's own 50% halves as expected.
    #[test]
    fn an_infection_is_rounded_once() {
        let blow = |percent: i32, hit_points: u32| {
            let kind = crate::classes::Class { hit_points, ..Default::default() };
            super::infection_blow(percent, &kind)
        };
        assert_eq!(blow(10, 15), 2, "not 1");
        assert_eq!(blow(10, 35), 4, "not 3");
        assert_eq!((blow(50, 1000), blow(50, 15)), (500, 8), "the game's fire");
        assert_eq!(blow(0, 1000), 0, "no share");
    }

    /// A hurricane spawns its storm (here the fixture's fighter class) for the caster at the
    /// place, blows on a building of a player the caster is at war with but not on one at
    /// peace, and kills its storm when it ends.
    #[test]
    fn hurricanes_blow_on_enemies() {
        use crate::command::{Action, Command};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].range = 6.0;
        fixture.classes[4].hit_points = 1000;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[75][0] = 1 << 4;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_HURRICANE,
            cost: 100,
            unit_set: 75,
            damage: 100.0,
            pulse_milliseconds: 1000,
            radius: 2.0,
            duration_milliseconds: 3000,
            object: 1,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, prophet);
        let enemy = world.spawn(2, 4, 6.5, 5.5, None).unwrap();
        let action = Action::Cast { unit: prophet, tech: 9900, tile: (5, 5) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let storm = world.calamities()[0].storm;
        assert!(world.unit(storm).is_some_and(|s| s.alive && s.owner == 1), "the caster's storm");
        assert!(world.unit(storm).unwrap().undeletable, "the storm may not be deleted");
        assert_eq!(world.calamities()[0].height, 0.0, "no second graphic, no height");
        for _ in 0..30 {
            world.step();
        }
        assert!(world.unit(enemy).unwrap().hit_points < 1000, "it blew on the enemy");
        world.set_war(1, 2, false);
        let calm = world.unit(enemy).unwrap().hit_points;
        for _ in 0..20 {
            world.step();
        }
        assert_eq!(world.unit(enemy).unwrap().hit_points, calm, "not on a player at peace");
        for _ in 0..20 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over at its duration");
        assert!(world.unit(storm).is_none_or(|s| !s.alive), "and its storm is gone");
    }

    /// The calamity holds its storm by reference (004a8577): one killed before the end blows on
    /// from where it died, and no other is made (004ab08a). A storm made anew for a loaded
    /// game, whose file holds only the pulse, starts its pulses over (004ab099, 004aaf1b).
    #[test]
    fn a_dead_storm_blows_on() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[4].hit_points = 1000;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[75][0] = 1 << 4;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let enemy = world.spawn(2, 4, 6.5, 5.5, None).unwrap();
        let class = super::Class {
            kind: super::KIND_HURRICANE,
            unit_set: 75,
            damage: 100.0,
            pulse_milliseconds: 1000,
            radius: 3.0,
            duration_milliseconds: 60_000,
            object: 1,
            ..super::Class::default()
        };
        let mut storm =
            super::Calamity { player: 1, x: 5.5, y: 5.5, pulse: 990, ..super::Calamity::default() };
        world.hurricane(&mut storm, &class);
        assert_eq!(storm.pulse, 50, "the pulses start with the storm");
        let made = storm.storm;
        let index = world.index_of(made).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill_as(index, crate::units::Killed::Gone);
        for _ in 0..19 {
            world.hurricane(&mut storm, &class);
        }
        assert_eq!(world.unit(enemy).unwrap().hit_points, 900, "its first pulse at a second");
        assert_eq!(storm.storm, made, "no other storm");
    }

    /// A quake's pulse strikes a gate once, not once for each of its five parts, which all
    /// pass the blow to the head (004aa84f to 004aa8ab).
    #[test]
    fn a_quake_strikes_a_gate_once() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let [_, _, head, ..] = gate_at(world, 1, (6, 5));
            let before = world.unit(head).unwrap().hit_points;
            let (x, y) = (world.unit(head).unwrap().x, world.unit(head).unwrap().y);
            let class = super::Class {
                kind: super::KIND_EARTHQUAKE,
                respects_immunity: true,
                damage: 1.0,
                damage_factor: 1.0,
                radius: 5.0,
                ..super::Class::default()
            };
            let quake = super::Calamity { x, y, ..super::Calamity::default() };
            world.shake_down(&quake, &class, (1, 5.0));
            assert_eq!(world.unit(head).unwrap().hit_points, before - 1, "one blow a pulse");
        });
    }

    /// A storm's blow reaches the units whose centres lie within its radius, however wide the
    /// others are: the search lists them by their centres.
    #[test]
    fn a_storm_strikes_within_its_radius() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[4].hit_points = 1000;
        fixture.classes[4].outer_collision_sphere = 2.0;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[75][0] = 1 << 4;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let near = world.spawn(2, 4, 6.5, 4.5, None).unwrap();
        let wide = world.spawn(2, 4, 8.5, 4.5, None).unwrap();
        let class = super::Class {
            kind: super::KIND_HURRICANE,
            unit_set: 75,
            damage: 100.0,
            radius: 3.0,
            ..super::Class::default()
        };
        let storm = super::Calamity {
            player: 1,
            x: 4.5,
            y: 4.5,
            storm: 9999,
            ..super::Calamity::default()
        };
        world.blow(&storm, &class, 1);
        assert_eq!(world.unit(near).unwrap().hit_points, 900, "two tiles off");
        assert_eq!(world.unit(wide).unwrap().hit_points, 1000, "four off, its edge within");
    }

    /// A scenario trigger starts a famine with no caster at a tile: it strikes the citizen there
    /// at 5050 ms as a cast one does; a plague with no unit to strike is ignored.
    #[test]
    fn triggers_start_calamities() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].hit_points = 100;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[73][0] = 1 << 2;
        fixture.sets = sets;
        let famine = super::Class {
            kind: super::KIND_FAMINE,
            unit_set: 73,
            radius: 2.0,
            damage: 250.0,
            pulse_milliseconds: 2000,
            duration_milliseconds: 7000,
            wait_milliseconds: 5000,
            ..super::Class::default()
        };
        let plague =
            super::Class { kind: super::KIND_PLAGUE, unit_set: 73, ..super::Class::default() };
        fixture.calamities = vec![famine, plague];
        let mut world = fixture.world(3);
        let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
        world.trigger_calamity(1, (5, 5), None);
        assert!(world.calamities().is_empty(), "a plague needs its unit");
        // In the grid but off the diamond there is no tile to start one on (004a8eb0).
        let before = world.random_state();
        world.trigger_calamity(0, (0, 0), None);
        assert!(world.calamities().is_empty(), "no tile there");
        assert_eq!(world.random_state(), before, "nothing drawn for it");
        world.trigger_calamity(0, (5, 5), None);
        assert_eq!(world.calamities()[0].caster, u32::MAX, "no caster");
        for _ in 0..102 {
            world.step();
        }
        assert_eq!(world.unit(citizen).unwrap().hit_points, 1, "struck as a cast famine strikes");
    }

    /// A power tech 9900 granting calamity 0, made by class 1 (the fixture's fighter), and the sets: 145 the prophets (class 1 unless a hero), 86 and 85 class 2.
    fn power_fixture(class: super::Class, hero: bool) -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].range = 6.0;
        fixture.classes[2].hit_points = 1000;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        if !hero {
            sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        }
        (sets[85][0], sets[86][0]) = (1 << 2, 1 << 2);
        fixture.sets = sets;
        fixture.calamities = vec![class];
        let mut tech = crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            ..crate::techs::Tech::default()
        };
        // Prophets and heroes alike cast what their class produces (`UnitMayCast_005befcb`).
        (tech.producers[0], tech.producer_count) = (1, 1);
        fixture.techs.push(tech);
        fixture
    }

    /// A place power cast on a corner of the grid, off the map's diamond, starts nothing and
    /// costs nothing (`StartCalamityAtTile_004a8e46`: no record for the tile, 004a8eb0).
    #[test]
    fn a_cast_off_the_diamond_is_not_paid_for() {
        let famine =
            super::Class { kind: super::KIND_FAMINE, cost: 60, radius: 1.0, ..Default::default() };
        let mut fixture = power_fixture(famine, false);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).mana = 100;
        world.cast_at(index, 0, (0, 0));
        assert_eq!((world.calamities().len(), world.unit(id).unwrap().mana), (0, 100), "nothing");
        world.cast_at(index, 0, (6, 6));
        assert_eq!((world.calamities().len(), world.unit(id).unwrap().mana), (1, 40), "cast");
    }

    /// A cast is the selection's (`EEMCastCalamity::Execute` 004b455d): whichever prophet the
    /// message names, the first in the selection's order with the power's cost casts, alone; the
    /// next order is the next one's, and one after that nobody's. A prophet outside the
    /// selection never casts.
    #[test]
    fn the_first_of_the_selection_with_the_power_casts() {
        use crate::command::{Action, Command};
        let famine = super::Class {
            kind: super::KIND_FAMINE,
            cost: 100,
            unit_set: 85,
            radius: 1.0,
            pulse_milliseconds: 2000,
            duration_milliseconds: 60_000,
            ..super::Class::default()
        };
        let mut fixture = power_fixture(famine, false);
        let mut world = fixture.world(3);
        let citizen = world.spawn(1, 2, 2.5, 4.5, None).unwrap();
        let prophets: [u32; 3] = core::array::from_fn(|i| {
            #[allow(clippy::cast_precision_loss, reason = "a small offset")]
            let x = 2.5 + i as f32;
            world.spawn(1, 1, x, 3.5, None).unwrap()
        });
        world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
        let mut sequence = 0;
        let mut send = |world: &mut crate::world::World<'_>, action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            sequence += 1;
        };
        for unit in [citizen, prophets[2], prophets[0]] {
            send(&mut world, Action::Select { unit });
        }
        for count in [1, 2, 2] {
            // The panel's unit is named each time.
            send(&mut world, Action::Cast { unit: prophets[0], tech: 9900, tile: (5, 5) });
            world.step();
            assert_eq!(world.calamities().len(), count, "one cast an order");
        }
        let by: [u32; 2] = core::array::from_fn(|at| world.calamities()[at].caster);
        assert_eq!(by, [prophets[2], prophets[0]], "in the selection's order");
        assert!(world.unit(prophets[1]).unwrap().mana >= 100, "not selected, not asked");
    }

    /// A battle cry: no graphics, radius 1, 90 s, set 86, cast on a place within its own 7
    /// tiles.
    const BATTLE_CRY: super::Class = super::Class {
        kind: super::KIND_EXTRA_DAMAGE,
        cost: 75,
        unit_set: 86,
        range: 7.0,
        respects_immunity: false,
        damage: 0.0,
        damage_factor: 0.0,
        pulse_milliseconds: 0,
        cracks: 0,
        radius: 1.0,
        growth_milliseconds: 0,
        travel_lifetime: 0,
        duration_milliseconds: 90_000,
        wait_milliseconds: 0,
        spread_radius: 0.0,
        spread_chance: 0.0,
        spread_milliseconds: 0,
        infection_percent: 0,
        spare_hostile: false,
        object: -1,
        water_only: false,
        raises_morale: false,
        hit_point_share: 0.0,
        first_graphic: false,
        margin_tiles: 0,
        shake_period: 0.0,
        inner_radius: 0.0,
        begin_height: 0.0,
    };

    /// A hero (not a prophet, but its class makes the power's tech) casts a battle cry beside
    /// an enemy and a friendly citizen: the enemy on the next tile is shaken and takes 60%
    /// more damage, the friend and an enemy two tiles away are not, and at 90 s it lets go. A
    /// unit that neither is a prophet nor makes the tech may not cast it.
    #[test]
    fn battle_cries_shake_enemies() {
        use crate::command::{Action, Command};
        let mut fixture = power_fixture(BATTLE_CRY, true);
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let hero = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let enemy = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        let far = world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        let friend = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
        let other = world.spawn(1, 2, 3.5, 2.5, None).unwrap();
        let cast = |sequence, unit| Command {
            tick: sequence,
            player: 1,
            sequence,
            action: Action::Cast { unit, tech: 9900, tile: (5, 5) },
        };
        // The selection casts, whoever the order names.
        world.selection_add(1, other);
        world.submit(cast(0, other)).unwrap();
        world.step();
        assert!(world.calamities().is_empty(), "a citizen may not cast it");
        world.selection_add(1, hero);
        world.submit(cast(1, hero)).unwrap();
        world.step();
        assert_eq!(world.unit(hero).unwrap().mana, 25, "the cost is paid");
        assert_eq!(world.calamities()[0].afflicted(), &[enemy], "the enemy within one tile");
        assert_eq!(world.unit(enemy).unwrap().shaken, 1);
        assert_eq!(world.unit(far).unwrap().shaken, 0, "two tiles away");
        assert_eq!(world.unit(friend).unwrap().shaken, 0, "not a friend");
        let (index, before) =
            (world.index_of(enemy).unwrap(), world.unit(enemy).unwrap().hit_points);
        world.wound(index, 100, hero);
        assert_eq!(before - world.unit(enemy).unwrap().hit_points, 160, "100 and 60 more");
        for _ in 0..1800 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over at 90 s");
        assert_eq!(world.unit(enemy).unwrap().shaken, 0, "let go");
    }

    /// A Shield Battery cast on the caster's own citizen raises its morale once its graphic
    /// (500 ms) has played: it then takes a fifth of a blow, until the battery ends at 2 s.
    #[test]
    fn shield_batteries_hearten_their_unit() {
        use crate::command::{Action, Command};
        let battery = super::Class {
            kind: super::KIND_MORALE,
            cost: 50,
            unit_set: 85,
            range: 6.0,
            duration_milliseconds: 2000,
            wait_milliseconds: 500,
            raises_morale: true,
            ..super::Class::default()
        };
        let mut fixture = power_fixture(battery, true);
        let mut world = fixture.world(3);
        let hero = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, hero);
        let citizen = world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        let tile = world.cast_tile(citizen).unwrap();
        let action = Action::CastOn { unit: hero, tech: 9900, target: citizen, tile };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..9 {
            world.step();
        }
        assert_eq!(world.unit(citizen).unwrap().heartened, 0, "before its graphic has played");
        world.step();
        assert_eq!(world.unit(citizen).unwrap().heartened, 1);
        let (index, before) =
            (world.index_of(citizen).unwrap(), world.unit(citizen).unwrap().hit_points);
        world.wound(index, 100, hero);
        let taken = before - world.unit(citizen).unwrap().hit_points;
        assert_eq!(taken, 20, "80 of 100 taken away");
        for _ in 0..30 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over at 2 s");
        assert_eq!(world.unit(citizen).unwrap().heartened, 0, "let go");
    }

    /// Both counters take their shares of the damage as it arrives: 10 raised and lowered is
    /// 10 − 8 + 6; 5 lowered is 5 + round(3.0); 3 raised is 3 − round(2.4).
    #[test]
    fn morale_counters_scale_damage() {
        assert_eq!(crate::shots::under_calamities(10, (1, 1)), 8);
        assert_eq!(crate::shots::under_calamities(5, (0, 2)), 8);
        assert_eq!(crate::shots::under_calamities(3, (1, 0)), 1);
        assert_eq!(crate::shots::under_calamities(7, (0, 0)), 7);
    }

    /// A volcano rising from data 366 and throwing lava 367 (the original's objects, so the
    /// lava's immunity rule applies), a two-tile building with a splash of one tile.
    fn volcano_fixture() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].range = 10.0;
        fixture.classes[2].hit_points = 1000;
        let lava = usize::try_from(super::LAVA_OBJECT).unwrap();
        fixture.classes.resize(lava + 1, crate::classes::Class::default());
        fixture.classes[lava - 1] = crate::classes::Class {
            present: true,
            hit_points: 9999,
            unit_class: 2,
            tile_size: 2,
            range: 9.0,
            reload_milliseconds: 2000,
            attack: 10.0,
            area_effect: 1.0,
            combat_type: Some(0),
            projectile: super::LAVA_OBJECT,
            ..crate::classes::Class::default()
        };
        fixture.classes[lava] = crate::classes::Class { present: true, ..Default::default() };
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(super::PROPHET_SET).unwrap()][0] = 1 << 1;
        fixture.sets = sets;
        fixture.calamities = vec![super::Class {
            kind: super::KIND_VOLCANO,
            cost: 60,
            unit_set: 101,
            respects_immunity: true,
            object: super::LAVA_OBJECT - 1,
            wait_milliseconds: 1000,
            duration_milliseconds: 20_000,
            inner_radius: 1.0,
            radius: 3.0,
            ..super::Class::default()
        }];
        fixture.techs.push(crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        fixture
    }

    /// The volcano's script, as the game's `volcano.tai` reads without its death include.
    const VOLCANO_SCRIPT: &[u8] = b"
        Idle { ChooseRandomVolcanoTarget true(AttackLocation) }
        AttackLocation { ReadyToFireAgain true(Idle) }
    ";

    /// A prophet casts a volcano at tile (6, 6): it is refused where its footprint would leave
    /// the map. After its delay (1000 ms) the volcano rises there for the caster and the
    /// citizen standing on its footprint is moved off it. Run by its script, it throws lava
    /// one point after another until a ring of enemy citizens around it has been hit, and
    /// at its duration it is killed. Every citizen is scripted too, idle under the same table.
    #[test]
    fn volcanoes_rise_and_throw_lava() {
        use crate::command::{Action, Command};
        let (mut actions, mut transitions, mut conditions) =
            (vec![tai::Action::default(); 8], vec![tai::Transition::default(); 8], vec![0; 16]);
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(VOLCANO_SCRIPT, &mut |_| None, storage).unwrap();
        assert!(crate::behavior::scriptable(&table));
        let tables = [table];
        let mut fixture = volcano_fixture();
        let mut world = fixture.world(3);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        world.set_behaviors(crate::behavior::Behaviors { tables: &tables, stances: &[] });
        world.set_war(1, 0, true);
        let prophet = world.spawn(1, 1, 3.5, 2.5, None).unwrap();
        world.selection_add(1, prophet);
        let standing = world.spawn(0, 2, 6.5, 6.5, None).unwrap();
        let ring: vec::Vec<u32> = [(8.5, 6.5), (4.5, 6.5), (6.5, 8.5), (6.5, 4.5)]
            .iter()
            .chain(&[(8.5, 8.5), (4.5, 4.5), (8.5, 4.5), (4.5, 8.5)])
            .map(|(x, y)| world.spawn(0, 2, *x, *y, None).unwrap())
            .collect();
        let cast = |sequence, tile| Command {
            tick: sequence,
            player: 1,
            sequence,
            action: Action::Cast { unit: prophet, tech: 9900, tile },
        };
        world.submit(cast(0, (0, 6))).unwrap();
        world.step();
        assert!(world.calamities().is_empty(), "its footprint would leave the map");
        world.submit(cast(1, (6, 6))).unwrap();
        for _ in 0..21 {
            world.step();
        }
        let volcano = world.calamities()[0].storm;
        let risen = *world.unit(volcano).unwrap();
        assert!(risen.alive && risen.owner == 1, "risen");
        // Half a tile left of and below its point, 0.9 below the calamity's height (the flat
        // ground and no graphic's radius here) and a building's thousandth up, unturned.
        assert_eq!((risen.x, risen.y, risen.yaw), (6.0, 6.0, 0.0));
        assert_eq!(risen.z.to_bits(), ((0.0f32 - 0.9) + 0.001).to_bits());
        let moved = world.unit(standing).unwrap();
        assert!(!(5..=6).contains(&moved.tile().0) || !(5..=6).contains(&moved.tile().1));
        for _ in 0..300 {
            world.step();
        }
        let hit = ring.iter().filter(|id| world.unit(**id).is_none_or(|u| u.hit_points < 1000));
        assert!(hit.count() > 0, "the lava has struck");
        for _ in 0..100 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over at its duration");
        assert!(world.unit(volcano).is_none_or(|v| !v.alive), "and the volcano is gone");
    }

    /// A volcano's next point (`PickLavaTarget_004adb20`) is its position plus the two stored
    /// products of the drawn angle's cosines with the distance kept on the stack, kept exactly
    /// and not taken to its tile's centre; a point off the map's diamond is drawn again. Checked
    /// against the draws replayed on a generator of the same state.
    #[test]
    fn lava_points_are_exact_and_on_the_map() {
        use crate::behavior::{Point, Target};
        use crate::scalar::{X87, cos, sin};
        let mut fixture = volcano_fixture();
        let mut world = fixture.world(3);
        let class = world.rules.catalog.calamities[0];
        let centre = (2.0f32, 3.0f32);
        let mut retried = 0u32;
        for _ in 0..200 {
            let mut random = world.random;
            let Target::Ground { x, y, point } = world.pick_lava_target(centre, &class) else {
                panic!("a place");
            };
            let Point::Exact { x: px, y: py, z } = point else { panic!("an exact point") };
            let (px, py) = (f32::from_bits(px), f32::from_bits(py));
            assert!((0.0..1.0).contains(&(px - f32::from(x))), "its tile");
            assert!((0.0..1.0).contains(&(py - f32::from(y))), "its tile");
            assert!(world.map.tile(u32::from(x), u32::from(y)).is_some(), "on the map");
            assert_eq!(f32::from_bits(z), world.map.lowest(u32::from(x), u32::from(y)));
            let mut tries = 0u32;
            loop {
                let angle =
                    (random.quotient() * core::f32::consts::TAU - core::f32::consts::PI).store();
                let share = random.generate();
                // Inner 1, outer 3: exact in `f64`, as the stack holds it.
                let distance = f64::from(share) * 3.0 + (1.0 - f64::from(share));
                let at = |cosine: f32| (X87::load(cosine) * X87::load_double(distance)).store();
                let (dx, dy) = (at(cos(angle)), at(sin(angle)));
                if (centre.0 + dx, centre.1 + dy) == (px, py) {
                    break;
                }
                tries += 1;
                assert!(tries < super::LAVA_TRIES_MAX, "the draws agree");
            }
            retried += tries;
        }
        assert!(retried > 0, "some points fall off the map near its edge");
    }

    /// Lava landing on two enemy citizens hurts the one in the open and spares the one an area
    /// effect makes immune to calamities.
    #[test]
    fn lava_spares_the_immune() {
        let mut fixture = volcano_fixture();
        let mut world = fixture.world(3);
        let object = u16::try_from(super::LAVA_OBJECT - 1).unwrap();
        let volcano = world.spawn(1, object, 6.5, 6.5, None).unwrap();
        let open = world.spawn(0, 2, 9.5, 6.5, None).unwrap();
        let immune = world.spawn(0, 2, 9.5, 6.5, None).unwrap();
        let shield = crate::areas::CALAMITY_IMMUNE;
        world.units[crate::map::index(world.index_of(immune).unwrap())].shielded = shield;
        let index = world.index_of(volcano).unwrap();
        world.strike_ground(index, [9.5, 6.5, 0.0]);
        assert!(world.unit(open).unwrap().hit_points < 1000, "the open one is burnt");
        assert_eq!(world.unit(immune).unwrap().hit_points, 1000, "the immune one is spared");
        // Unscripted, it throws lava on its own once reloaded, and seeks no enemy.
        for _ in 0..41 {
            world.step();
        }
        let thrown = world.unit(volcano).unwrap();
        assert!(matches!(thrown.goal.target, crate::behavior::Target::Ground { .. }));
        assert_eq!(thrown.order, crate::units::Order::Idle, "no attack of its own");
    }

    /// The Resonator, cast by a hero on a place, takes the enemy citizen within one tile
    /// after its graphic (1000 ms), then strikes it once, at 1400 ms (its 700 ms clock rounds
    /// to nearest), for 7 × its attack of 10. A friend and an enemy two tiles away are
    /// untouched, it ends at 2 s, and a trigger cannot start it without a caster.
    #[test]
    fn resonators_strike_by_their_victims_attack() {
        use crate::command::{Action, Command};
        let resonator = super::Class {
            kind: super::KIND_AREA_EFFECT,
            cost: 75,
            unit_set: 86,
            range: 8.0,
            radius: 1.0,
            damage: 7.0,
            pulse_milliseconds: 700,
            duration_milliseconds: 2000,
            wait_milliseconds: 1000,
            first_graphic: true,
            ..super::Class::default()
        };
        let mut fixture = power_fixture(resonator, true);
        // Too short-sighted to start fights of their own.
        (fixture.classes[1].line_of_sight, fixture.classes[2].line_of_sight) = (0.5, 0.5);
        let mut world = fixture.world(3);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        world.set_war(1, 2, true);
        world.trigger_calamity(0, (5, 5), None);
        assert!(world.calamities().is_empty(), "no caster, no resonance");
        let hero = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, hero);
        let enemy = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        let far = world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        let friend = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
        let action = Action::Cast { unit: hero, tech: 9900, tile: (5, 5) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..20 {
            world.step();
        }
        assert_eq!(world.calamities()[0].afflicted(), &[enemy], "after its graphic");
        for _ in 0..7 {
            world.step();
        }
        assert_eq!(world.unit(enemy).unwrap().hit_points, 1000, "not before 1400 ms");
        world.step();
        assert_eq!(world.unit(enemy).unwrap().hit_points, 930, "7 × 10 once");
        for _ in 0..12 {
            world.step();
        }
        assert!(world.calamities().is_empty(), "over at 2 s");
        assert_eq!(world.unit(enemy).unwrap().hit_points, 930, "struck once");
        assert_eq!(world.unit(far).unwrap().hit_points, 1000, "two tiles away");
        assert_eq!(world.unit(friend).unwrap().hit_points, 1000, "not a friend");
    }

    /// An area effect whose record names no first graphic fails its `Begin` (004a98ed): the
    /// hero's cast keeps no calamity, but its power is spent.
    #[test]
    fn an_area_effect_without_its_graphic_does_not_begin() {
        use crate::command::{Action, Command};
        let resonator = super::Class {
            kind: super::KIND_AREA_EFFECT,
            cost: 75,
            unit_set: 86,
            range: 8.0,
            radius: 1.0,
            duration_milliseconds: 2000,
            ..super::Class::default()
        };
        let mut fixture = power_fixture(resonator, true);
        let mut world = fixture.world(3);
        world.set_sees_all(1, true);
        let hero = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.selection_add(1, hero);
        let before = world.unit(hero).unwrap().mana;
        let action = Action::Cast { unit: hero, tech: 9900, tile: (5, 5) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert!(world.calamities().is_empty(), "nothing begins");
        assert_eq!(world.unit(hero).unwrap().mana + 75, before, "the power is spent");
    }

    /// One calamity past the port's room stops the game: left out, it would act in the
    /// original's game and not here.
    #[test]
    #[should_panic(expected = "the calamities are full: 128, 128 fit")]
    fn a_calamity_past_the_room_stops_the_game() {
        let mut fixture = crate::world::tests::Fixture::sized(24);
        let mut world = fixture.world(3);
        for _ in 0..=super::CALAMITIES_MAX {
            world.append_calamity(super::Calamity::default());
        }
    }

    /// One unit more than a calamity can afflict stops the game.
    #[test]
    #[should_panic(expected = "the units a calamity afflicts are full: 2048, 2048 fit")]
    fn a_unit_ill_past_the_room_stops_the_game() {
        let mut calamity = super::Calamity::default();
        for id in 1..=2049 {
            calamity.infect(id);
        }
    }
}

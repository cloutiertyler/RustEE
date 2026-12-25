//! Unit animation as simulation state (`notes/rendering.md` 8.1.1, `notes/animation.md`).
//!
//! Each graphic's animations have a frame range, milliseconds per frame, a looping flag, a loop
//! delay, sound frames and a speed-scaled flag (`dbgraphics`). A unit holds the animation it
//! plays, its frame, the milliseconds carried toward the next frame, and a hold flag
//! (`+0x260`, `+0x178`, `+0x2fc`, `+0x337`). Two routines change them:
//!
//! - **StartAnimation** (`EEComplexUnit::StartAnimation` 005efd6d), called by the actions'
//!   entries: the animation's first frame, nothing carried, the hold flag as asked. Walking (13)
//!   and walking laden (2) are not restarted while they play ([`World::start_animation`]).
//! - **AdvanceAnimation** (`EEUnitClass::AdvanceAnimation_0062462b`, class slot 47), from each
//!   unit's update: frames by the tick's milliseconds; a looping animation with a loop delay
//!   holds its first frame for the delay at each wrap, and the idle pair (7 and 8) picks again
//!   between them with **one synchronized draw** each time the delay runs out; a finished
//!   animation that does not loop holds its last frame ([`World::advance_animation`]).
//!
//! Entering Idle (5000) picks the idle animation with **two draws**: which of the pair, and how
//! far into its loop delay to start ([`World::idle_animation`]). A shot is released when the
//! attack animation crosses its release frame ([`crossed_release`], `ReleaseShotIfDue_0062405b`).
//!
//! Scripted units change animation only through these entries (`crate::behavior`). Units on
//! orders, which the original does not have, pick from what they do ([`World::pick_animation`]),
//! entering idle as Idle's entry does. Next-frame interpolation and sounds are presentation:
//! the view reads `Unit::frame` and works them out itself.

use crate::classes::Class;
use crate::scalar::X87;
use crate::units::{Order, Unit};
use crate::world::World;

/// One animation of a graphic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Animation {
    pub start: u16,
    pub end: u16,
    pub frame_milliseconds: u32,
    pub looping: bool,
    pub speed_scaled: bool,
    /// How long a looping animation holds its first frame after each loop (graphic `+0x318`);
    /// the attack animation's is always 300,000 ms, whatever the file says.
    pub loop_delay_milliseconds: u32,
    /// The frame of the animation's first sound (graphic `+0x3f8`), where an attack releases its
    /// shot; `u32::MAX` when the animation names no sound. A class with no graphic keeps the
    /// default, frame 0, so it releases as its attack starts.
    pub release_frame: u32,
    /// Whether the animation plays at half its frames when it has more than 4 (graphic
    /// `+0x4cf + N`): its model loads with every other frame taken from a neighbour
    /// (`crate::model_skips`), and the view's blend steps two frames ([`World::animation_tween`]).
    pub skip_alternate: bool,
}

/// The animations the simulation plays, by their place in [`Class::animations`].
pub const IDLE: u8 = 0;
pub const WALK: u8 = 1;
pub const ATTACK: u8 = 2;
pub const BUILD: u8 = 3;
pub const CARRY: u8 = 4;
pub const CHOP: u8 = 5;
pub const MINE: u8 = 6;
pub const FORAGE: u8 = 7;
pub const HUNT: u8 = 8;
pub const FARM: u8 = 9;
pub const DIE: u8 = 10;
pub const DECAY: u8 = 11;
/// The graphic's animation 3, which a healer plays healing (`EEUnitClass::HealUnit_00621019`):
/// the same place as a citizen's chopping.
pub const HEAL: u8 = CHOP;
/// The graphic's animation 9, which a priest plays converting (`EEUCBasicPriest::EnterAction`
/// 00600267): the same place as a citizen's mining.
pub const CONVERT: u8 = MINE;
/// The graphic's animation 11, which a caster plays casting a power
/// (`EEUGCastCalamity::EnterAction` 0060e837): the same place as a citizen's hunting.
pub const CAST: u8 = HUNT;
/// The second idle animation (8), which Idle's entry and the idle loop pick at random.
pub const IDLE_ALTERNATE: u8 = 12;
/// The graphic's animation index of each (`notes/rendering.md` 8.1.1): idle 7, walk 13, attack
/// 0, build 1, walk carrying 2, chop 3, mine 9, forage 10, hunt 11, farm 6, die 4, decay 5, the
/// other idle 8.
pub const GRAPHIC_INDEX: [u8; 13] = [7, 13, 0, 1, 2, 3, 9, 10, 11, 6, 4, 5, 8];
/// Animations a class keeps.
pub const ANIMATIONS: usize = GRAPHIC_INDEX.len();
const _: () = assert!(ANIMATIONS == IDLE_ALTERNATE as usize + 1, "the alternate idle is last");

/// The unit classes that fly (`class+0x5d4` bit 0, set by `EEUnitClass::EEUnitClass` for unit
/// classes 3, 7, 17, 26 and 28): WaitForReload leaves their animation alone.
pub(crate) const AIR_CLASSES: [i32; 5] = [3, 7, 17, 26, 28];
/// The largest frame number an animation may name.
pub(crate) const FRAME_MAX: i32 = 4096;
/// The attack animation's loop delay, which the loader puts in place of the file's
/// (`FUN_004d1f6a`).
const ATTACK_LOOP_DELAY_MILLISECONDS: u32 = 300_000;
/// What the x87 stores for a float it cannot round into an `i32` (NaN or out of range): the
/// "integer indefinite", read back as an unsigned frame time.
const INTEGER_INDEFINITE: u32 = 0x8000_0000;

/// An animation's fields as `dbgraphics` stores them.
struct Fields {
    start: i32,
    end: i32,
    milliseconds: i32,
    looping: bool,
    speed_scaled: bool,
    skip_alternate: bool,
    loop_delay: i32,
    sound_frame: i32,
    sound: i32,
}

/// One animation of a graphic, read from its record's fields by name.
macro_rules! read {
    ($row:expr, $s:ident, $e:ident, $t:ident, $l:ident, $c:ident, $k:ident, $d:expr, $f:expr,
     $o:expr) => {
        animation(&Fields {
            start: $row.$s(),
            end: $row.$e(),
            milliseconds: $row.$t(),
            looping: $row.$l(),
            speed_scaled: $row.$c(),
            skip_alternate: $row.$k(),
            loop_delay: $d,
            sound_frame: $f,
            sound: $o,
        })
    };
}

/// Reads each class's animations from its graphic in `dbgraphics` (positions are graphic
/// indexes; `Class::graphic` names one). Classes without a graphic keep none.
pub fn load(graphics: &[u8], classes: &mut [Class]) -> Result<u32, db::Error> {
    let (mut position, mut loaded) = (0i32, 0u32);
    db::variable::frame("dbgraphics.dat", graphics, &mut |piece| {
        if piece.kind != "graphic" {
            return;
        }
        let at = position;
        position += 1;
        let Some(row) = db::generated::dbgraphics_graphic::Row::new(piece.record) else { return };
        let animations = graphic_animations(&row);
        for class in classes.iter_mut().filter(|c| c.graphic == at) {
            class.animations = animations;
            loaded += 1;
        }
    })?;
    assert!(position >= 0);
    assert!(loaded == 0 || position > 0, "classes load from graphics seen");
    assert!(loaded as usize <= classes.len());
    Ok(loaded)
}

/// A graphic's animations, in [`Class::animations`] order.
pub type Animations = [Animation; ANIMATIONS];
/// The most graphics [`load_graphics`] keeps, by position: as many as the turret table names.
pub const GRAPHIC_COUNT_MAX: usize = crate::turrets::GRAPHIC_COUNT_MAX;

/// Reads every graphic's animations from `dbgraphics` into `graphics`, by position, for tech
/// effect kind 6, which installs a graphic's animations with it (`crate::media`); returns how
/// many graphics there are. A record that does not read keeps no animations.
pub fn load_graphics(file: &[u8], graphics: &mut [Animations]) -> Result<u32, db::Error> {
    let mut position = 0usize;
    graphics.fill([Animation::default(); ANIMATIONS]);
    db::variable::frame("dbgraphics.dat", file, &mut |piece| {
        if piece.kind != "graphic" {
            return;
        }
        let at = position;
        position += 1;
        let Some(row) = db::generated::dbgraphics_graphic::Row::new(piece.record) else { return };
        if let Some(slot) = graphics.get_mut(at) {
            *slot = graphic_animations(&row);
        }
    })?;
    assert!(graphics.len() <= GRAPHIC_COUNT_MAX, "a bounded table");
    let kept = position.min(graphics.len());
    assert!(kept <= GRAPHIC_COUNT_MAX, "positions the table holds");
    Ok(u32::try_from(kept).expect("bounded"))
}

/// One graphic record's animations, in [`Class::animations`] order.
fn graphic_animations(row: &db::generated::dbgraphics_graphic::Row<'_>) -> Animations {
    let [idle, walk, attack] = motion_animations(row);
    let [build, carry, chop, mine] = work_animations(row);
    let [forage, hunt, farm, alternate] = more_animations(row);
    let [die, decay] = end_animations(row);
    let animations =
        [idle, walk, attack, build, carry, chop, mine, forage, hunt, farm, die, decay, alternate];
    assert_eq!(animations.len(), ANIMATIONS, "one per place");
    assert_eq!(animations[usize::from(IDLE_ALTERNATE)], alternate, "the alternate idle last");
    animations
}

/// A graphic's idle (7), walk (13) and attack (0) animations.
fn motion_animations(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [Animation; 3] {
    let made = [
        read!(
            row,
            animation_7_start_frame,
            animation_7_end_frame,
            animation_7_frame_time_milliseconds,
            animation_7_looping,
            animation_7_speed_scaled,
            animation_7_skip_alternate_frames,
            row.animation_7_loop_delay_milliseconds(),
            row.animation_7_sound_0_frame(),
            row.animation_7_sound_0()
        ),
        read!(
            row,
            animation_13_start_frame,
            animation_13_end_frame,
            animation_13_frame_time_milliseconds,
            animation_13_looping,
            animation_13_speed_scaled,
            animation_13_skip_alternate_frames,
            row.animation_13_loop_delay_milliseconds(),
            row.animation_13_sound_0_frame(),
            row.animation_13_sound_0()
        ),
        read!(
            row,
            animation_0_start_frame,
            animation_0_end_frame,
            animation_0_frame_time_milliseconds,
            animation_0_looping,
            animation_0_speed_scaled,
            animation_0_skip_alternate_frames,
            i32::try_from(ATTACK_LOOP_DELAY_MILLISECONDS).expect("small"),
            row.animation_0_sound_0_frame(),
            row.animation_0_sound_0()
        ),
    ];
    assert!(made.iter().all(|a| i32::from(a.end) <= FRAME_MAX), "frames in range");
    assert_eq!(made[2].loop_delay_milliseconds, ATTACK_LOOP_DELAY_MILLISECONDS, "fixed delay");
    assert_eq!(made.len(), usize::from(BUILD), "the motion animations come first");
    made
}

/// A graphic's build (1), walk carrying (2), chop (3) and mine (9) animations.
fn work_animations(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [Animation; 4] {
    let made = [
        read!(
            row,
            animation_1_start_frame,
            animation_1_end_frame,
            animation_1_frame_time_milliseconds,
            animation_1_looping,
            animation_1_speed_scaled,
            animation_1_skip_alternate_frames,
            row.animation_1_loop_delay_milliseconds(),
            row.animation_1_sound_0_frame(),
            row.animation_1_sound_0()
        ),
        read!(
            row,
            animation_2_start_frame,
            animation_2_end_frame,
            animation_2_frame_time_milliseconds,
            animation_2_looping,
            animation_2_speed_scaled,
            animation_2_skip_alternate_frames,
            row.animation_2_loop_delay_milliseconds(),
            row.animation_2_sound_0_frame(),
            row.animation_2_sound_0()
        ),
        read!(
            row,
            animation_3_start_frame,
            animation_3_end_frame,
            animation_3_frame_time_milliseconds,
            animation_3_looping,
            animation_3_speed_scaled,
            animation_3_skip_alternate_frames,
            row.animation_3_loop_delay_milliseconds(),
            row.animation_3_sound_0_frame(),
            row.animation_3_sound_0()
        ),
        read!(
            row,
            animation_9_start_frame,
            animation_9_end_frame,
            animation_9_frame_time_milliseconds,
            animation_9_looping,
            animation_9_speed_scaled,
            animation_9_skip_alternate_frames,
            row.animation_9_loop_delay_milliseconds(),
            row.animation_9_sound_0_frame(),
            row.animation_9_sound_0()
        ),
    ];
    assert!(made.iter().all(|a| i32::from(a.end) <= FRAME_MAX), "frames in range");
    assert_eq!(usize::from(BUILD) + made.len(), usize::from(FORAGE), "the rest follow");
    made
}

/// A graphic's forage (10), hunt (11), farm (6) and second idle (8) animations.
fn more_animations(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [Animation; 4] {
    let made = [
        read!(
            row,
            animation_10_start_frame,
            animation_10_end_frame,
            animation_10_frame_time_milliseconds,
            animation_10_looping,
            animation_10_speed_scaled,
            animation_10_skip_alternate_frames,
            row.animation_10_loop_delay_milliseconds(),
            row.animation_10_sound_0_frame(),
            row.animation_10_sound_0()
        ),
        read!(
            row,
            animation_11_start_frame,
            animation_11_end_frame,
            animation_11_frame_time_milliseconds,
            animation_11_looping,
            animation_11_speed_scaled,
            animation_11_skip_alternate_frames,
            row.animation_11_loop_delay_milliseconds(),
            row.animation_11_sound_0_frame(),
            row.animation_11_sound_0()
        ),
        read!(
            row,
            animation_6_start_frame,
            animation_6_end_frame,
            animation_6_frame_time_milliseconds,
            animation_6_looping,
            animation_6_speed_scaled,
            animation_6_skip_alternate_frames,
            row.animation_6_loop_delay_milliseconds(),
            row.animation_6_sound_0_frame(),
            row.animation_6_sound_0()
        ),
        read!(
            row,
            animation_8_start_frame,
            animation_8_end_frame,
            animation_8_frame_time_milliseconds,
            animation_8_looping,
            animation_8_speed_scaled,
            animation_8_skip_alternate_frames,
            row.animation_8_loop_delay_milliseconds(),
            row.animation_8_sound_0_frame(),
            row.animation_8_sound_0()
        ),
    ];
    assert!(made.iter().all(|a| i32::from(a.end) <= FRAME_MAX), "frames in range");
    assert_eq!(usize::from(FORAGE) + made.len() - 1, usize::from(DIE), "the end ones follow");
    made
}

/// A graphic's death (4) and decay (5) animations, which have no sounds.
fn end_animations(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [Animation; 2] {
    let made = [
        read!(
            row,
            animation_4_start_frame,
            animation_4_end_frame,
            animation_4_frame_time_milliseconds,
            animation_4_looping,
            animation_4_speed_scaled,
            animation_4_skip_alternate_frames,
            row.animation_4_loop_delay_milliseconds(),
            -1,
            -1
        ),
        read!(
            row,
            animation_5_start_frame,
            animation_5_end_frame,
            animation_5_frame_time_milliseconds,
            animation_5_looping,
            animation_5_speed_scaled,
            animation_5_skip_alternate_frames,
            row.animation_5_loop_delay_milliseconds(),
            -1,
            -1
        ),
    ];
    assert!(made.iter().all(|a| i32::from(a.end) <= FRAME_MAX), "frames in range");
    assert!(made.iter().all(|a| a.release_frame == u32::MAX), "no sound frames");
    made
}

impl Animation {
    /// How long the animation runs once through, in milliseconds; 0 for a still one.
    pub fn duration(&self) -> u32 {
        if self.frame_milliseconds == 0 || self.end < self.start {
            return 0;
        }
        let frames = u32::from(self.end - self.start) + 1;
        let total = frames.saturating_mul(self.frame_milliseconds);
        assert!(frames >= 1 && frames <= FRAME_MAX.unsigned_abs() + 1);
        assert!(total >= self.frame_milliseconds || total == u32::MAX, "a frame at least");
        total
    }
}

/// An animation from its record's fields, clamped to sane ranges. The release frame is the
/// first sound's frame when the sound is named (`FUN_00405a58` resolves it), else none. The
/// resolver answers none for a position at or past the end of `dbsounds` too (an unsigned
/// compare with the vector's length); `cargo db check` holds every animation's sound in the
/// shipped `dbgraphics` to a `dbsounds` record (`ref:dbsounds.sound`), so none lies past it.
fn animation(fields: &Fields) -> Animation {
    let frame = |v: i32| u16::try_from(v.clamp(0, FRAME_MAX)).expect("clamped");
    let whole = |v: i32| u32::try_from(v.max(0)).expect("clamped");
    let release_frame = if fields.sound >= 0 {
        u32::from_ne_bytes(fields.sound_frame.to_ne_bytes())
    } else {
        u32::MAX
    };
    let made = Animation {
        start: frame(fields.start),
        end: frame(fields.end),
        frame_milliseconds: whole(fields.milliseconds),
        looping: fields.looping,
        speed_scaled: fields.speed_scaled,
        loop_delay_milliseconds: whole(fields.loop_delay),
        release_frame,
        skip_alternate: fields.skip_alternate,
    };
    assert!(i32::from(made.end) <= FRAME_MAX);
    assert!(i32::from(made.start) <= FRAME_MAX, "frames are in range");
    assert!(made.frame_milliseconds <= i32::MAX.unsigned_abs(), "from a non-negative i32");
    made
}

/// The next frame and the fraction's change of an animation played at half its frames
/// (`EEUnitClass::virtual_47` 0062462b, 00624909 on): from `current` of `(start, end, current)`
/// the frame two on, the end from the frame before it (the start instead when the count is
/// even and it loops), and at the end the start when it loops; the fraction halved but on the
/// end of an odd count, plus a half on an odd frame, each step rounded to `f32` as stored.
fn skipped_tween(
    (start, end, current): (u16, u16, u16),
    count: u32,
    looping: bool,
) -> (u16, impl Fn(f32) -> f32) {
    let even = count % 2 == 0;
    let next = if current == end {
        if looping { start } else { current }
    } else if current.wrapping_add(1) == end {
        if even && looping { start } else { end }
    } else {
        current.wrapping_add(2)
    };
    let halve = current != end || even;
    let odd = current.wrapping_sub(start) & 1 == 1;
    assert!(count > 4, "only a long enough animation skips");
    assert!(next == start || next == end || next == current.wrapping_add(2), "a frame it steps to");
    let change = move |fraction: f32| {
        let halved = if halve { fraction * 0.5 } else { fraction };
        if odd { halved + 0.5 } else { halved }
    };
    (next, change)
}

/// Whether the attack animation crossed its release frame `release` this tick, from frame
/// `before` to frame `after` (`ReleaseShotIfDue_0062405b`): passing it going forward, or
/// wrapping past the end and coming round to it. Standing on it before does not count.
pub fn crossed_release(release: u32, before: u32, after: u32) -> bool {
    (before < release && (release <= after || after <= before))
        || (release < before && after <= before && release <= after)
}

/// A frame time rounded as the x87 stores it (`fistp`, ties to even), unsigned: NaN or out of
/// the `i32` range gives the integer indefinite. Free of assertions: it runs for every walking
/// unit every tick.
fn whole_milliseconds(value: f32) -> u32 {
    if value.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&value) {
        return INTEGER_INDEFINITE;
    }
    #[allow(clippy::cast_possible_truncation, reason = "in the i32 range, tested above")]
    let whole = value as i32;
    #[allow(clippy::cast_precision_loss, reason = "a whole part of a float, exact below 2^24")]
    let fraction = value - whole as f32;
    let away = fraction.abs() > 0.5 || (fraction.abs() == 0.5 && whole % 2 != 0);
    let step = if value < 0.0 { -1 } else { 1 };
    u32::from_ne_bytes((if away { whole + step } else { whole }).to_ne_bytes())
}

/// The milliseconds one frame of `playing` takes for `unit` of `class`: the animation's own,
/// or for a speed-scaled one, that divided by the larger of the unit's speed and turn rate
/// over its class's maxima, each at least one half (006248b8 to 0062496a). The maxima are the
/// class's own (`class+0x430`, `+0x440`), not its player's (`stats+0xac`): a citizen whose
/// speed its player has raised by a tenth walks its frames a tenth faster. The speed's quotient
/// stays on the stack, compared and divided by unrounded; the turn's is stored first, and so is
/// the result, which `fistp` rounds. A quotient of 0 over 0 counts as below one half, since
/// `jae` is not taken on an unordered comparison.
fn frame_time(playing: &Animation, unit: &Unit, class: &Class) -> u32 {
    if !playing.speed_scaled {
        return playing.frame_milliseconds;
    }
    let mut speed = X87::load(unit.speed) / class.maximum_velocity;
    if !at_least_half(speed) {
        speed = X87::load(0.5);
    }
    let turn = (X87::load(unit.yaw_rate).abs() / class.maximum_angular_velocity).store();
    let mut turn = X87::load(turn);
    if !at_least_half(turn) {
        turn = X87::load(0.5);
    }
    let ratio = if speed > turn { speed } else { turn };
    let own = X87::load_double(f64::from(playing.frame_milliseconds));
    whole_milliseconds((own / ratio).store())
}

/// Whether `ratio` is one half or more; false for no number. Free of assertions, as
/// [`whole_milliseconds`] is.
fn at_least_half(ratio: X87) -> bool {
    ratio >= X87::load(0.5)
}

impl World<'_> {
    /// The class of `unit` as the database has it, with nothing its player has raised. Free of
    /// assertions: every playing animation asks it every tick.
    fn plain_class(&self, unit: &Unit) -> &Class {
        &self.rules.classes[usize::from(unit.class)]
    }

    /// Starts animation `which` on unit `index` (`EEComplexUnit::StartAnimation` 005efd6d): its
    /// first frame, nothing carried, held if `hold`. Walking and walking laden are left alone
    /// while they already play. A foundation not yet begun (byte `+0x345`,
    /// [`crate::sight::waiting_to_begin`]) keeps its frame and model and takes only the rest.
    /// The model switch and the start frame's sound are presentation.
    pub(crate) fn start_animation(&mut self, index: u32, which: u8, hold: bool) {
        assert!(usize::from(which) < ANIMATIONS, "an animation the class keeps");
        let unit = &self.units[crate::map::index(index)];
        if (unit.animation == WALK || unit.animation == CARRY) && unit.animation == which {
            return;
        }
        let waiting = crate::sight::waiting_to_begin(unit);
        let start = self.class_of(unit).animations[usize::from(which)].start;
        let frame = if waiting { unit.frame } else { start };
        let unit = &mut self.units[crate::map::index(index)];
        (unit.animation, unit.frame, unit.frame_milliseconds) = (which, frame, 0);
        unit.animation_held = hold;
        if !waiting {
            unit.made_graphic = 0;
        }
        assert!(waiting || unit.frame == start, "from its first frame");
        assert_eq!(unit.animation_held, hold, "held as asked");
    }

    /// Starts the animation unit `index` plays again on the frame it is on, held if `hold`
    /// (`StartAnimation` 005efd6d with the unit's own `+0x260` and `+0x178`, a trigger's
    /// attribute 11): nothing carried, and its class's graphic again. Walking is left alone.
    pub(crate) fn restart_animation(&mut self, index: u32, hold: bool) {
        let before = self.units[crate::map::index(index)];
        assert!(usize::from(before.animation) < ANIMATIONS, "an animation the class keeps");
        self.start_animation(index, before.animation, hold);
        let unit = &mut self.units[crate::map::index(index)];
        unit.frame = before.frame;
        assert_eq!(unit.animation, before.animation, "the one it plays");
    }

    /// One synchronized draw choosing between the idle pair for unit `index`: under one half
    /// the first (7), else the second (8). A high shooter (stats `+0x15c`, `Class::shoots_high`)
    /// takes 7 whatever the draw, which it still makes (0061ad41).
    pub(crate) fn idle_pick(&mut self, index: u32) -> u8 {
        let high = self.class_of(&self.units[crate::map::index(index)]).shoots_high;
        let drawn = self.random_quotient();
        let which = if drawn < 0.5f32 || high { IDLE } else { IDLE_ALTERNATE };
        assert!(which == IDLE || drawn >= 0.5f32, "the first below one half");
        assert!(which == IDLE_ALTERNATE || drawn < 0.5f32 || high, "the second from one half");
        which
    }

    /// Unit `id`'s animation state as a scenario or saved game holds it (`EEComplexUnit::Restore`
    /// 005e191d): the graphic's animation index, frame, carried milliseconds, hold flag and high
    /// mode, taken as they are, with no draw. An index the port does not keep (12, or past 13)
    /// or a frame past the largest leaves the unit as placed **[gap: no such record seen]**.
    /// Returns whether the state was taken.
    pub fn restore_animation(
        &mut self,
        id: u32,
        saved: &scenario::players::Animation,
        scenario_file: bool,
    ) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let place = GRAPHIC_INDEX.iter().position(|g| u32::from(*g) == saved.index);
        let frame = u16::try_from(saved.frame).ok().filter(|f| i32::from(*f) <= FRAME_MAX);
        let (Some(place), Some(frame)) = (place, frame) else { return false };
        let unit = &mut self.units[crate::map::index(index)];
        unit.animation = u8::try_from(place).expect("a place of thirteen");
        (unit.frame, unit.frame_milliseconds) = (frame, saved.carried_milliseconds);
        (unit.animation_held, unit.high) = (saved.held, saved.high);
        // The rot timer comes with it (`+0x2a8`, read at 68 in `Restore`'s step 5, at most the
        // class's rot time, `+0x548`: `ResolveReferences` 005e6024's end), and the
        // body's scale: the class's model scale for a stored 0 or whenever the file is a
        // scenario's (`DAT_009198c8`, `crate::original::load_named`), else the stored one.
        let rot = i32::from_ne_bytes(saved.rot_milliseconds.to_ne_bytes());
        unit.rot = rot.min(self.rules.classes[usize::from(unit.class)].rot_milliseconds);
        let stored = f32::from_bits(saved.scale_bits);
        let class_scale = self.rules.classes[usize::from(unit.class)].model_scale;
        let class_taken = scenario_file || stored == 0.0 || !stored.is_finite();
        unit.scale = if class_taken { class_scale } else { stored };
        assert!(!scenario_file || unit.scale.to_bits() == class_scale.to_bits());
        assert!(usize::from(unit.animation) < ANIMATIONS, "a place the class keeps");
        assert_eq!(
            GRAPHIC_INDEX[usize::from(unit.animation)],
            u8::try_from(saved.index).unwrap_or(0)
        );
        true
    }

    /// The end of the load for unit `id` (`ResolveReferences` 005e6024): an animation that
    /// stands on its last frame or past it starts again, held there or not. It is judged by the
    /// graphic the unit's player gives its class by then, so it runs after the players' starts,
    /// whose epochs install theirs (`crate::media`).
    pub(crate) fn restart_ended_animation(&mut self, id: u32) {
        let Some(index) = self.index_of(id) else { return };
        assert!(self.recording.loading, "the end of a load");
        let unit = &self.units[crate::map::index(index)];
        let playing = self.kind(unit.owner, unit.class).animations[usize::from(unit.animation)];
        let unit = &mut self.units[crate::map::index(index)];
        if unit.frame >= playing.end {
            unit.frame = playing.start;
        }
        assert!(unit.frame < playing.end || unit.frame == playing.start, "not on its end");
    }

    /// Whether unit `index` plays one of its idle pair: 7, or 8 unless it shoots high, whose 8 is
    /// its high attack (Idle's entry 0061ad41, `AdvanceAnimation_0062462b`).
    pub(crate) fn idling(&self, unit: &Unit) -> bool {
        let high = self.class_of(unit).shoots_high;
        let idling = unit.animation == IDLE || (unit.animation == IDLE_ALTERNATE && !high);
        assert!(usize::from(unit.animation) < ANIMATIONS, "an animation the class keeps");
        idling
    }

    /// The attack animation unit `unit` plays: 8 for a high shooter in high mode (`Unit::high`,
    /// `EEUGAttackUnit::EnterAction` 0060b26f, `ReleaseShotIfDue_0062405b`), else 0. Free of
    /// assertions: every attacking unit asks it every tick.
    pub(crate) fn attack_animation(&self, unit: &Unit) -> u8 {
        if unit.high && self.class_of(unit).shoots_high { IDLE_ALTERNATE } else { ATTACK }
    }

    /// Idle 5000's animation (`EEUnitClass::EnterAction` 0061ad41, and `InitializeUnit`
    /// 0062113b, which enters Idle): unless the class is a building with no attack or the unit
    /// already plays an idle animation, pick one of the pair (a draw), start it held, and start
    /// the hold somewhere in its loop delay (a second draw, `FUN_005531c2(0, delay)`), so units
    /// made together do not idle in step.
    pub(crate) fn idle_animation(&mut self, index: u32) {
        // Read in place: every idle unit asks every tick, and most already idle.
        let unit = &self.units[crate::map::index(index)];
        let class = self.class_of(unit);
        let still = crate::units::is_building(class) && class.attack <= 0.0;
        if still || self.idling(unit) {
            return;
        }
        let which = self.idle_pick(index);
        self.start_animation(index, which, true);
        // Starting an animation changes neither the unit's owner nor its class.
        let unit = &self.units[crate::map::index(index)];
        let delay = self.class_of(unit).animations[usize::from(which)].loop_delay_milliseconds;
        let into = self.random_integer(0, delay.min(crate::world::RANDOM_INTEGER_MAX));
        let unit = &mut self.units[crate::map::index(index)];
        unit.frame_milliseconds = into;
        assert!(unit.animation_held, "the idle animation waits out its delay first");
        assert!(into <= delay, "inside the delay");
    }

    /// An idle scripted unit's animation under a push (`EEPhysicsModel::ApplyPush` 00549a08,
    /// `ResolveCollisions` 00549e61): pushed along, it walks (13) from the attack or an idle,
    /// carrying a whole frame so the walk steps at once; left standing while it walks, it
    /// goes back to the first idle (7), held, with no draw. Only Idle (5000) does this. A push
    /// counts as moving the animation only past 0.03 and under a physics action other than
    /// walking and the facing turn (`World::apply_push`, 00549a08).
    pub(crate) fn pushed_animation(&mut self, index: u32, moved: bool) {
        let unit = &self.units[crate::map::index(index)];
        if unit.action != crate::behavior::action::IDLE {
            return;
        }
        // The animation as the push found it, not a copy of the unit: every idler with
        // contacts comes here every tick.
        let animation = unit.animation;
        let idle = matches!(animation, ATTACK | IDLE | IDLE_ALTERNATE);
        if moved && idle {
            // The class as the unit had it before the walk started (which changes no class).
            let class = self.class_of(&self.units[crate::map::index(index)]);
            let frame = class.animations[usize::from(WALK)].frame_milliseconds;
            self.start_animation(index, WALK, false);
            self.units[crate::map::index(index)].frame_milliseconds = frame;
        } else if moved && animation == WALK {
            self.units[crate::map::index(index)].animation_held = false;
        } else if !moved && animation == WALK {
            self.start_animation(index, IDLE, true);
        }
        let after = &self.units[crate::map::index(index)];
        assert!(!moved || !idle || after.animation == WALK, "a pushed idler walks");
        assert!(moved || animation != WALK || after.animation == IDLE, "and stands again");
    }

    /// A unit made in play (`EEUnitClass::InitializeUnit` 0062113b, from the class's
    /// `CreateUnit`): `EEComplexUnit::Reset` leaves it on animation 0 at frame 0, and entering
    /// Idle then picks its idle with Idle's two draws, trained, born, created by a trigger or a
    /// calamity, converted or laid as a foundation alike. A helicopter's entry goes on to its
    /// flying animation (`EEUCHelicopter::EnterAction` 0060462a), so it idles in the air and the
    /// next entry of Idle (a Stop, say) draws again. Units a scenario or a save places keep the
    /// state they are loaded with, and make no draws.
    pub(crate) fn initialize_animation(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.alive, "a new unit");
        (unit.animation, unit.frame, unit.frame_milliseconds) = (ATTACK, 0, 0);
        unit.animation_held = false;
        self.idle_animation(index);
        self.hover_idle_after(index);
        let unit = &self.units[crate::map::index(index)];
        assert!(unit.animation != ATTACK || !unit.animation_held, "idle, or a still building");
    }

    /// One tick of unit `index`'s animation (`EEUnitClass::AdvanceAnimation_0062462b`), by
    /// `tick` game milliseconds; returns how many frames it stepped, which the shot's release
    /// reads. Held: the loop delay runs, and once it is over a looping animation plays again
    /// from its first frame (the idle pair re-picked with a draw); a finished animation that
    /// does not loop stays held. Playing: whole frames by the frame time; at a wrap with a
    /// loop delay the animation holds its first frame, and past the end of one that does not
    /// loop it holds the last. A foundation's animation that does not loop stands (unit slot
    /// 22). Sounds and the next-frame fraction are presentation.
    ///
    /// Runs for every unit every tick, so it carries no assertions; `animation_rules` in the
    /// tests check it.
    pub(crate) fn advance_animation(&mut self, index: u32, tick: u32) -> u32 {
        let at = crate::map::index(index);
        // Read in place: every unit's animation steps every tick, and nothing below changes the
        // unit before the last of these reads.
        let unit = &self.units[at];
        let playing = self.kind(unit.owner, unit.class).animations[usize::from(unit.animation)];
        if unit.animation_held {
            let waited = unit.frame_milliseconds.wrapping_add(tick);
            if waited < playing.loop_delay_milliseconds {
                self.units[at].frame_milliseconds = waited;
            } else if !playing.looping {
                // Held at its end for good: only its sound stops.
            } else if self.idling(&self.units[at]) {
                let which = self.idle_pick(index);
                self.start_animation(index, which, false);
            } else {
                let unit = &mut self.units[at];
                (unit.animation_held, unit.frame, unit.frame_milliseconds) =
                    (false, playing.start, 0);
                unit.made_graphic = 0;
            }
            return 0;
        }
        let frame_time = frame_time(&playing, unit, self.plain_class(unit));
        let elapsed = unit.frame_milliseconds.wrapping_add(tick);
        if elapsed < frame_time {
            self.units[at].frame_milliseconds = elapsed;
            return 0;
        }
        // A frame time of 0 steps one frame and carries nothing.
        let (steps, rest) = elapsed
            .checked_div(frame_time)
            .map_or((1, 0), |steps| (steps, elapsed - steps * frame_time));
        let (start, current) = (u32::from(playing.start), u32::from(unit.frame));
        let count = u32::from(playing.end).wrapping_sub(start).wrapping_add(1);
        let offset = current.wrapping_sub(start).wrapping_add(steps);
        let unit = &mut self.units[at];
        let next = if playing.looping {
            // A count of 0 cannot come from the loader (end before start clamps to a count
            // past any offset); the original would divide by zero.
            let next = offset.checked_rem(count).unwrap_or(0).wrapping_add(start);
            (current < next || playing.loop_delay_milliseconds == 0).then_some(next)
        } else if unit.foundation {
            return steps;
        } else {
            (offset < count).then_some(start.wrapping_add(offset))
        };
        // Each of the two sets the model again (`SetModelForAnimation_005e7c72`).
        unit.made_graphic = 0;
        match next {
            #[allow(clippy::cast_possible_truncation, reason = "inside the animation's frames")]
            Some(frame) => (unit.frame, unit.frame_milliseconds) = (frame as u16, rest),
            None => {
                let held = if playing.looping { playing.start } else { playing.end };
                (unit.animation_held, unit.frame, unit.frame_milliseconds) = (true, held, 0);
            }
        }
        steps
    }

    /// The frame `unit`'s animation moves toward and how far along it is, for the view to draw
    /// it between the two (`EEUnitClass::virtual_47` 0062462b writes them to `+0x308` and
    /// `+0x23c` each step; the draw passes them to `GEModel::SetFractionalFramePosition`): the
    /// fraction is the milliseconds carried into the frame over the frame's time (`f32` over
    /// `f32`), and the next frame the one after, or at the animation's end its start when it
    /// loops and its end when it does not. `None` when it stands on its frame: held, a frame time
    /// of 0, nothing carried, or no other frame to move to. Presentation only: nothing in the
    /// simulation reads it, and the frame's time is taken from the unit as the tick left it
    /// **[port: the original keeps the fraction of the step itself; a held animation keeps its
    /// last, which the port drops]**. An animation played at half its frames
    /// ([`Animation::skip_alternate`], more than 4 frames) steps two frames from an even one,
    /// halves the fraction (but on the end of an odd count) and adds a half on an odd frame,
    /// which shows its even neighbour's vertices: so it blends between the even frames, and
    /// an odd frame with nothing carried stands half way.
    pub fn animation_tween(&self, unit: &Unit) -> Option<(u16, f32)> {
        let playing = self.kind(unit.owner, unit.class).animations[usize::from(unit.animation)];
        let count = u32::from(playing.end.wrapping_sub(playing.start)).wrapping_add(1);
        let skips = playing.skip_alternate && count > 4;
        if unit.animation_held || (unit.frame_milliseconds == 0 && !skips) {
            return None;
        }
        let frame_time = frame_time(&playing, unit, self.plain_class(unit));
        if frame_time == 0 || frame_time == u32::MAX {
            return None;
        }
        let (start, end, current) = (playing.start, playing.end, unit.frame);
        #[allow(clippy::cast_precision_loss, reason = "milliseconds within a frame")]
        let mut fraction = unit.frame_milliseconds as f32 / frame_time as f32;
        let next = if skips {
            let (next, halved) = skipped_tween((start, end, current), count, playing.looping);
            fraction = halved(fraction);
            next
        } else if start == end {
            start
        } else if current == end {
            if playing.looping { start } else { end }
        } else {
            current.wrapping_add(1)
        };
        let tween =
            (next != current && fraction > 0.0 && fraction < 1.0).then_some((next, fraction));
        assert!(tween.is_none_or(|(_, f)| (0.0..1.0).contains(&f)), "a share of a frame");
        tween
    }

    /// Whether unit `index`, whose frame was `before` at the start of its update and which
    /// stepped `stepped` frames, releases its shot now (`ReleaseShotIfDue_0062405b`): it plays
    /// its attack animation (8 in high mode, [`World::attack_animation`]), not held, and crossed
    /// that animation's release frame.
    pub(crate) fn release_due(&self, index: u32, before: u16, stepped: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let swing = self.attack_animation(unit);
        if unit.animation != swing || stepped == 0 || unit.animation_held {
            return false;
        }
        let attack = self.class_of(unit).animations[usize::from(swing)];
        crossed_release(attack.release_frame, u32::from(before), u32::from(unit.frame))
    }

    /// Whether the attack animation, just started, stands on its release frame already, so
    /// the attack's entry fires at once (`EEUGAttackUnit::EnterAction` 0060b26f).
    pub(crate) fn at_release(&self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let swing = self.attack_animation(unit);
        assert_eq!(unit.animation, swing, "asked after the attack starts");
        let attack = self.class_of(unit).animations[usize::from(swing)];
        let at = attack.release_frame == u32::from(unit.frame);
        assert!(!at || attack.release_frame <= u32::from(u16::MAX), "a frame a unit can show");
        at
    }

    /// An attack begins (`EEUGAttackUnit::EnterAction` 0060b26f on AttackEnemyUnit, and the
    /// ground attack's alike: its `EnterAction`, 0060ab08, read in the disassembly as the
    /// export lacks it, runs the same steps on actions 0x7d1 and 0x7d2): the attack animation
    /// starts; true when it stands on its release frame already, so the caller fires now
    /// (which starts the reload); otherwise the reload starts here and the shot waits for the
    /// release frame ([`World::release_due`]).
    pub(crate) fn begin_attack(&mut self, index: u32) -> bool {
        let swing = self.attack_animation(&self.units[crate::map::index(index)]);
        self.start_animation(index, swing, false);
        let now = self.at_release(index);
        if !now {
            self.reload_in_full(index);
        }
        let unit = &self.units[crate::map::index(index)];
        let reload = self.class_of(unit).reload_milliseconds;
        assert!(now || unit.reload_milliseconds != 0 || reload == 0, "reloading as it swings");
        assert!(!unit.animation_held, "the attack plays");
        now
    }

    /// The walk a unit starts on Advance (10003) and TurnToUnitFacing (9006): walking laden (2)
    /// for a citizen carrying a load (unit class 6, a class with no resource of its own), else
    /// walking (13). With `strict` (TurnToUnitFacing), a laden citizen already walking laden
    /// starts plain walking, as the original's test reads.
    pub(crate) fn walk_animation(&mut self, index: u32, strict: bool) {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        let laden = class.unit_class == 6 && unit.load > 0 && class.resource_amount == 0;
        let which = if laden && !(strict && unit.animation == CARRY) { CARRY } else { WALK };
        self.start_animation(index, which, false);
        assert!(!laden || which == CARRY || strict, "a load is carried");
        assert!(self.units[crate::map::index(index)].animation == which, "it walks");
    }

    /// The animation a unit with no unit script plays for its order: walking while it moves,
    /// what it plays while it attacks (its attack starts when it strikes), idle otherwise. Only
    /// a unit with no action asks ([`World::animation_turn`]): the port's fallback for a unit its
    /// script does not drive, which the original does not have, as every unit there runs its
    /// script's actions and they pick its animations **[port]**.
    fn wanted_animation(&self, unit: &Unit, class: &Class) -> Option<u8> {
        let moving = unit.waypoints_left() > 0 && !unit.arrived && class.maximum_velocity > 0.0;
        assert!(class.maximum_velocity >= 0.0, "a speed");
        match unit.order {
            _ if moving => Some(WALK),
            Order::Attack { .. } | Order::AttackGround { .. } => None,
            _ => Some(IDLE),
        }
    }

    /// The animation of a unit on orders, before its frames advance: what it does picks one,
    /// started when it changes; going idle is Idle's entry, with its draws.
    pub(crate) fn pick_animation(&mut self, index: u32) {
        // Read in place: every unit on orders asks every tick.
        let unit = &self.units[crate::map::index(index)];
        let Some(wanted) = self.wanted_animation(unit, self.class_of(unit)) else { return };
        let animation = unit.animation;
        if wanted == IDLE {
            self.idle_animation(index);
        } else if animation != wanted {
            self.start_animation(index, wanted, false);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{
        ATTACK, Animation, IDLE, IDLE_ALTERNATE, INTEGER_INDEFINITE, WALK, crossed_release,
        whole_milliseconds,
    };
    use crate::random::Random;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const TICK: u32 = 50;

    /// A looping animation over `start..=end` at `milliseconds` a frame, holding `delay`.
    fn looping(start: u16, end: u16, milliseconds: u32, delay: u32) -> Animation {
        Animation {
            start,
            end,
            frame_milliseconds: milliseconds,
            looping: true,
            speed_scaled: false,
            loop_delay_milliseconds: delay,
            release_frame: u32::MAX,
            skip_alternate: false,
        }
    }

    /// A Paleolithic citizen's idle pair, as the install has them: frames 16 to 30 at
    /// 100 ms, holding 13 s and 7 s between loops.
    fn idle_pair(fixture: &mut Fixture, class: usize) {
        fixture.classes[class].animations[usize::from(IDLE)] = looping(16, 30, 100, 13_000);
        fixture.classes[class].animations[usize::from(IDLE_ALTERNATE)] =
            looping(16, 30, 100, 7_000);
    }

    /// How many draws took the generator from state `from` to state `to`, up to `most`.
    fn draws_between(from: u32, to: u32, most: u32) -> Option<u32> {
        let mut replay = Random::with_state(from);
        (0..=most).find(|_| {
            let reached = replay.state() == to;
            if !reached {
                replay.generate();
            }
            reached
        })
    }

    /// A restored body's scale (`EEComplexUnit::Restore` 005e191d): a saved game's stored
    /// scale stands, a stored 0 takes the class's model scale, and a scenario's file takes the
    /// class's whatever it stored (`DAT_009198c8`, raised by `EEGameStateLoader::Load`).
    #[test]
    fn a_scenario_file_takes_the_class_scale() {
        let mut fixture = Fixture::new();
        fixture.classes[1].model_scale = 1.25;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let id = world.units()[0].id;
        let saved = |scale: f32| scenario::players::Animation {
            index: 7,
            scale_bits: scale.to_bits(),
            ..scenario::players::Animation::default()
        };
        let mut scale_after = |scale: f32, scenario_file: bool| {
            assert!(world.restore_animation(id, &saved(scale), scenario_file));
            world.units()[0].scale
        };
        assert_eq!(scale_after(2.0, false), 2.0, "a saved game's own");
        assert_eq!(scale_after(0.0, false), 1.25, "none stored: the class's");
        assert_eq!(scale_after(2.0, true), 1.25, "a scenario's: the class's");
        assert_eq!(scale_after(0.0, true), 1.25);
    }

    /// A load starts an animation again that was saved on its last frame, and keeps one saved
    /// before it (005e6024: neoee-30's unit on frame 22 of 11 to 22 loads on 11, and drew an
    /// idle a tick late with its frame kept).
    #[test]
    fn a_load_starts_an_ended_animation_again() {
        let mut fixture = Fixture::new();
        (fixture.classes[1].animations[usize::from(IDLE)].start) = 11;
        (fixture.classes[1].animations[usize::from(IDLE)].end) = 22;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let id = world.units()[0].id;
        for (stored, loaded) in [(21, 21), (22, 11), (25, 11), (11, 11)] {
            let saved = scenario::players::Animation {
                index: 7,
                frame: stored,
                carried_milliseconds: 30,
                ..scenario::players::Animation::default()
            };
            world.recording.loading = true;
            assert!(world.restore_animation(id, &saved, false));
            world.restart_ended_animation(id);
            world.recording.loading = false;
            let unit = &world.units()[0];
            assert_eq!((unit.frame, unit.frame_milliseconds), (loaded, 30), "frame {stored}");
        }
    }

    /// `StartAnimation` (005efd6d) writes the start frame only while byte `+0x345` is clear: a
    /// foundation not yet begun keeps its frame, taking the animation, the cleared carry and
    /// the hold; once begun it starts from the first frame.
    #[test]
    fn a_site_not_yet_begun_keeps_its_frame() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(IDLE)] = looping(4, 3, 120, 0);
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        {
            let site = world.unit_mut(0);
            (site.foundation, site.begun, site.frame, site.frame_milliseconds) =
                (true, false, 9, 30);
        }
        world.start_animation(0, IDLE, true);
        let site = world.units()[0];
        assert_eq!((site.animation, site.frame, site.frame_milliseconds), (IDLE, 9, 0), "kept");
        assert!(site.animation_held, "held as asked");
        world.unit_mut(0).begun = true;
        world.start_animation(0, ATTACK, false);
        let start = world.rules.classes[1].animations[usize::from(ATTACK)].start;
        assert_eq!(world.units()[0].frame, start, "begun: from the first frame");
    }

    /// Frames step by the frame time, carrying the remainder: at 120 ms a frame, 50 ms ticks
    /// give frames 0, 0, 1, 1, 2, 2, 2, 3 ... from 0, and a loop with no delay wraps at once.
    #[test]
    fn frames_step_by_the_frame_time() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] = looping(0, 3, 120, 0);
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.start_animation(0, WALK, false);
        let mut frames = Vec::new();
        for _ in 0..12 {
            let stepped = world.advance_animation(0, TICK);
            frames.push((world.units()[0].frame, stepped));
        }
        let only: Vec<u16> = frames.iter().map(|f| f.0).collect();
        assert_eq!(only, [0, 0, 1, 1, 2, 2, 2, 3, 3, 0, 0, 1], "every 120 ms, wrapping");
        assert_eq!(frames.iter().map(|f| f.1).sum::<u32>(), 12 * TICK / 120, "frames counted");
        assert!(!world.units()[0].animation_held, "no delay, no hold");
    }

    /// The view's tween: at 120 ms a frame, after one 50 ms tick frame 0 is 50/120 of the way
    /// to frame 1; at the loop's last frame the next is its first; an animation that does not
    /// loop moves nowhere from its end; a held one stands.
    #[test]
    fn the_tween_follows_the_carried_milliseconds() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] = looping(0, 3, 120, 0);
        fixture.classes[1].animations[usize::from(ATTACK)] =
            Animation { looping: false, ..looping(0, 2, 120, 0) };
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.start_animation(0, WALK, false);
        assert_eq!(world.animation_tween(&world.units()[0]), None, "nothing carried yet");
        world.advance_animation(0, TICK);
        assert_eq!(world.animation_tween(&world.units()[0]), Some((1, 50.0 / 120.0)));
        for _ in 0..7 {
            world.advance_animation(0, TICK);
        }
        let unit = world.units()[0];
        assert_eq!((unit.frame, unit.frame_milliseconds), (3, 40), "the loop's last frame");
        assert_eq!(world.animation_tween(&unit), Some((0, 40.0 / 120.0)), "toward the first");
        world.start_animation(0, ATTACK, false);
        for _ in 0..5 {
            world.advance_animation(0, TICK);
        }
        let unit = world.units()[0];
        assert_eq!(unit.frame, 2, "at the end");
        assert_eq!(world.animation_tween(&unit), None, "an end that does not loop stands");
        world.unit_mut(0).animation_held = true;
        assert_eq!(world.animation_tween(&world.units()[0]), None, "held");
    }

    /// An animation played at half its frames (`0062462b` from 00624909): frames 0 to 5 (an
    /// even count, looping) at 120 ms; from frame 0 the tween goes two on at half the
    /// fraction; from odd frame 1 (frame 0's vertices) two on at half plus a half, so frame 1
    /// with nothing carried stands half way; from frame 4, the one before the end, to the
    /// start; from the end to the start, halved, plus a half on its odd offset. Four frames
    /// do not skip.
    #[test]
    fn a_skipping_animation_blends_between_even_frames() {
        let mut fixture = Fixture::new();
        let skipping = Animation { skip_alternate: true, ..looping(0, 5, 120, 0) };
        fixture.classes[1].animations[usize::from(WALK)] = skipping;
        fixture.classes[1].animations[usize::from(ATTACK)] =
            Animation { skip_alternate: true, ..looping(0, 3, 120, 0) };
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.start_animation(0, WALK, false);
        let at = |world: &mut crate::world::World<'_>, frame: u16, carried: u32| {
            (world.unit_mut(0).frame, world.unit_mut(0).frame_milliseconds) = (frame, carried);
            world.animation_tween(&world.units()[0])
        };
        assert_eq!(at(&mut world, 0, 60), Some((2, 0.25)), "two on, half the fraction");
        assert_eq!(at(&mut world, 1, 0), Some((3, 0.5)), "an odd frame stands half way");
        assert_eq!(at(&mut world, 1, 60), Some((3, 0.75)));
        assert_eq!(at(&mut world, 4, 60), Some((0, 0.25)), "before the end, to the start");
        assert_eq!(at(&mut world, 5, 60), Some((0, 0.75)), "the end, an odd offset");
        assert_eq!(at(&mut world, 0, 0), None, "nothing carried on an even frame");
        world.start_animation(0, ATTACK, false);
        assert_eq!(at(&mut world, 1, 60), Some((2, 0.5)), "four frames step one by one");
        assert_eq!(super::skipped_tween((0, 6, 5), 7, false).0, 6, "odd count: on to the end");
    }

    /// A loop with a delay holds its first frame for the delay at each wrap, then plays again
    /// from it; an animation that does not loop stops on its last frame, held for good.
    #[test]
    fn loops_hold_for_their_delay_and_ends_hold() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] = looping(5, 6, 50, 200);
        fixture.classes[1].animations[usize::from(ATTACK)] =
            Animation { looping: false, ..looping(0, 2, 50, 0) };
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.start_animation(0, WALK, false);
        let mut seen = Vec::new();
        for _ in 0..9 {
            world.advance_animation(0, TICK);
            let unit = world.units()[0];
            seen.push((unit.frame, unit.animation_held));
        }
        let held = [(5, true), (5, true), (5, true)];
        assert_eq!(seen[..2], [(6, false), (5, true)], "the wrap holds the first frame");
        assert_eq!(seen[2..5], held, "for the 200 ms delay, four ticks with the wrap's");
        let again = [(5, false), (6, false), (5, true), (5, true)];
        assert_eq!(seen[5..], again, "then it plays again");
        world.start_animation(0, ATTACK, false);
        for _ in 0..6 {
            world.advance_animation(0, TICK);
        }
        let unit = world.units()[0];
        assert_eq!((unit.frame, unit.animation_held), (2, true), "the end, held");
    }

    /// Entering Idle makes two draws (which idle, and where in its delay to start), and each
    /// time the delay runs out one more picks the idle again; nothing else draws.
    #[test]
    fn idle_draws_once_per_loop_and_twice_on_entry() {
        let mut fixture = Fixture::new();
        idle_pair(&mut fixture, 1);
        let mut world = fixture.world(7);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.start_animation(0, WALK, false);
        let before = world.random_state();
        world.idle_animation(0);
        assert_eq!(draws_between(before, world.random_state(), 4), Some(2), "two on entry");
        let unit = world.units()[0];
        assert!(unit.animation == IDLE || unit.animation == IDLE_ALTERNATE, "an idle");
        assert!(unit.animation_held && unit.frame == 16, "held on its first frame");
        let delay = if unit.animation == IDLE { 13_000 } else { 7_000 };
        assert!(unit.frame_milliseconds <= delay, "started inside the delay");
        let before = world.random_state();
        world.idle_animation(0);
        assert_eq!(world.random_state(), before, "already idle: no draw");
        let (mut draws, mut state) = (0, world.random_state());
        for _ in 0..2000 {
            world.advance_animation(0, TICK);
            let now = world.random_state();
            draws += draws_between(state, now, 2).expect("at most a draw a tick");
            state = now;
        }
        // 100 s of idling: each loop is 1.5 s of frames and 7 or 13 s of hold.
        assert!((6..=12).contains(&draws), "one draw a loop: {draws}");
    }

    /// The draw picks the first idle below one half and the second from one half.
    #[test]
    fn the_idle_draw_splits_at_one_half() {
        let mut fixture = Fixture::new();
        idle_pair(&mut fixture, 1);
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let mut picked = [0u32; 2];
        for _ in 0..200 {
            let mut replay = Random::with_state(world.random_state());
            let expected = if replay.generate() < 0.5 { IDLE } else { IDLE_ALTERNATE };
            world.units[0].animation = WALK;
            world.idle_animation(0);
            assert_eq!(world.units()[0].animation, expected, "the draw decides");
            picked[usize::from(expected == IDLE)] += 1;
        }
        assert!(picked.iter().all(|p| *p > 50), "both are picked: {picked:?}");
    }

    /// A speed-scaled walk keeps pace with the unit: at its top speed one frame takes the
    /// animation's time, at a quarter the floor of one half doubles it.
    #[test]
    fn speed_scales_the_frame_time() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] =
            Animation { speed_scaled: true, ..looping(0, 15, 44, 0) };
        fixture.classes[1].maximum_angular_velocity = 1.0;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let class = world.rules.classes[1];
        let walk = class.animations[usize::from(WALK)];
        world.units[0].speed = class.maximum_velocity;
        assert_eq!(super::frame_time(&walk, &world.units()[0], &class), 44, "at full speed");
        world.units[0].speed = class.maximum_velocity * 0.25;
        assert_eq!(super::frame_time(&walk, &world.units()[0], &class), 88, "floored at half");
        world.units[0].yaw_rate = -0.8;
        assert_eq!(super::frame_time(&walk, &world.units()[0], &class), 55, "turning: 44 / 0.8");
    }

    /// The speed is measured against the class's own maximum, whatever its player has raised it
    /// to: at the raised top speed, a quarter more, the walk's 100 ms frames take 80.
    #[test]
    fn a_raised_speed_walks_its_frames_faster() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] =
            Animation { speed_scaled: true, ..looping(0, 15, 100, 0) };
        fixture.classes[1].maximum_velocity = 0.5;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.stats_mut(0, 1).maximum_velocity = 0.625;
        world.units[0].speed = 0.625;
        world.start_animation(0, WALK, false);
        (0..8).for_each(|_| _ = world.advance_animation(0, TICK));
        let unit = &world.units()[0];
        assert_eq!((unit.frame, unit.frame_milliseconds), (5, 0), "400 ms are five frames of 80");
        assert!(world.kind(0, 1).maximum_velocity > world.rules.classes[1].maximum_velocity);
    }

    /// The speed's quotient is not rounded before it divides the frame time (006248c7 to
    /// 0062493b): 33 ms at these speeds of a class whose maximum is 1.2 are 35.4999982,
    /// 41.4999978, 42.5000010 and 58.5000007 ms by hand in doubles, stored as the halves 35.5,
    /// 41.5, 42.5 and 58.5 or beside them, and rounded to even. A quotient rounded first gives
    /// 35, 42, 43 and 59.
    #[test]
    fn the_speed_ratio_is_not_rounded_first() {
        let walk = Animation { speed_scaled: true, ..looping(0, 15, 33, 0) };
        let mut class = crate::classes::Class {
            maximum_velocity: f32::from_bits(0x3f99_999a),
            maximum_angular_velocity: 1.0,
            ..crate::classes::Class::default()
        };
        let mut unit = crate::units::Unit::default();
        for (speed, expected) in
            [(0x3f8e_c87au32, 36), (0x3f74_4790, 41), (0x3f6e_8822, 42), (0x3f2d_4ad5, 58)]
        {
            unit.speed = f32::from_bits(speed);
            assert_eq!(super::frame_time(&walk, &unit, &class), expected, "speed {speed:x}");
        }
        // Nothing over nothing is below one half (006248d2, `jae` after an unordered `fcom`).
        (unit.speed, class.maximum_velocity) = (0.0, 0.0);
        assert_eq!(super::frame_time(&walk, &unit, &class), 66, "no maximum speed");
    }

    /// The x87's rounding of frame times: ties to even, and the integer indefinite for NaN.
    #[test]
    fn frame_times_round_as_the_x87_stores_them() {
        assert_eq!(whole_milliseconds(88.5), 88);
        assert_eq!(whole_milliseconds(89.5), 90);
        assert_eq!(whole_milliseconds(54.99), 55);
        assert_eq!(whole_milliseconds(f32::NAN), INTEGER_INDEFINITE);
        assert_eq!(whole_milliseconds(3.0e9), INTEGER_INDEFINITE);
    }

    /// The release test: crossing the frame forward or by a wrap fires; standing on it, or a
    /// step that stops short of it, does not.
    #[test]
    fn releases_fire_when_the_frame_is_crossed() {
        assert!(crossed_release(3, 2, 3), "onto it");
        assert!(crossed_release(3, 2, 5), "past it");
        assert!(crossed_release(3, 2, 1), "wrapping, from before it");
        assert!(!crossed_release(3, 5, 1), "wrapping, from past it to short of it");
        assert!(crossed_release(3, 5, 4), "wrapping round past it");
        assert!(!crossed_release(3, 3, 4), "it stood there before");
        assert!(!crossed_release(3, 1, 2), "short of it");
        assert!(!crossed_release(3, 4, 5), "already past it");
        assert!(!crossed_release(u32::MAX, 1, 2), "no sound, no release going forward");
    }

    /// The tick of the first hit, for a fighter whose attack animation runs frames 0 to 5 at
    /// 100 ms with its release on `release`.
    fn first_hit(release: u32) -> u32 {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(ATTACK)] =
            Animation { looping: false, release_frame: release, ..looping(0, 5, 100, 0) };
        let mut world = fixture.world(1);
        let attacker = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let full = world.unit(target).unwrap().hit_points;
        let order = crate::command::Action::Attack { unit: attacker, target };
        let command = crate::command::Command { tick: 0, player: 0, sequence: 0, action: order };
        world.submit(command).unwrap();
        for tick in 0..100 {
            world.step();
            if world.unit(target).unwrap().hit_points < full {
                return tick;
            }
        }
        panic!("no hit");
    }

    /// Damage lands on the attack animation's release frame: on frame 0 as the attack starts,
    /// on frame 3 five ticks later: 300 ms of swing, the first 50 of them in the tick it
    /// starts (the entry runs before the animation steps).
    #[test]
    fn the_shot_waits_for_the_release_frame() {
        let (at_once, later) = (first_hit(0), first_hit(3));
        assert_eq!(later, at_once + 5, "300 ms of attack before the release");
    }

    /// A high shooter (stats `+0x15c`) idles on 7 whatever the draw, which it still makes, and
    /// its 8 is not an idle: Idle's entry picks again from it.
    #[test]
    fn high_shooters_idle_on_the_first_idle() {
        let mut fixture = Fixture::new();
        idle_pair(&mut fixture, 1);
        fixture.classes[1].shoots_high = true;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        for _ in 0..40 {
            world.units[0].animation = WALK;
            let before = world.random_state();
            world.idle_animation(0);
            assert_eq!(world.units()[0].animation, IDLE, "always the first");
            assert_eq!(draws_between(before, world.random_state(), 4), Some(2), "two draws");
        }
        world.units[0].animation = IDLE_ALTERNATE;
        let before = world.random_state();
        world.idle_animation(0);
        assert_ne!(world.random_state(), before, "8 is its high attack, not an idle");
        assert_eq!(world.units()[0].animation, IDLE);
    }

    /// In high mode a high shooter swings animation 8 and releases on 8's release frame, its
    /// reload half as long again; outside it, or for a class that does not shoot high, the
    /// attack is 0. A new goal ends high mode.
    #[test]
    fn the_high_attack_plays_eight() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(ATTACK)] =
            Animation { looping: false, release_frame: 0, ..looping(0, 5, 100, 0) };
        fixture.classes[1].animations[usize::from(IDLE_ALTERNATE)] =
            Animation { looping: false, release_frame: 22, ..looping(20, 25, 100, 0) };
        fixture.classes[1].shoots_high = true;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        world.units[0].high = true;
        assert!(!world.begin_attack(0), "8 starts on 20, short of its release");
        assert_eq!((world.units()[0].animation, world.units()[0].frame), (IDLE_ALTERNATE, 20));
        let reload = world.units()[0].reload_milliseconds;
        let mut released = 0;
        for _ in 0..8 {
            let before = world.units()[0].frame;
            let stepped = world.advance_animation(0, TICK);
            released += u32::from(world.release_due(0, before, stepped));
        }
        assert_eq!(released, 1, "once, crossing frame 22");
        world.units[0].reload_milliseconds = 0;
        world.strike(0, 1);
        let grown = crate::ammunition::high_reload(reload);
        assert_eq!(world.units()[0].reload_milliseconds, grown, "half again");
        let goal = crate::behavior::Goal {
            target: crate::behavior::Target::location(3, 3),
            player: true,
            attempts: 0,
        };
        world.push_goal(0, goal, false);
        assert!(!world.units()[0].high, "a new goal ends high mode");
        assert!(world.begin_attack(0), "the plain attack, released on its first frame");
        assert_eq!(world.units()[0].animation, ATTACK);
    }

    /// Runs idle and walking units with real-looking animations for `ticks`, returning every
    /// tick's checksum and the generator's final state.
    fn idle_run(ticks: u32) -> (Vec<u64>, u32) {
        let mut fixture = Fixture::new();
        idle_pair(&mut fixture, 1);
        fixture.classes[1].animations[usize::from(WALK)] = looping(0, 15, 44, 0);
        let mut world = fixture.world(3);
        for i in 0..6u8 {
            world.spawn(i % 2, 1, 2.5 + f32::from(i), 4.5 + f32::from(i % 3), None).unwrap();
        }
        world.order_move(0, world.units()[0].id, (9, 9));
        let checksums = (0..ticks).map(|_| {
            world.step();
            world.checksum()
        });
        (checksums.collect(), world.random_state())
    }

    /// Two runs of the same idling and walking agree tick by tick, and the idle loops draw
    /// beyond the tick's own two draws.
    #[test]
    fn idling_is_deterministic_and_draws() {
        let (first, second) = (idle_run(600), idle_run(600));
        assert_eq!(first, second, "the same run twice");
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let per_tick = draws_between(world.random_state(), first.1, 600 * 2);
        assert_eq!(per_tick, None, "more than the ticks' own draws");
    }

    /// An idle hold saved part-way and loaded into a fresh world runs on in step: the hold
    /// flag and the carried milliseconds are saved.
    #[test]
    fn an_idle_hold_survives_a_save() {
        let prepare = |fixture: &mut Fixture| idle_pair(fixture, 1);
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        prepare(&mut first);
        prepare(&mut second);
        let mut played = first.world(5);
        for i in 0..4u8 {
            played.spawn(0, 1, 3.5 + f32::from(i), 6.5, None).unwrap();
            played.units[usize::from(i)].animation = WALK;
        }
        for _ in 0..40 {
            played.step();
        }
        assert!(played.units().iter().any(|u| u.animation_held), "someone holds");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for _ in 0..600 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
    }

    /// A walking unit plays its class's walk animation, a frame every two ticks at 100 ms a
    /// frame, wrapping from the last frame to the first, and plays an idle once it arrives.
    #[test]
    fn walking_advances_and_wraps_then_idles() {
        let mut fixture = Fixture::new();
        fixture.classes[1].animations[usize::from(WALK)] = looping(10, 13, 100, 0);
        let mut world = fixture.world(1);
        let unit = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.order_move(0, unit, (8, 6));
        let mut frames = Vec::new();
        for _ in 0..12 {
            world.step();
            let u = world.unit(unit).unwrap();
            if u.animation == WALK {
                frames.push(u.frame);
            }
        }
        assert!(frames.len() >= 8, "it walked: {frames:?}");
        assert!(frames.iter().all(|f| (10..=13).contains(f)), "walk frames: {frames:?}");
        assert!(frames.windows(2).any(|w| w[0] == 13 && w[1] == 10), "the walk loops: {frames:?}");
        for _ in 0..400 {
            world.step();
        }
        let resting = world.unit(unit).unwrap();
        assert!(resting.animation == IDLE || resting.animation == IDLE_ALTERNATE, "idle");
        assert_eq!(resting.frame, 0, "on the idle's frame");
    }

    /// A scripted citizen gathering wood chops at the tree, walks carrying its load to the town
    /// center, and walks back empty: each part of the job plays its own animation.
    #[test]
    fn gathering_chops_and_carries() {
        use super::{CARRY, CHOP};
        use crate::command::{Action, Command};
        let prepare = |fixture: &mut Fixture| {
            let still = |start: u16| Animation { start, end: start, ..Animation::default() };
            for (which, start) in [(CHOP, 30), (CARRY, 40), (WALK, 50), (IDLE, 60)] {
                fixture.classes[2].animations[usize::from(which)] = still(start);
            }
            fixture.classes[2].animations[usize::from(IDLE_ALTERNATE)] = still(60);
        };
        crate::behavior::citizens::tests::with_fixture(prepare, |world| {
            let citizen = world.spawn(0, 2, 4.5, 6.5, None).unwrap();
            let tree = world.spawn(1, 3, 7.5, 6.5, None).unwrap();
            world.spawn(0, 4, 2.5, 6.5, None).unwrap();
            let gather = Command {
                tick: 0,
                player: 0,
                sequence: 0,
                action: Action::Gather { unit: citizen, target: tree },
            };
            world.submit(gather).unwrap();
            let mut seen = [false; super::ANIMATIONS];
            for _ in 0..600 {
                world.step();
                let unit = world.unit(citizen).unwrap();
                seen[usize::from(unit.animation)] = true;
                let expected = match unit.animation {
                    a if a == CHOP => 30,
                    a if a == CARRY => 40,
                    a if a == WALK => 50,
                    a if a == IDLE || a == IDLE_ALTERNATE => 60,
                    _ => 0,
                };
                assert_eq!(unit.frame, expected, "each animation's own frame");
            }
            assert!(seen[usize::from(CHOP)], "it chopped");
            assert!(seen[usize::from(CARRY)], "it carried a load home");
            assert!(seen[usize::from(WALK)], "it walked");
        });
    }

    /// A unit with a 200 ms death, a decay and a rot time of 100 ms falls when it dies: it
    /// plays its death animation to its last frame (held there), enters ResourcesRotting at
    /// its next turn and starts decaying, UnitRotting at the one after, and is Dead once its
    /// rot timer has run out (`crate::death`): eight ticks in all.
    #[test]
    fn the_dead_fall_then_decay() {
        use super::{DECAY, DIE};
        use crate::death::{DEAD, DYING, RESOURCES_ROTTING, UNIT_ROTTING};
        let mut fixture = Fixture::new();
        let run = |start: u16| Animation {
            start,
            end: start + 3,
            frame_milliseconds: 50,
            ..Animation::default()
        };
        fixture.classes[1].animations[usize::from(DIE)] = run(20);
        fixture.classes[1].animations[usize::from(DECAY)] = Animation { end: 32, ..run(27) };
        fixture.classes[1].rot_milliseconds = 100;
        let mut world = fixture.world(1);
        let unit = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        let body = *world.unit(unit).unwrap();
        assert_eq!((body.alive, body.animation, body.frame, body.action), (false, DIE, 20, DYING));
        let mut seen = Vec::new();
        for _ in 0..8 {
            world.step();
            let body = world.units[crate::map::index(index)];
            seen.push((body.action, body.animation, body.frame, body.animation_held));
        }
        assert_eq!(
            seen,
            [
                (DYING, DIE, 21, false),
                (DYING, DIE, 22, false),
                (DYING, DIE, 23, false),
                (DYING, DIE, 23, true),
                (RESOURCES_ROTTING, DECAY, 28, false),
                (UNIT_ROTTING, DECAY, 29, false),
                (UNIT_ROTTING, DECAY, 30, false),
                (DEAD, DECAY, 31, false),
            ]
        );
        assert!(world.unit(unit).is_none_or(|u| u.deleted), "deleted at the end of its Dead tick");
    }
}

//! The selected-units icon bar ("SRMUnit Icon Bar", `dbuicontrols` 891, control type 1014,
//! `EEUICUnitIconBar`; `notes/interface.md` 7.1): a strip along the bottom of the in-game form
//! with an icon for each selected unit, or, when one transport carrying units is selected, for
//! each passenger. Each icon has its class's button picture, a health bar on a black band above
//! it, and the control's frame over it; icons the person collected with Shift are outlined in
//! red.
//!
//! The strip's layout is the original's arithmetic (`EEUICUnitIconBar::EEUICUnitIconBar`
//! 006438cf, `FUN_00644844`, `DrawPolygons` 00643c7f, `GetIconIndex` 00644332); the clicks are
//! `MouseLButtonUp` 006443eb, `MouseRButtonUp` 006446e0 and `MouseMove` 006447d9.

/// The most icons the bar shows (`0x23` in `FUN_00644844` and `DrawPolygons`).
pub const ICONS_MAX: u32 = 35;
/// The pixels the icon width leaves out of the control's (`_DAT_008278ec`, 25, less the 1
/// added back), and the share of the rest an icon takes (`_DAT_0082b4f4`, 0.04).
const MARGIN: f32 = 25.0;
const ICON_SHARE: f32 = 0.04;
/// The black band over an icon, as shares of the control's height: the bar starts 0.09 down
/// (`_DAT_0083194c`) and is 0.1 tall (`_DAT_008254f0`); the band ends 0.18 + 0.1 down
/// (`_DAT_008254f4`), where the picture starts.
const BAR_TOP: f32 = 0.09;
const BAR_HEIGHT: f32 = 0.1;
const BAND: f32 = 0.18;
/// The bar runs across the icon from 0.1 (`_DAT_008254f0`) to 0.9 of its width (`_DAT_00825530`),
/// 0.8 of it (`_DAT_008254fc`) at full health.
const BAR_LEFT: f32 = 0.1;
const BAR_RIGHT: f32 = 0.9;
const BAR_SPAN: f32 = 0.8;

const _: () = assert!(ICONS_MAX == 0x23 && MARGIN > 1.0);
const _: () = assert!(BAR_TOP + BAR_HEIGHT < BAND + BAR_HEIGHT);

/// A screen rectangle in pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// The strip's layout for a number of icons on a control's rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// The control's rectangle.
    pub control: Place,
    /// An icon's width: the control's less 24, times 0.04 (the constructor's `+0x118`).
    pub icon_width: f32,
    /// How far each icon starts from the one before: the icon's width times the squeeze
    /// (`+0x138`), plus a pixel. Icons past the room overlap.
    pub step: f32,
    /// The icons shown.
    pub count: u32,
}

impl Strip {
    /// The strip for `count` icons (at most [`ICONS_MAX`] shown) on `control`. The squeeze
    /// (`FUN_00644844`) is the room after the first icon over the icons after it, never above
    /// 1; with one icon the division is by 0, which the original's comparison takes as 1.
    pub fn new(control: Place, count: u32) -> Strip {
        assert!(control.right >= control.left, "a rectangle");
        assert!(control.bottom >= control.top, "a rectangle");
        let width = control.right - control.left;
        let icon_width = (width - MARGIN + 1.0) * ICON_SHARE;
        let shown = count.min(ICONS_MAX);
        #[allow(clippy::cast_precision_loss, reason = "35 at most")]
        let squeeze =
            ((width - icon_width - MARGIN + 1.0) / icon_width - 1.0) / (shown as f32 - 1.0);
        // `fcomp` against 1.0 then `fstsw`/`test ah, 0x41`: a NaN or anything above 1 is 1.
        let squeeze = if squeeze <= 1.0 { squeeze } else { 1.0 };
        let strip = Strip { control, icon_width, step: icon_width * squeeze + 1.0, count: shown };
        assert!(strip.count <= ICONS_MAX, "a bounded strip");
        assert!(strip.step <= icon_width + 1.0 + 1e-3, "squeezed, never spread");
        strip
    }

    /// The control's height (`+0x28 - +0x34`), which every vertical share is of.
    fn height(&self) -> f32 {
        let height = self.control.bottom - self.control.top;
        assert!(height >= 0.0, "a rectangle");
        assert!(height.is_finite(), "on screen");
        height
    }

    /// Where icon `index` is: its left edge.
    fn left(&self, index: u32) -> f32 {
        assert!(index < self.count, "an icon shown");
        #[allow(clippy::cast_precision_loss, reason = "35 at most")]
        let left = self.control.left + index as f32 * self.step;
        assert!(left >= self.control.left, "from the control's left");
        left
    }

    /// Icon `index`'s whole rectangle: its frame, the control's height tall.
    pub fn frame(&self, index: u32) -> Place {
        let left = self.left(index);
        let place = Place {
            left,
            top: self.control.top,
            right: left + self.icon_width,
            bottom: self.control.top + self.height(),
        };
        assert!(place.right >= place.left, "a rectangle");
        place
    }

    /// Icon `index`'s picture: below the black band, to the frame's bottom.
    pub fn picture(&self, index: u32) -> Place {
        let frame = self.frame(index);
        let band = self.height() * (BAND + BAR_HEIGHT);
        let place = Place { top: frame.top + band, ..frame };
        assert!(place.top <= place.bottom, "inside the frame");
        place
    }

    /// Icon `index`'s black band, from the frame's top.
    pub fn band(&self, index: u32) -> Place {
        let frame = self.frame(index);
        let place = Place { bottom: frame.top + self.height() * (BAND + BAR_HEIGHT), ..frame };
        assert!(place.bottom <= frame.bottom, "inside the frame");
        place
    }

    /// Icon `index`'s health bar at `health` (a share of full): the green part, then the red.
    pub fn health(&self, index: u32, health: f32) -> (Place, Place) {
        assert!((0.0..=1.0).contains(&health), "a share of full health");
        let frame = self.frame(index);
        let top = frame.top + self.height() * BAR_TOP;
        let bottom = top + self.height() * BAR_HEIGHT;
        let start = frame.left + self.icon_width * BAR_LEFT;
        let split = start + self.icon_width * BAR_SPAN * health;
        let end = frame.left + self.icon_width * BAR_RIGHT;
        let green = Place { left: start, top, right: split, bottom };
        let red = Place { left: split, top, right: end, bottom };
        assert!(green.right <= red.right + 1e-3, "green then red");
        (green, red)
    }

    /// The icon under `x` (`GetIconIndex`: the mouse's distance from the control's left over
    /// the step, truncated), when the point is on the control and an icon is shown there.
    pub fn index_at(&self, (x, y): (f32, f32)) -> Option<u32> {
        let c = self.control;
        let on = x >= c.left && x < c.right && y >= c.top && y < c.bottom;
        if !on || self.count == 0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the strip")]
        let index = ((x - c.left) / self.step) as u32;
        assert!(self.step > 0.0, "a step to divide by");
        (index < self.count).then_some(index)
    }
}

/// A unit's share of full health as its icon shows it: hit points over its class's
/// (`+0x3c / class+0x144`), 0 for none left, at most 1.
pub fn health(hit_points: u32, maximum: u32) -> f32 {
    if maximum == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, reason = "hit points are small")]
    let share = hit_points as f32 / maximum as f32;
    let share = share.clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&share), "a share");
    assert!(maximum > 0, "divided by a maximum");
    assert!(hit_points < maximum || share == 1.0, "full at the maximum");
    share
}

/// What the bar shows: the selection's units, or, when the selection is one transport carrying
/// units, its passengers (`FUN_00644844`'s cargo branch, flag `+0x140`).
pub fn shown(world: &game::world::World<'_>, selected: &[u32]) -> (Vec<u32>, bool) {
    if let [transport] = selected {
        let carried = game::transport::Ferry::Carried { transport: *transport };
        let riders: Vec<u32> =
            world.units().iter().filter(|u| u.alive && u.ferry == carried).map(|u| u.id).collect();
        if !riders.is_empty() {
            assert!(riders.len() < 1 << 16, "a transport's passengers");
            return (riders, true);
        }
    }
    let units: Vec<u32> = selected.iter().copied().filter(|id| world.unit(*id).is_some()).collect();
    assert!(units.len() <= selected.len(), "only the selection's");
    (units, false)
}

/// What a click on an icon asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// A plain left click: that unit alone (`EEMSelectUnit`, 0x48).
    Select(u32),
    /// Control with a left click: every selected unit of its class (`EEMSelectTheseUnits`,
    /// 0x96, over the members whose object `+0x4b8` matches).
    SelectClass(u16),
    /// Shift with a left click: the unit collected, selected with the others when Shift is let
    /// go (`MouseMove` 006447d9).
    Collect(u32),
    /// A right click: the unit taken out of the selection (`EEMRemoveUnitFromSelectedGroup`,
    /// 0x4a).
    Remove(u32),
}

/// The click on the icon of `unit` (of `class`) with the left button or not, and the
/// modifiers held, outside the cargo branch: Control first, then Shift (or a collection under
/// way), else a plain click.
pub fn click(
    unit: u32,
    class: u16,
    (left, control, shift, collecting): (bool, bool, bool, bool),
) -> Click {
    let made = match (left, control, shift || collecting) {
        (false, _, _) => Click::Remove(unit),
        (true, true, _) => Click::SelectClass(class),
        (true, false, true) => Click::Collect(unit),
        (true, false, false) => Click::Select(unit),
    };
    assert!(left || made == Click::Remove(unit), "the right button only removes");
    assert!(!(left && control) || made == Click::SelectClass(class), "control wins");
    made
}

/// The families whose airport command a click on a parked airplane waits for: fighters (5),
/// bombers (20) and family 42, the airport's queues 1 to 3 (`MouseLButtonUp` 006443eb); an
/// airplane of any other family is scrambled whatever its airport's commands.
const COMMANDED_FAMILIES: [i32; 3] = [5, 20, 42];

/// The order a click on passenger `unit`'s icon gives when the selection is the one unit
/// `holder` carrying it (`MouseLButtonUp` 006443eb, `MouseRButtonUp` 006446e0), or none. From
/// a transport (unit classes 16, 17, 18, 29, `IsTransportContainerKind_00404b37`) either button
/// lets the passenger out (`EEMImmediateCargoUnload`, 0x95). From an airport or carrier the left
/// button scrambles the airplane to the holder's tile (`EEMScrambleAircraft`, 0xa0), unless the
/// airport already has a command for its family's queue (`FUN_005e154f`) or the airplane already
/// has a goal (its queue 1, which a scramble fills). The right button does nothing there.
pub fn cargo_click(
    world: &game::world::World<'_>,
    (holder, unit): (u32, u32),
    left: bool,
) -> Option<game::command::Action> {
    use game::command::Action;
    let (carrier, plane) = (world.unit(holder)?, world.unit(unit)?);
    let class = world.kind(carrier.owner, carrier.class);
    if game::transport::KINDS.contains(&class.unit_class) {
        return Some(Action::UnloadPassenger { transport: holder, unit });
    }
    if !left || !class.airport {
        return None;
    }
    let family = world.kind(plane.owner, plane.class).family;
    let queue = COMMANDED_FAMILIES.iter().position(|f| *f == family);
    let set = |goal: &game::behavior::Goal| goal.target != game::behavior::Target::None;
    if queue.is_some_and(|q| set(&carrier.sorties[q])) || set(&plane.goal) {
        return None;
    }
    let (x, y) = carrier.tile();
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert!(class.airport, "only an airport or carrier scrambles");
    assert!(left, "the left button scrambles");
    Some(Action::Scramble { unit, tile })
}

/// The holder's alert when it keeps a passenger the person asked out
/// (`EEMImmediateCargoUnload::Execute` 004b77fa): a player event of kind 2 for the holder's
/// owner (`MinimapFlare_0055eda6` → `RaiseAlert_0055edd2`), which for the person plays sound
/// 0x86 unless the alert's last sound still plays and adds the class's slot-58 string to the chat
/// log (`EEPPlayerEventList::Announce` 0055f14c, `EEPPlayerEvent::ShowText` 0055f2a2). A kind-2
/// event lasts no time (`FUN_0055e9c5`) and flashes nothing on the minimap. Slot 58 answers
/// 0x7c38 for a transport and 0x7c39 for the Fortress; a holder that is not a transport has no
/// string, so its alert only sounds.
pub const REFUSAL_SOUND: u16 = 0x86;
pub const REFUSED: u32 = 0x7c38;
pub const FORTRESS_REFUSED: u32 = 0x7c39;
/// The Fortress's unit class (`game::transport::KINDS`' last).
const FORTRESS_CLASS: i32 = 29;
/// Over the network the person's command reaches the world in a later turn the app does not
/// see, so its outcome is read this many ticks after the click **[port: a single-player game
/// reads it on the tick after the command is applied, as the original raises the alert then]**.
pub const NETWORK_WAIT_TICKS: u32 = 40;
const _: () = assert!(REFUSED + 1 == FORTRESS_REFUSED && NETWORK_WAIT_TICKS > 0);

/// A passenger the person asked out of a holder from the icon bar, watched until the world has
/// carried the command out, so a refusal can be told to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unloading {
    pub holder: u32,
    pub passenger: u32,
    /// The world's tick when the person clicked.
    pub asked: u32,
    pub networked: bool,
}

/// What became of an unload watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The command has not reached the world yet.
    Waiting,
    /// The passenger is out, or the holder gone: nothing to say.
    Done,
    /// The holder kept the passenger: the alert, with the string it shows, if any.
    Refused(Option<u32>),
}

/// The alert's string for a holder of unit class `unit_class` (`class+0x4b4`), by slot 58.
pub fn refusal_string(unit_class: i32) -> Option<u32> {
    let transport = game::transport::KINDS.contains(&unit_class);
    let string = match unit_class {
        FORTRESS_CLASS => Some(FORTRESS_REFUSED),
        _ if transport => Some(REFUSED),
        _ => None,
    };
    assert!(string.is_none() || transport, "only transports name the refusal");
    assert!(string.is_none_or(|s| s == REFUSED || s == FORTRESS_REFUSED), "one of the two");
    string
}

/// The outcome from what the world shows: whether the command has been carried out (`applied`),
/// whether the holder still lives with hit points (`Execute` raises nothing for one that does
/// not), and whether the passenger is still aboard it.
pub fn judge(applied: bool, holder_living: bool, aboard: bool, unit_class: i32) -> Outcome {
    let outcome = match (holder_living && aboard, applied) {
        (false, _) => Outcome::Done,
        (true, false) => Outcome::Waiting,
        (true, true) => Outcome::Refused(refusal_string(unit_class)),
    };
    assert!(holder_living || outcome == Outcome::Done, "a dead holder says nothing");
    assert!(applied || !matches!(outcome, Outcome::Refused(_)), "refused once carried out");
    outcome
}

impl Unloading {
    /// Watches the unload of `passenger` from `holder` asked now.
    pub fn new(world: &game::world::World<'_>, (holder, passenger): (u32, u32), net: bool) -> Self {
        let made = Unloading { holder, passenger, asked: world.tick(), networked: net };
        assert_eq!(made.asked, world.tick(), "asked now");
        assert_ne!(holder, passenger, "a holder does not carry itself");
        made
    }

    /// What has become of it in `world`. Alone, the command is carried out once the world has
    /// stepped past the click's tick with the command no longer queued; over the network,
    /// [`NETWORK_WAIT_TICKS`] after it.
    pub fn outcome(&self, world: &game::world::World<'_>) -> Outcome {
        use game::command::Action;
        let tick = world.tick();
        let queued = world.pending_commands().iter().any(|c| {
            c.action == Action::UnloadPassenger { transport: self.holder, unit: self.passenger }
        });
        let applied = if self.networked {
            tick >= self.asked.saturating_add(NETWORK_WAIT_TICKS)
        } else {
            tick > self.asked && !queued
        };
        let holder = world.unit(self.holder).filter(|h| h.alive && h.hit_points > 0);
        let aboard = world.unit(self.passenger).is_some_and(|p| {
            p.alive
                && p.held
                && p.ferry == game::transport::Ferry::Carried { transport: self.holder }
        });
        let class = holder.map_or(0, |h| world.kind(h.owner, h.class).unit_class);
        let outcome = judge(applied, holder.is_some(), aboard, class);
        assert!(tick >= self.asked || outcome != Outcome::Waiting || !applied, "time runs on");
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the refusal's rules: nothing while the command waits, nothing once the passenger
    /// is out or the holder is gone, and the alert with slot 58's string when the holder keeps
    /// the passenger: 0x7c38 for a transport, 0x7c39 for the Fortress, none for an airport.
    #[test]
    fn a_kept_passenger_raises_the_holders_alert() {
        assert_eq!(judge(false, true, true, 16), Outcome::Waiting);
        assert_eq!(judge(true, true, false, 16), Outcome::Done, "set down");
        assert_eq!(judge(true, false, true, 16), Outcome::Done, "the holder died");
        assert_eq!(judge(true, true, true, 18), Outcome::Refused(Some(REFUSED)));
        assert_eq!(judge(true, true, true, 29), Outcome::Refused(Some(FORTRESS_REFUSED)));
        assert_eq!(judge(true, true, true, 3), Outcome::Refused(None), "not a transport");
        assert_eq!(refusal_string(17), Some(REFUSED), "a helicopter transport");
    }

    /// The strip at the designed 1600 × 1200: the control is 0.003125 to 0.499375 across and
    /// 0.95 to 0.995833 down, 794 by 55 pixels; an icon is (794 − 24) × 0.04 = 30.8 wide.
    fn designed() -> Place {
        Place { left: 5.0, top: 1140.0, right: 799.0, bottom: 1195.0 }
    }

    /// Checks the icon width and that a few icons sit side by side a pixel apart, from the
    /// original's arithmetic.
    #[test]
    fn a_few_icons_stand_a_pixel_apart() {
        let strip = Strip::new(designed(), 3);
        assert!((strip.icon_width - 30.8).abs() < 1e-3);
        assert!((strip.step - 31.8).abs() < 1e-3, "{}", strip.step);
        assert_eq!(strip.frame(1).left, 5.0 + strip.step);
        assert_eq!(Strip::new(designed(), 1).step, strip.step, "one icon is never squeezed");
    }

    /// Checks that past the room the icons overlap so the last still ends inside the control,
    /// and that no more than 35 show.
    #[test]
    fn many_icons_squeeze_into_the_control() {
        let strip = Strip::new(designed(), 200);
        assert_eq!(strip.count, ICONS_MAX);
        assert!(strip.step < strip.icon_width + 1.0, "squeezed");
        let last = strip.frame(ICONS_MAX - 1);
        assert!(last.right <= designed().right + ICONS_MAX as f32, "{last:?}");
    }

    /// Checks the band, the bar and the picture's places as shares of the control's height
    /// (55 pixels): the bar 0.09 to 0.19 down, the picture from 0.28.
    #[test]
    fn the_health_bar_sits_on_the_band_above_the_picture() {
        let strip = Strip::new(designed(), 2);
        let (green, red) = strip.health(0, 0.5);
        assert!((green.top - (1140.0 + 4.95)).abs() < 1e-3);
        assert!((green.bottom - (1140.0 + 10.45)).abs() < 1e-3);
        assert!((green.left - (5.0 + 3.08)).abs() < 1e-3);
        assert!((green.right - red.left).abs() < 1e-6, "green meets red");
        assert!((red.right - (5.0 + 27.72)).abs() < 1e-3);
        assert!((strip.picture(0).top - (1140.0 + 15.4)).abs() < 1e-3);
        assert_eq!(strip.band(0).bottom, strip.picture(0).top);
    }

    /// Checks that a point picks the icon under it by the step, and nothing off the icons.
    #[test]
    fn a_point_picks_the_icon_under_it() {
        let strip = Strip::new(designed(), 3);
        assert_eq!(strip.index_at((6.0, 1150.0)), Some(0));
        assert_eq!(strip.index_at((5.0 + 31.9, 1150.0)), Some(1));
        assert_eq!(strip.index_at((5.0 + 100.0, 1150.0)), None, "past the last icon");
        assert_eq!(strip.index_at((6.0, 1100.0)), None, "above the control");
    }

    /// Checks health shares and the clicks' rules: Control before Shift, right removes.
    #[test]
    fn health_and_clicks_follow_the_original() {
        assert_eq!(health(50, 100), 0.5);
        assert_eq!(health(150, 100), 1.0);
        assert_eq!(health(0, 100), 0.0);
        assert_eq!(health(5, 0), 0.0, "a class without hit points");
        assert_eq!(click(7, 3, (true, true, true, false)), Click::SelectClass(3));
        assert_eq!(click(7, 3, (true, false, true, false)), Click::Collect(7));
        assert_eq!(click(7, 3, (true, false, false, true)), Click::Collect(7));
        assert_eq!(click(7, 3, (true, false, false, false)), Click::Select(7));
        assert_eq!(click(7, 3, (false, true, false, false)), Click::Remove(7));
    }
}

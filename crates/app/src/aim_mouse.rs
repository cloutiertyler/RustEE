//! The mouse over the world while the command panel aims (`notes/command_panel.md` 3.3 to 3.6):
//! which button acts and when, what the click does, and what the pointer says first. One
//! handler a mode in the original, called by `EEUIFMainGame::UpdateMouse` (00659b97) unless the
//! cursor is over the interface.
//!
//! A mode reads the buttons' edges (a button's vtable slot 7 just pressed, slot 8 just
//! released), and they differ by mode ([`does`]): a placement acts on the left's release and
//! ends on the right's; a rally acts on the left's press or the right's release; an unload, a
//! garrison and an attack on the ground on either's press; a heal and a cast on either's
//! release. So a right click does not cancel every aim: it rallies, unloads, garrisons and casts
//! as the left does, and Escape and the Cancel button end those.
//!
//! The mode's click is the mode's whole: the selection's own controls (`EEUICSelectUnits`,
//! `EEUICCommandUnits`) capture the mouse only from a press in the normal mode, so the release
//! after a press an aim took selects and orders nothing ([`Aiming::taken`]).

use crate::panel::Aim;
use crate::{confirmations, display, pointer, select, session};
use game::command::Action;
use game::pointing::CastAnswer;
use game::world::World;
use platform::{Button, Event};

/// The strings of the refusals a garrison's and an unload's click raise for the person alone
/// (`GarrisonModeMouse_00658fc2`, `UnloadModeMouse_006591fc`): nothing to garrison in, a
/// garrison that is full or not the person's, and no transport to unload.
pub const NO_GARRISON: u32 = 0x7c41;
pub const GARRISON_FULL: u32 = 0x7c3a;
pub const NO_UNLOAD: u32 = 0x7c3b;

/// How long a refusal's event lasts (kind 2, `FUN_0055e9c5`), and how near another of its kind
/// is the same one (`RaiseAlert_0055edd2`: `d² < 111` tiles): while it lasts, one as near is
/// not announced again.
const REFUSAL_MS: u64 = 5_000;
const REFUSAL_NEAR: i64 = 0x6f;

const _: () = assert!(GARRISON_FULL + 1 == NO_UNLOAD && NO_GARRISON > NO_UNLOAD);
const _: () = assert!(REFUSAL_MS > 0 && REFUSAL_NEAR > 0);

/// A refused click: its string and its tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub string: u32,
    pub tile: (u16, u16),
}

/// What the aims keep between frames.
#[derive(Clone, Debug, Default)]
pub struct Aiming {
    /// The buttons (left, right) whose press over the world an aim took: their release is not
    /// the selection's.
    pub taken: [bool; 2],
    /// Whether the last order of a rally (first) and of an airport's command (second) was sent
    /// with Shift held: the mode then ends when Shift is let go. They outlive the mode, as the
    /// original's bytes do (`DAT_009432a9`, `DAT_009432a8`).
    pub shifted: [bool; 2],
    /// The refusals waiting to be announced (`main::refusals`).
    pub refusals: Vec<Refusal>,
    /// The last one announced, and when its event ends.
    last: Option<(Refusal, u64)>,
}

impl Aiming {
    /// Notes a press taken from the selection, whose release is then not the selection's.
    pub fn take_press(&mut self, event: &Event) {
        let Event::MouseDown { button, .. } = *event else { return };
        if let Some(at) = slot(button) {
            self.taken[at] = true;
            assert!(self.taken[at], "its release will be taken too");
        }
        assert!(self.refusals.len() < 1 << 12, "a frame's refusals");
    }

    /// Whether `refusal` at `now` is announced: not while one as near still lasts.
    pub fn announces(&mut self, refusal: Refusal, now: u64) -> bool {
        let apart = |a: u16, b: u16| (i64::from(a) - i64::from(b)).pow(2);
        let near = |r: &Refusal| {
            apart(r.tile.0, refusal.tile.0) + apart(r.tile.1, refusal.tile.1) < REFUSAL_NEAR
        };
        let running = self.last.is_some_and(|(r, until)| until > now && near(&r));
        if !running {
            self.last = Some((refusal, now + REFUSAL_MS));
        }
        assert!(self.last.is_some(), "one announced, now or before");
        assert!(!running || self.last.is_some_and(|(_, until)| until > now), "still lasting");
        !running
    }
}

/// What a button's edge does while an aim is in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// The aim's click.
    Act,
    /// The aim ends, with nothing sent.
    End,
    /// Nothing, and the selection does not see it.
    Nothing,
}

/// What `event` does while `aim` is in force; `None` for anything but the left or the right
/// button's edge, which is not the aim's.
pub fn does(aim: Aim, event: &Event) -> Option<Does> {
    let (button, down) = match event {
        Event::MouseDown { button, .. } => (*button, true),
        Event::MouseUp { button, .. } => (*button, false),
        _ => return None,
    };
    if button == Button::Middle {
        return None;
    }
    let (left, right) = (button == Button::Left, button == Button::Right);
    let acts = match aim {
        // `BuildingModeMouse_00658c60`, 0063fbf4 and 0063fe56.
        Aim::Build { .. } | Aim::Gate { .. } | Aim::Wall { .. } => left && !down,
        // `RallyModeMouse_006597ff` and `HandleSetAirportCommandMouse_006587bc`.
        Aim::Rally { .. } | Aim::AirportCommand { .. } => (left && down) || (right && !down),
        // `UnloadModeMouse_006591fc`, `GarrisonModeMouse_00658fc2`, 00658a41.
        Aim::Unload { .. } | Aim::Garrison { .. } | Aim::AttackGround { .. } => {
            (left || right) && down
        }
        // `HealModeMouse_00659391` and `CastModeMouse_006594e7`.
        Aim::Heal { .. } | Aim::Cast { .. } => (left || right) && !down,
    };
    let places = matches!(aim, Aim::Build { .. } | Aim::Gate { .. } | Aim::Wall { .. });
    let ends = places && right && !down;
    assert!(!acts || !ends, "one or the other");
    assert!(left != right, "one of the two buttons the modes read");
    Some(if acts {
        Does::Act
    } else if ends {
        Does::End
    } else {
        Does::Nothing
    })
}

/// What lies under the cursor, as the aim's handler judges it for the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Where the aim would act.
    Allowed,
    /// A cast or a heal refused there.
    Refused,
    /// A cast an immunity area refuses.
    Protected,
    /// Ground the person does not see, for an attack on it.
    Unseen,
    /// Ground within the attacker's minimum range.
    TooClose,
    /// An enemy the airport's airplanes can hurt.
    Enemy,
}

/// The ammunition types an airport's commands judge an enemy by (the fourth argument the modes'
/// handlers pass, 006589ae to 006589d8): the fighters' 12, the others' 0.
const FIGHTERS: u8 = 8;
const FIGHTER_AMMUNITION: i32 = 12;

/// What `aim` finds under `mouse`.
pub fn over(
    world: &World<'_>,
    (selection, camera, size): (&select::Selection, &view::scene::Camera, (u32, u32)),
    aim: Aim,
    mouse: (i32, i32),
) -> Over {
    let player = selection.player;
    let (tile, under) = selection.under(world, camera, size, mouse);
    let found = match aim {
        Aim::Cast { caster, tech, .. } => {
            let asked = (caster, tech, selection.selected.as_slice());
            match tile.map(|t| world.cast_answer(player, asked, t, under)) {
                None | Some(CastAnswer::Allowed) => Over::Allowed,
                Some(CastAnswer::Refused) => Over::Refused,
                Some(CastAnswer::Immune) => Over::Protected,
            }
        }
        Aim::Heal { unit } if under.is_some_and(|u| !world.may_heal(unit, u)) => Over::Refused,
        Aim::AttackGround { unit } => match select::pick_point(world.map(), camera, size, mouse) {
            Some(point) if !sees(world, player, point) => Over::Unseen,
            Some(point) if !pointer::beyond_minimum_range(world, unit, point) => Over::TooClose,
            _ => Over::Allowed,
        },
        Aim::AirportCommand { command, .. } => {
            let ammunition = if command == FIGHTERS { FIGHTER_AMMUNITION } else { 0 };
            let enemy = under.and_then(|id| world.unit(id)).is_some_and(|u| {
                u.owner != player
                    && world.at_war(player, u.owner)
                    && select::in_sight(world, player, u)
                    && world.ammunition_hurts(ammunition, u.id)
            });
            if enemy { Over::Enemy } else { Over::Allowed }
        }
        _ => Over::Allowed,
    };
    assert!(found != Over::Protected || matches!(aim, Aim::Cast { .. }), "only a cast");
    assert!(found != Over::Enemy || under.is_some(), "an enemy is a unit");
    found
}

/// Whether `player` sees the ground at `point` now (`TileIsVisibleToPlayer_0044e46e`: its
/// tile's counter at 2 or more, or the whole map seen).
fn sees(world: &World<'_>, player: u8, (x, y, _): (f32, f32, f32)) -> bool {
    assert!(x.is_finite() && y.is_finite(), "a point");
    let side = world.map().side();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let (tx, ty) = (x.max(0.0) as u32, y.max(0.0) as u32);
    if tx >= side || ty >= side {
        return false;
    }
    let seen = world.map().visibility(u32::from(player), tx, ty) >= 2 || world.sees_all(player);
    assert!(!seen || world.explored(player, (tx, ty)), "what is seen is explored");
    seen
}

/// What an aim's click reaches: the world, the camera, the selection and the session.
type Reach<'a, 'w> = (
    &'a mut World<'w>,
    &'a view::scene::Camera,
    &'a mut select::Selection,
    &'a mut session::Session,
);

/// The frame's events on the world, `kept`, through the aim in force: its clicks act, every
/// other edge of a button is taken from the selection, and the release of a press an aim took
/// is too. The rest are returned in their order. The aim acts for the panel's unit, whichever it
/// is by now (`GetPanelUnit_006518bb`, asked at the click), but a cast for its caster.
pub fn frame(
    kept: Vec<Event>,
    (world, camera, selection, session): Reach<'_, '_>,
    over_interface: bool,
) -> Vec<Event> {
    let count = kept.len();
    let mut rest = Vec::with_capacity(count);
    shift_let_go((selection, session), (&kept, over_interface));
    for event in kept {
        follow_panel_unit(world, selection, session);
        let taken = took(&event, session);
        match session.aim.and_then(|aim| Some((aim, does(aim, &event)?))) {
            Some((_, Does::Nothing)) => {}
            Some((_, Does::End)) => session.end_mode(),
            Some((aim, Does::Act)) => {
                act(aim, &event, (&mut *world, camera, &mut *selection, &mut *session));
            }
            None if taken => {}
            None => rest.push(event),
        }
    }
    assert!(rest.len() <= count, "the aim takes events, never adds them");
    assert!(session.aiming.refusals.len() <= count, "a refusal a click at most");
    rest
}

/// Notes a press an aim takes, and answers whether `event` is the release of one taken earlier.
fn took(event: &Event, session: &mut session::Session) -> bool {
    let aims = session.aim.is_some();
    match *event {
        Event::MouseDown { .. } if aims => session.aiming.take_press(event),
        Event::MouseDown { button, .. } | Event::MouseUp { button, .. } => {
            let was = slot(button).is_some_and(|at| std::mem::take(&mut session.aiming.taken[at]));
            assert!(!was || slot(button).is_some(), "the left or the right");
            return was && matches!(event, Event::MouseUp { .. });
        }
        _ => {}
    }
    assert!(aims || !matches!(event, Event::MouseDown { .. }), "only an aim takes a press");
    false
}

/// A button's place in [`Aiming::taken`]: the two the game reads.
fn slot(button: Button) -> Option<usize> {
    let at = match button {
        Button::Left => Some(0),
        Button::Right => Some(1),
        Button::Middle => None,
    };
    assert!(at.is_none_or(|a| a < 2), "two buttons");
    assert!(button != Button::Left || at == Some(0), "the left first");
    at
}

/// A rally or an airport's command kept by Shift ends on the first frame over the world without
/// it, unless the frame has another click (`DAT_009432a9`, `DAT_009432a8`).
fn shift_let_go(
    (selection, session): (&select::Selection, &mut session::Session),
    (kept, over_interface): (&[Event], bool),
) {
    let at = match session.aim {
        Some(Aim::Rally { .. }) => 0usize,
        Some(Aim::AirportCommand { .. }) => 1,
        _ => return,
    };
    let aim = session.aim.expect("one of the two");
    let clicks = kept.iter().any(|e| does(aim, e) == Some(Does::Act));
    if over_interface || clicks || selection.shift() || !session.aiming.shifted[at] {
        return;
    }
    session.aiming.shifted[at] = false;
    session.end_mode();
    assert!(session.aim.is_none(), "the mode ended");
    assert!(!session.aiming.shifted[at], "once");
}

/// Hands the aim to the panel's unit when it is another than the one that began it. A cast
/// stays its caster's, and a heal ends with no unit on the panel (00659391).
fn follow_panel_unit(
    world: &World<'_>,
    selection: &select::Selection,
    session: &mut session::Session,
) {
    let Some(aim) = session.aim else { return };
    let panel = selection.panel_unit(world);
    let Some(unit) = panel else {
        if matches!(aim, Aim::Heal { .. }) {
            session.end_mode();
        }
        return;
    };
    let followed = aim.followed_by(unit);
    session.aim = Some(followed);
    assert!(matches!(aim, Aim::Cast { .. }) || followed.unit() == unit, "the panel's unit");
    assert!(!matches!(aim, Aim::Cast { .. }) || followed == aim, "the caster's own");
}

/// The aim's click at the event's point.
fn act(aim: Aim, event: &Event, (world, camera, selection, session): Reach<'_, '_>) {
    let (Event::MouseDown { x, y, button } | Event::MouseUp { x, y, button }) = *event else {
        return;
    };
    let at = (x, y);
    assert!(session.aim == Some(aim), "the aim in force");
    assert!(does(aim, event) == Some(Does::Act), "a click of its own");
    match aim {
        Aim::Wall { .. } => crate::wall_click(world, (camera, selection, session), at),
        Aim::Garrison { .. } => garrison(at, (world, camera, selection, session)),
        Aim::Unload { .. } => unload(at, (world, camera, selection, session)),
        Aim::AttackGround { .. } => attack_ground(aim, at, (world, camera, selection, session)),
        Aim::Cast { .. } => cast(aim, at, (world, camera, selection, session)),
        Aim::Heal { .. } => {
            let (_, under) = selection.under(world, camera, display::frame(), at);
            // A right click on nothing ends it; a left one does nothing.
            if under.is_none() && button == Button::Right {
                session.end_mode();
                return;
            }
            order(aim, at, (world, camera, selection, session));
        }
        Aim::Rally { .. } | Aim::AirportCommand { .. } => {
            let slot = usize::from(matches!(aim, Aim::AirportCommand { .. }));
            session.aiming.shifted[slot] = selection.shift();
            // A rally is only for a building whose class takes one (`class+0x607`).
            let rallies = |id: u32| {
                let class = world.unit(id).and_then(|u| world.class(u.class));
                class.is_some_and(|c| c.can_set_rally_point)
            };
            if slot == 1 || selection.panel_unit(world).is_none_or(rallies) {
                order(aim, at, (world, camera, selection, session));
            }
            // Without Shift it ends whatever became of the click.
            if !selection.shift() {
                session.end_mode();
            }
        }
        Aim::Build { .. } | Aim::Gate { .. } => {
            order(aim, at, (world, camera, selection, session));
        }
    }
}

/// The order `aim` makes of a click at `at`, sent when there is a unit on the panel to give it.
fn order(aim: Aim, at: (i32, i32), (world, camera, selection, session): Reach<'_, '_>) {
    if selection.panel_unit(world).is_none() {
        session.end_mode();
        return;
    }
    let marks = session.gate_marks.as_deref().unwrap_or(&[]);
    let action = crate::aimed_click(world, (camera, selection), (aim, marks), at);
    crate::tell_click(world, (camera, selection), action, at);
    crate::send_aimed(world, (selection, session), action);
    assert!(session.aim.is_none_or(|a| a == aim), "an aim only ends or stays");
    assert!(selection.player > 0, "the person's own orders");
}

/// A cast's click (`CastModeMouse_006594e7`): allowed, the caster on the panel casts and the
/// click leaves its ring, while any other unit there ends the mode; refused, nothing.
fn cast(aim: Aim, at: (i32, i32), (world, camera, selection, session): Reach<'_, '_>) {
    let Aim::Cast { caster, on_unit, .. } = aim else { return };
    if over(world, (selection, camera, display::frame()), aim, at) != Over::Allowed {
        return;
    }
    if selection.panel_unit(world) != Some(caster) {
        session.end_mode();
        return;
    }
    let (tile, under) = selection.under(world, camera, display::frame(), at);
    if tile.is_none() {
        return;
    }
    mark((world, camera, selection), at, under.filter(|_| on_unit));
    order(aim, at, (world, camera, selection, session));
    assert!(world.unit(caster).is_some(), "the caster lives");
    assert!(session.aim.is_none_or(|a| a == aim), "an aim only ends or stays");
}

/// An attack's click on the ground (00658a41): nothing where the person does not see; else the
/// order goes when the point is far enough, and the ring and the mode's end come either way.
fn attack_ground(aim: Aim, at: (i32, i32), (world, camera, selection, session): Reach<'_, '_>) {
    let point = select::pick_point(world.map(), camera, display::frame(), at);
    let Some(point) = point.filter(|p| sees(world, selection.player, *p)) else { return };
    let unit = selection.panel_unit(world);
    if let Some(unit) = unit {
        let (_, under) = selection.under(world, camera, display::frame(), at);
        mark((world, camera, selection), at, under);
        if pointer::beyond_minimum_range(world, unit, point) {
            order(aim, at, (world, camera, selection, session));
        }
    }
    session.end_mode();
    assert!(session.aim.is_none(), "the mode ends either way");
    assert!(unit.is_none_or(|u| world.unit(u).is_some()), "a unit of the world");
}

/// A garrison's click (`GarrisonModeMouse_00658fc2`): a finished building of the panel unit's
/// owner whose count is not its capacity takes the order and the click leaves its ring; else
/// the person alone is told why not. The mode ends either way, but for a click off the map.
fn garrison(at: (i32, i32), (world, camera, selection, session): Reach<'_, '_>) {
    let (tile, under) = selection.under(world, camera, display::frame(), at);
    let Some(tile) = tile else { return };
    let panel = selection.panel_unit(world).and_then(|id| world.unit(id)).copied();
    let target = under.and_then(|id| world.unit(id)).copied();
    let refused = match (panel, target) {
        (Some(panel), Some(on)) => {
            let capacity = world.class(on.class).map_or(0, |c| c.garrison_capacity);
            let takes = !on.foundation && on.owner == panel.owner && capacity != on.garrison;
            (!takes).then_some(if capacity > 0 { GARRISON_FULL } else { NO_GARRISON })
        }
        _ => Some(NO_GARRISON),
    };
    if let Some(string) = refused {
        let tile = target.and_then(|u| tile_of(&u)).unwrap_or(tile);
        session.aiming.refusals.push(Refusal { string, tile });
    } else if let (Some(panel), Some(container)) = (panel, under) {
        mark((world, camera, selection), at, under);
        let action = Action::Garrison { unit: panel.id, container };
        crate::send_aimed(world, (selection, session), Some(action));
    }
    session.end_mode();
    assert!(session.aim.is_none(), "the mode ends either way");
    assert!(refused.is_none_or(|s| s == NO_GARRISON || target.is_some()), "a full garrison");
}

/// An unload's click (`UnloadModeMouse_006591fc`): the panel's unit unloads at the point and
/// the click leaves its ring; with no unit there the person is told. The mode ends either way.
///
/// A point that would close NeoEE on every machine ([`closes_the_original`]) is refused as a
/// point no transport unloads at is **[port]**: the original's client sends it.
fn unload(at: (i32, i32), (world, camera, selection, session): Reach<'_, '_>) {
    let (tile, under) = selection.under(world, camera, display::frame(), at);
    let Some(tile) = tile else { return };
    let closes = closes_the_original(world, &selection.selected, selection.player, tile);
    if let Some(transport) = selection.panel_unit(world).filter(|_| !closes) {
        mark((world, camera, selection), at, under);
        let action = Action::Unload { transport, x: tile.0, y: tile.1 };
        crate::send_aimed(world, (selection, session), Some(action));
    } else {
        session.aiming.refusals.push(Refusal { string: NO_UNLOAD, tile });
    }
    session.end_mode();
    assert!(session.aim.is_none(), "the mode ends either way");
    assert!(u32::from(tile.0.max(tile.1)) < world.map().side(), "a tile of the map");
}

/// Whether an unload of `selected` at `tile` would close the original's clients: one of
/// `player`'s ships among them would find no water to stop at
/// ([`World::unload_finds_no_water`]). It reads the world as the click finds it, so units that
/// move before the order runs, and a ship's own place in a formation, can still differ.
fn closes_the_original(world: &World<'_>, selected: &[u32], player: u8, tile: (u16, u16)) -> bool {
    let own = |id: u32| world.unit(id).is_some_and(|u| u.owner == player);
    let closes = selected.iter().any(|id| own(*id) && world.unload_finds_no_water(*id, tile));
    assert!(!closes || !selected.is_empty(), "a ship of the selection");
    assert!(!closes || u32::from(tile.0.max(tile.1)) < world.map().side(), "a tile of the map");
    closes
}

/// `unit`'s tile, when it is one a command can name.
fn tile_of(unit: &game::units::Unit) -> Option<(u16, u16)> {
    let (x, y) = unit.tile();
    let tile = u16::try_from(x).ok().zip(u16::try_from(y).ok());
    assert!(tile.is_none_or(|t| (u32::from(t.0), u32::from(t.1)) == (x, y)), "the same tile");
    assert!(tile.is_some() || x.max(y) > u32::from(u16::MAX), "only a far tile has none");
    tile
}

/// The ring an aim's click leaves (`EEMakeCalamityEffectAtCursor_00663100`): on the unit under
/// the cursor, or on the ground there.
fn mark(
    (world, camera, selection): (&World<'_>, &view::scene::Camera, &mut select::Selection),
    at: (i32, i32),
    under: Option<u32>,
) {
    let Some((x, y, _)) = select::pick_point(world.map(), camera, display::frame(), at) else {
        return;
    };
    let unit = under.and_then(|id| world.unit(id));
    let player = selection.player;
    let enemy =
        unit.is_some_and(|u| u.owner != player && u.owner != 0 && world.at_war(player, u.owner));
    let click = confirmations::Click { at: (x, y), unit: unit.map(|u| u.id), enemy };
    selection.keep_click(click);
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert!(!enemy || click.unit.is_some(), "an enemy is a unit");
}

#[cfg(test)]
mod tests {
    use super::{Aiming, Does, Refusal, does};
    use crate::panel::Aim;
    use platform::{Button, Event};

    /// What each button's press and release does for `aim`: left down, left up, right down,
    /// right up.
    fn edges(aim: Aim) -> [Does; 4] {
        let (x, y) = (3, 4);
        [
            Event::MouseDown { button: Button::Left, x, y },
            Event::MouseUp { button: Button::Left, x, y },
            Event::MouseDown { button: Button::Right, x, y },
            Event::MouseUp { button: Button::Right, x, y },
        ]
        .map(|e| does(aim, &e).expect("a button's edge"))
    }

    /// Each mode answers its own edges (the handlers named at [`does`]), and a moved mouse or a
    /// key is never the aim's.
    #[test]
    fn each_aim_acts_on_its_own_edges() {
        use Does::{Act, End, Nothing};
        let places = [Nothing, Act, Nothing, End];
        assert_eq!(edges(Aim::Build { builder: 1, class: 34 }), places);
        assert_eq!(edges(Aim::Gate { builder: 1, tech: 3 }), places);
        assert_eq!(edges(Aim::Wall { builder: 1, tech: 3 }), places);
        let rallies = [Act, Nothing, Nothing, Act];
        assert_eq!(edges(Aim::Rally { building: 1 }), rallies);
        assert_eq!(edges(Aim::AirportCommand { airport: 1, command: 8 }), rallies);
        let presses = [Act, Nothing, Act, Nothing];
        assert_eq!(edges(Aim::Unload { transport: 1 }), presses);
        assert_eq!(edges(Aim::Garrison { citizen: 1 }), presses);
        assert_eq!(edges(Aim::AttackGround { unit: 1 }), presses);
        let releases = [Nothing, Act, Nothing, Act];
        assert_eq!(edges(Aim::Heal { unit: 1 }), releases);
        assert_eq!(edges(Aim::Cast { caster: 1, tech: 1018, on_unit: false }), releases);
        assert_eq!(does(Aim::Heal { unit: 1 }, &Event::MouseMoved { x: 1, y: 1 }), None);
    }

    /// A refusal is announced again only away from the last one or after its five seconds
    /// (`RaiseAlert_0055edd2`).
    #[test]
    fn a_refusal_near_a_running_one_is_silent() {
        let at = |x, y| Refusal { string: super::NO_GARRISON, tile: (x, y) };
        let mut aiming = Aiming::default();
        assert!(aiming.announces(at(10, 10), 1_000), "the first");
        assert!(!aiming.announces(at(20, 13), 2_000), "109 is near");
        assert!(aiming.announces(at(20, 14), 2_000), "116 is not");
        assert!(!aiming.announces(at(20, 14), 6_999), "still lasting");
        assert!(aiming.announces(at(20, 14), 7_000), "over");
    }
}

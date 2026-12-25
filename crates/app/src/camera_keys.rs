//! Two of the main game form's camera keys (`notes/interface.md` 9.1): Space moves the camera
//! to the person's events in turn, newest first (the handler at 005d8af8 queues
//! `EEAPlayerEvent`, whose `Execute` 00404ce0 takes `EEPPlayerEventList::GetNextEvent`
//! 0055eff2), and the period follows the selection's first unit with the camera (the handler at
//! 0064a1b3: `EECameraControl::FollowUnit` 0051f23f, kept by `UpdateFrame_0051ee75`).

/// The events the list keeps at most before it drops the oldest: `TrimExpired_0055ef00` pops
/// events past fifteen, and the cursor wraps at fifteen.
pub const EVENTS_MAX: usize = 15;
/// An event's coordinate when it has no map point (`FUN_0055f047` builds each with -10000).
pub const NO_POINT: i32 = -10_000;

/// The person's events with a map point (`EEPPlayerEventList`): the newest first, the one
/// raised last (`+0x1c`, until Space visits it), and the cursor Space walks with (`+0x38`).
#[derive(Clone, Debug, Default)]
pub struct Events {
    points: std::collections::VecDeque<(i32, i32)>,
    newest: bool,
    cursor: usize,
}

impl Events {
    /// A new event at tile `at`: it goes in front, it is the next Space visits, and the cursor
    /// starts again (`AddEvent` sets `+0x1c` and clears `+0x38`).
    pub fn raise(&mut self, at: (i32, i32)) {
        self.points.push_front(at);
        self.points.truncate(EVENTS_MAX);
        self.newest = true;
        self.cursor = 0;
        assert!(self.points.len() <= EVENTS_MAX, "a bounded list");
        assert_eq!(self.points.front(), Some(&at), "the newest first");
    }

    /// A saved game's events for the person (`EEPlayer::Load` step 23, `FUN_0055f047`), in the
    /// file's order, which is the list's: the newest first. None waits to be visited as the
    /// newest and the cursor is at the front. Past fifteen only the first fifteen are kept,
    /// the only ones Space reaches.
    pub fn restore(&mut self, points: &[(i32, i32)]) {
        self.points = points.iter().copied().take(EVENTS_MAX).collect();
        self.newest = false;
        self.cursor = 0;
        assert!(self.points.len() <= EVENTS_MAX, "a bounded list");
        assert!(self.points.len() == points.len().min(EVENTS_MAX), "the first fifteen");
    }

    /// The tile Space moves the camera to (`GetNextEvent`): the newest event while it waits to
    /// be visited, else the one at the cursor, which wraps at fifteen or the list's length;
    /// the cursor then steps on. `None` without events, or for an event with no map point
    /// (either coordinate [`NO_POINT`], which `EEAPlayerEvent::Execute` 00404ce0 passes over).
    pub fn next(&mut self) -> Option<(i32, i32)> {
        if self.cursor >= EVENTS_MAX || self.cursor >= self.points.len() {
            self.cursor = 0;
        }
        let at = if self.newest { self.points.front() } else { self.points.get(self.cursor) };
        let at = at.copied();
        self.newest = false;
        self.cursor += 1;
        assert!(self.cursor <= EVENTS_MAX, "the cursor wraps");
        assert!(at.is_some() || self.points.is_empty(), "an event when there are some");
        at.filter(|(x, y)| *x != NO_POINT && *y != NO_POINT)
    }
}

/// The least a followed unit's camera moves in a second, in tiles (`DAT_0082c6cc`).
const PACE_MIN: f32 = 15.0;

/// What a follow reads: whether the person sees another player's unit, the units' focus points
/// and the game speed (`DAT_009183c0`).
#[derive(Clone, Copy)]
pub struct Pace<'a> {
    pub seen: &'a dyn Fn(&game::units::Unit) -> bool,
    pub points: &'a crate::focus_points::FocusPoints,
    pub game_speed: f32,
}

/// The unit the camera follows and the point it last put the camera on: a camera moved from
/// there by anything else (a scroll, the minimap, a jump) stops following.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub unit: u32,
    at: (f32, f32),
    /// The swaps already walked (`World::unit_swaps_logged`); all of them until first placed.
    swaps_seen: Option<u32>,
    /// The frame's seconds, at most one.
    seconds: f32,
}

/// A frame at `clock` begins, the last one at `glided`: its seconds for the camera's glides, at
/// most one however long the last frame took, and whether a unit is followed.
pub fn frame(
    follow: &mut Option<Follow>,
    (glided, clock): (&mut std::time::Duration, std::time::Duration),
) -> (f32, bool) {
    let seconds = clock.saturating_sub(*glided).as_secs_f32().min(1.0);
    *glided = clock;
    if let Some(follow) = follow.as_mut() {
        follow.seconds = seconds;
    }
    assert!((0.0..=1.0).contains(&seconds), "a frame's seconds");
    (seconds, follow.is_some())
}

/// The period: follow the selection's first unit, or the unit inspected without a selection
/// (the handler takes `FUN_006332f2`: the selected group's first member, or `player+0x9dc`).
pub fn follow(selection: &crate::select::Selection) -> Option<u32> {
    let unit = selection.selected.first().copied().or(selection.inspected);
    assert!(selection.inspected.is_none() || selection.selected.is_empty(), "one or the other");
    assert!(unit.is_none() || !selection.selected.is_empty() || selection.inspected.is_some());
    unit
}

/// Starts following `unit`: the next frame puts the camera on it.
pub fn start(unit: u32) -> Follow {
    let at = (f32::NAN, f32::NAN);
    let follow = Follow { unit, at, seconds: 0.0, swaps_seen: None };
    assert!(follow.at.0.is_nan(), "not yet placed, so no move is seen");
    assert_eq!(follow.unit, unit);
    follow
}

/// Keeps the camera on the followed unit's focus point (`crate::focus_points`) this frame: the
/// period cuts to it, then each frame the camera goes toward it (`SetTargetKey_0051e79c`'s
/// branch for a followed unit, the key's rate 1) at the unit's own speed times the game speed,
/// or at [`PACE_MIN`] tiles a second if that is less. Following stops when the camera was moved
/// since the last frame, or when the unit has no hit points, is off the map, or is another
/// player's the person no longer sees (`UpdateFrame_0051ee75` releases the unit then; the
/// visible test is `pace.seen`).
pub fn keep(
    follow: &mut Option<Follow>,
    world: &game::world::World<'_>,
    (player, pace): (u8, Pace<'_>),
    camera: &mut view::scene::Camera,
) {
    let Some(f) = follow.as_mut() else { return };
    follow_swaps(f, world);
    let moved = !f.at.0.is_nan() && (camera.target.0, camera.target.1) != f.at;
    let side = world.map().side();
    let on_map = |u: &&game::units::Unit| u.tile().0 < side && u.tile().1 < side;
    let unit = world
        .unit(f.unit)
        .filter(|u| u.alive && u.hit_points > 0 && (u.owner == player || (pace.seen)(u)))
        .filter(on_map);
    let Some(unit) = unit.filter(|_| !moved) else {
        *follow = None;
        return;
    };
    let focus = pace.points.of(world, unit);
    let (from, first) = (camera.target, f.at.0.is_nan());
    let away = [focus[0] - from.0, focus[1] - from.1, focus[2] - from.2];
    let distance = away.iter().map(|d| d * d).sum::<f32>().sqrt();
    let reach = (unit.speed * pace.game_speed).max(PACE_MIN) * f.seconds;
    camera.target = if first || distance <= reach {
        (focus[0], focus[1], focus[2])
    } else {
        let t = reach / distance;
        (from.0 + away[0] * t, from.1 + away[1] * t, from.2 + away[2] * t)
    };
    f.at = (camera.target.0, camera.target.1);
    assert!(f.at.0.is_finite() && f.at.1.is_finite(), "a unit on numbers");
    assert_eq!((camera.target.0, camera.target.1), f.at, "the camera on the unit");
}

/// The camera's part of `EEPhysics::ApplyUnitReplacements_00547025` (00546f84) for each swap
/// the world applied since the last frame: a camera on a unit just replaced (an upgrade, a
/// trigger's replacement) follows the new one, which stands where the old one did.
fn follow_swaps(follow: &mut Follow, world: &game::world::World<'_>) {
    let logged = world.unit_swaps_logged();
    let kept = u32::try_from(game::unit_swaps::SWAPS_MAX).expect("a bounded log");
    let seen = follow.swaps_seen.unwrap_or(logged);
    let first = seen.min(logged).max(logged.saturating_sub(kept));
    for swap in (first..logged).filter_map(|n| world.unit_swap_logged(n)) {
        follow_swap(follow, (swap.old, swap.new));
    }
    follow.swaps_seen = Some(logged);
    assert!(logged - first <= kept, "at most the log's length");
    assert!(first <= logged, "walked forward");
}

/// One swap: a camera on `old` is put on `new`.
fn follow_swap(follow: &mut Follow, (old, new): (u32, u32)) {
    assert_ne!(old, new, "a replacement is another unit");
    if follow.unit == old {
        follow.unit = new;
    }
    assert_ne!(follow.unit, old, "never on the unit gone");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Space visits the newest event first, then walks the list from its front, wrapping at
    /// its end; a new event is visited next and starts the walk again; with none it gives
    /// nothing; the list keeps fifteen.
    #[test]
    fn space_visits_the_newest_event_then_walks_the_list() {
        let mut events = Events::default();
        assert_eq!(events.next(), None, "no events");
        events.raise((1, 1));
        events.raise((2, 2));
        events.raise((3, 3));
        let walk: Vec<_> = (0..5).map(|_| events.next()).collect();
        let expected = [(3, 3), (2, 2), (1, 1), (3, 3), (2, 2)].map(Some);
        assert_eq!(walk, expected, "newest, then the list from the cursor");
        events.raise((4, 4));
        assert_eq!(events.next(), Some((4, 4)), "a new event first");
        assert_eq!(events.next(), Some((3, 3)), "then the cursor's");
        for at in 0..20 {
            events.raise((at, at));
        }
        assert_eq!(events.points.len(), EVENTS_MAX, "fifteen kept");
        assert_eq!(events.points.back(), Some(&(5, 5)), "the oldest dropped");
    }

    /// A saved game's events: Space walks them from the front, with no newest waiting, and
    /// passes over one without a map point; past fifteen the first fifteen are kept.
    #[test]
    fn a_saved_games_events_are_walked_from_the_front() {
        let mut events = Events::default();
        events.restore(&[(7, 7), (NO_POINT, NO_POINT), (9, 9)]);
        let walk: Vec<_> = (0..4).map(|_| events.next()).collect();
        assert_eq!(walk, [Some((7, 7)), None, Some((9, 9)), Some((7, 7))]);
        let many: Vec<_> = (0..20).map(|at| (at, at)).collect();
        events.restore(&many);
        assert_eq!(events.points.len(), EVENTS_MAX, "fifteen kept");
        assert_eq!(events.points.back(), Some(&(14, 14)), "the file's first fifteen");
    }

    /// Over Waterloo's running world: the period's follow puts the camera on the person's
    /// first unit, keeps it there, and lets go when the camera is moved or the unit is gone.
    #[test]
    fn the_period_follows_until_the_camera_moves() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let unit = *world.units().iter().find(|u| u.alive && u.owner == 1).unwrap();
        let mut selection = crate::select::Selection::new(1);
        assert_eq!(follow(&selection), None, "nothing selected, nothing to follow");
        selection.selected.push(unit.id);
        let mut camera = view::scene::Camera::top_down((1.0, 1.0, 0.0), 1.0);
        let mut following = follow(&selection).map(start);
        let never = |_: &game::units::Unit| false;
        let points = crate::focus_points::FocusPoints::default();
        let pace = Pace { seen: &never, points: &points, game_speed: 1.0 };
        keep(&mut following, &world, (1, pace), &mut camera);
        assert_eq!((camera.target.0, camera.target.1), (unit.x, unit.y), "on the unit");
        // Put 3 tiles off (as a unit teleported away leaves it), it returns 1.5 in 0.1 s.
        camera.target.0 -= 3.0;
        following.as_mut().unwrap().at.0 -= 3.0;
        let (mut last, now) = (std::time::Duration::ZERO, std::time::Duration::from_millis(100));
        assert_eq!(frame(&mut following, (&mut last, now)), (0.1, true), "a unit followed");
        assert_eq!(last, now, "the next frame counts from this one");
        keep(&mut following, &world, (1, pace), &mut camera);
        assert!((camera.target.0 - (unit.x - 1.5)).abs() < 1.0e-3, "at 15 tiles a second");
        keep(&mut following, &world, (1, pace), &mut camera);
        keep(&mut following, &world, (1, pace), &mut camera);
        assert_eq!(camera.target.0, unit.x, "there");
        keep(&mut following, &world, (1, pace), &mut camera);
        assert!(following.is_some(), "still following");
        // Replaced, it is followed as the new unit; another unit's swap changes nothing.
        let other = world.units().iter().find(|u| u.alive && u.id != unit.id).unwrap().id;
        let mut swapped = following.unwrap();
        follow_swap(&mut swapped, (other, unit.id));
        assert_eq!(swapped.unit, unit.id, "not the one replaced");
        follow_swap(&mut swapped, (unit.id, other));
        assert_eq!(swapped.unit, other, "the new one");
        camera.target.0 += 1.0;
        keep(&mut following, &world, (1, pace), &mut camera);
        assert_eq!(following, None, "a moved camera lets go");
        let mut theirs = Some(start(unit.id));
        keep(&mut theirs, &world, (2, pace), &mut camera);
        assert_eq!(theirs, None, "another's unit out of sight is not followed");
    }
}

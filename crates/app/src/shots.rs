//! The cinematic camera in a running game: the camera effects' shots taken from the world as
//! the original's `EECameraControl` takes them (`notes/triggers.md` "The cinematic camera",
//! `notes/rendering.md` 9.7). The rules (zoom mode 3, poses, the glide between keys) are
//! `view::cinematic`'s; this module finds the units, their facings and the ground.
//!
//! A camera effect (player kind 1, `FUN_005b007c`) either lays a path of camera keys through a
//! camera object's units (class 359, "x Camera Object"), each looking along its unit's facing,
//! played one after another (`EECameraControl::StartCinematic_0051db3b`); or builds one key
//! (`BuildZoomKey_0051ddd7`) on a unit or an area, looking at another unit or area, and keeps
//! following either unit each frame when its flag says so (`UpdateFrame_0051ee75`).

use std::collections::{BTreeMap, VecDeque};
use view::cinematic::{Glide, Key, Placement, Pose};

/// The class whose units mark a camera path (`dbobjects` 359, "x Camera Object"; the effect
/// tests the class's object id, `+0x4b8`, against 0x167).
pub const CAMERA_CLASS: u16 = 0x167;
/// The seconds a followed shot's key is rebuilt with each frame (`UpdateFrame_0051ee75`: 1.0).
const FOLLOW_SECONDS: f32 = 1.0;
/// Keys on one camera path at most.
const KEYS_MAX: usize = 64;
const _: () = assert!(CAMERA_CLASS == 359 && FOLLOW_SECONDS > 0.0 && KEYS_MAX > 0);

/// What a shot stands on or looks at: a unit by id, or a map point (an area's centre).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Unit(u32),
    Point((f32, f32)),
}

/// One camera effect, as `FUN_005b007c` reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Where the camera stands: the first unit of object `+0x17c`, or area `+0x178`'s centre.
    pub target: Option<Mark>,
    /// What it looks at: the first unit of object `+0x124`, or with `+0x189` an area's centre.
    pub look: Option<Mark>,
    /// The units of a camera path: object `+0x17c`'s when it is also the look-at object and
    /// neither area flag is set; a path only if every one is a camera object.
    pub path: Vec<u32>,
    /// `+0x114`: the key's seconds, 0 a cut.
    pub seconds: u32,
    /// `+0x118` read as a zoom (`view::cinematic::effect_zoom`), which puts the camera in mode 3.
    pub zoom: Option<f32>,
    /// `+0x18a`: keep standing on the target unit as it moves.
    pub follow: bool,
    /// `+0x18b`: keep looking at the look-at unit (or point) as it moves.
    pub attach: bool,
    /// The camera objects' placements as the scenario saved them (height and tilt included),
    /// by unit id, for the units this effect names.
    pub placed: Vec<(u32, Placement)>,
}

/// The cinematic camera: where it glides, its zoom, the path it plays and what it follows.
#[derive(Clone, Debug)]
pub struct Director {
    glide: Glide,
    /// The zoom level (`EECameraControl + 0xe0`).
    zoom: f32,
    /// Whether an effect's zoom has put the camera in mode 3 (`+0xf4`); a cinematic starts in
    /// the play camera's mode, which its end puts back (`EndCinematic` 005a18d0).
    mode_3: bool,
    /// The camera path's keys still to play, and whether one plays (`+0xfe`).
    keys: VecDeque<Key>,
    playing: bool,
    /// The units followed (`+0xd0`, `+0xd4`) or the point looked at (`+0xc4`).
    follow: Option<u32>,
    attached: Option<Mark>,
    /// Camera objects' placements the effects have named so far.
    placed: BTreeMap<u32, Placement>,
    /// Where on each class's model the camera stands or looks (`crate::focus_points`).
    points: crate::focus_points::FocusPoints,
}

impl Director {
    /// The camera as it stands, before any shot; `points` gives the units' focus points.
    pub fn new(camera: &view::scene::Camera, points: crate::focus_points::FocusPoints) -> Director {
        let zoom = crate::scene::zoom_of(camera);
        let director = Director {
            glide: Glide::still(Pose::of(camera)),
            zoom,
            mode_3: false,
            keys: VecDeque::new(),
            playing: false,
            follow: None,
            attached: None,
            placed: BTreeMap::new(),
            points,
        };
        assert!(director.glide.arrived(), "standing still");
        assert!((0.0..=1.0).contains(&director.zoom), "a zoom level");
        assert!(!director.playing && director.keys.is_empty(), "no path yet");
        assert!(director.follow.is_none() && director.attached.is_none(), "following nothing");
        director
    }

    /// Whether a camera path plays, which takes the person's hands (`+0xfe`).
    pub fn playing(&self) -> bool {
        assert!(self.keys.len() <= KEYS_MAX, "a bounded path");
        assert!(self.playing || self.keys.is_empty(), "keys are a path's");
        self.playing
    }

    /// Takes a camera effect: lays its path, or builds its one key.
    pub fn take(&mut self, request: &Request, world: &game::world::World<'_>) {
        assert!(request.seconds < 1 << 24, "seconds of a key");
        assert!(request.path.len() < 1 << 16, "a bounded path");
        // Every effect stops the camera's own cinematic first (`EndCinematic_0051cc0a`).
        self.keys.clear();
        self.playing = false;
        self.placed.extend(request.placed.iter().copied());
        self.mode_3 |= request.zoom.is_some();
        let path = !request.path.is_empty()
            && request
                .path
                .iter()
                .all(|id| world.unit(*id).is_some_and(|u| u.class == CAMERA_CLASS));
        if path {
            self.lay_path(request, world);
        } else {
            self.one_key(request, world);
        }
        assert!(self.keys.len() <= KEYS_MAX, "a bounded path");
        assert!(!self.playing || self.follow.is_none(), "a path follows nothing");
        assert!(path || self.keys.is_empty(), "one key lays no path");
    }

    /// A camera path (`FUN_005b007c`'s first branch): the zoom set in mode 3 (a negative one
    /// counting as 0), then a key on each camera object, standing where the scenario placed it
    /// and looking along it, turned down by the zoom's pitch, the first a cut when there are
    /// several and the rest over the effect's seconds.
    fn lay_path(&mut self, request: &Request, world: &game::world::World<'_>) {
        if let Some(zoom) = request.zoom {
            self.zoom = zoom.max(0.0);
        }
        let offset = match request.zoom {
            Some(_) => view::cinematic::offset(self.zoom),
            None => self.glide.target().offset,
        };
        let pitch = view::cinematic::pitch(self.zoom);
        let count = request.path.len();
        #[allow(clippy::cast_precision_loss, reason = "seconds the editor keeps small")]
        let seconds = request.seconds as f32;
        for (i, id) in request.path.iter().enumerate().take(KEYS_MAX) {
            let Some(focus) = self.focus(world, *id) else { continue };
            let yaw = world.unit(*id).map_or(0.0, |u| u.yaw);
            let pose = match self.placed.get(id) {
                Some(placement) => Pose { focus, ..placement.pose(pitch, offset) },
                None => Pose { focus, yaw, pitch, offset },
            };
            let seconds = if count > 1 && i == 0 { 0.0 } else { seconds };
            self.keys.push_back(Key { pose, seconds });
        }
        self.follow = None;
        self.attached = None;
        self.playing = true;
        self.next_key();
        assert!(self.follow.is_none() && self.attached.is_none(), "released");
        assert!(self.keys.len() < count.max(1), "the first key taken, if any");
        assert!(request.zoom.is_none() || self.zoom >= 0.0, "a path's zoom is not negative");
    }

    /// The next key of the path, or the path's end (`AdvanceCinematicKey`).
    fn next_key(&mut self) {
        match self.keys.pop_front() {
            Some(key) => self.glide.toward(key),
            None => self.playing = false,
        }
        assert!(self.playing || self.keys.is_empty(), "a path ends when its keys do");
        assert!(self.keys.len() < KEYS_MAX, "a bounded path");
    }

    /// One key (`BuildZoomKey_0051ddd7`) from an effect, and what it follows after.
    fn one_key(&mut self, request: &Request, world: &game::world::World<'_>) {
        if let Some(zoom) = request.zoom {
            self.zoom = zoom;
        }
        #[allow(clippy::cast_precision_loss, reason = "seconds the editor keeps small")]
        let seconds = request.seconds as f32;
        let target = request.target.map(|m| stand_in(world, m)).filter(|m| valid(world, *m));
        let look = request.look.map(|m| stand_in(world, m)).filter(|m| valid(world, *m));
        if target.is_some() {
            self.follow = match target {
                Some(Mark::Unit(id)) if request.follow => Some(id),
                _ => None,
            };
        }
        if look.is_some() {
            self.attached = look.filter(|_| request.attach);
        }
        let key = self.key(world, (target, look), request.zoom, seconds);
        self.glide.toward(key);
        assert!(self.follow.is_none_or(|id| world.unit(id).is_some()), "following a unit");
        assert!(!self.playing, "one key is no path");
        assert!(request.zoom.is_none_or(|z| z == self.zoom), "the zoom asked for is kept");
        let followed = matches!(target, Some(Mark::Unit(_))) && request.follow;
        assert!(!followed || self.follow.is_some(), "a followed unit is kept");
    }

    /// The key `BuildZoomKey_0051ddd7` builds standing on `target` and looking at `look`, at
    /// `zoom` (none keeps the current offset), over `seconds`.
    fn key(
        &self,
        world: &game::world::World<'_>,
        (target, look): (Option<Mark>, Option<Mark>),
        zoom: Option<f32>,
        seconds: f32,
    ) -> Key {
        let current = self.glide.target();
        let offset = zoom.map_or(current.offset, view::cinematic::offset);
        let raise = raise(self.mode_3, offset);
        let mut focus = match target {
            // A unit's focus point is raised by the offset in mode 3.
            Some(Mark::Unit(id)) => self.focus(world, id).map(|f| [f[0], f[1], f[2] + raise]),
            Some(Mark::Point(p)) => Some([p.0, p.1, ground(world, p.0, p.1)]),
            None => None,
        }
        .unwrap_or(current.focus);
        let at = look.and_then(|m| match m {
            Mark::Unit(id) => self.focus(world, id),
            Mark::Point(p) => Some([p.0, p.1, ground(world, p.0, p.1)]),
        });
        let pitch = view::cinematic::pitch(self.zoom);
        let pose = match (at, look) {
            (None, _) => match zoom {
                Some(z) => Pose {
                    yaw: core::f32::consts::FRAC_PI_4,
                    pitch: view::cinematic::pitch(z),
                    ..current
                },
                None => current,
            },
            // Looking at the unit it stands on: along the unit's own orientation.
            (Some(_), Some(Mark::Unit(id))) if target == look => match self.placed.get(&id) {
                Some(placement) => Pose { focus, ..placement.pose(pitch, offset) },
                // A unit drawn facing the camera, or one with no body, leaves the camera
                // turned as it is (`UnitViewOrientation_0051d95f`).
                None => match world.unit(id).filter(|u| self.points.looks_out(world, u.class)) {
                    Some(unit) => Pose { yaw: unit.yaw, pitch, ..current },
                    None => current,
                },
            },
            (Some(_), _) if !turns((target, look), zoom) => current,
            (Some(at), _) => {
                if matches!((target, look), (Some(Mark::Point(_)), Some(Mark::Point(_)))) {
                    focus[2] += raise;
                }
                Pose::aimed(focus, at, offset)
            }
        };
        let key = Key { pose: Pose { focus, offset, ..pose }, seconds };
        assert!(key.pose.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(key.seconds >= 0.0, "seconds of a key");
        assert!(key.pose.offset <= 0.0, "mode 3 stands on its point or behind it");
        key
    }

    /// The camera this frame, `seconds` after the last (`UpdateFrame_0051ee75`): a followed
    /// shot rebuilt toward where its units are now, a path's next key once the last is reached,
    /// the glide moved on, and the eye kept above the ground.
    pub fn frame(&mut self, world: &game::world::World<'_>, seconds: f32) -> view::scene::Camera {
        assert!(seconds >= 0.0 && seconds.is_finite(), "time runs forward");
        if self.follow.is_some_and(|id| !valid(world, Mark::Unit(id))) {
            self.follow = None;
        }
        if self.attached.is_some_and(|m| !valid(world, m)) {
            self.attached = None;
        }
        if !self.playing && (self.follow.is_some() || self.attached.is_some()) {
            let pace = if self.glide.cutting() { 0.0 } else { FOLLOW_SECONDS };
            let target = self.follow.map(Mark::Unit);
            let key = self.key(world, (target, self.attached), None, pace);
            self.glide.toward(key);
        }
        if self.glide.arrived() {
            if self.playing {
                self.next_key();
            }
        } else {
            self.glide.advance(seconds);
        }
        // No unit followed or looked at and no path playing (`+0xd0`, `+0xd4`, `+0xfe`): free.
        let free = self.follow.is_none() && self.attached.is_none() && !self.playing;
        let pose = self.glide.pose().cleared(|x, y| world.map().height_at(x, y), free);
        let camera = pose.camera(self.zoom);
        assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "on numbers");
        assert!(matches!(camera.lens, view::scene::Lens::Perspective { .. }), "a perspective");
        assert!(!self.playing || self.follow.is_none(), "a path follows nothing");
        assert!(self.keys.len() <= KEYS_MAX, "a bounded path");
        camera
    }

    /// A unit's focus point (`CameraFocusPointOfUnit_0051d890`): a camera object's placed point
    /// when the scenario gave one, carried to the point of its model
    /// (`crate::focus_points`), else where the unit stands; none for a dead or held unit.
    fn focus(&self, world: &game::world::World<'_>, id: u32) -> Option<[f32; 3]> {
        let unit = standing(world, id)?;
        let focus = match self.placed.get(&id) {
            Some(p) => p.carried(self.points.within(world, unit).unwrap_or([0.0; 3])),
            None => self.points.of(world, unit),
        };
        assert!(focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(world.unit(id).is_some(), "a unit of the world");
        assert!(self.placed.len() <= game::units::UNIT_COUNT_MAX as usize, "units of a world");
        Some(focus)
    }
}

/// How much the offset raises the point stood on: a share of it in mode 3, nothing in the play
/// camera's modes (`BuildZoomKey_0051ddd7` tests `+0xf4`).
fn raise(mode_3: bool, offset: f32) -> f32 {
    let raise = if mode_3 { offset * view::cinematic::RAISE_PER_OFFSET } else { 0.0 };
    assert!(raise.is_finite(), "a height");
    assert!(mode_3 || raise == 0.0, "raised in mode 3 only");
    raise
}

/// Whether a key turns the camera toward what it looks at. From one point to another it turns
/// only with a zoom: `BuildZoomKey_0051ddd7` leaves the orientation as it is when the zoom is
/// below -1, as the -1.1 of an effect without one is.
fn turns((target, look): (Option<Mark>, Option<Mark>), zoom: Option<f32>) -> bool {
    let points = matches!((target, look), (Some(Mark::Point(_)), Some(Mark::Point(_))));
    let turns = look.is_some() && (!points || zoom.is_some());
    assert!(!turns || look.is_some(), "toward something");
    assert!(turns || points || look.is_none(), "a unit at either end always turns it");
    turns
}

/// Whether a mark can be stood on or looked at: a point, or a living unit on the map
/// (`BuildZoomKey_0051ddd7` drops a unit without hit points or held off the map).
fn valid(world: &game::world::World<'_>, mark: Mark) -> bool {
    let fine = match mark {
        Mark::Point(p) => p.0.is_finite() && p.1.is_finite(),
        Mark::Unit(id) => standing(world, id).is_some(),
    };
    assert!(!fine || !matches!(mark, Mark::Point(p) if p.0.is_nan()), "a point on numbers");
    assert!(matches!(mark, Mark::Point(_) | Mark::Unit(_)), "a mark");
    fine
}

/// Unit `id`, if a camera can stand on it or look at it: living, and on the map.
fn standing<'w>(world: &'w game::world::World<'_>, id: u32) -> Option<&'w game::units::Unit> {
    let unit = world.unit(id).filter(|u| u.alive && u.hit_points > 0)?;
    if unit.x <= -1.0e4 || unit.y <= -1.0e4 {
        return None;
    }
    assert_eq!(unit.id, id, "the unit asked for");
    assert!(unit.x.is_finite() && unit.y.is_finite(), "a unit on numbers");
    Some(unit)
}

/// The unit a key stands on or looks at in `mark`'s place (`BuildZoomKey_0051ddd7`): a unit held
/// by another (its body's `+0x1d8`: a passenger, a garrison, a parked airplane) gives its holder,
/// which is then followed or attached to in its stead **[port: a holder the world no longer has
/// leaves the unit, which then stands nowhere]**.
fn stand_in(world: &game::world::World<'_>, mark: Mark) -> Mark {
    let Mark::Unit(id) = mark else { return mark };
    let ferry = world.unit(id).map(|u| u.ferry);
    let found = ferry.and_then(|f| holder(f, &|h| world.unit(h).is_some()));
    assert!(found != Some(id), "a unit is not its own holder");
    assert!(found.is_none() || ferry.is_some(), "a holder of a unit");
    found.map_or(mark, Mark::Unit)
}

/// The holder a unit with `ferry` stands for, when `exists` says the world has it.
fn holder(ferry: game::transport::Ferry, exists: &dyn Fn(u32) -> bool) -> Option<u32> {
    let game::transport::Ferry::Carried { transport } = ferry else { return None };
    let found = Some(transport).filter(|h| *h != 0 && exists(*h));
    assert!(found.is_none_or(|h| h == transport), "the unit's own holder");
    assert!(found != Some(0), "no unit is 0");
    found
}

/// The ground's height at `(x, y)`, 0 off the map.
fn ground(world: &game::world::World<'_>, x: f32, y: f32) -> f32 {
    assert!(x.is_finite() && y.is_finite(), "a point on numbers");
    let height = world.map().height_at(x, y).unwrap_or(0.0);
    assert!(height.is_finite(), "a height");
    assert!(height.abs() < 1.0e4, "a height a map can hold");
    assert!(world.map().height_at(x, y).is_some() || height == 0.0, "0 off the map");
    height
}

#[cfg(test)]
mod tests {
    use super::{Mark, holder, raise, turns};
    use game::transport::Ferry;

    /// A unit held by another stands for its holder (`BuildZoomKey_0051ddd7`, `+0x1d8`); one
    /// boarding, free, or held by a unit the world lacks stands for itself.
    #[test]
    fn a_held_unit_stands_for_its_holder() {
        let exists = |id: u32| id == 40;
        assert_eq!(holder(Ferry::Carried { transport: 40 }, &exists), Some(40));
        assert_eq!(holder(Ferry::Carried { transport: 41 }, &exists), None, "gone");
        assert_eq!(holder(Ferry::Boarding { transport: 40 }, &exists), None, "not yet aboard");
        assert_eq!(holder(Ferry::None, &exists), None);
    }

    /// Between two areas the camera turns only for an effect with a zoom; with a unit at
    /// either end it turns without one, and with nothing to look at it never does.
    #[test]
    fn two_areas_turn_the_camera_only_with_a_zoom() {
        let (point, unit) = (Some(Mark::Point((4.5, 6.5))), Some(Mark::Unit(7)));
        assert!(!turns((point, point), None));
        assert!(turns((point, point), Some(0.0)));
        for ends in [(point, unit), (unit, point), (unit, unit), (None, point)] {
            assert!(turns(ends, None), "{ends:?}");
        }
        assert!(!turns((unit, None), Some(0.5)));
    }

    /// The point stood on rises with the offset in mode 3 only: 4.2 at the farthest.
    #[test]
    fn only_mode_3_raises_the_point() {
        assert_eq!(raise(false, -20.5), 0.0);
        assert!((raise(true, view::cinematic::OFFSET_FAR) - 4.2).abs() < 1.0e-5);
        assert_eq!(raise(true, 0.0), 0.0);
    }
}

//! The projectiles as the view shows them: those in flight, those lying where they fell, and the
//! effect and the sound one makes as it lands.
//!
//! The original's projectiles are complex units (`notes/combat.md` 2.5.5), drawn as any unit is:
//! their class's model under their own transformation (`u+0x130`), which the simulation turns
//! with the arc (`EEPMProjectile::UpdateMovement` 00550695) or toward a missile's target. One
//! that met the ground or the water lies there in Generic Death until it has rotted: whole
//! through Dying and ResourcesRotting, then, in UnitRotting, fading with what is left of its rot
//! timer (`ComputeObjectDrawOpacity_005044d7`), and under water sinking by its own movement
//! (`game::remains`). Its death and rot animations (4 and 5) are one frame of its one model in
//! the user's data. Having no hit points left it casts no shadow, as a body casts none.
//!
//! Landing (`EEUCProjectile::EnterAction` 00607b11, the missile's 00605e9b, on Dying): its
//! class's effect 0 is made at it, at the ground's height when it is below its tile's lowest
//! corner; or, below height 0 over a tile that reaches under water and with no unit struck, its
//! effect 5 at height 0. Its class's death sound (`dbobjects` `sound_5`) plays either way,
//! placed where it is.

use game::world::World;
use std::collections::BTreeMap;

/// A transformation's top three rows, the translation fourth in each.
type Rows = [f32; 12];

/// A projectile where the view draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Its own unit id.
    pub id: u32,
    /// Its class.
    pub class: u16,
    /// The shooter's class, whose effect 12 rides it (`crate::effects`).
    pub shooter: u16,
    pub owner: u8,
    /// Its transformation, unscaled.
    pub rows: Rows,
    /// Whether it is a missile (`EEUCMissile`).
    pub missile: bool,
}

impl Flight {
    /// Where it is.
    pub fn at(&self) -> [f32; 3] {
        let at = position(&self.rows);
        assert!(self.id != 0, "a unit's id");
        at
    }
}

/// The place in `rows`.
fn position(rows: &Rows) -> [f32; 3] {
    let at = [rows[3], rows[7], rows[11]];
    assert!(at.iter().all(|v| v.is_finite()), "a place");
    at
}

/// Whether `player` sees `(x, y)` now, as a unit standing there is seen
/// (`IsUnitVisibleToPlayer_00631b64`): by the projectile's own tile, whoever fired it.
fn seen(world: &World<'_>, player: u8, (x, y): (f32, f32)) -> bool {
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
    !world.sight_on(player)
        || world.sees_all(player)
        || crate::effects::in_sight(world.map(), player, (x, y))
}

/// The transformation shot `shot` flies under; `None` for one that has none to fly.
fn rows_of(shot: &game::shots::Shot) -> Option<Rows> {
    let rows = shot.missile.map(|m| m.rows).or_else(|| shot.ballistic.map(|b| b.rows))?;
    assert!(shot.missile.is_none() || shot.ballistic.is_none(), "one kind of flight");
    // Turned and not scaled: the way it points is as long as one.
    let forward = rows[1] * rows[1] + rows[5] * rows[5] + rows[9] * rows[9];
    assert!((forward - 1.0).abs() < 1.0e-2, "a rotation: {forward}");
    assert!(rows.iter().all(|v| v.is_finite()), "a transformation");
    Some(rows)
}

/// The projectiles in flight that `player` sees.
pub fn flights(world: &World<'_>, player: u8) -> Vec<Flight> {
    let mut found = Vec::new();
    for shot in world.shots() {
        let Some(rows) = rows_of(shot) else { continue };
        if !seen(world, player, (rows[3], rows[7])) {
            continue;
        }
        found.push(Flight {
            id: shot.id,
            class: shot.projectile,
            shooter: shot.source.class,
            owner: shot.source.owner,
            rows,
            missile: shot.missile.is_some(),
        });
    }
    assert!(found.len() <= world.shots().len(), "a flight per shot at most");
    assert!(found.iter().all(|f| f.missile || f.rows[11].is_finite()), "somewhere");
    found
}

/// How opaque `remains` is drawn (`ComputeObjectDrawOpacity_005044d7`): whole until UnitRotting,
/// then what is left of its rot timer over its class's rot time. A projectile a load left
/// hanging in the air (`game::remains::HANGING`, Idle) is whole for good: only action 6002 fades.
fn opacity(world: &World<'_>, remains: &game::remains::Remains) -> f32 {
    assert!(remains.lasts(), "a death action, or hanging");
    if remains.action != game::death::UNIT_ROTTING {
        return 1.0;
    }
    let whole = world.class(remains.class).map_or(0, |c| c.rot_milliseconds);
    let opacity = view::model::rotting_opacity(remains.rot, whole);
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    opacity
}

/// The world matrix of a projectile under `rows`, its model scaled by its class's scale (1 when
/// it has none).
pub fn matrix(rows: &Rows, scale: f32) -> render::math::Matrix {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let mut scaled = [0.0; 16];
    for row in 0..3 {
        for column in 0..3 {
            scaled[row * 4 + column] = rows[row * 4 + column] * s;
        }
    }
    scaled[15] = 1.0;
    let [x, y, z] = position(rows);
    let scaled = render::math::Matrix(scaled);
    let world = render::math::Matrix::translation(x, y, z).then_after(&scaled);
    assert!(s.is_finite(), "a model has a size");
    assert!(world.0.iter().all(|v| v.is_finite()), "a placed projectile");
    assert_eq!(world.0[15], 1.0, "its last row kept");
    world
}

/// Adds to `into` the projectiles `player` sees, in flight and lying where they fell, each its
/// class's model under its own transformation; returns how many.
pub fn place(
    units: &crate::scene::Units,
    world: &World<'_>,
    player: u8,
    into: &mut Vec<crate::scene::Placed>,
) -> u32 {
    let before = into.len();
    let map = world.map();
    let mut add = |(class, owner, rows): (u16, u8, &Rows), shadow, opacity| {
        let Some((model, scale)) = units.by_class.get(&class).copied() else { return };
        let [x, y, z] = position(rows);
        into.push(crate::scene::Placed {
            model,
            x,
            y,
            scale,
            owner,
            rotation: [
                rows[0], rows[1], rows[2], rows[4], rows[5], rows[6], rows[8], rows[9], rows[10],
            ],
            frame: 0,
            lift: z - map.height_at(x, y).unwrap_or(0.0),
            faces_camera: false,
            modelless: false,
            shadow,
            opacity,
            gauge: None,
            sway: None,
            height: 1.0,
            tween: None,
            unit: 0,
            tint: None,
            parts: 0,
            dim: false,
            building: false,
        });
    };
    for flight in flights(world, player) {
        let shadow = units.shadow_classes.get(flight.class).and_then(|c| {
            let picture = u32::try_from(c.picture?).ok()?;
            Some(crate::shadows::Cast { size: c.size, plain: false, picture })
        });
        add((flight.class, flight.owner, &flight.rows), shadow, 1.0);
    }
    for remains in world.remains() {
        // A missile's remains keep no transformation; its class rots in no time, so it is gone in
        // the two ticks of its dying **[port]**.
        let lies = remains.rows != [0.0; 12];
        let opacity = opacity(world, remains);
        if lies && opacity > 0.0 && seen(world, player, (remains.rows[3], remains.rows[7])) {
            add((remains.class, remains.owner, &remains.rows), None, opacity);
        }
    }
    let added = into.len() - before;
    assert!(added <= world.shots().len() + world.remains().len(), "a model each at most");
    assert!(into[before..].iter().all(|p| p.lift.is_finite()), "placed");
    u32::try_from(added).expect("a bounded sky")
}

/// A projectile that has landed since the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landed {
    pub class: u16,
    pub owner: u8,
    /// Where it struck.
    pub at: [f32; 3],
    /// Whether it fell in water, striking no unit: its class's effect 5 in place of effect 0.
    pub splashed: bool,
}

/// The projectiles in flight at the last frame, by id: class, owner, and where the next tick
/// would take each.
#[derive(Debug, Default)]
pub struct Watch {
    flying: BTreeMap<u32, (u16, u8, [f32; 3])>,
    tick: Option<u32>,
}

impl Watch {
    /// The projectiles that have landed since the last call. The first call, and the first after
    /// the world has gone back (a restart, a loaded game), only learns what flies.
    pub fn landed(&mut self, world: &World<'_>) -> Vec<Landed> {
        let now = world.tick();
        if self.tick == Some(now) {
            return Vec::new();
        }
        let follows = self.tick.is_some_and(|last| last < now);
        let mut found = Vec::new();
        let before = std::mem::take(&mut self.flying);
        for shot in world.shots() {
            let Some(rows) = rows_of(shot) else { continue };
            let previous = shot.missile.map(|m| m.previous);
            let previous = previous.or_else(|| shot.ballistic.map(|b| b.previous));
            let (at, previous) = (position(&rows), previous.unwrap_or_default());
            let next = core::array::from_fn(|axis| 2.0 * at[axis] - previous[axis]);
            self.flying.insert(shot.id, (shot.projectile, shot.source.owner, next));
        }
        for (id, (class, owner, next)) in before {
            if follows && !self.flying.contains_key(&id) {
                found.push(landed(world, (id, class, owner), next));
            }
        }
        self.tick = Some(now);
        assert!(self.flying.len() <= world.shots().len(), "an id a shot");
        assert!(follows || found.is_empty(), "nothing lands in a world just met");
        assert!(
            found.iter().all(|l| usize::from(l.owner) < game::world::PLAYER_COUNT_MAX),
            "owners"
        );
        found
    }
}

/// How projectile `id` landed, `next` being where its flight would have taken it: what is left
/// of it says where it fell; one that left nothing struck a unit there.
fn landed(world: &World<'_>, (id, class, owner): (u32, u16, u8), next: [f32; 3]) -> Landed {
    let map = world.map();
    let remains = world.remains().iter().find(|r| r.id == id);
    let lies = remains.filter(|r| r.rows != [0.0; 12]).map(|r| position(&r.rows));
    let mut at = lies.unwrap_or(next);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let tile = (at[0].max(0.0) as u32, at[1].max(0.0) as u32);
    let lowest =
        if tile.0 < map.side() && tile.1 < map.side() { map.lowest(tile.0, tile.1) } else { at[2] };
    let splashed = remains.is_some() && at[2] < 0.0 && lowest < 0.0;
    if splashed {
        at[2] = 0.0;
    } else if at[2] < lowest {
        at[2] = map.height_at(at[0], at[1]).unwrap_or(lowest);
    }
    assert!(at.iter().all(|v| v.is_finite()), "a place");
    assert!(lies.is_none() || remains.is_some(), "what lies there says where");
    assert!(!splashed || at[2] == 0.0, "on the water");
    Landed { class, owner, at, splashed }
}

#[cfg(test)]
mod tests {
    use super::{Landed, Watch};
    use game::command::{Action, Command};

    /// The long bowman, whose arrow (98) rots in 10 seconds, and a fast enough target.
    const BOWMAN: u16 = 17;
    const ARROW: u16 = 98;
    const RUNNER: u16 = 11;
    const SIZE: (u32, u32) = (640, 480);

    /// Remains are whole in every action they have but UnitRotting, one a load left hanging in
    /// the air too (a saved game of the original's has one, which stopped the drawing); rotting,
    /// they have what is left of their class's rot time. Skipped without the user's files.
    #[test]
    fn only_rotting_remains_fade() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbobjects.dat").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = crate::gallery::flat_map(20).unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let world = simulation.world().unwrap();
        let whole = world.class(ARROW).unwrap().rot_milliseconds;
        let rot = whole / 2;
        let shown = |action| {
            let lying = game::remains::Remains::default();
            let remains = game::remains::Remains { class: ARROW, action, rot, ..lying };
            super::opacity(&world, &remains)
        };
        assert_eq!(shown(game::remains::HANGING), 1.0, "hanging");
        assert_eq!(shown(game::death::DYING), 1.0, "dying");
        assert!((shown(game::death::UNIT_ROTTING) - 0.5).abs() < 0.01, "half rotted");
    }

    /// Bowmen firing at horsemen who ride across leave arrows in the ground: drawn in flight
    /// under their own transformations, then where they fell, nose down and without a shadow,
    /// whole and then fading until they have rotted; and each that lands is told once, to the
    /// effects and the sounds. Writes `game/compare/fallen/*.bmp` for eyes. Skipped without the
    /// user's files.
    #[test]
    fn arrows_that_miss_lie_until_they_rot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbobjects.dat").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = crate::gallery::flat_map(58).unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let mut world = simulation.world().unwrap();
        world.set_conquest(false);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let units =
            crate::scene::Units::from_path_with(&root, &path, &[BOWMAN, ARROW, RUNNER]).unwrap();
        let mut sequence = 0;
        for n in 0..8u16 {
            let n = f32::from(n);
            let bow = world.spawn(1, BOWMAN, 56.5 + n, 60.5, None).unwrap();
            let runner = world.spawn(2, RUNNER, 50.5 + n, 65.5, None).unwrap();
            let orders = [
                (2, Action::Move { unit: runner, goal: (76, 65) }),
                (1, Action::Attack { unit: bow, target: runner }),
            ];
            for (player, action) in orders {
                let command = Command { tick: world.tick(), player, sequence, action };
                world.submit(command).unwrap();
                sequence += 1;
            }
        }
        let (mut watch, mut told) = (Watch::default(), Vec::<Landed>::new());
        let (mut flew, mut lay, mut faded) = (0, 0u32, false);
        let mut pictures = [("flight", false), ("lying", false), ("fading", false)];
        for _ in 0..600 {
            let last: Vec<u32> = world.shots().iter().map(|s| s.id).collect();
            world.step();
            let gone = last.iter().filter(|id| !world.shots().iter().any(|s| s.id == **id)).count();
            let landed = watch.landed(&world);
            assert!(landed.len() == gone || told.is_empty(), "each landing told once");
            assert!(watch.landed(&world).is_empty(), "nothing lands between ticks");
            told.extend(landed);
            let mut placed = Vec::new();
            super::place(&units, &world, 1, &mut placed);
            let flying = super::flights(&world, 1).len();
            for arrow in &placed[..flying] {
                assert!(arrow.opacity == 1.0 && arrow.lift > -0.1, "in the air");
            }
            for arrow in &placed[flying..] {
                assert!(arrow.shadow.is_none(), "no shadow lying");
                assert!(arrow.lift.abs() < 0.6, "on the ground: {}", arrow.lift);
                assert!(arrow.rotation[7] < 0.0, "nose down: {}", arrow.rotation[7]);
            }
            let low = placed[flying..].iter().map(|p| p.opacity).fold(1.0f32, f32::min);
            let shown = [flying > 3, placed.len() > flying + 3, low < 0.5];
            flew += flying;
            lay = lay.max(u32::try_from(placed.len() - flying).unwrap());
            faded |= low < 0.1;
            for ((name, done), now) in pictures.iter_mut().zip(shown) {
                if now && !*done {
                    *done = true;
                    let file = root.join("game/compare/fallen").join(format!("{name}.bmp"));
                    picture(&root, &path, (&units, &world), &file);
                }
            }
        }
        assert!(flew > 0 && lay > 3 && faded, "{flew} in flight, {lay} lying, faded {faded}");
        assert!(told.iter().all(|l| l.class == ARROW && !l.splashed), "arrows on land");
    }

    /// Draws the units and projectiles of `world` in perspective, close, to `file`.
    fn picture(
        root: &std::path::Path,
        path: &str,
        (units, world): (&crate::scene::Units, &game::world::World<'_>),
        file: &std::path::Path,
    ) {
        let mut placed = Vec::new();
        let memory = crate::scene::Remembered::default();
        crate::scene::live(units, world, (1, &memory, 0), &mut placed);
        super::place(units, world, 1, &mut placed);
        let mut scene = crate::scene::World::load(root, path).unwrap();
        let colours = scene.colours.clone();
        let map = scene.map().unwrap();
        let models = crate::scene::models_of(units);
        let levels = crate::scene::image_level_textures(units);
        let images = crate::scene::textures_of(units, &levels);
        let shown = crate::scene::Models {
            placed: &placed,
            ..crate::scene::Models::of(&models, &images, Some(units))
        };
        let camera = view::scene::Camera::perspective((62.0, 63.0), 0.0, 1.0);
        let mut frame = crate::scene::Frame::new(SIZE.0, SIZE.1);
        let mut pixels = vec![0u32; (SIZE.0 * SIZE.1) as usize];
        frame.draw(&map, (&colours, &[]), (&[], Some(&shown)), &camera, SIZE, &mut pixels);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        crate::hud::tests::save_bmp(file, SIZE, &pixels);
    }
}

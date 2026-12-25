//! The model table from the user's models (`game/data`, git-ignored), if present, as the edge
//! builds it (`tools/xtask/src/model_table.rs`): every present class's graphic describes
//! (hierarchies that fit, mounts within bounds), the armed classes that throw projectiles have
//! aim points, and an arrow's physical model placed on a target's aim point meets the target's
//! model while one placed well away does not, with or without its step. A naval priest and a
//! fishing boat deleted on the water sink until their own model's box is under it
//! (`game::sinking`), and only then is their death over.

mod common;

use game::classes::{CLASS_COUNT_MAX, Class};
use game::models::{ANIMATIONS, Graphic, Mount, NONE, Table};
use game::physical::{Body, Line, intersects};
use std::collections::BTreeMap;
use std::{fs, path::PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

/// The classes and the table, leaked for the test; `None` without the user's files.
fn load() -> Option<(Vec<Class>, &'static Table<'static>)> {
    let data = root().join("data");
    let objects = fs::read(data.join("db/dbobjects.dat")).ok()?;
    let graphics = fs::read(data.join("db/dbgraphics.dat")).ok()?;
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    game::classes::load(&objects, &mut classes).ok()?;
    let count = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).ok()?.count();
    classes.truncate(count as usize);
    let base = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let path = text.split('\0').next().unwrap_or("").to_owned();
        path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
    };
    let mut names: Vec<(String, Vec<String>)> = Vec::new();
    db::variable::frame("dbgraphics.dat", &graphics, &mut |piece| match piece.kind {
        "graphic_model" => names.push((base(piece.record.bytes), Vec::new())),
        "graphic_animation_model" => names.last_mut().unwrap().1.push(base(piece.record.bytes)),
        _ => {}
    })
    .ok()?;
    let mut files: BTreeMap<String, u16> = BTreeMap::new();
    let mut models = Vec::new();
    let mut open = |name: &str| -> u16 {
        if name.is_empty() {
            return NONE;
        }
        *files.entry(name.to_owned()).or_insert_with(|| {
            let Ok(bytes) = fs::read(data.join(format!("models/{name}.cem"))) else { return NONE };
            let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
            models.push(model::Model::parse(bytes).unwrap().0);
            u16::try_from(models.len() - 1).unwrap()
        })
    };
    let mut plans = Vec::new();
    for class in classes.iter().filter(|c| c.present) {
        let Some((name, animation_names)) =
            usize::try_from(class.graphic).ok().and_then(|g| names.get(g))
        else {
            continue;
        };
        let base = open(name);
        let mut animations = [base; ANIMATIONS];
        for (slot, name) in animations.iter_mut().zip(animation_names) {
            if !name.is_empty() {
                *slot = open(name);
            }
        }
        plans.push((class.graphic as usize, base, animations));
    }
    let models: &'static [model::Model<'static>] = Box::leak(models.into_boxed_slice());
    let mut described = vec![Graphic::default(); names.len()];
    let mut mounts = vec![Mount::default(); 1 << 14];
    let mut used = 0usize;
    for (graphic, base, animations) in plans {
        let first = u32::try_from(used).unwrap();
        let (graphic_description, written) =
            game::models::describe(models, base, animations, first, &mut mounts[used..]).unwrap();
        described[graphic] = graphic_description;
        used += written;
    }
    mounts.truncate(used);
    let table = Table::new(
        models,
        Box::leak(described.into_boxed_slice()),
        Box::leak(mounts.into_boxed_slice()),
    );
    Some((classes, Box::leak(Box::new(table))))
}

/// A unit's level transformation at `(x, y, z)` facing `yaw`.
fn placed(yaw: f32, at: [f32; 3]) -> [f32; 12] {
    game::models::oriented(yaw, 0.0, 0.0, at)
}

#[test]
fn the_models_describe_and_projectiles_strike_them() {
    let Some((classes, table)) = load() else { return };
    let throwers: Vec<&Class> = classes
        .iter()
        .filter(|c| c.present && c.range > 1.0)
        .filter(|c| {
            usize::try_from(c.projectile)
                .ok()
                .and_then(|p| classes.get(p))
                .is_some_and(|p| p.unit_class == 9)
        })
        .collect();
    assert!(throwers.len() > 10, "archers and the like");
    let aimed =
        throwers.iter().filter(|c| table.graphic(c.graphic).is_some_and(|g| g.attack.is_some()));
    assert!(aimed.count() * 2 > throwers.len(), "most throwers have an attack point");
    let mounted = classes
        .iter()
        .filter(|c| c.present)
        .filter(|c| {
            (0..u8::try_from(ANIMATIONS).unwrap()).any(|a| table.mount_count(c.graphic, a) > 0)
        })
        .count();
    assert!(mounted > 0, "some graphics mount weapons");
    // An arrow from the first thrower, against a target unit that has an attack point.
    let arrow = &classes[usize::try_from(throwers[0].projectile).unwrap()];
    let target = throwers
        .iter()
        .find(|c| table.graphic(c.graphic).is_some_and(|g| g.attack.is_some() && g.base != NONE))
        .unwrap();
    let at = [20.0, 20.0, 1.0];
    let target_rows = placed(0.3, at);
    let attack = table.graphic(target.graphic).unwrap().attack.unwrap();
    let scaled = attack.map(|v| v * target.model_scale);
    let aim = [
        at[0] + scaled[0] * 0.3f32.cos() - scaled[1] * 0.3f32.sin(),
        at[1] + scaled[0] * 0.3f32.sin() + scaled[1] * 0.3f32.cos(),
        at[2] + scaled[2],
    ];
    let model = table.model(target.graphic, 0).unwrap();
    let scale = [target.model_scale; 3];
    let detail = if target.model_scale >= 1.5 { 2 } else { 1 };
    for (yaw, pitch) in [(0.0, 0.0), (1.2, -0.4), (-2.0, 0.3)] {
        let body = table
            .body(
                arrow.graphic,
                (0, 0),
                game::models::oriented(yaw, pitch, 0.0, aim),
                arrow.model_scale,
            )
            .expect("an arrow has a model");
        let struck = intersects(&body, (&model, &target_rows, 0), None, detail, scale);
        assert!(struck, "an arrow on the aim point strikes, yaw {yaw}");
        let away = Body { transform: placed(yaw, [40.0, 40.0, 1.0]), ..body };
        assert!(!intersects(&away, (&model, &target_rows, 0), None, detail, scale), "far away");
        // A step through the target from far behind is caught by the line.
        let behind = [aim[0] - 6.0, aim[1], aim[2]];
        let line = Line { start: behind, direction: [12.0, 0.0, 0.0] };
        let passing = Body { transform: placed(yaw, behind), ..body };
        let crossed = intersects(&passing, (&model, &target_rows, 0), Some(&line), detail, scale);
        assert!(crossed, "the step crosses the target");
    }
}

/// Runs `play` on a world of a flat map at sea level, with `table`'s models and `turrets`.
fn on_a_flat_map<R>(
    classes: &[Class],
    (table, turrets): (&'static Table<'static>, &game::turrets::Table),
    play: impl FnOnce(&mut game::world::World<'_>) -> R,
) -> R {
    use rts_engine::map::{Map, Storage, Tile, counts};
    const SIDE: u32 = 48;
    let db = root().join("data/db");
    let read = |name: &str| fs::read(db.join(name)).unwrap();
    let tables = game::combat::Tables::load(
        &read("dbweapontohit.dat"),
        &read("dbfamily.dat"),
        &read("dbworld.dat"),
    )
    .unwrap();
    let (tile_count, vertices, visibility) = counts(SIDE, 3);
    let grid = (SIDE * SIDE) as usize;
    let mut tiles = vec![Tile::default(); tile_count as usize];
    let mut heights = vec![0.0; vertices as usize];
    let mut counters = vec![0; visibility as usize];
    let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(SIDE / 2, SIDE / 2, 3, 0, storage).unwrap();
    let (mut stamp, mut cost, mut parent) = (vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut state, mut heap) = (vec![0; grid], vec![(0, 0, 0); 1 << 12]);
    let mut parked = vec![rts_engine::path::Parked::default(); 1 << 16];
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let techs = [game::techs::Tech::default()];
    let catalog = game::effects::Catalog::empty();
    let rules = game::world::Rules { classes, combat: &tables, techs: &techs, catalog };
    let count = 64usize;
    let mut units = vec![game::units::Unit::default(); count];
    let mut hot = vec![game::lookup::Hot::default(); count];
    let mut cells = vec![0; game::lookup::CHAIN_COUNT];
    let mut contacts = vec![game::contacts::Node::default(); game::contacts::nodes(count)];
    let mut sub_sectors =
        vec![game::subsectors::SubSector::default(); game::subsectors::SUB_SECTORS_MAX];
    let mut route_nodes = vec![game::routes::Node::default(); game::routes::POOL_NODES];
    let mut tables: Box<game::world_tables::Tables> = Box::default();
    let mut path_tables: Box<game::world_tables::PathTables> = Box::default();
    let mut group_tables: Box<game::world_tables::GroupTables> = Box::default();
    let mut tasks = vec![game::world_tables::Task::default(); game::world_tables::TASKS_MAX];
    let mut marks = vec![game::units::OlderMark::default(); game::units::OLDER_MARKS_MAX];
    let mut tried = vec![0; game::units::TRIED_WORDS];
    let storage = game::units::Storage {
        units: &mut units,
        more: None,
        hot: &mut hot,
        cells: &mut cells,
        contacts: &mut contacts,
        sub_sectors: &mut sub_sectors,
        route_nodes: &mut route_nodes,
        tables: &mut tables,
        path_tables: &mut path_tables,
        group_tables: &mut group_tables,
        tasks: &mut tasks,
        marks: &mut marks,
        tried: &mut tried,
    };
    let mut stats = vec![Class::default(); game::world::PLAYER_COUNT_MAX * classes.len()];
    let mut world = game::world::World::new(7, 3, map, rules, storage, &mut stats, path);
    world.set_models(table);
    world.set_turrets(turrets);
    play(&mut world)
}

/// Plays a unit of class `class` deleted on a flat map at sea level, with `table`'s models, and
/// returns how many ticks it stayed Dying and where its body was when it left that action.
fn sink(classes: &[Class], table: &'static Table<'static>, class: u16) -> (u32, game::units::Unit) {
    let turrets = common::turrets(&root(), classes).expect("the models");
    on_a_flat_map(classes, (table, &turrets), |world| {
        let ship = world.spawn(1, class, 20.5, 20.5, None).unwrap();
        let action = game::command::Action::Delete { unit: ship };
        world.submit(game::command::Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for dying in 0..4000 {
            world.step();
            let body = *world.unit(ship).unwrap();
            if body.action != game::death::DYING {
                return (dying, body);
            }
        }
        panic!("class {class}: still Dying after 4000 ticks");
    })
}

/// An arrow that meets two units of one region cell in the same step strikes the one that
/// entered the cell first: `FindReplacementTargetNearOldTarget_0061f6a4` goes back to its loop's
/// head (0061fbec) and leaves it (0061f93b) once it holds a unit. Two clubmen stand abreast
/// right before a Simple Bowman shooting at a third, made in either order.
#[test]
fn a_shot_into_a_crowd_strikes_the_first_unit_of_the_cell() {
    const BOWMAN: u16 = 10;
    const CLUBMAN: u16 = 20;
    let Some((classes, table)) = load() else { return };
    let turrets = common::turrets(&root(), &classes).expect("the models");
    for rows in [[20.4, 20.6], [20.6, 20.4]] {
        on_a_flat_map(&classes, (table, &turrets), |world| {
            world.set_war(1, 2, true);
            let bowman = world.spawn(1, BOWMAN, 17.8, 20.5, None).unwrap();
            let pair = rows.map(|y| world.spawn(2, CLUBMAN, 18.5, y, None).unwrap());
            let target = world.spawn(2, CLUBMAN, 21.5, 20.5, None).unwrap();
            let health = |world: &game::world::World<'_>| {
                [pair[0], pair[1], target].map(|id| world.unit(id).unwrap().hit_points)
            };
            let full = health(world);
            let action = game::command::Action::Attack { unit: bowman, target };
            let command = game::command::Command { tick: 0, player: 1, sequence: 0, action };
            world.submit(command).unwrap();
            for _ in 0..200 {
                world.step();
                if health(world) != full {
                    break;
                }
            }
            let left = health(world);
            assert!(left[0] < full[0], "the first of the cell is struck: {left:?} of {full:?}");
            assert_eq!(left[1..], full[1..], "and it alone");
        });
    }
}

/// A projectile leaves the barrel of a turned turret
/// (`LaunchProjectileUnitFromTurret_00623a53`): for every land or sea class with one turret that
/// shoots a projectile from a mount in it, turning the turret a quarter turn about its pivot
/// moves the muzzle, as far from the pivot on the ground and no higher or lower.
#[test]
fn a_projectile_leaves_the_turned_barrel() {
    let Some((classes, table)) = load() else { return };
    let turrets = common::turrets(&root(), &classes).expect("the models");
    let shooting: Vec<u16> = (0u16..)
        .zip(&classes)
        .filter(|(_, c)| c.present && c.projectile > 0 && turrets.of(c.graphic).len() == 1)
        .map(|(i, _)| i)
        .collect();
    let mut moved = Vec::new();
    for class in &shooting {
        on_a_flat_map(&classes, (table, &turrets), |world| {
            let id = world.spawn(1, *class, 20.5, 20.5, None).unwrap();
            let muzzle = |angle: f32| {
                let mut unit = *world.unit(id).unwrap();
                unit.turret_angles[0] = angle;
                world.fired_muzzle(&unit).unwrap()
            };
            let quarter = std::f32::consts::FRAC_PI_2;
            let at = [0.0, quarter, 2.0 * quarter, 3.0 * quarter].map(muzzle);
            let far = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
            if far(at[0], at[1]) > 0.01 {
                // Opposite turnings are as far apart both ways round the pivot.
                let across = (far(at[0], at[2]), far(at[1], at[3]));
                assert!((across.0 - across.1).abs() < 0.01, "object {class}: {at:?}");
                assert!(at.iter().all(|p| (p[2] - at[0][2]).abs() < 0.01), "level: {at:?}");
                moved.push(*class);
            }
        });
    }
    eprintln!("{} of {} classes shoot from a turret: {moved:?}", moved.len(), shooting.len());
    assert!(!moved.is_empty(), "some class shoots a projectile from its turret");
}

/// The place a projectile keeps as the one before its first move (`+0x118`), as NeoEE's own run
/// has it (the lab's battle 6): a bowman's arrow is made on its muzzle's tile, at the centre on
/// the ground (00607dae through `CreateUnitAtTile`), and what a turret shoots, a shell or a
/// missile, at the muzzle itself (00606093 and 00607dae through 00623a53's `CreateUnit`), so its
/// first search finds nothing between the tile's centre and the barrel. A mount outside its
/// class's turret, which turning the turret does not move, launches as the bowman does.
#[test]
fn a_turrets_shot_is_made_at_its_muzzle() {
    const BOWMAN: u16 = 10;
    const CLUBMAN: u16 = 20;
    let Some((classes, table)) = load() else { return };
    let turrets = common::turrets(&root(), &classes).expect("the models");
    let land = |c: &Class| c.passes[0] && c.maximum_velocity > 0.0 && c.range >= 4.0;
    let from_turrets = (0u16..)
        .zip(&classes)
        .filter(|(_, c)| c.present && c.projectile > 0 && land(c))
        .filter(|(_, c)| turrets.of(c.graphic).len() == 1 && c.combat_type.is_some())
        .map(|(class, _)| class);
    let mut seen = [0u32; 2];
    for class in from_turrets.chain([BOWMAN]) {
        on_a_flat_map(&classes, (table, &turrets), |world| {
            world.set_war(1, 2, true);
            let shooter = world.spawn(1, class, 20.3, 20.3, None).unwrap();
            let target = world.spawn(2, CLUBMAN, 23.5, 20.5, None).unwrap();
            let action = game::command::Action::Attack { unit: shooter, target };
            let command = game::command::Command { tick: 0, player: 1, sequence: 0, action };
            world.submit(command).unwrap();
            let shot = (0..300).find_map(|_| {
                world.step();
                world.shots().first().copied()
            });
            let Some(shot) = shot else { return };
            let (at, previous) = match (shot.missile, shot.ballistic) {
                (Some(missile), _) => (missile.position(), missile.previous),
                (None, Some(flight)) => (flight.launch, flight.previous),
                (None, None) => unreachable!("a flight"),
            };
            let muzzle = |turn: f32| {
                let mut unit = *world.unit(shooter).unwrap();
                unit.turret_angles[0] += turn;
                world.fired_muzzle(&unit).unwrap()
            };
            let turret = class != BOWMAN && muzzle(0.0) != muzzle(1.5);
            let tile = [at[0].floor() + 0.5, at[1].floor() + 0.5, 0.0];
            let made = if turret { at } else { tile };
            assert_eq!(previous, made, "object {class}, its muzzle {at:?}");
            seen[usize::from(turret)] += 1;
        });
    }
    eprintln!("{} classes shot from a turret", seen[1]);
    assert!(seen[0] > 0 && seen[1] > 0, "both ways of launching: {seen:?}");
}

/// Every modelled fishing boat (unit class 22) and naval priest (14; the user's data has none)
/// deleted on the water sinks: its death lasts until the box of its model's frame, through its
/// tipped and lowered transformation, lies below sea level (`EEUCNavalCitizen::EvaluateCondition`
/// 00606ef0, `EEUCNavalPriest::EvaluateCondition` 006071af), which takes it tipped well over and
/// some way down, and longer than a moment.
#[test]
fn a_sinking_ship_ends_under_the_water() {
    let Some((classes, table)) = load() else { return };
    let sinking: Vec<u16> = (0u16..)
        .zip(&classes)
        .filter(|(_, c)| c.present && [14, 22].contains(&c.unit_class))
        .filter(|(_, c)| table.graphic(c.graphic).is_some_and(|g| g.base != NONE))
        .map(|(i, _)| i)
        .collect();
    assert!(!sinking.is_empty(), "the fishing boats");
    for class in sinking {
        let unit_class = classes[usize::from(class)].unit_class;
        let (ticks, body) = sink(&classes, table, class);
        eprintln!("object {class} (unit class {unit_class}): {ticks} ticks, z {}", body.z);
        assert!(ticks > 10, "object {class}: it takes a while to go under");
        assert!(body.z < -0.1, "object {class}: its body went down: {}", body.z);
        assert!(body.attitude.pitch.abs() > 0.3, "object {class}: tipped over");
        assert!(!body.alive, "object {class}: dead");
    }
}

/// A carrier's deck is its weapon mounts (`notes/combat.md` 2.5.3, `game::behavior::carriers`):
/// the two carriers (objects 126, 127) are of air traffic kind 2 and have at least the three
/// mounts the launch reads (0 and 2) in their idle animation; the take-off reads past none.
#[test]
fn the_carriers_decks_have_their_mounts() {
    let Some((classes, table)) = load() else { return };
    for object in [126usize, 127] {
        let class = &classes[object];
        assert_eq!(class.air_traffic_kind, 2, "object {object}: a carrier's kind");
        let counts: Vec<u32> = (0..u8::try_from(ANIMATIONS).unwrap())
            .map(|a| table.mount_count(class.graphic, a))
            .collect();
        assert!(counts[0] >= 3, "object {object}: the deck's mounts {counts:?}");
        assert!(counts.iter().all(|&c| c == 0 || c >= 3), "object {object}: {counts:?}");
    }
}

/// A foundation still to begin shows its construction object's base model (`+0x26c`, set by
/// `EEComplexUnit::virtual_25` 005ed737 through `GEPhysicalModel::SetModel`, which writes only
/// the model), at the unit's own frame (`+0x178`, which `GEPhysicalModel::Intersects` 10032efd
/// reads): each construction object (`FUN_0062c5c3`: 306, 307, 310, 360 and, where the data
/// has it, 717) is drawn and struck at the frame asked while its base model has it, and at its
/// last past that. The 6x6 foundation's (360) has many frames, so the frame matters.
#[test]
fn a_foundation_keeps_its_own_frame() {
    let Some((classes, table)) = load() else { return };
    let rows = placed(0.0, [10.0, 10.0, 0.0]);
    let mut animated = 0;
    for object in [306usize, 307, 310, 360, 717] {
        let Some(class) = classes.get(object) else { continue };
        let graphic = class.graphic;
        let base = table.graphic(graphic).expect("a described graphic").base;
        assert_ne!(base, NONE, "object {object}: a base model");
        let frames = table.models[usize::from(base)].frames;
        eprintln!("object {object}: {frames} frames");
        for frame in [0, frames - 1, frames, frames + 7] {
            let body = table.base_body(graphic, frame, rows, 1.0).unwrap();
            assert_eq!(body.frame, frame.min(frames - 1), "object {object} at {frame}");
            assert_eq!(body.model.frames, frames, "object {object}: the base model");
        }
        animated += u32::from(frames > 1);
    }
    assert!(animated > 0, "some foundation's model has frames to show");
}

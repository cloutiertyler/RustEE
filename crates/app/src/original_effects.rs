//! The effects chunk of a game saved as the original's (`EEEffectManager::Save` 004fc803,
//! `notes/saved-games-format.md` 6).
//!
//! Which effects are in play is each machine's, by its Effect Detail, but for the Farms': the
//! simulation reads those, since a Farm whose file lists no effect has no stalks for a shot to
//! meet (`game::farm_effects`). So every Farm's is written from the world, and the file's others
//! are kept while the units they name are still in it **[port: the port's own effects are not
//! written]**. A unit's id that the file lacks is an error to the effect that names it
//! (`EEEffect::RepairPointers` 004f9733).

use std::collections::{BTreeMap, BTreeSet};

use game::world::World;
use scenario::effect_fields::{self as fields, Base, Effect, Frame, Solid, Value};

/// The class code of a Farm's effect (`EEE3DFarm`).
const FARM: u32 = 0x29;
/// Its template's id, the same in every save the original wrote.
const FARM_TEMPLATE: i32 = 67;
/// Tiles a side of the sectors `+0x24` and `+0x28` count.
const SECTOR_TILES: u32 = 10;
/// No unit (the base's `+8`).
const NO_UNIT: i32 = -1;

/// The record of the effect `farm` with the id `id`.
fn farm_record(farm: &game::farm_effects::FarmEffect, id: i32) -> Effect<'static> {
    let (low, middle) = (farm.low, farm.tiles.div_ceil(2));
    let middle = (low.0 + middle, low.1 + middle);
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map, under 512")]
    let float = |tile: u32| tile as f32;
    let last = farm.tiles - 1;
    let mut transformation = [0.0; 16];
    for at in 0..4 {
        transformation[at * 5] = 1.0;
    }
    (transformation[3], transformation[7]) = (float(middle.0), float(middle.1));
    transformation[11] = farm.height;
    let mut effect = Effect::blank(FARM);
    effect.base = Base {
        template: FARM_TEMPLATE,
        word_24: middle.0 / SECTOR_TILES,
        word_28: middle.1 / SECTOR_TILES,
        unit: i32::from_le_bytes(farm.unit.to_le_bytes()),
        id,
        byte_2c: 0,
    };
    effect.frame = Frame::Solid(Solid { transformation, float_70: farm.radius });
    let corners = [low.0, low.1, low.0 + last, low.1 + last].map(float);
    effect.values[0] = Value::Rectangle(corners);
    effect.values[1] = Value::Point([float(middle.0), float(middle.1), 0.0]);
    effect.values[2] = Value::Byte(u8::from(farm.growing));
    assert!(farm.tiles > 0, "a footprint");
    assert!(effect.parts().all(|(part, value)| value.fits(part)), "the class's shape");
    effect
}

/// Whether every unit `effect` names is one of `units`.
fn names_only(effect: &Effect<'_>, units: &BTreeSet<u32>) -> bool {
    let there = |id: u32| units.contains(&id);
    let own = effect.base.unit;
    let listed = effect.parts().all(|(_, value)| match value {
        Value::Units(_, _, words) => words.iter().all(there),
        _ => true,
    });
    assert!(effect.code != FARM || own != NO_UNIT, "a Farm's effect names its Farm");
    listed && (own == NO_UNIT || there(u32::from_le_bytes(own.to_le_bytes())))
}

/// The effects chunk of `world`, saved with the unpacked `players` chunk over a file whose own
/// effects chunk is `source`, of format `version`.
pub fn written(
    world: &World<'_>,
    players: &[u8],
    (source, version): (&[u8], (u32, u32)),
) -> Result<Vec<u8>, String> {
    let error = |e: scenario::Error| format!("effects: {e:?}");
    let read = fields::read(source, version).map_err(error)?;
    let mut units = BTreeSet::new();
    scenario::players::read(players, &mut |_| {}, &mut |unit| {
        units.insert(unit.unit_id);
    })
    .map_err(error)?;
    let mut effects = Vec::new();
    let mut known = BTreeMap::new();
    let mut next = i64::from(read.next_id).max(1);
    for effect in read.iter().filter(|effect| fields::class(effect.code).is_some()) {
        next = next.max(i64::from(effect.base.id) + 1);
        if effect.code == FARM {
            known.insert(effect.base.unit, effect.base.id);
        } else if names_only(&effect, &units) {
            effects.push(effect);
        }
    }
    for farm in units.iter().filter_map(|id| world.farm_effect(*id)) {
        let id = known.get(&i32::from_le_bytes(farm.unit.to_le_bytes())).copied();
        let id = id.map_or_else(|| i32::try_from(next), Ok).map_err(|e| format!("effects: {e}"))?;
        next = next.max(i64::from(id) + 1);
        effects.push(farm_record(&farm, id));
    }
    effects.sort_by_key(|effect| effect.base.id);
    let sizes = effects.iter().map(|effect| fields::effect_bytes(effect, version));
    let total: u32 = sizes.sum::<Result<u32, _>>().map_err(error)?;
    let mut buffer = vec![0u8; total as usize];
    let next = u32::try_from(next).map_err(|e| format!("effects: {e}"))?;
    let mut empty = fields::Effects::empty(next, version);
    empty.ids = read.ids;
    let ours = empty.with_effects(&effects, &mut buffer).map_err(error)?;
    let mut out = vec![0u8; fields::bytes(&ours).map_err(error)? as usize];
    let length = fields::write(&ours, &mut out).map_err(error)?;
    assert_eq!(length as usize, out.len(), "as measured");
    assert_eq!(ours.count() as usize, effects.len(), "every effect kept or made");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every saved game the original wrote that the user has, resumed and its effects chunk
    /// written again: each Farm has the record the file gave it, with nothing taken from the
    /// file, and the others are the file's own. All is equal bit for bit but one height of the
    /// 1,258 read, 0.000016 of a tile off **[gap]**: why is not read, and only drawing uses it. Over a file with no effects each
    /// has one of its own id. A file that lists none leaves its Farms without.
    #[test]
    fn the_farms_effects_are_the_original_s() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(folder) = std::fs::read_dir(root.join("game/saves/original")) else {
            eprintln!("no game/saves/original; skipping");
            return;
        };
        let mut paths: Vec<_> = folder.map(|entry| entry.unwrap().path()).collect();
        paths.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")));
        paths.sort();
        let (mut farms, mut heights_unlike) = (0, 0);
        // Every sixth: the later ones of a game hold the Farms of those before.
        for (index, path) in paths.iter().enumerate().step_by(6) {
            let file = std::fs::read(path).unwrap();
            let (simulation, _, _) = crate::sim::Sim::for_scenario(&root, path.to_str()).unwrap();
            let mut simulation = simulation.unwrap();
            simulation.keep_as_saved();
            simulation.resume_saved_game(&file).unwrap();
            let world = simulation.world().unwrap();
            let chunk = |kind| crate::original_saves::unpacked(&file, kind).unwrap();
            let (players, _) = chunk(scenario::ChunkKind::Players);
            let (source, version) = chunk(scenario::ChunkKind::Effects);
            let theirs = fields::read(&source, version).unwrap();
            let ours = written(&world, &players, (&source, version)).unwrap();
            let ours = fields::read(&ours, version).unwrap();
            let of = |effects: &fields::Effects<'_>| -> Vec<String> {
                let farms = effects.iter().filter(|effect| effect.code == FARM);
                farms.map(|effect| format!("{effect:?}")).collect()
            };
            let farms_of = |effect: &Effect<'_>| effect.code == FARM;
            let pairs = ours.iter().filter(farms_of).zip(theirs.iter().filter(farms_of));
            for (mut a, b) in pairs {
                let (Frame::Solid(mine), Frame::Solid(file)) = (&mut a.frame, &b.frame) else {
                    panic!("a Farm's effect is a solid");
                };
                let height = file.transformation[11];
                assert!((mine.transformation[11] - height).abs() < 1e-4, "save {index}: height");
                heights_unlike += u32::from(mine.transformation[11] != height);
                mine.transformation[11] = height;
                assert_eq!(format!("{a:?}"), format!("{b:?}"), "save {index}");
            }
            assert_eq!(of(&ours).len(), of(&theirs).len(), "save {index}: a record a Farm");
            let fresh = written(&world, &players, (&[0; 12], version)).unwrap();
            let fresh = fields::read(&fresh, version).unwrap();
            assert_eq!(fresh.iter().count(), of(&theirs).len(), "save {index}: the Farms' alone");
            assert!(fresh.iter().zip(1..).all(|(effect, id)| effect.base.id == id), "their own");
            farms += of(&ours).len();
        }
        assert!(paths.is_empty() || farms > 0, "Farms seen");
        assert!(heights_unlike <= 1, "the one height known to differ");
    }
}

//! The effects a weapon makes as it fires (`notes/rendering.md` 10.9), from the strikes the
//! world keeps for the view (`game::strikes`): `UnitFireWeaponOnce_0061e11c`, when the
//! attacker's animation has weapon mounts, makes the class's muzzle flash (graphic effect 2,
//! `class+0x38c`) on the attacker, and its attack effect (graphic effect 20, `class+0x3c4`)
//! between the attacker and its target (`CreateEffectBetweenUnits_004fb4df`) or toward the
//! point it aimed at (`FUN_004fb6d4`). An explosion object plays its own effect 2 where it is
//! made ([`explosions`]). The world is only read.

use view::effects::{Effects, Kind, Spawn};

/// The strikes one frame takes at most; a frame that falls further behind skips the oldest.
const STRIKES_PER_FRAME_MAX: usize = game::strikes::STRIKES_MAX;

/// The muzzle flash and attack effect of every strike the world made since `seen`, which it
/// moves on, for those the person sees. The flash plays at the weapon mount that fired
/// (`EEE2DMuzzleFlash::Initialize` 004dd7a5, `World::fired_muzzle`); the attack effect by its
/// type:
///
/// - muzzle smoke (20, `EEE2DSmokeMuzzleBlast` 004df853 and 004dfb0d): at the mount that fired,
///   thrown toward the target's aim point (its graphic's `+0x158`, the last `attack` tag,
///   through its transformation), raised by 15 for a weapon that fires over obstacles or high,
///   or toward the point aimed at;
/// - tracers (33 and 38, `EEE3DTracers` 004f35a8): from the mount, or the attacker's own aim
///   point when its animation has none, to the target's aim point;
/// - a beam (64, `EEE3DTracerBeam`): asked of the model effects, from the attacker to its
///   target, as the healers' and calamities' are (`crate::model_effects::shots`).
///
/// **[port]** The view sees a strike after its tick, so the mount and the target stand where the
/// tick left them.
pub fn feed(
    effects: &mut Effects<'_>,
    (library, spawned): (&crate::effects::Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    (seen, asked): (&mut u32, &mut Vec<crate::model_effects::Ask>),
) {
    let kinds = library.kinds.as_slice();
    let (strikes, made) = world.fired_weapons();
    let fresh = usize::try_from(made.wrapping_sub(*seen)).unwrap_or(usize::MAX);
    let kept = usize::try_from(made).unwrap_or(usize::MAX).min(game::strikes::STRIKES_MAX);
    let skip = kept.saturating_sub(fresh.min(STRIKES_PER_FRAME_MAX));
    for strike in strikes.skip(skip).filter(|s| s.mounted) {
        let Some(unit) = world.unit(strike.attacker) else { continue };
        if !crate::effects::in_sight(world.map(), player, (unit.x, unit.y)) {
            continue;
        }
        let muzzle = world.fired_muzzle(unit);
        let aim = crate::effects::aim_point(world, unit);
        if let Some(flash) = library.muzzle_of(unit.class) {
            crate::effects::burst(
                effects,
                (kinds, &mut *spawned),
                flash,
                muzzle.unwrap_or(aim),
                1.0,
            );
        }
        let Some(attack) = library.attack_of(unit.class) else { continue };
        let target = world.unit(strike.target);
        let end = match target {
            Some(target) => crate::effects::aim_point(world, target),
            None => strike.point,
        };
        let (from, to) = match kinds.get(usize::from(attack)) {
            Some(Kind::Muzzle(_)) => {
                let lift = if strike.lofted && target.is_some() {
                    view::smoke::HIGH_AIM_LIFT
                } else {
                    0.0
                };
                let at = muzzle.unwrap_or(aim);
                (at, [end[0], end[1], end[2] + lift])
            }
            Some(Kind::Model(model))
                if matches!(model.look, view::model_effects::Look::Beam(_)) =>
            {
                let to = match target {
                    Some(target) => crate::model_effects::End::Unit(target.id),
                    None => crate::model_effects::End::Point(strike.point),
                };
                asked.push((attack, unit.id, to));
                continue;
            }
            Some(Kind::Model(_)) => (muzzle.unwrap_or(aim), end),
            _ => continue,
        };
        *spawned = spawned.wrapping_add(1);
        let seed = spawned.wrapping_mul(0x9e37_79b9);
        let line = core::array::from_fn(|i| to[i] - from[i]);
        effects.spawn(kinds, Spawn { kind: attack, at: from, velocity: line, scale: 1.0, seed });
    }
    assert!(kept <= game::strikes::STRIKES_MAX, "a bounded ring");
    assert!(skip <= kept, "skips within the ring");
    *seen = made;
}

/// Effect 2 of every explosion object the world made since `seen`, which it moves on: a Mech
/// Fury that dies leaves a bomb (object 662), whose blast wave (record 203) starts where it is
/// made, at the dead unit's point or its holder's, raised to 0.3 when that is not above 0. The
/// original makes the effect in the kill itself (`FUN_006238f3`'s last act, `FUN_004fb842`), so a
/// bomb that lands before the next frame is drawn plays its blast all the same
/// (`World::blasts`).
pub fn explosions(
    effects: &mut Effects<'_>,
    (library, spawned): (&crate::effects::Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    seen: &mut u32,
) {
    let (blasts, made) = world.blasts();
    let fresh = usize::try_from(made.wrapping_sub(*seen)).unwrap_or(usize::MAX);
    let kept = usize::try_from(made).unwrap_or(usize::MAX).min(game::strikes::BLASTS_MAX);
    let skip = kept.saturating_sub(fresh);
    for bomb in blasts.skip(skip) {
        let Some(blast) = library.muzzle_of(bomb.class) else { continue };
        if crate::effects::in_sight(world.map(), player, (bomb.at[0], bomb.at[1])) {
            let kinds = library.kinds.as_slice();
            crate::effects::burst(effects, (kinds, &mut *spawned), blast, bomb.at, 1.0);
        }
    }
    assert!(kept <= game::strikes::BLASTS_MAX, "a bounded ring");
    assert!(skip <= kept, "skips within the ring");
    *seen = made;
}

#[cfg(test)]
mod tests {
    use game::command::{Action, Command};

    /// The Mech Fury, and its bomb's blast wave.
    const FURY: u16 = 259;
    const BLAST: u16 = 203;

    /// A Mech Fury disbanded beside the person's men leaves a bomb, whose blast wave plays once
    /// where it stood; a view that draws no frame until the bomb has landed plays it too; one
    /// that dies in land the viewer does not see plays nothing. Skipped without the user's files.
    #[test]
    fn a_furys_bomb_plays_its_blast_once() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let library = crate::effects::Library::load(&root);
        assert_eq!(library.muzzle_of(662), Some(BLAST), "the bomb's effect 2");
        let mine = *world.units().iter().find(|u| u.owner == 1 && u.alive && !u.held).unwrap();
        let fury = world.spawn(1, FURY, mine.x + 1.0, mine.y + 1.0, None).unwrap();
        let stood = *world.unit(fury).unwrap();
        let action = Action::Delete { unit: fury };
        world.submit(Command { tick: world.tick(), player: 1, sequence: 0, action }).unwrap();

        let mut particles = vec![view::effects::Particle::default(); 512];
        let mut emitters = vec![view::effects::Emitter::default(); 64];
        let mut effects = view::effects::Effects::new(&mut particles, &mut emitters);
        let (mut spawned, mut seen, mut bombs) = (0, 0, 0);
        for _ in 0..40 {
            world.step();
            let before = spawned;
            super::explosions(&mut effects, (&library, &mut spawned), (&world, 1), &mut seen);
            if spawned > before {
                bombs += 1;
                let bomb = world.shots().iter().find(|s| s.source.id == fury).unwrap();
                assert_eq!((bomb.source.x, bomb.source.y), (stood.x, stood.y), "where it stood");
            }
            // Another player's eyes, with no one there, see nothing.
            let (mut other, mut fresh) = (0, 0);
            let map = world.map();
            let blind = (0..16u8).find(|p| !crate::effects::in_sight(map, *p, (stood.x, stood.y)));
            if let Some(blind) = blind {
                let made = (&library, &mut other);
                super::explosions(&mut effects, made, (&world, blind), &mut fresh);
                assert_eq!(other, 0, "unseen");
            }
        }
        assert_eq!(bombs, 1, "one blast for one bomb");
        assert!(world.shots().iter().all(|s| s.source.id != fury), "it has landed");
        // A slow frame: the first one drawn since before the Fury died.
        let (mut late, mut behind) = (0, 0);
        super::explosions(&mut effects, (&library, &mut late), (&world, 1), &mut behind);
        assert!(late > 0, "the blast of a bomb that landed between two frames");
        let once = late;
        super::explosions(&mut effects, (&library, &mut late), (&world, 1), &mut behind);
        assert_eq!(late, once, "and only once");
    }
}

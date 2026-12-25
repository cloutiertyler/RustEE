//! The calamities in play written as the original's calamities chunk (kind 11), as
//! `EEPCalamityHelper::Save` (0053d352) writes it into a saved game
//! (`BuildSaveGamePersistentList_0054020b`): each calamity by `EECalamity::Save` (004a82ba), then
//! each contagion by `EEContagionManager::Save` (004af749). It is the way back from
//! `crate::calamity_restore`, which says what each field means (`notes/calamities.md` 7).
//!
//! The record's rectangle and second point, the sound `+0x74` and the list of graphic handles
//! are drawing's, and no load reads them back: they are written as zeros, the list six long as in
//! every save of the user's **[port]**. The stage flag `+0x8c` of the battle cries is their second
//! graphic's, which the port does not keep with the calamity: it is written with the selection's,
//! `+0x8d` **[port]**. A contagion's handle only has to agree with its calamity's, so it is the
//! calamity's place in the list plus one **[port]**.

use crate::calamity::{self, Calamity, Class};
use crate::world::World;
use scenario::calamity_fields::{Calamity as Saved, ChunkWriter};

/// Whether calamities of `kind` keep a contagion: every class `crate::calamity_restore` gives one
/// back to, the diseases, the cries and the Resonator.
fn contagious(kind: i32) -> bool {
    let single = matches!(
        kind,
        calamity::KIND_EARTHQUAKE
            | calamity::KIND_HURRICANE
            | calamity::KIND_VOLCANO
            | calamity::KIND_MORALE
            | calamity::KIND_TELEPORT
            | calamity::KIND_TIME_WARP
    );
    assert!(kind != 0, "a ported kind");
    assert!(!single || kind != calamity::KIND_PLAGUE, "a disease spreads");
    !single
}

/// A count of milliseconds as the `f32` the original keeps.
fn float(milliseconds: u32) -> f32 {
    assert!(milliseconds < 1 << 24, "exact in an f32");
    #[allow(clippy::cast_precision_loss, reason = "under 2^24")]
    let value = milliseconds as f32;
    assert!(value >= 0.0, "a time");
    value
}

/// The record of `calamity`, the one at `index` of the list, its point at `height`.
fn record((index, calamity): (u32, &Calamity), class: &Class, height: f32) -> Saved<'static> {
    let mut saved = Saved::BLANK;
    saved.points[0] = [calamity.x, calamity.y, height].map(f32::to_bits);
    saved.class_index = i32::from(calamity.class);
    saved.float_68 = calamity.elapsed;
    saved.floats_58[3] = calamity.height;
    (saved.id_84, saved.word_88) = (calamity.caster, u32::from(calamity.player));
    // `+0x80` is the storm or the volcano it made, or the unit it was cast on.
    let first = calamity.afflicted().first().copied();
    saved.id_80 = match class.kind {
        calamity::KIND_HURRICANE | calamity::KIND_VOLCANO => calamity.storm,
        _ if class.on_unit() => first.unwrap_or(u32::MAX),
        _ => u32::MAX,
    };
    // `+0x90` says it holds a unit, which a load then looks for by `+0x80` and drops the calamity
    // without (`crate::calamity_restore`). Time Warp keeps the flag: it reads its unit unguarded.
    let holds = saved.id_80 != u32::MAX || class.kind == calamity::KIND_TIME_WARP;
    saved.bytes_8c =
        [u8::from(calamity.cracked), u8::from(calamity.returned), 0, 0, u8::from(holds)];
    match class.kind {
        calamity::KIND_EARTHQUAKE => {
            // The shake's accumulator and the start delay are in seconds.
            saved.floats_58[1] = calamity.quake.shake;
            saved.floats_58[2] = calamity.delay;
            saved.words_78[0] = u32::from_le_bytes(calamity.pulse.to_le_bytes());
        }
        calamity::KIND_HURRICANE => {
            saved.words_78[0] = u32::from_le_bytes(calamity.pulse.to_le_bytes());
        }
        calamity::KIND_TIME_WARP => {
            #[allow(clippy::cast_possible_truncation, reason = "a tile of the map")]
            let tile = [calamity.home.0 as i32, calamity.home.1 as i32];
            saved.words_3c = tile.map(|at| u32::from_ne_bytes(at.to_ne_bytes()));
            (saved.floats_58[1], saved.floats_58[2]) = (calamity.height, calamity.delay);
            saved.words_78[1] = if calamity.ended { u32::MAX } else { 0 };
        }
        kind if contagious(kind) => {
            saved.words_78[0] = index + 1;
            saved.floats_6c = [float(class.pulse_milliseconds.min(1_000_000)), calamity.clock];
            if kind == calamity::KIND_EXTRA_DAMAGE {
                saved.bytes_8c[1] = u8::from(calamity.cracked);
            }
        }
        _ => {}
    }
    assert!(saved.float_68 >= 0.0, "a time passed");
    assert!(usize::from(calamity.player) < crate::world::PLAYER_COUNT_MAX, "a player's");
    saved
}

impl World<'_> {
    /// Writes the calamities in play as an original's calamities chunk; returns its length.
    pub fn save_calamities(&self, out: &mut [u8]) -> Result<u32, scenario::Error> {
        let class = |calamity: &Calamity| {
            *self.calamity_class(calamity.class).expect("a calamity in play has its class")
        };
        let count = |spreads: bool| {
            let all = self.calamities().iter();
            let found = all.filter(|c| !spreads || contagious(class(c).kind)).count();
            u32::try_from(found).expect("a bounded list")
        };
        let mut writer = ChunkWriter::new(count(false), out)?;
        for (index, calamity) in (0u32..).zip(self.calamities()) {
            let height = self.calamity_point_height(calamity);
            writer.calamity(&record((index, calamity), &class(calamity), height))?;
        }
        writer.contagions(count(true))?;
        for (index, calamity) in (0u32..).zip(self.calamities()) {
            if contagious(class(calamity).kind) {
                let clocks = [calamity.spread_clock, calamity.since_spread];
                writer.contagion(index, calamity.afflicted(), index + 1, clocks)?;
            }
        }
        let length = writer.finish();
        assert!(length >= 8, "the two counts");
        assert!(count(true) <= count(false), "a contagion has a calamity");
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use crate::calamity::{self, Calamity, Class};
    use crate::world::tests::Fixture;

    /// One calamity of each shape (a plague with two units and its clocks, an earthquake under
    /// way, a hurricane before its storm and one with it) is written as the original's chunk and
    /// read back the same, its caster and its storm too; one whose caster is gone is dropped; and
    /// with none in play the chunk is its two counts. The units' marks are in no chunk: a load
    /// marks the units the plague lists again (004aee76), and a unit marked without being ill,
    /// as a converted one may be, has lost its mark.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a few calamities")]
    fn calamities_are_saved_as_they_are_restored() {
        let kinds = [calamity::KIND_PLAGUE, calamity::KIND_EARTHQUAKE, calamity::KIND_HURRICANE];
        let classes = kinds.map(|kind| Class {
            kind,
            pulse_milliseconds: 3000,
            spread_milliseconds: 1000,
            duration_milliseconds: 300_000,
            ..Class::default()
        });
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.calamities = classes.to_vec();
        let mut out = [0u8; 1024];
        let mut world = fixture.world(3);
        assert_eq!(world.save_calamities(&mut out), Ok(8), "two counts");
        let spawn = |world: &mut crate::world::World<'_>| {
            [5.5, 7.5, 9.5].map(|x| world.spawn(1, 2, x, 6.5, None).unwrap())
        };
        let [caster, patient, blown] = spawn(&mut world);
        let mut plague = Calamity {
            player: 1,
            caster,
            x: 6.5,
            y: 7.5,
            elapsed: 9107.14,
            clock: -107.25,
            spread_clock: 107.5,
            since_spread: 400.125,
            infected_count: 2,
            ..Calamity::default()
        };
        plague.infected[..2].copy_from_slice(&[patient, blown]);
        let mut quake = Calamity {
            class: 1,
            player: 2,
            caster: u32::MAX,
            elapsed: 5000.0,
            delay: 1.25,
            pulse: 350,
            cracked: true,
            ..Calamity::default()
        };
        quake.quake.shake = 0.75;
        let storm = Calamity { class: 2, player: 1, caster: u32::MAX, pulse: 20, ..quake };
        let storm = Calamity { cracked: false, delay: 0.0, ..storm };
        let blowing = Calamity { storm: blown, cracked: true, caster, ..storm };
        let lost = Calamity { caster: 0x0100_0077, ..storm };
        for calamity in [plague, quake, storm, blowing, lost] {
            world.append_calamity(calamity);
        }
        world.mark_afflicted(caster, calamity::KIND_PLAGUE);
        assert_eq!([caster, patient, blown].map(|id| world.afflictions(id)), [1; 3], "marked");
        let length = world.save_calamities(&mut out).unwrap();
        let before = world.calamities().to_vec();
        let mut world = fixture.world(3);
        assert_eq!(spawn(&mut world), [caster, patient, blown], "the same units");
        let restored = world.restore_calamities(&out[..length as usize], (0, 0xe7)).unwrap();
        assert_eq!((restored.restored, restored.dropped), (4, 1));
        let marks = [caster, patient, blown].map(|id| world.afflictions(id));
        assert_eq!(marks, [0, 1, 1], "only the ill");
        for (mut was, now) in before.into_iter().zip(world.calamities()) {
            if was.class == 2 {
                was.quake = Calamity::default().quake;
            }
            assert_eq!(was, *now, "the same calamity");
        }
        assert_eq!(world.save_calamities(&mut out[..20]), Err(scenario::Error::OutputSmall));
    }
}

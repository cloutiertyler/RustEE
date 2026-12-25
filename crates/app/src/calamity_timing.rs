//! The calamities' graphics that come in time rather than with a stage the view watches
//! (`crate::calamity_view::Watch`): a class keeps its first graphic's lifetime (Time Warp's
//! `+0x44`, `EECCTimeWarp::InitializeFromData` 004aca28; a cry's `+0x40`,
//! `EECCAEExtraDamage::InitializeFromData`), and in the tick whose elapsed time reaches it makes
//! its second graphic: Time Warp's "out" above its unit (`Update` 004ad00d), and the Ion Pulse
//! Cannon's wave 0.05 above the ground at its point (`Update` 004a9754). The world is only read.

use crate::calamity_view::{Key, Records, key};

/// What a cry's second graphic is lifted above the ground (`DAT_00825508`).
const CRY_LIFT: f32 = 0.05;

/// The elapsed time each calamity had when it was last seen.
#[derive(Clone, Debug, Default)]
pub struct Timing {
    seen: Vec<(Key, u32)>,
    started: bool,
}

/// A calamity's second graphic due now: the calamity and its class, the record and where it
/// stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub serial: Key,
    pub class: u8,
    pub graphic: u16,
    pub at: [f32; 3],
}

impl Timing {
    /// Whether calamity `serial`, `elapsed` milliseconds into its run, has reached `start` since
    /// it was last seen; those running when watching starts reach nothing they have passed.
    fn reaches(&mut self, (serial, elapsed): (Key, u32), start: u32) -> bool {
        let known = self.seen.iter_mut().find(|(k, _)| *k == serial);
        let reached = elapsed >= start
            && match &known {
                Some((_, before)) => *before < start,
                None => self.started,
            };
        match known {
            Some((_, before)) => *before = elapsed,
            None => self.seen.push((serial, elapsed)),
        }
        assert!(self.seen.iter().any(|(k, e)| *k == serial && *e == elapsed), "seen now");
        assert!(!reached || elapsed >= start, "reached");
        reached
    }

    /// The second graphics due in `world` since the last call, its calamities' graphics in
    /// `records` and each graphic's lifetime from `lifetime`.
    pub fn step(
        &mut self,
        world: &game::world::World<'_>,
        records: &Records,
        lifetime: &dyn Fn(u16) -> u32,
    ) -> Vec<Due> {
        use game::calamity::{KIND_EXTRA_DAMAGE, KIND_TIME_WARP};
        let calamities = world.calamities();
        self.seen.retain(|(k, _)| calamities.iter().any(|c| key(c) == *k));
        let mut due = Vec::new();
        for calamity in calamities.iter().filter(|c| !c.ended) {
            let Some(record) = records.get(calamity.class) else { continue };
            if ![KIND_TIME_WARP, KIND_EXTRA_DAMAGE].contains(&record.kind) {
                continue;
            }
            let start = record.first.map_or(0, lifetime);
            if !self.reaches((key(calamity), calamity.elapsed_milliseconds()), start) {
                continue;
            }
            let at = if record.kind == KIND_TIME_WARP {
                let unit = calamity.afflicted().first().and_then(|id| world.unit(*id));
                unit.filter(|u| u.alive).map(|u| crate::warp_view::warp_point(world, u))
            } else {
                let height = world.map().height_at(calamity.x, calamity.y);
                height.map(|z| [calamity.x, calamity.y, z + CRY_LIFT])
            };
            if let (Some(graphic), Some(at)) = (record.second, at) {
                due.push(Due { serial: key(calamity), class: calamity.class, graphic, at });
            }
        }
        self.started = true;
        assert!(self.seen.len() <= calamities.len(), "only those in play");
        assert!(due.len() <= calamities.len(), "one each at most");
        due
    }
}

#[cfg(test)]
mod tests {
    use super::Timing;

    /// A calamity reaches its time once, in the frame that passes it, however long the frame;
    /// one already running when watching starts, only a time still ahead of it.
    #[test]
    fn a_time_is_reached_once() {
        let mut timing = Timing::default();
        assert!(!timing.reaches((1, 700), 600), "passed before watching");
        assert!(!timing.reaches((2, 500), 600));
        timing.started = true;
        assert!(!timing.reaches((1, 750), 600));
        assert!(timing.reaches((2, 600), 600), "reached at its time");
        assert!(!timing.reaches((2, 650), 600), "once");
        assert!(timing.reaches((3, 900), 600), "cast and passed within one frame");
        assert!(timing.reaches((4, 50), 0), "without a first graphic, at once");
    }
}

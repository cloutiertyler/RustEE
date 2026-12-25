//! Timing marks for benchmarks: the world tells an optional probe when it enters and leaves
//! each part of a tick, so a caller at the edge (`cargo battle`) can measure where the time
//! goes. The simulation never reads a clock: the probe is a plain function that receives only
//! the section and whether it is entered, so it cannot see or change the world, and a world
//! with no probe (the default) behaves exactly as one with a probe.

/// The parts of a tick a probe is told about. Sections nest: a unit's turn (`Units`) contains
/// its movement, which contains its path search and its sight; a probe that keeps a stack and
/// charges time to the innermost section measures each part on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Applying the tick's commands.
    Commands,
    /// The units' turns, less the sections below: scripts, production, animation, upkeep.
    Units,
    /// Units stepping along their paths and flying.
    Movement,
    /// Path searches, and counting the tiles' blockers they read.
    Pathing,
    /// Soft collision between units.
    Collision,
    /// Looking for enemies, attacking, projectiles and splash.
    Combat,
    /// Line of sight stamped onto the map as units move.
    Visibility,
    /// The computer players (marked by the caller's hook).
    Computers,
    /// Scenario triggers (marked by the caller's hook).
    Triggers,
}

/// How many sections there are.
pub const SECTION_COUNT: usize = 9;

impl Section {
    /// Every section, in a fixed order.
    pub const ALL: [Section; SECTION_COUNT] = [
        Section::Commands,
        Section::Units,
        Section::Movement,
        Section::Pathing,
        Section::Collision,
        Section::Combat,
        Section::Visibility,
        Section::Computers,
        Section::Triggers,
    ];

    /// The section's position in [`Section::ALL`].
    pub fn index(self) -> usize {
        // The declaration order is the order of `ALL` (`tests` checks it).
        self as usize
    }
}

/// A probe: told `(section, true)` on entering a section and `(section, false)` on leaving it.
pub type Probe = fn(Section, bool);

impl crate::world::World<'_> {
    /// Gives the world a probe to tell about the sections of each tick, or takes it away.
    pub fn set_probe(&mut self, probe: Option<Probe>) {
        let tick = self.tick();
        self.probe = probe;
        assert_eq!(self.tick(), tick, "a probe changes no state");
        assert_eq!(self.probe.is_some(), probe.is_some(), "set as asked");
    }

    /// Tells the probe, if any, that `section` is entered (`true`) or left: the world's own
    /// sections, and the computer players and triggers, which the caller's hook marks.
    pub fn mark(&self, section: Section, enter: bool) {
        if let Some(probe) = self.probe {
            probe(section, enter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SECTION_COUNT, Section};

    /// Every section has its own place in the list.
    #[test]
    fn sections_are_numbered_once() {
        for (place, section) in Section::ALL.iter().enumerate() {
            assert_eq!(section.index(), place);
        }
        assert_eq!(Section::ALL.len(), SECTION_COUNT);
    }
}

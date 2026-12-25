//! The class names the rename effect sets (`EESMEffect::SetObjectName_005ac64e`).
//!
//! The original keeps no name for a unit. Each player holds an upgraded record of each class
//! (`player+0x878[class]`, `notes/economy.md` 2.1), a unit points at its owner's (`+0x34`), and
//! the record's own name is the string at `+0x4c`, empty until an effect writes it (005b4775).
//! So renaming one unit renames its class for its owner: every unit of that class the player
//! has, now or later. The status panel shows that name, or the class's own string while it is
//! empty (`EEUIFMGStatusBox_cpp_006549c1`).
//!
//! The port keeps which effect named each, since the strings are the view's.

use super::{ClassName, Triggers};
use crate::classes::CLASS_COUNT_MAX;
use crate::world::PLAYER_COUNT_MAX;

/// Names enough for every class of every player.
pub const CLASS_NAMES_MAX: usize = CLASS_COUNT_MAX * PLAYER_COUNT_MAX;

impl Triggers<'_> {
    /// The effect whose name (`+0x8c`) `owner`'s units of `class` carry, if one named them.
    pub fn class_name(&self, owner: u8, class: u16) -> Option<u32> {
        let names = self.class_names();
        let effect = names.iter().find(|n| (n.owner, n.class) == (owner, class)).map(|n| n.effect);
        assert!(effect.is_none() || !names.is_empty(), "named");
        assert!(effect.is_none_or(|e| crate::map::index(e) < self.storage.effects.len()));
        effect
    }

    /// Every class named, in the order first named.
    pub fn class_names(&self) -> &[ClassName] {
        let names = &self.storage.names[..crate::map::index(self.names)];
        assert!(names.iter().all(|n| usize::from(n.class) < CLASS_COUNT_MAX), "classes");
        assert!(names.len() <= CLASS_NAMES_MAX, "one a class a player");
        names
    }

    /// Gives `owner`'s units of `class` the name of `effect`, in place of any they had.
    pub(super) fn name_class(&mut self, owner: u8, class: u16, effect: u32) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player");
        assert!(usize::from(class) < CLASS_COUNT_MAX, "a class");
        let used = crate::map::index(self.names);
        let name = ClassName { owner, class, effect };
        let kept = self.storage.names[..used]
            .iter()
            .position(|n| (n.owner, n.class) == (owner, class))
            .unwrap_or(used);
        assert!(kept < CLASS_NAMES_MAX, "one a class a player");
        self.storage.names[kept] = name;
        if kept == used {
            self.names += 1;
        }
        assert_eq!(self.class_name(owner, class), Some(effect), "named");
    }
}

//! The classes' media references, for what they decide in the simulation: which graphic loads
//! a shared model file first (`crate::models::Shared`), and when such a file is freed so that
//! the next load picks its frame map again (`notes/rendering.md`, "Who loads the nine first").
//!
//! A player's class takes its first media reference as its first unit is set up
//! (`EEUnit::RequestClassMedia_00616bf5` → `UnitClassAddMediaReference_00627d0f`), and every
//! player's citizen and female citizen take one as the player is made (`CreatePlayers_0052f327`
//! with the foundations). The first reference loads the class's graphic. The reference is a
//! count (`class+0x154`: `UnitClassAddMediaReference_00627d0f` adds one,
//! `UnitClassReleaseMediaReference_00628285` takes one off and releases the media at the last),
//! and every unit gives its own back as it is deleted: `DeleteQueuedUnits` (0055f947) calls the
//! unit's slot 1 (`EEComplexUnit::Invalidate` 005e91c3), which calls `EEUnit::RemoveFromWorld`
//! (0061637d, at 005e93c3, always), which releases the class's reference
//! (`EEPlayer::ReleaseClassMediaReference` 0055c0a2, or through the loading thread's message
//! 0x409 for a unit made as a foundation). So a player's class stays referenced while a unit of
//! it is not yet deleted, or for good for the seven classes `CreatePlayers` references; when
//! its last unit is deleted (a rebuilt unit's old self included, at the tick's deletions) its
//! graphic is released. A class with a reference given a new graphic
//! (`EEUnitClass::SetGraphic_00627fed`) releases the old one (`ReleaseUnitGraphicsMedia_004d343b`
//! on its last load) and loads the new. A model file is freed when the last graphic holding it
//! is released (`GEModel::Dereference` 10031758 removes it from the manager), and read again by
//! the next graphic to load it.
//!
//! What a building is making holds a reference too. `SetCurrentProduction` (005f077c) posts
//! 0x40a to the loading thread for the tech it starts and 0x40b for the one it ends, and the
//! node's `AcquireAssets` (005bf168; an epoch's 005bdae1) and `ReleaseAssets` (005bf592,
//! 005bdf28) take and give back the class the tech makes, the class each conversion of its
//! event turns units into (effect kind 19), the graphic each kind 6 effect installs, and for an
//! epoch its buildings. So a soldier's graphic loads as his training starts, not as he appears,
//! and stays while another trains ([`World::load_production`]). The thread runs beside the
//! tick; the port loads and releases at the tick's deletions.
//!
//! The port keeps a bit per player's class (saved with the world) and derives the rest: a
//! graphic is loaded while a referenced class shows it, and the tick's deletions clear the bit
//! of each class no unit holds any more ([`World::release_unheld`]). Two releases need no work
//! here. A file's computer player replaced by a person
//! (`ReplaceComputerPlayerWithHuman_0052da13`, [`crate::seated`]) gives its references up and
//! its copy takes them again, which leaves every shared file with the map it had: the copy's
//! units are made, and hold their graphics, before the old ones go; a graphic the tree gives
//! goes with the old player, but then either another graphic holds the file, which keeps its
//! map, or the file is read again by that same graphic as the copy's tree starts, in the order
//! the old one's gave them. And a tech tree is reloaded (`ReloadPlayerTechTree_0055a781`) only
//! by the original editor's player screen, where no game runs. Not followed: a research a dead
//! building had under way, which holds its media until the body goes.

use crate::classes::CLASS_COUNT_MAX;
use crate::units::{Item, Unit};
use crate::world::{PLAYER_COUNT_MAX, Rules, World};

/// Words of the reference bits: a bit per player's class.
pub const REFERENCE_WORDS: usize = PLAYER_COUNT_MAX * CLASS_COUNT_MAX / 64;
/// The classes `CreatePlayers_0052f327` references for every player beside the foundations:
/// the citizen (0x20) and the female citizen (0x1e0).
const CITIZENS: [u16; 2] = [0x20, 0x1e0];
/// Every class `CreatePlayers_0052f327` references for each player (0052f3bf on, mask 0x7f):
/// the construction objects and the citizens, whose count never falls to 0 in play.
const HELD_FOR_GOOD: [u16; 7] = [0x136, 0x132, 0x133, 0x168, 0x2cd, 0x20, 0x1e0];

/// A bit per player's class, as [`World::media_references`] holds them: the classes some unit
/// not yet deleted holds ([`World::release_unheld`]).
pub type Held = [u64; REFERENCE_WORDS];

/// Marks `owner`'s class `class` held in `held`.
pub(crate) fn hold(held: &mut Held, owner: u8, class: u16) {
    let bit = usize::from(owner) * CLASS_COUNT_MAX + usize::from(class);
    if let Some(word) = held.get_mut(bit / 64) {
        *word |= 1 << (bit % 64);
    }
}

/// What a building's work holds loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asset {
    Class(u16),
    Graphic(i32),
}

/// The families of the epoch's classes loaded ahead (`IsOwnerEpochReached_005bf041`, class
/// `+0x4c4`): the buildings.
const PRELOADED_FAMILIES: [i32; 2] = [3, 0x16];
/// An epoch's nodes have ids above this (005bdb01); its first records are placeholders.
const NODE_ID_MIN: i32 = 14;

/// What `item`, under way for a player who started in epoch `start`, holds loaded
/// (`EETechTreeNode::AcquireAssets` 005bf168, `EETechTreeEpoch::AcquireAssets` 005bdae1), each
/// given to `take`; returns how many.
fn production_assets(rules: &Rules<'_>, item: Item, start: u8, take: &mut dyn FnMut(Asset)) -> u32 {
    let mut count = 0u32;
    let mut give = |asset: Asset| {
        count += 1;
        take(asset);
    };
    let class_of =
        |object: i32| u16::try_from(object).ok().filter(|c| usize::from(*c) < rules.classes.len());
    let tech = match item {
        Item::Unit(class) => {
            give(Asset::Class(class));
            None
        }
        Item::Research(at) => rules.techs.get(usize::from(at)),
        Item::Empty => None,
    };
    if let Some(tech) = tech {
        if tech.is_epoch() {
            let from = rules.techs.partition_point(|t| t.id < (tech.id + 1) * 1000);
            let its = rules.techs[from..].iter().take_while(|t| t.id < (tech.id + 2) * 1000);
            // `0 < object`: the tech makes something the player has (005bf041).
            let made = its.filter(|t| t.id > NODE_ID_MIN && t.object > 0);
            for t in made.filter(|t| !t.editor_only && t.end_epoch >= start) {
                let family = |c: u16| rules.classes[usize::from(c)].family;
                let class = class_of(t.object).filter(|c| PRELOADED_FAMILIES.contains(&family(*c)));
                class.into_iter().for_each(|class| give(Asset::Class(class)));
            }
        }
        for effect in rules.catalog.event(tech.research_event) {
            match effect.kind {
                crate::research::EFFECT_CONVERT => {
                    class_of(effect.target_object).into_iter().for_each(|c| give(Asset::Class(c)));
                }
                crate::media::EFFECT_REPLACE_GRAPHIC => give(Asset::Graphic(effect.graphic)),
                _ => {}
            }
        }
    }
    assert!(start < crate::techs::EPOCH_COUNT, "an epoch");
    assert!(item != Item::Empty || count == 0, "nothing is made of nothing");
    count
}

const _: () = assert!((PLAYER_COUNT_MAX * CLASS_COUNT_MAX) % 64 == 0, "whole words");

impl World<'_> {
    /// Whether `owner`'s class `class` holds a media reference.
    pub(crate) fn class_referenced(&self, owner: u8, class: u16) -> bool {
        let bit = usize::from(owner) * CLASS_COUNT_MAX + usize::from(class);
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(class) < CLASS_COUNT_MAX, "a class");
        self.media_references[bit / 64] >> (bit % 64) & 1 == 1
    }

    /// `UnitClassAddMediaReference_00627d0f`: the class's first reference loads its graphic
    /// ([`World::graphic_loaded`]); later ones change nothing here.
    pub(crate) fn reference_class(&mut self, owner: u8, class: u16) {
        if usize::from(class) >= self.rules.classes.len() || self.class_referenced(owner, class) {
            return;
        }
        let bit = usize::from(owner) * CLASS_COUNT_MAX + usize::from(class);
        self.media_references[bit / 64] |= 1 << (bit % 64);
        self.graphic_loaded(self.kind(owner, class).graphic);
        assert!(self.class_referenced(owner, class), "referenced now");
    }

    /// `CreatePlayers_0052f327`'s references for player `player`, after its units and its
    /// tree's start: the citizen and the female citizen, whatever units it has.
    pub fn reference_citizens(&mut self, player: u8) {
        if player == 0 || self.player(player).is_none() {
            return;
        }
        for class in CITIZENS {
            self.reference_class(player, class);
        }
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// `owner`'s class `class`, given graphic `new` in place of `old` (`SetGraphic_00627fed`):
    /// with a reference, the old graphic is released and the new one loaded.
    pub(crate) fn regraph_referenced(&mut self, owner: u8, class: u16, old: i32, new: i32) {
        if !self.class_referenced(owner, class) || old == new {
            return;
        }
        self.release_graphic(old);
        self.graphic_loaded(new);
        assert_eq!(self.kind(owner, class).graphic, new, "the class shows the new graphic");
    }

    /// The item `building` has under way (`+0x25c`): the front of its queue once it started.
    fn under_way(&self, building: &Unit) -> Item {
        let started = building.production_milliseconds != 0 && building.queue_length > 0;
        let item = if started { self.queue(building)[0] } else { Item::Empty };
        assert!(started || item == Item::Empty, "nothing before it starts");
        assert!(!building.deleted || item == Item::Empty, "a deleted one makes nothing");
        item
    }

    /// What building `index` is making is loaded and marked in `held`
    /// (`SetCurrentProduction` 005f077c, the module's third paragraph).
    pub(crate) fn load_production(&mut self, index: u32, held: &mut Held) {
        let building = self.units[crate::map::index(index)];
        let (owner, item) = (building.owner, self.under_way(&building));
        let (rules, start) = (self.rules, self.starting_epoch(owner));
        let taken = production_assets(&rules, item, start, &mut |asset| match asset {
            Asset::Class(class) => {
                hold(held, owner, class);
                self.reference_class(owner, class);
            }
            Asset::Graphic(graphic) => self.graphic_loaded(graphic),
        });
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(taken == 0 || item != Item::Empty, "for something made");
    }

    /// The graphics that researches under way hold loaded for the classes they will show them
    /// (effect kind 6), each given to `take`: every building is looked at, so only for a
    /// release.
    fn researched_graphics(&self, take: &mut dyn FnMut(i32)) {
        let mut at = 0;
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let building = &self.units[crate::map::index(index)];
            let item = self.under_way(building);
            let start = self.starting_epoch(building.owner);
            production_assets(&self.rules, item, start, &mut |asset| {
                if let Asset::Graphic(graphic) = asset {
                    take(graphic);
                }
            });
        }
        assert!(at <= self.unit_count, "each unit once");
        assert!(self.unit_count as usize <= self.units.len(), "the units there are");
    }

    /// The tick's deletions (`DeleteQueuedUnits` 0055f947, each deleted unit's
    /// `EEUnit::RemoveFromWorld` 0061637d releasing its class's reference): every player's class
    /// referenced that no unit not yet deleted holds (`held`) gives its reference up, but the
    /// seven a player's creation holds for good; then each shared file no graphic still shown
    /// holds is freed. Returns how many references went.
    pub(crate) fn release_unheld(&mut self, held: &Held) -> u32 {
        let classes = self.rules.classes.len().min(CLASS_COUNT_MAX);
        let (mut released, mut frees) = (0u32, false);
        for (word_at, held_word) in held.iter().enumerate() {
            let mut stale = self.media_references[word_at] & !held_word;
            // Bounded by the 64 bits of the word.
            for _ in 0..64 {
                if stale == 0 {
                    break;
                }
                let bit = word_at * 64 + stale.trailing_zeros() as usize;
                stale &= stale - 1;
                let owner = u8::try_from(bit / CLASS_COUNT_MAX).expect("a player slot");
                let class = u16::try_from(bit % CLASS_COUNT_MAX).expect("a class");
                let created = owner != 0 && self.player(owner).is_some();
                if created && HELD_FOR_GOOD.contains(&class) {
                    continue;
                }
                self.media_references[word_at] &= !(1 << (bit % 64));
                released += 1;
                if usize::from(class) < classes {
                    let graphic = self.kind(owner, class).graphic;
                    frees |= self.models.as_ref().is_some_and(|t| t.loads(graphic));
                }
            }
        }
        if frees {
            let shown = self.loaded_shared_graphics();
            if let Some(table) = self.models.as_mut() {
                table.release(&|g| shown.contains(&g));
            }
        }
        assert!(released as usize <= REFERENCE_WORDS * 64, "a bit once");
        assert!(!frees || released > 0, "only a released class frees a file");
        released
    }

    /// Graphic `graphic` lost a reference: when no referenced class shows it any more it is
    /// released, and each shared file it held that no loaded graphic holds is freed
    /// ([`crate::models::Table::release`]).
    fn release_graphic(&mut self, graphic: i32) {
        let Some(table) = self.models else { return };
        if !table.loads(graphic) {
            return;
        }
        let shown = self.loaded_shared_graphics();
        if shown.contains(&graphic) {
            return;
        }
        if let Some(table) = self.models.as_mut() {
            table.release(&|g| shown.contains(&g));
        }
        assert!(!shown.contains(&graphic), "released only when nothing shows it");
    }

    /// Whether graphic `graphic` is loaded: some player's class that shows it holds a media
    /// reference. Each such class counts once on the graphic (`+0x4a8`), and the last to give
    /// its reference up releases it (`ReleaseUnitGraphicsMedia_004d343b`), base model
    /// (`+0x26c`) and all. Every class of every player is looked at, so only a deleted unit's
    /// graphic, which alone can be gone, is worth asking about.
    pub(crate) fn graphic_held(&self, graphic: i32) -> bool {
        let classes = self.rules.classes.len().min(CLASS_COUNT_MAX);
        assert!(classes > 0, "a unit has a class");
        let mut researched = false;
        self.researched_graphics(&mut |g| researched |= g == graphic);
        let held = (0..PLAYER_COUNT_MAX * CLASS_COUNT_MAX)
            .filter(|bit| self.media_references[bit / 64] >> (bit % 64) & 1 == 1)
            .map(|bit| (bit / CLASS_COUNT_MAX, bit % CLASS_COUNT_MAX))
            .filter(|(_, class)| *class < classes)
            .any(|(owner, class)| {
                let owner = u8::try_from(owner).expect("a player slot");
                let class = u16::try_from(class).expect("a class");
                self.kind(owner, class).graphic == graphic
            });
        assert!(!held || self.media_references.iter().any(|w| *w != 0), "held by a reference");
        held || researched
    }

    /// The graphics the referenced classes show, those that load a shared file only (a short
    /// list: the loaders of the order-dependent files).
    fn loaded_shared_graphics(&self) -> SmallSet {
        let mut shown = SmallSet::default();
        let classes = self.rules.classes.len().min(CLASS_COUNT_MAX);
        let Some(table) = self.models else { return shown };
        for (word_at, &word) in self.media_references.iter().enumerate() {
            let mut bits = word;
            // Bounded by the 64 bits of the word.
            for _ in 0..64 {
                if bits == 0 {
                    break;
                }
                let bit = word_at * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let (owner, class) = (bit / CLASS_COUNT_MAX, bit % CLASS_COUNT_MAX);
                if class >= classes {
                    continue;
                }
                let owner = u8::try_from(owner).expect("a player slot");
                let class = u16::try_from(class).expect("a class");
                let graphic = self.kind(owner, class).graphic;
                if table.loads(graphic) {
                    shown.insert(graphic);
                }
            }
        }
        self.researched_graphics(&mut |graphic| {
            if table.loads(graphic) {
                shown.insert(graphic);
            }
        });
        assert!(shown.count <= SMALL_SET_MAX, "a bounded set");
        shown
    }
}

/// The most loader graphics the order-dependent files have.
const SMALL_SET_MAX: usize = crate::models::SHARED_MAX * crate::models::LOADERS_MAX;

/// A short set of graphics.
#[derive(Clone, Copy, Debug)]
struct SmallSet {
    items: [i32; SMALL_SET_MAX],
    count: usize,
}

impl Default for SmallSet {
    fn default() -> Self {
        SmallSet { items: [0; SMALL_SET_MAX], count: 0 }
    }
}

impl SmallSet {
    fn contains(&self, graphic: &i32) -> bool {
        self.items[..self.count].contains(graphic)
    }

    fn insert(&mut self, graphic: i32) {
        if !self.contains(&graphic) && self.count < SMALL_SET_MAX {
            self.items[self.count] = graphic;
            self.count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::models::{NO_SHARED, Shared, Table};
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Unit `id` dies with no body left, so the tick's deletions take it.
    fn gone(world: &mut World<'_>, id: u32) {
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.alive, unit.hit_points, unit.corpse) = (false, 0, 0);
    }

    /// The shared file of the test below, loaded by graphic 40 (variant 0) and 287 (variant 1).
    const SHARED_FILE: [Shared; 1] = [Shared {
        variants: [3, 7, 0, 0],
        variant_count: 2,
        loaders: [(40, 0), (287, 1), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
        loader_count: 2,
    }];

    /// A building's work holds its media (`SetCurrentProduction` 005f077c, `AcquireAssets`
    /// 005bf168, `ReleaseAssets` 005bf592): the class a unit in training is of has its graphic
    /// loaded before the first is made, and a unit of another class that shows the same file
    /// then finds it loaded; the class's last unit deleted, the training holds it still; the
    /// production ended, it goes. So does the class a research converts another's units into
    /// (effect kind 19), and the graphic it installs (kind 6).
    #[test]
    fn what_a_building_makes_is_loaded_while_it_makes_it() {
        use crate::effects::{Effect, Event};
        use crate::units::Item;
        let shared_of = [NO_SHARED, NO_SHARED, NO_SHARED, 0];
        let mut table = Table::new(&[], &[], &[]);
        (table.shared, table.shared_of) = (&SHARED_FILE, &shared_of);
        let mut fixture = Fixture::new();
        fixture.classes.iter_mut().for_each(|class| class.graphic = 0);
        (fixture.classes[1].graphic, fixture.classes[2].graphic) = (287, 40);
        // Two researches: one turns units into fighters, one gives a class graphic 287.
        let installs = Effect { kind: 6, object: 4, graphic: 287, ..Effect::default() };
        let converts = Effect { kind: 19, object: 4, target_object: 1, ..Effect::default() };
        let base = *fixture.techs.iter().find(|t| t.id == 9100).unwrap();
        for (id, effect) in [(9160, converts), (9161, installs)] {
            fixture.effects.push(effect);
            let place = u16::try_from(fixture.effects.len() - 1).unwrap();
            fixture.event_effects.push(place);
            let first = u16::try_from(fixture.event_effects.len() - 1).unwrap();
            fixture.events.push(Event { first, count: 1 });
            let research_event = i32::try_from(fixture.events.len() - 1).unwrap();
            let at = fixture.techs.partition_point(|t| t.id < id);
            fixture.techs.insert(at, crate::techs::Tech { id, research_event, ..base });
        }
        let at = |id| u16::try_from(fixture.techs.partition_point(|t| t.id < id)).unwrap();
        let researches = [Item::Research(at(9160)), Item::Research(at(9161))];
        let mut world = fixture.world(1);
        world.set_models(&table);
        let house = world.spawn(1, 3, 5.5, 5.5, None).unwrap();
        let house = world.index_of(house).unwrap();
        let start = |world: &mut World<'_>, item: Item| {
            world.queue_insert(house, 0, item);
            world.unit_mut(house).production_milliseconds = 500;
            world.delete_queued();
        };
        world.delete_queued();
        assert_eq!(world.loaded_variants()[0], NO_SHARED, "nobody shows it yet");
        start(&mut world, Item::Unit(1));
        assert_eq!(world.loaded_variants()[0], 1, "the trained fighter's graphic loads it");
        let fighter = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
        gone(&mut world, fighter);
        world.delete_queued();
        assert!(world.class_referenced(1, 1), "another is in training");
        assert!(world.graphic_held(287), "its graphic with it");
        let end = |world: &mut World<'_>| {
            world.queue_remove(house, 0);
            world.unit_mut(house).production_milliseconds = 0;
            world.delete_queued();
        };
        end(&mut world);
        assert!(!world.class_referenced(1, 1), "nothing holds it");
        assert_eq!(world.loaded_variants()[0], NO_SHARED, "freed");
        start(&mut world, researches[0]);
        assert_eq!(world.loaded_variants()[0], 1, "the class the units will turn into");
        end(&mut world);
        assert_eq!(world.loaded_variants()[0], NO_SHARED, "freed");
        start(&mut world, researches[1]);
        assert_eq!(world.loaded_variants()[0], 1, "the graphic the research installs");
        assert!(world.graphic_held(287), "held by the research");
    }

    /// A shared file (model 3, variants 3 and 7) loaded by graphic 287 (variant 1), the
    /// fighters', and graphic 40 (variant 0), the citizens'. Player 1's first fighter loads it
    /// as variant 1. Its first fighter deleted, the second still holds the class's reference
    /// (the count at `class+0x154`); the second deleted at the tick's deletions
    /// (`DeleteQueuedUnits` 0055f947 → `EEComplexUnit::Invalidate` 005e91c3 →
    /// `EEUnit::RemoveFromWorld` 0061637d → `ReleaseClassMediaReference` 0055c0a2), the class
    /// gives its reference up and the file is freed, so a citizen made next picks variant 0.
    #[test]
    fn a_class_s_last_unit_deleted_frees_its_shared_file() {
        let shared_of = [NO_SHARED, NO_SHARED, NO_SHARED, 0];
        let mut table = Table::new(&[], &[], &[]);
        (table.shared, table.shared_of) = (&SHARED_FILE, &shared_of);
        let mut fixture = Fixture::new();
        (fixture.classes[1].graphic, fixture.classes[2].graphic) = (287, 40);
        let mut world = fixture.world(1);
        world.set_models(&table);
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let second = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        assert_eq!(world.loaded_variants()[0], 1, "the fighters' graphic loaded it first");
        gone(&mut world, first);
        world.delete_queued();
        assert!(world.class_referenced(1, 1), "the second fighter holds it");
        assert_eq!(world.loaded_variants()[0], 1, "kept");
        gone(&mut world, second);
        world.delete_queued();
        assert!(!world.class_referenced(1, 1), "given up with the last fighter");
        assert_eq!(world.loaded_variants()[0], NO_SHARED, "freed");
        world.spawn(1, 2, 9.5, 5.5, None).unwrap();
        assert_eq!(world.loaded_variants()[0], 0, "the citizens' graphic picks again");
        world.delete_queued();
        assert!(world.class_referenced(1, 2), "a citizen holds it");
        assert_eq!(world.loaded_variants()[0], 0, "still loaded");
    }
}

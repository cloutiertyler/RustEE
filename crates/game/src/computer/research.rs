//! A computer player's research (`EECPResearchManager`, `notes/computer_players.md` 3.5 and
//! 3.5.1), read in the decompilation.
//!
//! Every think (`Update` 00486a74): the first arms the timer, `1000 · round(attribute 15 · the
//! attribute 23 modifier)` ms away (100 s at the defaults; no random draw). When the player's
//! epoch changes, the candidates are rebuilt (`FUN_00485c17`): the research techs of the current
//! epoch down to the first, in the tree's order, that it has not researched and that a building
//! researches. Then at most one queued research starts, from the queues of epochs 0 up to the
//! current one (`FUN_004865d3`), on an idle building. When the timer has strictly passed, and
//! with activity 2 on, the "random" research (`FUN_004858d9`) picks a tech: the first candidate
//! it may research that raises a citizen's gather rate, else, after shuffling the candidates in
//! place with `random_shuffle` (`FUN_00486c58`), the first it may research whose producer it
//! has. The tech is queued only when every cost is strictly below the stock, and leaves the
//! candidates until the next epoch.
//!
//! The candidates and the queue live in the world, saved and checksummed, because the shuffle
//! keeps its order from one research to the next. Stand-ins, each marked: the queue holds
//! [`QUEUED_MAX`] techs in one list walked by epoch; "may research" is available and not yet
//! researched; a producer is a finished building of the player's; the unit manager's record of a
//! class is a living unit of it, so a tech with none of its producers has the first asked for
//! when it is filed (`QueueResearch` 00485f57), and a record left with no units has them asked
//! for again at the start (`FUN_004865d3`, [`Ask`]); "idle" is an empty
//! production queue, and a lone producer needs room in its queue.

use super::{Computer, Computers};
use crate::techs::{EPOCH_COUNT, Tech};
use crate::world::{PLAYER_COUNT_MAX, World};

/// Candidates one player keeps (the shipped tree has 270 research techs with a producer).
pub const CANDIDATES_MAX: usize = 384;
/// Techs one player's queue holds.
pub const QUEUED_MAX: usize = 16;
/// Words one player's research saves as: a header, then two tech positions a word.
pub const RESEARCH_WORDS: usize = 1 + CANDIDATES_MAX / 2 + QUEUED_MAX / 2;
/// The epoch before the first rebuild (`+0x114` is -1 when built).
pub const UNBUILT: u8 = u8::MAX;
/// The citizen classes whose gather rates the preferred upgrades raise.
const CITIZEN_CLASSES: [i32; 2] = [0x20, 0x1e0];
/// The gather-rate attributes the first pass looks for: 0x1a to 0x21 but 0x1e, which
/// `FUN_004858d9`'s chain of compares (00485a2f on) leaves out.
const GATHER_ATTRIBUTES: [i32; 7] = [0x1a, 0x1b, 0x1c, 0x1d, 0x1f, 0x20, 0x21];
/// The effect kind that changes a class attribute.
const EFFECT_CLASS_ATTRIBUTE: i32 = 2;
/// A tech id the candidate test turns away (`FUN_004869b1`), and the stockpile's resources.
const EXCLUDED_TECH: i32 = 2027;
const RESOURCES: core::ops::RangeInclusive<usize> = 2..=6;
const _: () = assert!(GATHER_ATTRIBUTES[3] == 0x1d && GATHER_ATTRIBUTES[4] == 0x1f, "no 0x1e");
const _: () = assert!(CANDIDATES_MAX % 2 == 0 && QUEUED_MAX % 2 == 0, "pairs to a word");
const _: () = assert!(CANDIDATES_MAX < 1 << 16 && QUEUED_MAX < 1 << 8, "counts fit the header");

/// One computer player's research: the epoch its candidates were built for, the candidates in
/// their current order and the queued techs, all as tech positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Research {
    pub epoch: u8,
    pub count: u16,
    pub candidates: [u16; CANDIDATES_MAX],
    pub queued: u8,
    pub queue: [u16; QUEUED_MAX],
}

impl Default for Research {
    fn default() -> Research {
        let research = Research {
            epoch: UNBUILT,
            count: 0,
            candidates: [0; CANDIDATES_MAX],
            queued: 0,
            queue: [0; QUEUED_MAX],
        };
        assert!(research.epoch == UNBUILT, "built at the first update");
        assert!(research.count == 0, "no candidates");
        assert!(research.queued == 0, "nothing queued");
        research
    }
}

impl Research {
    /// Its fields as words, in the order the save and the checksum take them.
    pub fn words(&self) -> [u32; RESEARCH_WORDS] {
        let mut words = [0u32; RESEARCH_WORDS];
        words[0] =
            u32::from(self.epoch) | u32::from(self.queued) << 8 | u32::from(self.count) << 16;
        let pairs = self.candidates.chunks_exact(2).chain(self.queue.chunks_exact(2));
        for (word, pair) in words[1..].iter_mut().zip(pairs) {
            *word = u32::from(pair[0]) | u32::from(pair[1]) << 16;
        }
        assert!(usize::from(self.count) <= CANDIDATES_MAX, "a bounded list");
        assert!(usize::from(self.queued) <= QUEUED_MAX, "a bounded queue");
        words
    }

    /// The research from its words; `None` for counts, an epoch or a tech position no game
    /// makes (`techs` is the tree's length).
    pub fn from_words(words: &[u32; RESEARCH_WORDS], techs: usize) -> Option<Research> {
        let epoch = u8::try_from(words[0] & 0xff).expect("masked");
        let queued = u8::try_from(words[0] >> 8 & 0xff).expect("masked");
        let count = u16::try_from(words[0] >> 16).expect("shifted");
        let epoch_known = epoch == UNBUILT || epoch < EPOCH_COUNT;
        if !epoch_known || usize::from(count) > CANDIDATES_MAX || usize::from(queued) > QUEUED_MAX {
            return None;
        }
        let mut research = Research { epoch, count, queued, ..Research::default() };
        let positions = research.candidates.iter_mut().chain(research.queue.iter_mut());
        for (at, position) in positions.enumerate() {
            let word = words[1 + at / 2];
            *position = u16::try_from(if at % 2 == 0 { word & 0xffff } else { word >> 16 })
                .expect("masked");
        }
        let live = research.candidates[..usize::from(count)]
            .iter()
            .chain(&research.queue[..usize::from(queued)]);
        let empty = research.candidates[usize::from(count)..]
            .iter()
            .chain(&research.queue[usize::from(queued)..]);
        if live.copied().any(|p| usize::from(p) >= techs) || empty.copied().any(|p| p != 0) {
            return None;
        }
        assert_eq!(research.words(), *words, "the same words back");
        assert!(usize::from(research.count) <= CANDIDATES_MAX, "a bounded list");
        Some(research)
    }
}

/// Whether `tech` raises a citizen's gather rate.
fn gathering_upgrade(world: &World<'_>, tech: &Tech) -> bool {
    let upgrade = world.rules.catalog.event(tech.research_event).any(|e| {
        e.kind == EFFECT_CLASS_ATTRIBUTE
            && CITIZEN_CLASSES.contains(&e.object)
            && raises_gathering(e.attribute)
    });
    assert!(!upgrade || tech.research_event >= 0, "an upgrade has effects");
    assert!(!upgrade || !tech.is_epoch() || tech.object < 0, "checked on research techs");
    upgrade
}

/// Whether a class-attribute effect on a citizen with `attribute` counts as a gather-rate
/// upgrade in the first pass of `FUN_004858d9`.
fn raises_gathering(attribute: i32) -> bool {
    let raises = GATHER_ATTRIBUTES.contains(&attribute);
    assert!(!raises || (0x1a..=0x21).contains(&attribute), "within the gather block");
    assert!(!raises || attribute != 0x1e, "0x1e is not compared");
    raises
}

/// The candidate test (`FUN_004869b1`): an id above 0, not 2027, a tech that makes no object
/// (the node's `+0x7c`, the record's `creates_object`, which the port's `Tech::object` keeps as
/// -1 when clear), with a producer that is no citizen and is itself made by a tech that is not
/// an epoch. An epoch's tech passes from epoch 1: its producers are the Town Center and the
/// Capitol, made by buildings' techs (`notes/computer_players.md` 3.5.2).
pub(super) fn candidate(world: &World<'_>, tech: &Tech) -> bool {
    if tech.id <= 0 || tech.id == EXCLUDED_TECH || tech.object >= 0 {
        return false;
    }
    let producers = &tech.producers[..usize::from(tech.producer_count)];
    let found = producers.iter().any(|producer| {
        let Ok(class) = u16::try_from(*producer) else { return false };
        let citizen_class = CITIZEN_CLASSES.contains(producer);
        let made_by = world.rules.classes.get(usize::from(class)).map(|c| c.tech_id);
        let made = made_by.and_then(|id| crate::techs::find(world.rules.techs, id));
        !citizen_class && made.is_some_and(|t| !t.is_epoch())
    });
    assert!(tech.object < 0, "only techs that make nothing reach the producers");
    assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
    found
}

/// Whether `player` may research the tech at `position` now: not researched, and the computer
/// player's `CanBuildTech`.
fn may_research(world: &World<'_>, player: u8, position: u16) -> bool {
    let tech = world.rules.techs[usize::from(position)];
    // `AttemptRandomResearch` asks slot 21 with the tech's first producer (`FUN_0042e31f(0)`),
    // a count of 1, the price, the limited units' mode 3 and no message.
    let producer = tech.producers[..usize::from(tech.producer_count)].first();
    let producer = producer.and_then(|p| u16::try_from(*p).ok());
    let buildable = (0..i32::from(EPOCH_COUNT)).contains(&tech.id)
        || (tech.kind != crate::techs::POWER_KIND
            && world
                .can_build_tech(player, (&tech, producer), 1, true, crate::can_build::Limited::Both)
                .is_ok());
    let may = !world.researched(player, position) && buildable;
    assert!(usize::from(position) < world.rules.techs.len(), "a tech of the tree");
    assert!(player != 0, "the world researches nothing");
    may
}

/// A computer player's `CanBuildTech` (004302e9, the override of `EEPlayer`'s slot 21): an
/// epoch's id (0 to 13) passes outright; any other tech must pass the player's own test (the
/// port's `World::available`) and must not be a power (kind 5), so the computer never
/// researches powers itself.
pub(super) fn can_build_tech(world: &World<'_>, player: u8, tech: &Tech) -> bool {
    if (0..i32::from(EPOCH_COUNT)).contains(&tech.id) {
        return true;
    }
    let can = tech.kind != crate::techs::POWER_KIND && world.available(player, tech);
    assert!(!can || tech.kind != crate::techs::POWER_KIND, "never a power");
    assert!(player != 0, "the world builds nothing");
    can
}

/// Whether `player` holds a unit of one of `tech`'s producer classes: the unit manager's record
/// of one is not empty (`FUN_0048f885`, foundations counted).
fn has_producer(world: &World<'_>, player: u8, tech: &Tech) -> bool {
    let producers = &tech.producers[..usize::from(tech.producer_count)];
    let has = producers
        .iter()
        .filter_map(|p| u16::try_from(*p).ok())
        .any(|class| world.record_size(player, class) > 0);
    assert!(player != 0, "the world produces nothing");
    assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
    has
}

/// What `StartQueuedResearch` (004865d3) does with a queued tech, each producer class in turn
/// by the unit manager's record of it (`computer::records`): a class with no record is passed
/// over; a record of no units (all lost) asks for the producer again (`empty`, the walk going
/// on); a record of one unit gives it when it is finished (`+0x340`), whatever it is doing; a
/// longer one the first finished unit in the record's order whose action is Idle (5000) or the
/// garrison's wait (12008); a dead unit left in a record (below) is found as any other. A
/// Citizen producer (0x20, 0x1e0) queues the object the tech makes, which no queued tech does
/// (research and epochs make none). The port's queues have a bound (`crate::queues`), which a
/// unit must have room under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    /// Started at this building.
    At(u32),
    /// The tech's object queued for a Citizen producer to build: the entry leaves the queue.
    Object(u16),
}

/// The building `tech` starts at, or the object it queues ([`Start`]); `empty` hears each
/// producer class passed whose record is empty, in the walk's order.
fn starter(
    world: &World<'_>,
    player: u8,
    tech: &Tech,
    empty: &mut dyn FnMut(u16),
) -> Option<Start> {
    use crate::behavior::action::IDLE;
    use crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
    use crate::units::{CITIZEN, FEMALE_CITIZEN};
    let producers = &tech.producers[..usize::from(tech.producer_count)];
    for class in producers.iter().filter_map(|p| u16::try_from(*p).ok()) {
        // The producer's own tech node: a class with none is passed over.
        if super::build::tech_of(world, class).is_none() {
            continue;
        }
        if class == CITIZEN || class == FEMALE_CITIZEN {
            if let Ok(object) = u16::try_from(tech.object) {
                return Some(Start::Object(object));
            }
            continue;
        }
        if !world.record_made(player, class) {
            continue;
        }
        let size = world.record_size(player, class);
        if size == 0 {
            empty(class);
            continue;
        }
        let mut record = world.record(player, class).filter_map(|id| world.unit(id));
        let found = if size < 2 {
            record.next().filter(|u| !u.foundation)
        } else {
            record.find(|u| {
                let waiting = u.action == IDLE || u.action == WAIT_FOR_GARRISON_COST;
                waiting && !u.foundation
            })
        };
        if let Some(unit) = found {
            assert!(unit.owner == player, "its own building");
            // Not necessarily alive: `RegisterAllPlayerUnits` (0048fab5) registers every unit
            // of the player's list, the dead that wait for deletion too, and nothing takes them
            // out again, since a unit leaves its record only as it dies. So a trigger that
            // removes a building and then switches its owner's computer player back on (A
            // Change of Heart's trigger 16) leaves it alone in its record, and the one-unit
            // branch, which asks only `+0x340`, starts the tech there ([`World::research_at`]).
            assert!(!unit.foundation, "a finished building");
            return Some(Start::At(unit.id));
        }
    }
    assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
    None
}

/// What a walk of the queues asks of the build and unit managers, after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// A research tech's producer whose record is empty, asked for again.
    Producer(u16),
    /// An epoch's producer whose record is empty: the advance is ended and timed again.
    Epoch,
    /// The object a tech makes, for a Citizen producer (`QueueBuilding(object, 0, 0)`).
    Object(u16),
}

/// The asks one walk can make: every queued tech's producers.
const ASKS_MAX: usize = QUEUED_MAX * crate::techs::PRODUCERS_MAX;

impl Computers<'_> {
    /// The research manager's update, every think.
    pub(super) fn research(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        assert_ne!(player, 0, "the world does not research");
        if computer.research_ms == u32::MAX {
            computer.research_ms = self.research_after(now);
        }
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        if world.research[usize::from(player)].epoch != epoch {
            self.rebuild(world, player, epoch);
        }
        let queued = world.research[usize::from(player)].queued;
        let mut asks = [Ask::Epoch; ASKS_MAX];
        let mut count = 0usize;
        start_queued(world, player, epoch, &mut |ask| {
            crate::room::push("techs to ask for", &mut asks, &mut count, ask);
        });
        for ask in asks[..count].iter().copied() {
            self.ask(computer, world, ask);
        }
        assert!(world.research[usize::from(player)].queued <= queued, "starting only removes");
        if computer.research_ms < now {
            if Self::on(computer, 2) {
                self.attempt(computer, world);
            }
            computer.research_ms = self.research_after(now);
        }
        assert!(computer.research_ms != u32::MAX, "the timer is armed");
        assert_eq!(world.research[usize::from(player)].epoch, epoch, "built for the epoch");
    }

    /// Does what a walk of the queues asked ([`Ask`], `StartQueuedResearch` 004865d3): a
    /// research tech's producer with an empty record is queued when it is a building (class
    /// slot 0x54), else requested (`RequestUnits(p, 1, 0, 0)`); an epoch's ends the advance
    /// (`+0x78` cleared) and marks the epoch to be timed again (`+0x79`); a Citizen's object is
    /// queued.
    fn ask(&self, computer: &mut Computer, world: &World<'_>, ask: Ask) {
        match ask {
            Ask::Producer(class) => {
                let kind = world.rules.classes.get(usize::from(class)).filter(|c| c.present);
                if kind.is_some_and(crate::units::is_building) {
                    Self::queue_building(computer, world, class, (false, false));
                } else {
                    self.request_units(computer, world, (class, 1));
                }
            }
            Ask::Epoch => (computer.advancing, computer.retime) = (false, true),
            Ask::Object(object) => {
                Self::queue_building(computer, world, object, (false, false));
            }
        }
        assert!(ask != Ask::Epoch || computer.retime, "marked to be timed again");
        assert!(usize::from(computer.request_count) <= super::REQUESTS_MAX, "a bounded list");
    }

    /// The next random research time (`SetNextRandomResearchTime` 00486924).
    fn research_after(&self, now: u32) -> u32 {
        // `GetResearchIntervalModifier` (0043118f) on the stack, `fimul` the seconds, stored
        // and rounded (`fistp`), disassembled; the port keeps a second at least.
        let seconds = self.modifier_x87(23)
            * crate::scalar::X87::load_double(f64::from(self.attributes[15].first.max(1)));
        let seconds = seconds.store().clamp(1.0, 1.0e6);
        let rounded = u32::try_from(crate::scalar::round_ties_even(seconds)).unwrap_or(1);
        let interval = rounded.max(1).saturating_mul(1000);
        assert!(interval >= 1000, "a second at least");
        let after = now.saturating_add(interval).min(u32::MAX - 1);
        assert!(after > now || now >= u32::MAX - 1, "ahead");
        after
    }

    /// Rebuilds the candidates for `epoch` (`FUN_00485c17`): the epochs from `epoch` down to
    /// the first, each in the tree's order, keeping those the test passes and not researched.
    fn rebuild(&self, world: &mut World<'_>, player: u8, epoch: u8) {
        let mut research = world.research[usize::from(player)];
        research.count = 0;
        research.candidates = [0; CANDIDATES_MAX];
        let techs = world.rules.techs;
        for current in (0..=epoch.min(EPOCH_COUNT - 1)).rev() {
            for (position, tech) in techs.iter().enumerate() {
                let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
                let wanted = tech.epoch == current
                    && tech.id > i32::from(EPOCH_COUNT)
                    && !world.researched(player, position)
                    && candidate(world, tech);
                if wanted {
                    let held = usize::from(research.count);
                    crate::room::place("techs to choose from", held, CANDIDATES_MAX);
                    research.candidates[usize::from(research.count)] = position;
                    research.count += 1;
                }
            }
        }
        assert!(
            research.candidates[..usize::from(research.count)]
                .iter()
                .all(|p| !world.researched(player, *p)),
            "none researched"
        );
        research.epoch = epoch;
        world.research[usize::from(player)] = research;
        assert!(usize::from(research.count) <= CANDIDATES_MAX, "a bounded list");
        assert!(epoch < EPOCH_COUNT, "an epoch");
    }

    /// `QueueResearch`'s producer (00485f57): when the unit manager has a record of none of
    /// `tech`'s producer classes (`FUN_0048f8af`: a record made, even one left empty), the first producer that is not a Town Center or Capitol (0x23, 0x29) and has a
    /// class is asked for, a building queued (`QueueBuilding(p, 0, 0)`, class slot 0x54) or else
    /// a unit requested (`RequestUnits(p, 1)`), whatever comes of it. Returns whether the tech
    /// is then filed: with a record, or a producer asked for.
    pub(super) fn producer_asked(
        &self,
        computer: &mut Computer,
        world: &World<'_>,
        tech: &Tech,
    ) -> bool {
        let player = computer.player;
        let producers = &tech.producers[..usize::from(tech.producer_count)];
        let classes = producers.iter().filter_map(|p| u16::try_from(*p).ok());
        let recorded = classes.clone().any(|class| world.record_made(player, class));
        if recorded {
            return true;
        }
        for class in classes.filter(|c| *c != 0x23 && *c != 0x29) {
            let Some(kind) = world.rules.classes.get(usize::from(class)).filter(|c| c.present)
            else {
                continue;
            };
            if crate::units::is_building(kind) {
                Self::queue_building(computer, world, class, (false, false));
            } else {
                self.request_units(computer, world, (class, 1));
            }
            assert!(usize::from(class) < world.rules.classes.len(), "a class");
            return true;
        }
        assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
        false
    }

    /// The random research (`FUN_004858d9`); returns the tech queued. The chosen tech leaves
    /// the candidates once priced, filed or not.
    fn attempt(&self, computer: &mut Computer, world: &mut World<'_>) -> Option<u16> {
        let player = computer.player;
        let mut research = world.research[usize::from(player)];
        let count = usize::from(research.count);
        let techs = world.rules.techs;
        let chosen = research.candidates[..count].iter().copied().find(|p| {
            may_research(world, player, *p) && gathering_upgrade(world, &techs[usize::from(*p)])
        });
        let chosen = chosen.or_else(|| {
            super::selector::shuffle(world, &mut research.candidates[..count]);
            world.research[usize::from(player)] = research;
            research.candidates[..count].iter().copied().find(|p| {
                may_research(world, player, *p)
                    && has_producer(world, player, &techs[usize::from(*p)])
            })
        })?;
        let tech = techs[usize::from(chosen)];
        assert!(tech.object < 0, "a research tech");
        assert!(may_research(world, player, chosen), "one it may research");
        let stockpile = world.player(player)?.stockpile;
        // The tech's price with what it still needs (`SumCosts` 005bbc04, `crate::tech_costs`),
        // each amount through the player's cost hook (`AttemptRandomResearch` 004858d9 calls
        // slot 27), strictly below the stock (`FUN_0046d68f`, `setl` at 0046d6a5).
        let costs = world.adjusted(player, &world.sum_costs(player, tech.id));
        if !RESOURCES.into_iter().all(|slot| costs[slot] < stockpile[slot]) {
            return None;
        }
        let filed = candidate(world, &tech) && self.producer_asked(computer, world, &tech);
        if filed {
            crate::room::place("techs queued", usize::from(research.queued), QUEUED_MAX);
            research.queue[usize::from(research.queued)] = chosen;
            research.queued += 1;
            // A research tech's cost joins the demand as it is filed (`QueueResearch` 00485f57).
            super::demand::add(computer, world, &tech, 1);
        }
        let at =
            research.candidates[..count].iter().position(|p| *p == chosen).expect("a candidate");
        research.candidates.copy_within(at + 1..count, at);
        research.candidates[count - 1] = 0;
        research.count -= 1;
        world.research[usize::from(player)] = research;
        assert!(usize::from(research.count) < count, "taken from the candidates");
        assert!(!filed || research.queue[..usize::from(research.queued)].contains(&chosen));
        filed.then_some(chosen)
    }
}

/// The queue a tech waits in (`QueueResearch` 00485f57, disassembled at 0048604f..004860ac):
/// an epoch's tech in the queue of the epoch before it.
pub(super) fn queue_of(tech: &Tech) -> Option<u8> {
    let queue = if tech.is_epoch() {
        u8::try_from(tech.id - 1).ok().filter(|e| *e < EPOCH_COUNT)
    } else {
        // A research tech by its id, `id / 1000 - 1` (as `build::queue_epoch`), so a tech whose
        // thousands name a later epoch than its node's waits for it, and pulls the epoch
        // (`FUN_00485ef7`). An id with no queue there (below 1000, which the original files out
        // of its fourteen) takes the node's epoch **[port]**.
        super::build::queue_epoch(tech.id).or(Some(tech.epoch)).filter(|e| *e < EPOCH_COUNT)
    };
    assert!(queue.is_none_or(|q| q < EPOCH_COUNT), "one of the fourteen queues");
    assert!(!tech.is_epoch() || tech.id >= 0, "an epoch's id");
    queue
}

/// Queues the epoch at tech `position` at the front of its queue (`QueueResearch` 00485f57,
/// asked by `AttemptEpochAdvance` 0046c966), once the caller has made the filing tests (the
/// candidate test and a Town Center's or Capitol's record, [`Computers::producer_asked`]).
pub(super) fn queue_epoch(world: &mut World<'_>, player: u8, position: u16) {
    let mut research = world.research[usize::from(player)];
    let queued = usize::from(research.queued);
    // An epoch still waiting when its advance was ended ([`Ask::Epoch`]) is filed twice in the
    // original, whose second copy starts nothing; once here.
    if research.queue[..queued].contains(&position) {
        return;
    }
    crate::room::place("techs queued", queued, QUEUED_MAX);
    research.queue.copy_within(0..queued, 1);
    research.queue[0] = position;
    research.queued += 1;
    world.research[usize::from(player)] = research;
    assert!(world.rules.techs[usize::from(position)].is_epoch(), "an epoch's tech");
    assert!(usize::from(research.queued) <= QUEUED_MAX, "a bounded queue");
}

/// Starts at most one queued research (`Update`'s walk and `FUN_004865d3`): the queues of
/// epochs 0 up to `epoch`, each in order; the first that starts leaves the queue. `ask` hears what the walk asks of the other
/// managers ([`Ask`]), in order, for the caller to do after the walk, which nothing they do
/// changes. Returns the tech started.
fn start_queued(
    world: &mut World<'_>,
    player: u8,
    epoch: u8,
    ask: &mut dyn FnMut(Ask),
) -> Option<u16> {
    let mut research = world.research[usize::from(player)];
    let techs = world.rules.techs;
    let mut started = None;
    'epochs: for current in 0..=epoch.min(EPOCH_COUNT - 1) {
        for at in 0..usize::from(research.queued) {
            let position = research.queue[at];
            let tech = techs[usize::from(position)];
            if queue_of(&tech) != Some(current) {
                continue;
            }
            // The node is asked first (004865f3..00486606): a tech researched since it was filed
            // is no longer available (`+4`, 005bef72), so it is passed over and stays here. One
            // is filed again while its first copy is still researched, as a new epoch's
            // candidates list every tech not yet done.
            if !world.available(player, &tech) || world.researched(player, position) {
                continue;
            }
            let is_epoch = tech.is_epoch();
            let mut empty = |class| ask(if is_epoch { Ask::Epoch } else { Ask::Producer(class) });
            match starter(world, player, &tech, &mut empty) {
                Some(Start::At(building)) => {
                    // The entry leaves whatever the building answers (005e8908): a tech being
                    // researched, its node closed (`+0x1d`), starts nothing. A body left in its
                    // record answers as the living do, into a queue that never runs.
                    let index = world.index_of(building).expect("a building just found");
                    let alive = world.units()[crate::map::index(index)].alive;
                    if alive {
                        world.order_research(player, building, tech.id);
                    } else {
                        world.research_at(player, index, tech.id);
                    }
                    started = Some((at, Some(position)));
                    break 'epochs;
                }
                Some(Start::Object(object)) => {
                    ask(Ask::Object(object));
                    started = Some((at, Some(position)));
                    break 'epochs;
                }
                None => {}
            }
        }
    }
    let (at, position) = started?;
    let queued = usize::from(research.queued);
    research.queue.copy_within(at + 1..queued, at);
    research.queue[queued - 1] = 0;
    research.queued -= 1;
    world.research[usize::from(player)] = research;
    assert!(usize::from(research.queued) < queued, "one left the queue");
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    position
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{CANDIDATES_MAX, Research, queue_of, raises_gathering};

    /// A research tech waits in the queue its id names (`QueueResearch` 00485f57: `id / 1000 -
    /// 1`), not its node's epoch; an epoch's tech in the one before it; an id below 1000 in its
    /// node's epoch (the port's).
    #[test]
    fn research_queues_follow_tech_ids() {
        let tech = |id: i32, epoch: u8| crate::techs::Tech { id, epoch, ..Default::default() };
        assert_eq!(queue_of(&tech(5042, 2)), Some(4), "its thousands, not its node");
        assert_eq!(queue_of(&tech(3001, 2)), Some(2), "the same when they agree");
        assert_eq!(queue_of(&tech(7, 0)), Some(6), "an epoch in the one before");
        assert_eq!(queue_of(&tech(500, 3)), Some(3), "no thousands: the node's");
    }

    /// The first pass of the random research (`FUN_004858d9`) compares the effect's attribute
    /// with 0x1a, 0x1b, 0x1c, 0x1d, 0x20, 0x21 and 0x1f, never 0x1e; the port once took the
    /// whole range 0x1a..=0x21.
    #[test]
    fn the_gather_pass_skips_attribute_0x1e() {
        let taken: [bool; 10] =
            core::array::from_fn(|i| raises_gathering(0x19 + i32::try_from(i).unwrap()));
        let expected = [false, true, true, true, true, false, true, true, true, false];
        assert_eq!(taken, expected, "0x19 to 0x22");
    }

    /// The research survives its words, and a position past the tree or a count past the list
    /// is refused.
    #[test]
    fn research_round_trips() {
        let mut research = Research { epoch: 3, count: 3, queued: 1, ..Research::default() };
        research.candidates[..3].copy_from_slice(&[7, 2, 5]);
        research.queue[0] = 9;
        assert_eq!(Research::from_words(&research.words(), 10), Some(research));
        assert_eq!(Research::from_words(&research.words(), 9), None, "9 is past the tree");
        let mut words = research.words();
        words[0] = 3 | u32::try_from(CANDIDATES_MAX + 1).unwrap() << 16;
        assert_eq!(Research::from_words(&words, 10), None, "too many candidates");
        let unbuilt = Research::default();
        assert_eq!(Research::from_words(&unbuilt.words(), 0), Some(unbuilt), "before a rebuild");
    }

    /// `StartQueuedResearch` (004865d3) with the producer's record left empty by its loss: a
    /// research tech asks for the producer again, a building queued, and stays in the research
    /// queue; an epoch ends the advance and marks the epoch to be timed again (`+0x78`
    /// cleared, `+0x79` set). A producer never recorded is passed over and asks nothing.
    #[test]
    fn an_empty_record_asks_for_its_producer_again() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[4].unit_class = 2;
        fixture.techs.insert(
            0,
            crate::techs::Tech {
                id: 1,
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            },
        );
        let mut world = fixture.world(5);
        let attributes = [super::super::Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster = super::super::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [None; 4],
        };
        let medium = super::super::Difficulty::Medium;
        let computers = super::super::Computers::new(&world, 1 << 1, &attributes, roster, medium);
        let position = |world: &crate::world::World<'_>, id| {
            u16::try_from(world.rules.techs.iter().position(|t| t.id == id).unwrap()).unwrap()
        };
        let (epoch, other) = (position(&world, 1), position(&world, 9100));
        let mut asked = std::vec::Vec::new();
        computers.start(&mut world);
        let mut research = world.research[1];
        research.queue[0] = other;
        research.queued = 1;
        world.research[1] = research;
        let started = super::start_queued(&mut world, 1, 13, &mut |a| asked.push(a));
        assert_eq!((started, asked.len()), (None, 0), "no record: passed over, nothing asked");
        let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        world.remove(world.index_of(center).unwrap());
        assert!(world.record_made(1, 4) && world.record_size(1, 4) == 0, "made, empty");
        let started = super::start_queued(&mut world, 1, 13, &mut |a| asked.push(a));
        assert_eq!(started, None, "nothing started");
        assert_eq!(asked, [super::Ask::Producer(4)], "the producer asked for");
        assert_eq!(world.research[1].queued, 1, "the tech waits");
        let mut computer = computers.computer(&world, 1);
        computer.advancing = true;
        computers.ask(&mut computer, &world, asked[0]);
        assert_eq!(computer.request_count, 1, "the town center queued");
        assert!(computer.requests[0].building && computer.requests[0].class == 4);
        super::queue_epoch(&mut world, 1, epoch);
        assert_eq!(world.research[1].queued, 2, "the epoch before the tech");
        asked.clear();
        super::start_queued(&mut world, 1, 13, &mut |a| asked.push(a));
        assert_eq!(asked, [super::Ask::Epoch, super::Ask::Producer(4)], "the epoch first");
        computers.ask(&mut computer, &world, asked[0]);
        assert!(!computer.advancing && computer.retime, "the advance ended, to be timed again");
    }

    /// A queued tech researched since it was filed is passed over and stays in the queue
    /// (`StartQueuedResearch` 004865d3 asks its node first, 00486601, and
    /// `EETechTreeNode::IsAvailable` 005bef72 refuses a researched one), and the walk goes on to
    /// the next, which starts. Before, the port took the researched one off the queue and ended
    /// the walk there, so that the next waited for another.
    #[test]
    fn a_tech_researched_since_stays_queued_and_holds_nothing_up() {
        let mut fixture = crate::world::tests::Fixture::new();
        let done = *fixture.techs.iter().find(|t| t.id == 9100).unwrap();
        let after = fixture.techs.iter().position(|t| t.id == 9100).unwrap() + 1;
        let next = crate::techs::Tech {
            id: 9101,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            build_milliseconds: 1000,
            ..done
        };
        fixture.techs.insert(after, next);
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 5000, 5000, 5000, 5000, 5000]);
        world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        let attributes = [super::super::Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster = super::super::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [None; 4],
        };
        let medium = super::super::Difficulty::Medium;
        let computers = super::super::Computers::new(&world, 1 << 1, &attributes, roster, medium);
        computers.start(&mut world);
        let position =
            |id| u16::try_from(world.rules.techs.iter().position(|t| t.id == id).unwrap()).unwrap();
        let (done, next) = (position(9100), position(9101));
        assert!(world.grant(1, 9100), "researched");
        (world.research[1].queue[0], world.research[1].queue[1]) = (done, next);
        world.research[1].queued = 2;
        let started = super::start_queued(&mut world, 1, 13, &mut |_| {});
        assert_eq!(started, Some(next), "the walk goes past it");
        let research = world.research[1];
        assert_eq!((research.queued, research.queue[0]), (1, done), "it stays");
        assert_eq!(super::start_queued(&mut world, 1, 13, &mut |_| {}), None, "for good");
        assert_eq!(world.research[1].queued, 1, "nothing else leaves");
    }

    /// A lone finished producer whose queue holds thirty citizens still starts a research tech
    /// or the epoch (`StartQueuedResearch` 004865d3 asks only that it is finished, and the
    /// original's queue has no bound), and the epoch leaves the research queue for a place
    /// far past five. Before, the port kept five places and one for the epoch.
    #[test]
    fn a_lone_producer_with_a_long_queue_starts_research() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.techs.insert(
            0,
            crate::techs::Tech {
                id: 1,
                epoch: 1,
                build_milliseconds: 1000,
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            },
        );
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 5000, 5000, 5000, 5000, 5000]);
        let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        for _ in 0..30 {
            world.order_train(1, center, 2);
        }
        // A computer player's unit manager records the center (`computer::records`).
        let attributes = [super::super::Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster = super::super::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [None; 4],
        };
        let medium = super::super::Difficulty::Medium;
        let computers = super::super::Computers::new(&world, 1 << 1, &attributes, roster, medium);
        computers.start(&mut world);
        let position = |id| world.rules.techs.iter().position(|t| t.id == id).unwrap();
        let (epoch, other) = (position(1), position(9100));
        let starter = |world: &crate::world::World<'_>, at: usize| {
            super::starter(world, 1, &world.rules.techs[at], &mut |_| panic!("none empty"))
        };
        let at = Some(super::Start::At(center));
        assert_eq!(starter(&world, other), at, "an ordinary tech finds room");
        assert_eq!(starter(&world, epoch), at, "and the epoch");
        super::queue_epoch(&mut world, 1, u16::try_from(epoch).unwrap());
        assert_eq!(world.research[1].queued, 1, "the epoch queued");
        let started = super::start_queued(&mut world, 1, 0, &mut |_| panic!("nothing asked"));
        assert_eq!(started, Some(u16::try_from(epoch).unwrap()));
        assert_eq!(world.research[1].queued, 0, "it left the research queue");
        assert_eq!(world.unit(center).unwrap().queue_length, 31, "the epoch's place, past five");
    }

    /// A building removed and then registered again while its body waits for deletion, as A
    /// Change of Heart's trigger 16 does (it removes units, then switches the computer players
    /// on: `RegisterAllPlayerUnits` 0048fab5 walks the player's list, the dead included), is
    /// the lone unit of its record, and `StartQueuedResearch` (004865d3), which asks a lone
    /// unit only whether it is finished, starts the queued tech there: the entry leaves the
    /// research queue, the tech is paid and queued as at a living building, in a queue that
    /// never runs, and its node stays closed, so it is never queued again (`World::research_at`). Before, the port asserted the
    /// building alive and the game panicked.
    #[test]
    fn a_dead_building_left_in_its_record_takes_the_research() {
        let mut fixture = crate::world::tests::Fixture::new();
        let priced = fixture.techs.iter().position(|t| t.id == 9100).unwrap();
        fixture.techs[priced].costs = [0, 0, 100, 50, 0, 0, 0];
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 5000, 5000, 5000, 5000, 5000]);
        let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        let attributes = [super::super::Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster = super::super::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [None; 4],
        };
        let medium = super::super::Difficulty::Medium;
        let computers = super::super::Computers::new(&world, 1 << 1, &attributes, roster, medium);
        computers.start(&mut world);
        assert_eq!(world.record_size(1, 4), 1, "the center recorded");
        let index = world.index_of(center).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        assert_eq!(world.record_size(1, 4), 0, "it left its record as it died");
        world.set_computer_active(1, false);
        world.set_computer_active(1, true);
        assert_eq!(world.record(1, 4).collect::<std::vec::Vec<_>>(), [center], "back, dead");
        let other = world.rules.techs.iter().position(|t| t.id == 9100).unwrap();
        let other = u16::try_from(other).unwrap();
        let mut research = world.research[1];
        research.queue[0] = other;
        research.queued = 1;
        world.research[1] = research;
        let stockpile = world.player(1).unwrap().stockpile;
        let tech = world.rules.techs[usize::from(other)];
        let price = world.research_price_at(1, &tech, Some(4));
        assert!(price.iter().any(|p| *p > 0), "a tech with a price");
        let started = super::start_queued(&mut world, 1, 13, &mut |_| panic!("nothing asked"));
        assert_eq!(started, Some(other), "started at the dead center");
        assert_eq!(world.research[1].queued, 0, "it left the research queue");
        let mut paid = stockpile;
        for (slot, cost) in paid.iter_mut().zip(world.adjusted(1, &price)) {
            *slot -= cost;
        }
        assert_eq!(world.player(1).unwrap().stockpile, paid, "paid as at a living building");
        let body = world.unit(center).unwrap();
        assert_eq!(world.queue(body), [crate::units::Item::Research(other)], "queued at the body");
        assert!(world.research_queued(1, other), "its node closed");
        assert!(!world.researched(1, other), "and never researched");
        // Queued again, it starts nothing more: the node stays closed.
        let mut research = world.research[1];
        research.queue[0] = other;
        research.queued = 1;
        world.research[1] = research;
        super::start_queued(&mut world, 1, 13, &mut |_| panic!("nothing asked"));
        assert_eq!(world.player(1).unwrap().stockpile, paid, "paid once");
        assert_eq!(world.unit(center).unwrap().queue_length, 1, "queued once");
        // A unit a training request starts there is paid for and queued as well (`TrainRequest`
        // 0049014f asks only `+0x340`; `World::train_at`).
        let kind = world.rules.classes[2];
        let tech = *crate::techs::find(world.rules.techs, kind.tech_id).unwrap();
        let price = world.adjusted(1, &world.price_at(1, 2, &tech, Some(4)));
        let index = world.index_of(center).unwrap();
        world.train_at(1, index, 2);
        for (slot, cost) in paid.iter_mut().zip(price) {
            *slot -= cost;
        }
        assert_eq!(world.player(1).unwrap().stockpile, paid, "the unit paid for");
        let queued = [crate::units::Item::Research(other), crate::units::Item::Unit(2)];
        assert_eq!(world.queue(world.unit(center).unwrap()), queued, "and queued at the body");
    }
}

//! Military aid to allies (`EECPMilitaryAidPackage`, `FUN_00474e85`, `FUN_0047793a`,
//! `FUN_00480c7f`; `notes/computer_players.md` 5.4.3), read in the decompilation.
//!
//! Each defence update, after the intelligence, the commander first walks its packages
//! (`FUN_0047793a`): a package due re-sends (`FUN_00480c7f`): its town's threat is measured
//! again, and the next re-send is 20 s away while the threat is above attribute 69 (0.1), 35 s
//! when it is not or the package has no group left. A package is kept while its threat is
//! above attribute 69 with a group alive, or until its expiry: now plus attribute 114 by
//! difficulty, in minutes, for a computer ally, none for a human one. The commander's next look
//! is the soonest re-send, at most 30 s away.
//!
//! Then the aid itself (`FUN_00474e85`): one raw draw, rounded to 0 or 1, picks one of two fixed
//! orders of the ally list (`FUN_0040cfc7`); walked from the back, the first ally with a
//! threatened town (`FindMostThreatenedTown`, else its last town with more than two members)
//! that has no package yet, while there is room for defenders, gets a package and a defence
//! group sized against the town's leading threat (attribute 87's range, held to the room).
//! As read, attribute 69 does not hold this back: the test passes for any ally we are at peace
//! with. One package per update.
//!
//! Before the aid, the player's own towns (`FUN_004751f1`, 5.4.4): each with no package gets
//! one and a defence group, against the town's leading threat or else a hostile player drawn at
//! random, while there is room. A package at our own town is kept while its group lives.
//!
//! A re-send above attribute 69 puts the package in mode 1 and reinforces it (`FUN_0048098a`):
//! with fewer sub-groups than the hostile armies `ListHostileArmiesNearTown` lists (at most three;
//! `computer::town_threat`), or at our own town fewer than twice as many while their weights
//! outweigh ours, and its expiry passed, another group is sent and the expiry re-armed; then
//! its sub-groups near the town take posts at the hull's vertices nearest those armies
//! (`FUN_00480eff`). Back below it, mode 1 stands down (`FUN_00480bcc`): a sub-group posted at
//! the town takes task mode 2, any other leaves its task. A package dropped lets its sub-groups
//! leave their tasks (`FUN_00481248`); the groups live on.
//!
//! The allies are the player's list (`+0x884`, [`World::allies_of`]).
//!
//! Stand-ins, each marked: a package lists at most [`PACKAGE_IDS_MAX`] sub-groups; modes 2 and 3 are not
//! entered (nothing read enters them); a player keeps at most [`PACKAGES_MAX`] packages, and its
//! own-town, aid and attack groups share the [`GROUPS_MAX`] slots; a defence group takes sea
//! units only when the town is near water (`+0x98`). The packages stand in the order of the
//! commander's map (`+4`), by their towns' ids. In a world whose towns are rebuilt rather than
//! listed (tests), towns have no ids and are found again by their centre within 16 tiles.

use super::groups::{self, GROUPS_MAX, Mission};
use super::towns::{POINTS_MAX, TOWNS_MAX, Town};
use super::{Computer, Computers, Difficulty};
use crate::world::{PLAYER_COUNT_MAX, World};

/// Packages one player keeps at most **[port: the original's map grows]**: one a town, so every
/// town a player can have ([`TOWNS_MAX`]) and as many of its allies'. Past it the game stops.
pub const PACKAGES_MAX: usize = 2 * TOWNS_MAX;
/// The packages a player's fixed words hold, and the ids each one's do; the further ones follow
/// them ([`words`]), so few save and hash as they did when these were the limits.
const PACKAGES_HEAD: usize = 16;
const IDS_HEAD: usize = 16;
/// Words one package saves as, before its further ids.
const PACKAGE_WORDS: usize = 6 + IDS_HEAD;
/// Where a package's first word counts its further ids, and a player's first package's the
/// further packages: six bits each, the mode's bit above them, then the ids' count's seventh
/// bit and the packages' seventh and eighth.
const FAR_IDS_BIT: u32 = 8;
const FAR_PACKAGES_BIT: u32 = 14;
const FAR_IDS_HIGH_BIT: u32 = 21;
const FAR_PACKAGES_HIGH_BIT: u32 = 22;
const _: () = assert!(PACKAGE_IDS_MAX - IDS_HEAD < 128 && PACKAGES_MAX - PACKAGES_HEAD < 256);
/// The commander's look with packages, at most (`FUN_0047793a` starts from 30000).
pub const LOOK_MS: u32 = 30_000;
/// Re-send delays: threatened, not, and with no group (`FUN_0048149d`, `FUN_004813ae`).
const THREATENED_MS: u32 = 20_000;
const CALM_MS: u32 = 35_000;
/// A town is found again within this many tiles of its centre, squared (the 16-tile reach).
const TOWN_REACH_SQUARED: f32 = 256.0;
/// A listed sub-group farther than this, squared, from the town's hull is left where it is
/// (0x4b0), and one no farther than this from its post is there (0x90).
const NEAR_TOWN: i64 = 1200;
const AT_POST: i64 = 144;
const _: () = assert!(THREATENED_MS < LOOK_MS && LOOK_MS < CALM_MS);

/// Sub-groups one package lists at most (port-only bound: the original's vector grows). A
/// sub-group at a guard post files itself each time it takes one, so an id may be there twice,
/// and the sub-groups a player has are no bound. Nine were seen.
pub const PACKAGE_IDS_MAX: usize = 128;

/// One package: the ally, the town it covers (its id, and its centre's tile), the town's threat,
/// the sub-groups sent, whether it is threatened (mode 1), its timers and the player it defends
/// against (`+0x20`, `+0x28`, `+0x14`, `+0x24`, `+0x04`, `+0x2c`, `+0x30`, `+0x34`, `+0x38`).
#[derive(Clone, Copy, PartialEq)]
pub struct Package {
    /// 0 for a free slot.
    pub ally: u8,
    /// The sub-groups' ids (`SubGroup::id`) in the order sent; the first 0 ends the list.
    pub ids: [u32; PACKAGE_IDS_MAX],
    /// The town's id (`+0x74` of it), by which the commander's map keeps the package; 0 in a
    /// world whose towns are rebuilt.
    pub town_id: u32,
    pub town: (u16, u16),
    pub threat: f32,
    /// Mode 1 (`+0x2c`): the threat was last above attribute 69; mode 0 otherwise.
    pub threatened: bool,
    pub next_ms: u32,
    pub expiry_ms: u32,
    /// The threatening player (`+0x38`, set as the package is made: the town's leading threat,
    /// else a hostile player drawn), whom every defence group it sends is made against.
    pub enemy: u8,
}

/// What it holds, without the room left.
impl core::fmt::Debug for Package {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(usize::from(self.ally) < PLAYER_COUNT_MAX, "a player slot");
        assert!(self.listed().len() <= PACKAGE_IDS_MAX, "a bounded list");
        f.debug_struct("Package")
            .field("ally", &self.ally)
            .field("ids", &self.listed())
            .field("town_id", &self.town_id)
            .field("town", &self.town)
            .field("threat", &self.threat)
            .field("threatened", &self.threatened)
            .field("next_ms", &self.next_ms)
            .field("expiry_ms", &self.expiry_ms)
            .field("enemy", &self.enemy)
            .finish()
    }
}

impl Default for Package {
    /// A free slot.
    fn default() -> Package {
        let free = Package {
            ally: 0,
            ids: [0; PACKAGE_IDS_MAX],
            town_id: 0,
            town: (0, 0),
            threat: 0.0,
            threatened: false,
            next_ms: 0,
            expiry_ms: 0,
            enemy: 0,
        };
        assert!(free.ally == 0, "nobody's");
        assert!(free.listed().is_empty(), "it sends nobody");
        free
    }
}

impl Package {
    /// The ids it lists.
    pub fn listed(&self) -> &[u32] {
        let count = self.ids.iter().take_while(|id| **id != 0).count();
        assert!(self.ids[count..].iter().all(|id| *id == 0), "a packed list");
        assert!(count == 0 || self.ally != 0, "a free slot sends nobody");
        &self.ids[..count]
    }

    /// Adds `id` at the end (`FUN_0040fecc`, a push that looks for no copy). The game stops when
    /// the list is full.
    pub fn push(&mut self, id: u32) {
        assert!(id != 0, "a sub-group's id");
        let count = self.listed().len();
        crate::room::place("groups of an ally's package", count, PACKAGE_IDS_MAX);
        self.ids[count] = id;
        assert_eq!(self.listed().len(), count + 1, "one more");
    }

    /// Keeps the ids `keep` accepts, in order (`RemoveMissingGroups` 00481186).
    pub fn retain(&mut self, mut keep: impl FnMut(u32) -> bool) {
        let before = self.listed().len();
        let mut kept = [0u32; PACKAGE_IDS_MAX];
        let mut count = 0usize;
        for id in self.ids.into_iter().take(before).filter(|id| keep(*id)) {
            kept[count] = id;
            count += 1;
        }
        self.ids = kept;
        assert!(count <= before, "only dropped");
        assert_eq!(self.listed().len(), count, "packed");
    }

    /// Its fields as words, in the order the save and the checksum take them: the first word
    /// holds the ally, how many ids follow the fixed ones, the mode at bit 20 and the enemy from
    /// bit 24; the first [`IDS_HEAD`] ids come last.
    fn words(&self) -> [u32; PACKAGE_WORDS] {
        let far = u32::try_from(self.far_ids().len()).expect("bounded");
        let first = u32::from(self.ally)
            | (far & 0x3f) << FAR_IDS_BIT
            | far >> 6 << FAR_IDS_HIGH_BIT
            | u32::from(self.threatened) << 20
            | u32::from(self.enemy) << 24;
        let mut words = [0u32; PACKAGE_WORDS];
        words[0] = first;
        words[1] = u32::from(self.town.0) << 16 | u32::from(self.town.1);
        words[2] = self.threat.to_bits();
        (words[3], words[4]) = (self.next_ms, self.expiry_ms);
        words[5] = self.town_id;
        words[6..].copy_from_slice(&self.ids[..IDS_HEAD]);
        assert!(usize::from(self.ally) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(self.enemy) < PLAYER_COUNT_MAX, "a player slot");
        assert_eq!(words[3], self.next_ms, "the re-send fourth");
        words
    }

    /// The ids past the fixed words'.
    fn far_ids(&self) -> &[u32] {
        let far = self.listed().get(IDS_HEAD..).unwrap_or_default();
        assert!(far.len() <= PACKAGE_IDS_MAX - IDS_HEAD, "a bounded list");
        assert!(far.is_empty() || self.ids[IDS_HEAD - 1] != 0, "the fixed ones full");
        far
    }

    /// A package from its words, the further ids from `next`; `None` for a slot, a list or a
    /// threat no package holds.
    fn from_words(
        words: [u32; PACKAGE_WORDS],
        next: &mut dyn FnMut() -> Option<u32>,
    ) -> Option<Package> {
        let ally = u8::try_from(words[0] & 0xff).expect("masked");
        let mut ids = [0u32; PACKAGE_IDS_MAX];
        ids[..IDS_HEAD].copy_from_slice(&words[6..]);
        let far = words[0] >> FAR_IDS_BIT & 0x3f | (words[0] >> FAR_IDS_HIGH_BIT & 1) << 6;
        let far = far as usize;
        for id in ids.get_mut(IDS_HEAD..IDS_HEAD + far)? {
            *id = Some(next()?).filter(|id| *id != 0)?;
        }
        let threatened = words[0] >> 20 & 1 == 1;
        let enemy = u8::try_from(words[0] >> 24).expect("shifted");
        let threat = f32::from_bits(words[2]);
        let packed = ids.windows(2).all(|w| w[0] != 0 || w[1] == 0);
        let valid = usize::from(ally) < PLAYER_COUNT_MAX
            && words[0] & 0x00cf_c000 == 0
            && usize::from(enemy) < PLAYER_COUNT_MAX
            && packed
            && threat.is_finite()
            && (0.0..=1.0).contains(&threat)
            && (ally != 0 || (ids[0] == 0 && !threatened));
        if !valid {
            return None;
        }
        let town = (
            u16::try_from(words[1] >> 16).expect("shifted"),
            u16::try_from(words[1] & 0xffff).expect("masked"),
        );
        let package = Package {
            ally,
            ids,
            town_id: words[5],
            town,
            threat,
            threatened,
            next_ms: words[3],
            expiry_ms: words[4],
            enemy,
        };
        assert_eq!(package.words(), words, "the same words back");
        assert!((0.0..=1.0).contains(&package.threat), "a threat");
        assert!(package.ally != 0 || package.listed().is_empty(), "a free slot sends nobody");
        Some(package)
    }
}

/// One player's packages as words, in the order the save and the checksum take them: the first
/// [`PACKAGES_HEAD`] slots, each with its further ids after it, then the further slots up to the
/// last in use, which the first word counts.
pub(crate) fn words(packages: &[Package; PACKAGES_MAX]) -> impl Iterator<Item = u32> + '_ {
    let last = packages.iter().rposition(|p| p.ally != 0).map_or(0, |last| last + 1);
    let far = last.saturating_sub(PACKAGES_HEAD);
    let kept = packages[..PACKAGES_HEAD + far].iter().enumerate();
    assert!(far <= PACKAGES_MAX - PACKAGES_HEAD, "a bounded map");
    assert!(packages[PACKAGES_HEAD + far..].iter().all(|p| p.ally == 0), "none left out");
    kept.flat_map(move |(slot, package)| {
        let mut words = package.words();
        if slot == 0 {
            let far = u32::try_from(far).expect("bounded");
            words[0] |= (far & 0x3f) << FAR_PACKAGES_BIT | far >> 6 << FAR_PACKAGES_HIGH_BIT;
        }
        words.into_iter().chain(package.far_ids().iter().copied())
    })
}

/// One player's packages from [`words`]; `None` for what no game keeps.
pub(crate) fn read(next: &mut dyn FnMut() -> Option<u32>) -> Option<[Package; PACKAGES_MAX]> {
    #[allow(clippy::large_stack_arrays, reason = "one player's packages, read once a load")]
    let mut packages = [Package::default(); PACKAGES_MAX];
    let mut count = PACKAGES_HEAD;
    for (slot, package) in packages.iter_mut().enumerate() {
        if slot >= count {
            break;
        }
        let mut words = [0u32; PACKAGE_WORDS];
        for word in &mut words {
            *word = next()?;
        }
        if slot == 0 {
            let high = words[0] >> FAR_PACKAGES_HIGH_BIT & 3;
            count += (words[0] >> FAR_PACKAGES_BIT & 0x3f | high << 6) as usize;
            words[0] &= !(0x3f << FAR_PACKAGES_BIT | 3 << FAR_PACKAGES_HIGH_BIT);
        }
        *package = Package::from_words(words, next)?;
    }
    let ended = count == PACKAGES_HEAD || packages.get(count - 1).is_some_and(|p| p.ally != 0);
    assert!(count >= PACKAGES_HEAD, "the fixed ones at least");
    assert!(packages.iter().all(|p| p.threat.is_finite()), "finite threats");
    ended.then_some(packages)
}

/// The fixed scramble of a list by one draw (`FUN_0040cfc7`, `notes/computer_players.md`
/// 5.6.1): with `s = k mod n`, for `i = n - 1, n - 3, ...` while `i > 0`, swap `i` with `s` and
/// `i - 1` with `n - s - 1`, then `s = (2(n - s - 1) + 1) mod n`; if `i` ends at 0 and `s` is not,
/// swap 0 with `s`.
pub(crate) fn scramble<T: Copy + Into<u64>>(list: &mut [T], k: u32) {
    let n = list.len();
    if n < 2 {
        return;
    }
    let before: u64 = list.iter().map(|p| (*p).into()).sum();
    let mut s = k as usize % n;
    // The walk steps down by two from n - 1, ending at 0 when n is odd, past it when even.
    let mut i = n - 1;
    for _ in 0..n {
        if i == 0 {
            break;
        }
        let m = n - s - 1;
        list.swap(i, s);
        list.swap(i - 1, m);
        s = (2 * m + 1) % n;
        if i < 2 {
            i = usize::MAX;
            break;
        }
        i -= 2;
    }
    if i == 0 && s != 0 {
        list.swap(0, s);
    }
    assert_eq!(list.iter().map(|p| (*p).into()).sum::<u64>(), before, "a permutation");
    assert!(s < n, "an index");
}

/// A town and its owner's towns' points.
type At<'a> = (&'a Town, &'a [(i32, i32)]);

impl Computers<'_> {
    /// Whether `player` is a human: not one of the computer players.
    pub(super) fn human(&self, player: u8) -> bool {
        let computer = self.mask >> player & 1 == 1;
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(player != 0 || !computer, "the world is no computer");
        !computer
    }

    /// The commander's packages (`FUN_0047793a`), in their map's order: re-send those due, drop
    /// those no longer needed; returns the delay to the next look.
    pub(super) fn update_packages(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) -> u32 {
        let player = usize::from(computer.player);
        let limit = self.attributes[69].third;
        let mut look = LOOK_MS;
        for slot in 0..PACKAGES_MAX {
            if world.aid[player][slot].ally == 0 {
                continue;
            }
            let due = now >= world.aid[player][slot].next_ms;
            let delay = if due { self.resend(computer, world, slot, now) } else { 0 };
            let package = world.aid[player][slot];
            let alive = !package.listed().is_empty();
            // Kept while threatened with a group, while its town is ours with a group, or
            // until it expires.
            let ours = package.ally == computer.player;
            if (package.threat > limit && alive) || (ours && alive) || now < package.expiry_ms {
                if delay != 0 && delay <= look {
                    look = delay;
                }
            } else {
                release(world, computer.player, &package);
                world.aid[player][slot] = Package::default();
            }
        }
        assert!(look > 0 && look <= LOOK_MS, "a look within 30 s");
        assert!(look == LOOK_MS || look == THREATENED_MS, "30 s, or a threatened re-send");
        look
    }

    /// When a package for `ally`'s town made now expires: attribute 114's minutes by difficulty
    /// (115's in a deathmatch) for a computer player (ourselves included), none for a human (`+0x34`, cleared for a
    /// human owner).
    fn expiry(&self, ally: u8, now: u32) -> u32 {
        if self.human(ally) {
            return 0;
        }
        // The loader multiplies the whole minutes (`imul 0xea60`, 00431fd0..0043203c).
        let id = if self.deathmatch { 115 } else { 114 };
        let milliseconds = self.whole_by_difficulty(id).wrapping_mul(60_000).max(0);
        // Set AI Variable writes the milliseconds fields with minutes (cases 114 and 115).
        let slot = super::variables::slot(self.difficulty);
        let direct = if self.deathmatch {
            self.direct.town_guard_deathmatch_ms
        } else {
            self.direct.town_guard_ms
        };
        let milliseconds = direct.map_or(milliseconds, |ms| ms[slot].max(0));
        let expiry = now.saturating_add(u32::try_from(milliseconds).unwrap_or(u32::MAX));
        assert!(expiry >= now, "never in the past");
        assert!(ally != 0, "a player's town");
        expiry
    }

    /// The tasks at the player's own towns (`FUN_004751f1`, then `DefendTown(player, town, 0)`
    /// 004746ad; `notes/computer_players.md` 5.4.4): its towns from the back, each with no
    /// package yet, defended as [`Self::defend_town`] defends one, an existing group re-tasked
    /// first. Returns how many tasks were made.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(super) fn own_towns(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) -> u32 {
        let player = computer.player;
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        let count = super::towns::towns_with_points(world, player, &mut towns, &mut points);
        let mut made = 0u32;
        for town in towns[..count].iter().rev() {
            let packages = &world.aid[usize::from(player)];
            let tasked = packages.iter().any(|p| p.ally == player && covers(world, p, town));
            if !tasked && self.defend_town(computer, world, (town, &points), true, now).is_some() {
                made += 1;
            }
        }
        assert!(count <= TOWNS_MAX, "a bounded list");
        assert!(made as usize <= PACKAGES_MAX, "a package each");
        made
    }

    /// `DefendTown(player, town, !reuse)` (004746ad) at one of the player's own towns. With a
    /// package for the town, `ReinforceTownTask(package, !reuse)` (004777ea) sends a defence
    /// group against the package's enemy (`+0x38`), listed in the package. Without one, the
    /// town's threat and its leading player are measured; with no leader a hostile player is
    /// drawn (`PickRandomHostilePlayer` 0047d99a), and with none nothing is made. Then, with
    /// `reuse`, an existing group is re-tasked first (`FUN_00474835`, `computer::retask`); else,
    /// with room, a defence group is made (`BuildTownDefenseGroup` 004753a9,
    /// [`Self::defense_group`]). The package is kept only when a group was found
    /// (`FUN_00477e9d`), else deleted. The group sent.
    pub(super) fn defend_town(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (town, points): (&Town, &[(i32, i32)]),
        reuse: bool,
        now: u32,
    ) -> Option<u8> {
        let player = computer.player;
        let packages = &world.aid[usize::from(player)];
        let listed = packages.iter().position(|p| p.ally == player && covers(world, p, town));
        if let Some(slot) = listed {
            let package = world.aid[usize::from(player)][slot];
            let at = (town, points);
            let mut package = package;
            let group = self.reinforce_town_task(computer, world, at, (reuse, &mut package));
            world.aid[usize::from(player)][slot] = package;
            assert!(world.aid[usize::from(player)][slot].ally == player, "the package kept");
            return group;
        }
        let (threat, leader) = self.town_threat(world, (player, player), (town, points));
        assert!((0.0..=1.0).contains(&threat), "a capped threat");
        assert!(leader != player, "never our own threat");
        let enemy =
            if leader != 0 { leader } else { super::defense::random_hostile(world, player) };
        // The town defence tests the slot's index (004746ad): the world's player makes none.
        if enemy == 0 {
            return None;
        }
        let at = (town, points);
        let mut package = Package {
            ally: player,
            town_id: town.id,
            town: tile_of(world, town.centre),
            threat,
            expiry_ms: self.expiry(player, now),
            enemy,
            ..Package::default()
        };
        let group = self.reinforce_town_task(computer, world, at, (reuse, &mut package))?;
        keep(world, player, package);
        assert!(!package.listed().is_empty(), "the group listed");
        assert!(enemy != player, "a hostile player");
        Some(group)
    }

    /// One re-send (`FUN_00480c7f`, modes 0 and 1: `FUN_0048149d`, `FUN_004813ae`): the groups
    /// checked, the town found again and its threat measured; above attribute 69, mode 0 turns
    /// to 1 and both reinforce (`SetMode(1)`, `FUN_0048098a`), 20 s; below it, mode 1 stands
    /// down (`SetMode(0)`, `FUN_00480bcc`), 35 s. Returns the delay to the next.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn resend(&self, computer: &mut Computer, world: &mut World<'_>, slot: usize, now: u32) -> u32 {
        let player = usize::from(computer.player);
        let mut package = world.aid[player][slot];
        package.retain(|id| groups::find_sub(world, computer.player, id).is_some());
        let mut points = [(0i32, 0i32); POINTS_MAX];
        let town = find_town(world, &package, &mut points);
        let delay = match (package.listed().first(), town) {
            (None, _) => CALM_MS,
            (Some(_), None) => {
                release(world, computer.player, &package);
                package.retain(|_| false);
                (package.expiry_ms, package.threat) = (0, 0.0);
                CALM_MS
            }
            (Some(_), Some(town)) => {
                let at = (computer.player, package.ally);
                let (threat, _) = self.town_threat(world, at, (&town, &points));
                package.threat = threat;
                let above = threat > self.attributes[69].third;
                world.aid[player][slot] = package;
                if above {
                    world.aid[player][slot].threatened = true;
                    self.reinforce(computer, world, slot, (&town, &points), now);
                } else if package.threatened {
                    world.aid[player][slot].threatened = false;
                    stand_down(world, computer.player, &package);
                }
                package = world.aid[player][slot];
                if above { THREATENED_MS } else { CALM_MS }
            }
        };
        package.next_ms = now.saturating_add(delay);
        world.aid[player][slot] = package;
        assert!(delay == THREATENED_MS || delay == CALM_MS, "one of the two delays");
        assert!(package.next_ms >= now, "the next ahead");
        delay
    }

    /// `EECPMilitaryAidPackage::Reinforce` (0048098a): the hostile armies near the town listed
    /// (`ListHostileArmiesNearTown` 00475270, at most three; with none, nothing). With the expiry
    /// passed and fewer sub-groups than armies, or at our own town fewer than twice as many and
    /// the records' hostile weights above their own, `ReinforceTownTask(package, 0)` runs against
    /// the package's enemy. Whatever was decided, its sub-groups then take their posts
    /// (`FUN_00480eff`, [`Self::position_groups`]); and the expiry is re-armed when the task ran:
    /// attribute 114 for a computer owner, attribute 4 for a human one.
    fn reinforce(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        slot: usize,
        (town, points): (&Town, &[(i32, i32)]),
        now: u32,
    ) {
        let player = computer.player;
        let mut package = world.aid[usize::from(player)][slot];
        let squared = super::town_threat::radius_squared(self.difficulty, self.human(package.ally));
        let at = (player, package.ally);
        let found = super::town_threat::town_threat(world, at, (town, points), squared, true);
        let listed = found.listed() as usize;
        if listed == 0 {
            return;
        }
        let sent = package.listed().len();
        let ours = package.ally == player;
        let wanted = sent < listed || (ours && sent < 2 * listed && found.net() > 0);
        let due = wanted && package.expiry_ms <= now;
        if due {
            let _ = self.reinforce_town_task(computer, world, (town, points), (true, &mut package));
        }
        self.position_groups(computer, world, &package, ((town, points), &found), now);
        if due {
            package.expiry_ms = if self.human(package.ally) {
                self.assist_expiry(now)
            } else {
                self.expiry(package.ally, now)
            };
            assert!(package.expiry_ms >= now, "re-armed ahead");
        }
        world.aid[usize::from(player)][slot] = package;
        assert!(package.listed().len() >= sent, "only added to");
    }

    /// `PositionGroupsAtGuardPosts` (`FUN_00480eff`, disassembled): the package's sub-groups from
    /// the last, each with units and no leg left (`+0x70`), whose position (slot 16, unforced)
    /// lies within 1200, squared, of the town hull's vertex nearest it (slot 7) or inside the
    /// hull. One within 144 of that vertex is left there when an army is listed at it, and one
    /// whose task is active is left when an army is listed at the task's point. Any other takes
    /// the next listed army's vertex as its task's point, naming no object (0044e535 clears the
    /// location first, 0048109c), the armies in turn, with mode 2, and marches there (slot 63)
    /// when it is farther than 144 from it and in a state that may be called away
    /// ([`may_be_sent`]).
    fn position_groups(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        package: &Package,
        ((town, points), found): (At<'_>, &super::town_threat::TownThreat),
        now: u32,
    ) {
        let player = computer.player;
        let (armies, count) = found.armies();
        let armies = &armies[..count];
        assert!(!armies.is_empty(), "an army listed");
        let mut turn = 0usize;
        for id in package.listed().iter().rev() {
            let Some((slot, place)) = groups::find_sub(world, player, *id) else { continue };
            let sub = world.groups.view((player, slot, place));
            if sub.count() == 0 || sub.legs != 0 {
                continue;
            }
            let (location, active) = (sub.location, sub.active);
            let tile = groups::position_at(world, now, (player, slot, place));
            let here = (i32::from(tile.0), i32::from(tile.1));
            let vertex = super::town_threat::town_vertex(town, points, here);
            let away = rts_engine::points::squared(here, vertex);
            if away > NEAR_TOWN && !super::towns::hull(town, points).contains(here) {
                continue;
            }
            let location = (i32::from(location.0), i32::from(location.1));
            let posted = away <= AT_POST && armies.contains(&vertex);
            if posted || (active && armies.contains(&location)) {
                continue;
            }
            let post = armies[turn % count];
            turn += 1;
            let (Ok(x), Ok(y)) = (u16::try_from(post.0), u16::try_from(post.1)) else { continue };
            let sub = world.groups.head_mut((player, slot, place)).expect("a sub-group found");
            // The new location is a bare point, only its owner said (its id and kind cleared,
            // 0048109c): the task names the town no longer, so state 6008 draws nothing.
            (sub.location, sub.mode) = ((x, y), 2);
            sub.object = super::location_object::LocationObject::None;
            let sent = may_be_sent(sub.state);
            if rts_engine::points::squared(here, post) > AT_POST && sent {
                self.send_sub(computer, world, (slot, place), ((x, y), now));
            }
        }
        assert!(turn <= package.listed().len(), "a turn a sub-group");
    }

    /// `ReinforceTownTask(package, !reuse)` (004777ea): with `reuse`, an existing group first
    /// (`computer::retask`), else a defence group made against the package's enemy (`+0x38`; none
    /// without one) where there is room. The sub-groups sent join the package's list, a made
    /// group's from its last. Nothing is sent to a town whose owner the player has since turned
    /// hostile to (its `+0x9e4` word, 00477843). The group's slot.
    fn reinforce_town_task(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (town, points): (&Town, &[(i32, i32)]),
        (reuse, package): (bool, &mut Package),
    ) -> Option<u8> {
        let player = computer.player;
        if package.ally != computer.player && world.at_war(computer.player, package.ally) {
            return None;
        }
        if reuse
            && let Some((slot, place)) =
                self.retask_existing(computer, world, (town, points), package.ally)
        {
            package.push(world.groups.view((player, slot, place)).id);
            return Some(u8::try_from(slot).expect("a group slot"));
        }
        if package.enemy == 0 || self.room(computer, world) == 0 {
            return None;
        }
        let slot = self.defense_group(computer, world, package, (town, points))?;
        for place in world.groups.fighting(player, slot).rev() {
            let sub = world.groups.view((player, slot, place));
            if sub.occupied() {
                package.push(sub.id);
            }
        }
        assert!(slot < GROUPS_MAX, "a group slot");
        assert!(package.enemy != computer.player, "a hostile player");
        Some(u8::try_from(slot).expect("a group slot"))
    }

    /// When a reinforced package for a human's town expires: now plus attribute 4's minutes by
    /// difficulty (`+0xcc0..+0xcc8`): the loader multiplies the whole minutes, hard's `_ftol`'d
    /// first (00431780); a scenario's hard value is the float's, times 60000 and truncated
    /// (005b06aa).
    fn assist_expiry(&self, now: u32) -> u32 {
        let third = matches!(self.difficulty, Difficulty::Hard | Difficulty::Other);
        let milliseconds = if self.direct.assist_scaled && third {
            let minutes = self.attributes[4].third;
            (crate::scalar::X87::load(minutes) * 60_000.0).truncate().max(0)
        } else {
            self.whole_by_difficulty(4).wrapping_mul(60_000).max(0)
        };
        let expiry = now.saturating_add(u32::try_from(milliseconds).unwrap_or(u32::MAX));
        assert!(expiry >= now, "never in the past");
        assert!(milliseconds >= 0, "a duration");
        expiry
    }

    /// A town's threat to its owner as `observer` sees it (`FUN_004759ce`), and the player
    /// leading it (0 for none).
    fn town_threat(
        &self,
        world: &World<'_>,
        (observer, owner): (u8, u8),
        (town, points): (&Town, &[(i32, i32)]),
    ) -> (f32, u8) {
        let squared = super::town_threat::radius_squared(self.difficulty, self.human(owner));
        let at = (town, points);
        let found = super::town_threat::town_threat(world, (observer, owner), at, squared, false);
        let found = (found.threat, found.leader);
        assert!((0.0..=1.0).contains(&found.0), "a capped threat");
        assert!(usize::from(found.1) < PLAYER_COUNT_MAX, "a player slot");
        found
    }

    /// The aid (`FUN_00474e85`): one draw orders the allies; from the back, the first with a
    /// town to cover and no package for it gets one, with a defence group, while there is
    /// room. Returns the package's slot.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(super) fn aid(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) -> Option<usize> {
        let player = computer.player;
        // `URandom::NextInSeries` over its range, stored as `f32` and rounded to nearest: 0 or
        // 1. The quotient is the one `URandom::Generate` returns.
        let k =
            u32::try_from(crate::scalar::round_ties_even(world.random_fraction())).expect("0 or 1");
        let mut list = [0u8; PLAYER_COUNT_MAX];
        let count = world.allies_of(player, &mut list);
        scramble(&mut list[..count], k);
        assert!(k < 2, "a rounded fraction");
        let mut points = [(0i32, 0i32); POINTS_MAX];
        for ally in list[..count].iter().rev().copied() {
            let Some((town, threat, enemy)) = self.ally_town(world, (player, ally), &mut points)
            else {
                continue;
            };
            let covered = world.aid[usize::from(player)]
                .iter()
                .any(|p| p.ally == ally && covers(world, p, &town));
            let room = self.room(computer, world);
            if covered || room == 0 {
                continue;
            }
            let at = (&town, &points[..]);
            let mut package = Package {
                ally,
                town_id: town.id,
                town: tile_of(world, town.centre),
                threat,
                expiry_ms: self.expiry(ally, now),
                enemy,
                ..Package::default()
            };
            // `ReinforceTownTask(package, 0)`.
            self.reinforce_town_task(computer, world, at, (true, &mut package))?;
            let slot = keep(world, player, package);
            assert!(ally != player, "aid goes to others");
            assert!(world.aid[usize::from(player)][slot].ally == ally, "the package kept");
            return Some(slot);
        }
        None
    }

    /// The town an ally's package would cover (`FUN_00474e85`): its most threatened
    /// (`FindMostThreatenedTown` 004761b8, [`super::threatened`]: a town we hold a package for
    /// gives its stored threat, and with none threatened the smallest without one, threat 0);
    /// else, from the back of its list, the first town of more than two tiles (`+0x1c`) that
    /// has no package, with no leader. With the town's threat and leading player.
    /// `points` takes the towns' point sets.
    fn ally_town(
        &self,
        world: &World<'_>,
        (player, ally): (u8, u8),
        points: &mut [(i32, i32); POINTS_MAX],
    ) -> Option<(Town, f32, u8)> {
        let mut towns = [Town::default(); TOWNS_MAX];
        let squared = super::town_threat::radius_squared(self.difficulty, self.human(ally));
        let (count, chosen) = super::threatened::most_threatened_town(
            world,
            (player, ally),
            (0, squared),
            &mut towns,
            points,
        );
        let found = match chosen {
            Some(c) => Some((towns[c.index], c.threat, c.leader)),
            None => {
                let tasked = super::threatened::tasked(world, (player, ally), &towns[..count]);
                (0..count)
                    .rev()
                    .find(|at| towns[*at].tiles > 2 && tasked[*at].is_none())
                    .map(|at| (towns[at], 0.0, 0))
            }
        };
        assert!(count <= TOWNS_MAX, "a bounded list");
        assert!(found.is_none_or(|(_, t, _)| (0.0..=1.0).contains(&t)), "a capped threat");
        found
    }

    /// `BuildTownDefenseGroup` (004753a9), with room for defenders: the task's location is the
    /// town (kind 5, its id `+0x60`) resolved to a random point of it (`FUN_0047c879`:
    /// `EETown::GetRandomPoint`, its draws), which must be on the map (`MapGetTileAtPoint`
    /// 0040dd00); the task is kind 1, mode 2, active, naming `enemy` (the package's `+0x38`); the
    /// strategy mission kind 1 with the favorites on and criteria of kinds 2 then 0
    /// (`CreateGroupFromStrategy` 0045106c, `computer::attack_group`: the selection sized by
    /// attribute 87's range). Each of its sub-groups is then posted at the town (`+0x1d8 = 3`)
    /// and listed in the package. The units it orders are made at the town, or, for an ally's, at
    /// our nearest own town to its centre (the strategy's `+0x20`), and with no town of ours in
    /// the ally's town's area (`+0x24`). The group's slot.
    fn defense_group(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        &Package { enemy, ally, .. }: &Package,
        (town, points): (&Town, &[(i32, i32)]),
    ) -> Option<usize> {
        assert!(enemy != 0 && enemy != computer.player, "a hostile player");
        let (x, y) = super::towns::random_point(world, town, points);
        let side = i32::try_from(world.map().side()).expect("a bounded map");
        if !(0..side).contains(&x) || !(0..side).contains(&y) {
            return None;
        }
        let point = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        let kind = (groups::KIND_DEFEND, groups::MODE_DEFEND);
        let task = super::attack_group::Task {
            // The location names the town (kind 5, its `+0x60`), whose owner is the package's.
            object: super::location_object::LocationObject::town(ally, town.id),
            ..super::attack_group::Task::active(enemy, kind, point, None)
        };
        #[allow(clippy::cast_possible_truncation, reason = "a listed town's centre is whole")]
        let centre = (town.centre.0 as i32, town.centre.1 as i32);
        let home = if ally == computer.player {
            town.id
        } else {
            super::towns::nearest_own_town_id(world, computer.player, centre)
        };
        let strategy = super::selector::Strategy {
            town: home,
            area: if home == 0 { town.area } else { 0 },
            ..super::selector::Strategy::of_mission(1)
        };
        let slot = self.create_group_from_strategy(computer, world, task, strategy)?;
        let mut posted = 0u32;
        for place in (0..groups::SUBS).rev() {
            let at = (computer.player, slot, place);
            if !world.groups.view(at).occupied() {
                continue;
            }
            world.groups.head_mut(at).expect("an occupied place").post = groups::POST_TOWN;
            posted += 1;
        }
        let mission = world.groups.group(computer.player, slot).mission;
        assert!(mission == Some(Mission::Defend), "a defence group");
        assert!(posted > 0, "posted at the town");
        Some(slot)
    }
}

/// Whether a sub-group in `state` (`+0x1d0`) marches when its post is moved (00481113..0048115a,
/// disassembled): not one that is forming (1000), at its leg (2002), crossing (2005 to 2007),
/// fighting (3000, 3003) or in 8000 and 8001.
fn may_be_sent(state: u16) -> bool {
    let stays = matches!(state, 1000 | 2002 | 2005..=2007 | 3000 | 3003 | 8000 | 8001);
    assert!(state != 0 || !stays, "an idle one marches");
    assert!(state != 3000 || stays, "a fighting one stays");
    !stays
}

/// Files the sub-group `id` with `player`'s package for `town`, its own, if there is one (`FUN_0047a65c` on the town's id, then the push 0040fecc): a guard post taken at the
/// most threatened town (`ChooseGuardPost` 004769f7, 0047742c..004774cd).
pub(super) fn file(world: &mut World<'_>, player: u8, town: &Town, id: u32) {
    let packages = &world.aid[usize::from(player)];
    let slot = packages.iter().position(|p| p.ally == player && covers(world, p, town));
    if let Some(slot) = slot {
        world.aid[usize::from(player)][slot].push(id);
        assert!(world.aid[usize::from(player)][slot].listed().contains(&id));
    }
    assert!(player != 0, "the world has no towns");
}

/// `EECPMilitaryAidPackage::StandDown` (00480bcc, `SetMode(0)`): the package's sub-groups from
/// the last, each found with units (`FUN_00409870`): one posted at a threatened town (`+0x1d8` 3)
/// takes task mode 2 (`+0x128`), any other leaves its task (the active byte `+0x12c` cleared).
/// No draw.
fn stand_down(world: &mut World<'_>, player: u8, package: &Package) {
    for id in package.listed().iter().rev() {
        let Some((slot, place)) = groups::find_sub(world, player, *id) else { continue };
        if world.groups.view((player, slot, place)).count() == 0 {
            continue;
        }
        let sub = world.groups.head_mut((player, slot, place)).expect("members");
        if sub.post == super::retask::POST_TOWN {
            sub.mode = 2;
        } else {
            sub.active = false;
        }
    }
    assert!(player != 0, "a computer player");
    assert!(package.ally != 0, "a package in use");
}

/// `ReleaseGroups` (00481248, as a package is deleted or its town is gone): each of its
/// sub-groups still there takes task mode 0 and leaves its task. The groups live on, free for
/// another town.
fn release(world: &mut World<'_>, player: u8, package: &Package) {
    for id in package.listed() {
        let Some((slot, place)) = groups::find_sub(world, player, *id) else { continue };
        let sub = world.groups.head_mut((player, slot, place)).expect("a sub-group found");
        (sub.mode, sub.active) = (0, false);
        assert!(sub.id == *id, "the one listed");
    }
    assert!(player != 0, "a computer player");
}

/// Keeps `package` among `player`'s in its map's order (`StdSetIntInsertUnique` 00477e9d, by the
/// town's id, unsigned ids never reaching the sign bit); returns its slot. The game stops when
/// every one is taken.
fn keep(world: &mut World<'_>, player: u8, package: Package) -> usize {
    let list = &mut world.aid[usize::from(player)];
    // Those in use first, in their order, then room made before the first of a higher id.
    let mut count = 0usize;
    for at in 0..PACKAGES_MAX {
        if list[at].ally != 0 {
            list.swap(count, at);
            count += 1;
        }
    }
    let count = crate::room::place("packages of aid", count, PACKAGES_MAX);
    let place = list[..count].iter().position(|p| p.town_id > package.town_id).unwrap_or(count);
    list[place..=count].rotate_right(1);
    list[place] = package;
    assert!(package.ally != 0, "a package in use");
    assert!(list[place].town_id == package.town_id, "kept");
    place
}

/// Which of its ally's `towns` `package` covers (`FindTownById` 0055706e): the first of its id;
/// with no id (a rebuilt world's), the one whose centre lies nearest its tile, within 16 tiles.
pub(super) fn place_among(towns: &[Town], package: &Package) -> Option<usize> {
    assert!(towns.len() <= TOWNS_MAX, "a bounded list");
    if package.town_id != 0 {
        return towns.iter().position(|t| t.id == package.town_id);
    }
    let (x, y) = (f32::from(package.town.0) + 0.5, f32::from(package.town.1) + 0.5);
    let squared =
        |t: &Town| (t.centre.0 - x) * (t.centre.0 - x) + (t.centre.1 - y) * (t.centre.1 - y);
    let near = (0..towns.len()).filter(|at| squared(&towns[*at]) <= TOWN_REACH_SQUARED);
    let found = near.min_by(|a, b| squared(&towns[*a]).total_cmp(&squared(&towns[*b])));
    assert!(found.is_none_or(|at| at < towns.len()), "one of them");
    found
}

/// The town `package` covers, its owner's towns' point sets into `points`.
pub(super) fn find_town(
    world: &World<'_>,
    package: &Package,
    points: &mut [(i32, i32); POINTS_MAX],
) -> Option<Town> {
    assert!(package.ally != 0, "the world has no towns");
    let mut towns = [Town::default(); TOWNS_MAX];
    let count = super::towns::towns_with_points(world, package.ally, &mut towns, points);
    let found = place_among(&towns[..count], package).map(|at| towns[at]);
    assert!(count <= TOWNS_MAX, "a bounded list");
    found
}

/// Whether `package` covers `town`, one of its ally's.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn covers(world: &World<'_>, package: &Package, town: &Town) -> bool {
    assert!(package.ally != 0, "a package in use");
    if town.id != 0 && package.town_id != 0 {
        return package.town_id == town.id;
    }
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let same = find_town(world, package, &mut points).is_some_and(|t| t == *town);
    assert!(!same || town.buildings > 0, "a town with members");
    same
}

/// A town's centre as a tile.
pub(super) fn tile_of(world: &World<'_>, centre: (f32, f32)) -> (u16, u16) {
    let side = world.map().side();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let tile = |v: f32| u16::try_from((v.max(0.0) as u32).min(side - 1)).unwrap_or(0);
    let tile = (tile(centre.0), tile(centre.1));
    assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "on the map");
    assert!(side > 0, "a map");
    tile
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Package, scramble};
    use crate::computer::groups::{self, Mission};
    use crate::computer::intelligence::LAND;
    use crate::computer::location_object::LocationObject;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// The loader's hard value for attribute 4 is its whole minutes times 60000 (00431780), so
    /// a third of a minute is nothing; a scenario's is the float's milliseconds truncated
    /// (005b0581 case 4), where the nearest would be one more.
    #[test]
    fn a_humans_package_expires_by_the_truncated_minutes() {
        let mut fixture = Fixture::sized(32);
        let world = fixture.world(7);
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[4] = Attribute { first: 2, second: 3, third: 0.333_33 };
        let expiry = |difficulty, scaled| {
            let roster = Roster::default();
            let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, difficulty);
            computers.direct.assist_scaled = scaled;
            computers.assist_expiry(1000)
        };
        assert_eq!(expiry(Difficulty::Easy, false), 121_000);
        assert_eq!(expiry(Difficulty::Medium, false), 181_000);
        assert_eq!(expiry(Difficulty::Hard, false), 1000, "no whole minute");
        assert_eq!(expiry(Difficulty::Easy, true), 121_000, "the integers alike");
        assert_eq!(expiry(Difficulty::Hard, true), 1000 + 19_999, "19999.8 truncated");
    }

    /// `Reinforce` and `StandDown` (0048098a, 00480bcc): player 1's town is two buildings,
    /// (30, 30) and (36, 30), with a package holding one defence group of two soldiers. Player
    /// 2's two armies, at (24, 30) and (44, 30), are nearest different vertices, so the list
    /// holds two: with one group and the expiry passed, the re-send above attribute 69 enters
    /// mode 1 and sends a second group against the package's enemy, made from the pooled
    /// soldiers (`BuildTownDefenseGroup` 004753a9), re-arming the expiry by attribute 114 (2
    /// minutes). At peace the threat is 0: mode 1 stands down, the first group's land sub-group
    /// (posted nowhere) leaving its task and the second's (posted at the town) taking mode 2.
    #[test]
    fn a_threatened_package_is_reinforced_and_stands_down() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].threat_value = 4;
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        world.spawn(1, 4, 36.5, 30.5, None).unwrap();
        let soldiers: [u32; 8] = core::array::from_fn(|at| {
            #[allow(clippy::cast_precision_loss, reason = "a small index")]
            let x = 26.5 + at as f32;
            world.spawn(1, 1, x, 52.5, None).unwrap()
        });
        for x in [23.5, 24.5] {
            world.spawn(2, 1, x, 30.5, None).unwrap();
        }
        for x in [44.5, 45.5] {
            world.spawn(2, 1, x, 30.5, None).unwrap();
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        attributes[114] = Attribute { first: 2, second: 2, third: 2.0 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            soldiers: [Some(1), None, None, None],
            ..Roster::default()
        };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.favorite = Some(1);
        let mission = (Mission::Defend, 2, (30, 30), None);
        let first = computers.form_group(&mut world, 1, mission, &soldiers[..2]).unwrap();
        for id in &soldiers[2..] {
            world.personnel[1].insert(1, *id);
        }
        world.aid[1][0] = Package { ally: 1, town: (30, 30), enemy: 2, ..Package::default() };
        // The first group left its own mission's post and task: not one to re-task.
        let first = world.groups.sub((1, first, LAND)).id;
        assert!(first != 0, "made");
        world.aid[1][0].push(first);
        crate::computer::intelligence::muster_all(&mut world);
        assert_eq!(computers.resend(&mut computer, &mut world, 0, 5000), 20_000, "threatened");
        let package = world.aid[1][0];
        assert!(package.threatened, "mode 1");
        assert_eq!(package.listed().len(), 2, "reinforced");
        assert_eq!(package.expiry_ms, 5000 + 120_000, "re-armed");
        world.set_war(1, 2, false);
        assert_eq!(computers.resend(&mut computer, &mut world, 0, 30_000), 35_000, "calm");
        let package = world.aid[1][0];
        assert!(!package.threatened, "mode 0");
        // The first group, posted nowhere, leaves its task; the second, the town's defence
        // group (posted at the town, 004753a9), takes task mode 2.
        let [first, second] = [0, 1].map(|at| {
            let (slot, place) =
                groups::find_sub(&world, 1, package.ids[at]).expect("two sub-groups");
            world.groups.sub((1, slot, place))
        });
        assert!(first.count() > 0 && !first.active, "stood down");
        assert_eq!((second.post, second.mode), (groups::POST_TOWN, 2), "held");
        assert!(second.active, "kept at the town");
    }

    /// `ReinforceTownTask` (004777ea) for player 3's town against player 2: with a package left
    /// from before player 1 turned hostile to player 3, nobody is sent and nothing is drawn; at
    /// peace again, a group made of the pooled soldiers is.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn a_town_turned_hostile_is_sent_nobody() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(1, 4, 14.5, 30.5, None).unwrap();
        world.spawn(3, 4, 30.5, 30.5, None).unwrap();
        for x in [26.5, 27.5, 28.5, 29.5] {
            let id = world.spawn(1, 1, x, 52.5, None).unwrap();
            world.personnel[1].insert(1, id);
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        let soldiers = [Some(1), None, None, None];
        let roster = Roster { citizen: 2, town_center: 4, soldiers, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.favorite = Some(1);
        let mut package = Package { ally: 3, town: (30, 30), enemy: 2, ..Package::default() };
        let mut points = [(0i32, 0i32); super::POINTS_MAX];
        let town = super::find_town(&world, &package, &mut points).expect("the ally's town");
        for hostile in [true, false] {
            world.set_war(1, 3, hostile);
            let before = world.random_state();
            let at = (&town, &points[..]);
            let task = (false, &mut package);
            let sent = computers.reinforce_town_task(&mut computer, &mut world, at, task);
            assert_eq!(sent.is_none(), hostile, "sent only at peace");
            assert_eq!(package.listed().is_empty(), hostile, "and listed");
            assert!(!hostile || world.random_state() == before, "no draw");
        }
    }

    /// `FUN_00480eff` and the filing of a town's guard post (004769f7): player 1's town is three
    /// buildings, player 2's two soldiers stand west of it, nearest its vertex (30, 25). A filed
    /// sub-group of one soldier 18 tiles south of that vertex takes it as its post in mode 2 and
    /// marches there; asked again, its task's point holds an army's vertex, so it is left; and
    /// one in battle takes the post but not the march. One 37 tiles off is not called, and its
    /// task goes on naming the town, which a post's point does not.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn filed_sub_groups_take_posts_facing_the_armies() {
        for (y, state, posted, marches) in
            [(43.5f32, 0u16, true, true), (43.5, 3000, true, false), (62.5, 0, false, false)]
        {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].threat_value = 4;
            let mut world = fixture.world(7);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            for (x, y) in [(30.5, 25.5), (36.5, 25.5), (33.5, 21.5)] {
                world.spawn(1, 4, x, y, None).unwrap();
            }
            let soldier = world.spawn(1, 1, 30.5, y, None).unwrap();
            for x in [23.5, 24.5] {
                world.spawn(2, 1, x, 25.5, None).unwrap();
            }
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Hard);
            let computer = computers.computer(&world, 1);
            let mission = (Mission::Defend, 2, (5, 5), None);
            let slot = computers.form_group(&mut world, 1, mission, &[soldier]).unwrap();
            let id = world.groups.sub((1, slot, LAND)).id;
            let named = LocationObject::town(1, 9);
            let head = world.groups.head_mut((1, slot, LAND)).expect("kept");
            (head.state, head.object) = (state, named);
            let mut points = [(0i32, 0i32); super::POINTS_MAX];
            let mut package = Package { ally: 1, town: (33, 24), enemy: 2, ..Package::default() };
            let town = super::find_town(&world, &package, &mut points).expect("the town");
            super::file(&mut world, 1, &town, id);
            assert!(world.aid[1][0].listed().is_empty(), "no package to file with");
            (package.town, package.town_id) = (super::tile_of(&world, town.centre), town.id);
            assert_eq!(super::keep(&mut world, 1, package), 0, "the only one");
            super::file(&mut world, 1, &town, id);
            assert_eq!(world.aid[1][0].listed(), &[id], "filed");
            let package = world.aid[1][0];
            let named = LocationObject::Town { owner: 1, id: 7 };
            world.groups.head_mut((1, slot, LAND)).expect("kept").object = named;
            let at = (&town, &points[..]);
            crate::computer::intelligence::muster_all(&mut world);
            let found = crate::computer::town_threat::town_threat(&world, (1, 1), at, 3025.0, true);
            let (armies, count) = found.armies();
            assert_eq!(&armies[..count], &[(30, 25)], "the army faces one vertex");
            let before = world.groups.sub((1, slot, LAND));
            computers.position_groups(&computer, &mut world, &package, (at, &found), 5000);
            let after = world.groups.sub((1, slot, LAND));
            assert_eq!(after.location == (30, 25) && after.mode == 2, posted, "the post");
            let object = if posted { LocationObject::None } else { named };
            assert_eq!(after.object, object, "a bare point: the town it was sent to is forgotten");
            let moved = world.unit(soldier).unwrap().order != crate::units::Order::Idle;
            assert_eq!(after.leg == (30, 25), marches, "the march");
            assert!(moved || !marches, "ordered there");
            assert_eq!((after.state, before.state), (state, state), "the state left");
            computers.position_groups(&computer, &mut world, &package, (at, &found), 5000);
            assert_eq!(world.groups.view((1, slot, LAND)).location, after.location, "left there");
        }
    }

    /// A sub-group whose march was broken off keeps the legs left of its route through a new post
    /// (00454485, whose slot 5, 00459b93, clears none), and `FUN_00480eff` passes over it while it
    /// has any (`+0x70`, 00480fb5), as NeoEE does in seeded mixed game 5068, tick 6406; with none
    /// left it takes the army's vertex.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn a_sub_group_with_legs_left_keeps_its_task() {
        for legs in [1u8, 0] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].threat_value = 4;
            let mut world = fixture.world(7);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            for (x, y) in [(30.5, 25.5), (36.5, 25.5), (33.5, 21.5)] {
                world.spawn(1, 4, x, y, None).unwrap();
            }
            let soldier = world.spawn(1, 1, 30.5, 43.5, None).unwrap();
            for x in [23.5, 24.5] {
                world.spawn(2, 1, x, 25.5, None).unwrap();
            }
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Hard);
            let computer = computers.computer(&world, 1);
            let mission = (Mission::Defend, 2, (5, 5), None);
            let slot = computers.form_group(&mut world, 1, mission, &[soldier]).unwrap();
            let mut sub = world.groups.sub((1, slot, LAND));
            (sub.legs, sub.route[0]) = (u16::from(legs), (12, 12));
            let task = (groups::KIND_DEFEND, 0);
            groups::take_given_task(&mut world, &mut sub, LAND, task, ((30, 40), None, 2));
            assert_eq!((sub.legs, sub.route[0]), (u16::from(legs), (12, 12)), "the legs stay");
            let id = sub.id;
            world.groups.put((1, slot, LAND), &sub);
            let mut points = [(0i32, 0i32); super::POINTS_MAX];
            let mut package = Package { ally: 1, town: (33, 24), enemy: 2, ..Package::default() };
            let town = super::find_town(&world, &package, &mut points).expect("the town");
            package.push(id);
            let at = (&town, &points[..]);
            crate::computer::intelligence::muster_all(&mut world);
            let found = crate::computer::town_threat::town_threat(&world, (1, 1), at, 3025.0, true);
            computers.position_groups(&computer, &mut world, &package, (at, &found), 5000);
            let after = world.groups.sub((1, slot, LAND));
            let left = legs > 0;
            assert_eq!(after.location, if left { (30, 40) } else { (30, 25) }, "{legs} legs");
            assert_eq!(after.mode, if left { 0 } else { 2 }, "the mode");
            let moved = world.unit(soldier).unwrap().order != crate::units::Order::Idle;
            assert_eq!(moved, !left, "sent only with no legs left");
        }
    }

    /// The packages stand by their towns' ids however they were made (00477e9d), a gap closed as
    /// the next comes; a town is found by its id, never by its centre, when it has one.
    #[test]
    fn packages_stand_by_their_towns_ids() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(7);
        let package = |town_id, town| Package { ally: 2, town_id, town, ..Package::default() };
        for (id, slot) in [(9, 0), (4, 0), (6, 1), (11, 3)] {
            assert_eq!(super::keep(&mut world, 1, package(id, (3, 3))), slot, "town {id}");
        }
        world.aid[1][1] = Package::default();
        assert_eq!(super::keep(&mut world, 1, package(5, (3, 3))), 1, "after 4");
        let ids: [u32; 5] = core::array::from_fn(|at| world.aid[1][at].town_id);
        assert_eq!(ids, [4, 5, 9, 11, 0], "ascending");
        let town = |id, x| super::Town { id, centre: (x, 3.5), buildings: 1, ..Default::default() };
        let towns = [town(3, 3.5), town(9, 40.5)];
        assert_eq!(super::place_among(&towns, &package(9, (3, 3))), Some(1), "by its id");
        assert_eq!(super::place_among(&towns, &package(4, (3, 3))), None, "gone");
        assert_eq!(super::place_among(&towns, &package(0, (4, 4))), Some(0), "by its centre");
    }

    /// The fixed scramble of three allies: draw 0 gives (b, a, c), draw 1 gives (a, c, b); two
    /// allies keep their order either way, as the swaps undo each other.
    #[test]
    fn the_ally_list_scrambles_two_ways() {
        let mut three = [1u8, 2, 3];
        scramble(&mut three, 0);
        assert_eq!(three, [2, 1, 3]);
        let mut three = [1u8, 2, 3];
        scramble(&mut three, 1);
        assert_eq!(three, [1, 3, 2]);
        for k in 0..2 {
            let mut two = [4u8, 5];
            scramble(&mut two, k);
            assert_eq!(two, [4, 5], "draw {k}");
        }
    }

    /// A package with two sub-groups in mode 1 survives its words; a list with a gap and a threat
    /// no package holds are refused.
    #[test]
    fn packages_round_trip() {
        let mut package = Package {
            ally: 2,
            ids: [0; super::PACKAGE_IDS_MAX],
            town_id: 12,
            town: (7, 9),
            threat: 0.5,
            threatened: true,
            next_ms: 20_000,
            expiry_ms: 0,
            enemy: 3,
        };
        package.push(7);
        package.push(9);
        let of = |words| Package::from_words(words, &mut || None);
        assert_eq!(of(package.words()), Some(package));
        assert_eq!(package.words()[0], 2 | 1 << 20 | 3 << 24);
        let mut gap = package.words();
        gap[6] = 0;
        assert_eq!(of(gap), None, "a gap in the list");
        let mut words = package.words();
        words[2] = 2.0f32.to_bits();
        assert_eq!(of(words), None, "a threat above 1");
        // The original's map and its packages' lists grow (00477e9d, 0040fecc): what is past
        // the sixteenth follows, and few take the words they always did.
        #[allow(clippy::large_stack_arrays, reason = "a test's list")]
        let mut all = [Package::default(); super::PACKAGES_MAX];
        all[0] = package;
        let length = |all: &[Package; super::PACKAGES_MAX]| super::words(all).count();
        assert_eq!(length(&all), 16 * 22, "the fixed words alone");
        let full =
            Package { ids: core::array::from_fn(|at| u32::try_from(at).unwrap() + 1), ..package };
        all[3] = full;
        all[20] = full;
        // The further ids' count is written as it was while seven bits are not needed.
        assert_eq!(full.words()[0] >> 8 & 0x3f, 112 & 0x3f, "the low six bits");
        assert_eq!(full.words()[0] >> 21 & 1, 1, "and the seventh");
        assert_eq!(length(&all), 16 * 22 + 112 + 5 * 22 + 112, "further ids and packages");
        let words: std::vec::Vec<u32> = super::words(&all).collect();
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            super::read(&mut || words.next()).filter(|_| words.next().is_none())
        };
        assert_eq!(read(&words), Some(all), "the same packages back");
        assert_eq!(read(&words[..words.len() - 1]), None, "a word short");
        // As many as there is room for, whose count takes the word's higher bits.
        all.fill(package);
        let words: std::vec::Vec<u32> = super::words(&all).collect();
        assert_eq!(words[0] >> 22 & 3, 3, "240 further ones");
        assert_eq!(read(&words), Some(all), "every one back");
    }
}

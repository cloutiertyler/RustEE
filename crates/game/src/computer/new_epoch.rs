//! What an epoch researched in play sets off at once for the computer players
//! (`notes/computer_players.md` 3.6.2): the player's `OnTechResearched` runs inside the research,
//! not at a later think, so its draws fall where the epoch completes.
//!
//! - A computer player's own epoch (`EEComputerPlayer` slot 29, 0043dcbf): the research
//!   manager's epoch marks (`FUN_00486977`, no draw), then `RefreshForNewEpoch` (0043d330): the
//!   new epoch's upgrade lines (`ResearchTechsOfKind(7)`), and the land, sea and air favorites
//!   drawn again (00430492, 004305bd, 00430367), then the personnel refresh (`FUN_00482b10`):
//!   from epoch 9, the old units no human sees are retired; then the new-epoch attack of epoch
//!   9 (`FUN_00470e16`, `computer::epoch_attack`).
//! - A human's epoch (`EEPlayer::OnTechResearched` 0055a569, for tech ids 0 to 13): every
//!   computer player in slot order, from slot 1, catches up (`ScheduleEpochCatchUp` 00431533).
//!   The delay is drawn between the bounds its attributes give, which the computer players
//!   lend the world each tick (`Computers::lend`), or 60 to 120 s when the human reached
//!   epoch 9; when the computer player is behind that human and its epoch time has passed or
//!   is later, the epoch time becomes now plus the delay (`SetNextEpochAdvanceTime(t, 1)`
//!   0046de8c).
//!
//! The same hooks run while a file loads (`notes/world.md` 7): `CreatePlayers_0052f327` gives
//! every player's tree its start (`EETechTree::SetUpAtGameStart` 005bc173), whose epochs are
//! researched through `EETechTreeEpoch::Research` (005bde0f) and so reach `OnTechResearched`.
//! A computer player's draws its favorites for each epoch the replay researches, with the
//! loading flag up, so without the personnel refresh; the port keeps them as [`Drawn`] until
//! its computer players start. These are the start's two draws that `notes/parity.md` 7.10
//! could not place (neoee-10's draw log: `PickFavoriteLandUnit` 00430492's two, under
//! `RefreshForNewEpoch` from `CreatePlayers`, the first after the file's generator word).

use crate::world::{PLAYER_COUNT_MAX, World};

/// The object ids (`class+0x4b8`) the personnel refresh retires from epoch 9 (`FUN_00482b10`'s
/// switch, read in the decompilation): the Cavalry Archer (11), Stone Thrower (14), Cross Bow
/// (16), Long Bow (17), Phalanx (25), Archery Range (54), Stable (64), Pilum (96), Trebuchet
/// (105), Serpentine Cannon (107), Knight (139), Bronze Cannon (142), Ballista (144), Royal
/// Galleon (309), Carabineer (311), Imperial Cuirassier (312) and Halberdier (368), named from
/// the user's `dbobjects`.
pub(crate) const RETIRED: [u16; 17] =
    [11, 14, 16, 17, 25, 54, 64, 96, 105, 107, 139, 142, 144, 309, 311, 312, 368];

/// The catch-up's bounds in milliseconds from the shipped attribute table at medium: attribute
/// 102's 1 to 12 minutes (`notes/computer_players.md` 3.1), unscaled.
const SHIPPED_CATCH_UP: (u32, u32) = (60_000, 720_000);
const _: () = assert!(SHIPPED_CATCH_UP.0 <= SHIPPED_CATCH_UP.1, "a range runs upward");

/// The units one refresh lists at most: past any population limit a game allows
/// (the original's vector grows).
const RETIRED_MAX: usize = 2048;
const _: () = assert!(RETIRED_MAX > 1200, "past the largest population limit");

/// The favorites a computer player drew while its file loaded, for the epoch it then stood in
/// (`RefreshForNewEpoch` 0043d330 under `CreatePlayers_0052f327`), which its first step takes
/// over (`Computers::start`) rather than drawing them again: the original's update draws a
/// favorite only when its class is missing (`EEComputerPlayer::Update` 0043d8ed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Drawn {
    pub(crate) land: Option<u16>,
    pub(crate) sea: Option<u16>,
    pub(crate) air: Option<u16>,
    pub(crate) epoch: u8,
}

/// Words the loaded favorites take in a save: two per slot.
pub(crate) const DRAWN_WORDS: usize = 2 * PLAYER_COUNT_MAX;
/// The second word's flag for a slot that holds favorites.
const DRAWN_PRESENT: u32 = 1 << 24;

/// The loaded favorites as words: per slot the land and sea classes (`u16::MAX` for none), then
/// the air class, the epoch and the present flag; a slot without favorites is two zeros.
pub(crate) fn drawn_words(drawn: &[Option<Drawn>; PLAYER_COUNT_MAX]) -> [u32; DRAWN_WORDS] {
    let mut words = [0u32; DRAWN_WORDS];
    let class = |c: Option<u16>| u32::from(c.unwrap_or(u16::MAX));
    for (slot, chunk) in drawn.iter().zip(words.chunks_exact_mut(2)) {
        if let Some(d) = slot {
            chunk[0] = class(d.land) | class(d.sea) << 16;
            chunk[1] = class(d.air) | u32::from(d.epoch) << 16 | DRAWN_PRESENT;
        }
    }
    assert!(drawn[0].is_none(), "the world is no computer player");
    assert_eq!(words.len(), 2 * drawn.len(), "two words a slot");
    words
}

/// The loaded favorites from [`drawn_words`]; `None` for an epoch past the last, a flag no
/// save sets, or favorites in the world's own slot.
pub(crate) fn drawn_from_words(
    words: &[u32; DRAWN_WORDS],
) -> Option<[Option<Drawn>; PLAYER_COUNT_MAX]> {
    let mut drawn = [None; PLAYER_COUNT_MAX];
    let class = |w: u32| u16::try_from(w & 0xffff).ok().filter(|c| *c != u16::MAX);
    for (slot, chunk) in drawn.iter_mut().zip(words.chunks_exact(2)) {
        if chunk[1] & DRAWN_PRESENT == 0 {
            if chunk != [0, 0] {
                return None;
            }
            continue;
        }
        let epoch = u8::try_from(chunk[1] >> 16 & 0xff).expect("masked");
        if chunk[1] >> 25 != 0 || epoch >= crate::techs::EPOCH_COUNT {
            return None;
        }
        let (land, sea, air) = (class(chunk[0]), class(chunk[0] >> 16), class(chunk[1]));
        *slot = Some(Drawn { land, sea, air, epoch });
    }
    if drawn[0].is_some() {
        return None;
    }
    assert_eq!(drawn_words(&drawn), *words, "the same words back");
    Some(drawn)
}

impl World<'_> {
    /// Player `owner` researched `epoch` in play (`EETechTree::ResearchTech`, counting): the
    /// computer players' hooks, as `OnTechResearched` runs them. Nothing before the computer
    /// players start.
    pub(crate) fn epoch_researched(&mut self, owner: u8, epoch: u8) {
        if !self.computer_state.started || owner == 0 {
            return;
        }
        assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch tech");
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        if let Some(computer) = self.computer_state.players[usize::from(owner)].as_mut() {
            // The research manager's hook first (`FUN_00486977`): no advance is under way
            // (`+0x78`) and the next is timed at the manager's next update (`+0x79`); then the
            // reached epoch's counter of techs toward it (the tree's `+0x4e4`-th record's
            // `+0x50`, `EETechTreeEpoch+0x48`) is emptied.
            (computer.advancing, computer.waiting, computer.retime) = (false, false, true);
            self.player_state_mut(owner).epoch_progress[usize::from(epoch)] = 0;
            self.refresh_for_new_epoch(owner, epoch);
        } else {
            self.catch_up_with(owner);
        }
    }

    /// Player `owner`'s tree researched `epoch` while its file loads, before the computer
    /// players start (`ResearchStartingEpochs` 005bc54d, or the stored current epoch, through
    /// `EETechTreeEpoch::Research` 005bde0f and `OnResearched` 005bc3b1): a computer player
    /// (`EEComputerPlayer::OnTechResearched` 0043dcbf, for ids 0 to 13) draws its land, sea and
    /// air favorites for the epoch, `RefreshForNewEpoch` (0043d330) with the loading flag up,
    /// so no personnel refresh nor epoch attack. The refresh researches the epoch's upgrade
    /// lines before it picks (`ResearchTechsOfKind_005bddbd` with 7, called ahead of 00430492),
    /// and the replay (`crate::epochs`) only comes to them after the hook. So the classes a line
    /// retires are no favorites: NeoEE's game 5036, started in epoch 10, picked its air
    /// favorite with the Heinkel (tech 11005), the ME109 and the Spitfire already obsolete.
    ///
    /// A human's hook (`EEPlayer::OnTechResearched` 0055a569) draws a catch-up for every
    /// computer player already in a slot below it ([`World::loaded_catch_up`]).
    ///
    /// A generated game's start runs the same hooks (`World::create_generated_players`), the
    /// loading flag down: there the refresh would also run the personnel's retirement and the
    /// epoch-9 attack, which finds nothing to do at a start: it acts only for a tree whose
    /// starting epoch is below 9 (`FUN_00470e16`), which replays no epoch 9. The retirement
    /// (`FUN_00482b10`) runs, from epoch 9, against the people in the slots below.
    pub(crate) fn loaded_epoch_researched(&mut self, owner: u8, epoch: u8) {
        // Only the players in use are made (`CreateGame_0052599b`, `DAT_009183cc`), and a
        // computer player only from a record of the computer kind.
        let computer = self.loaded_computer(owner);
        let starting = self.recording.loading || self.recording.creating_players;
        if !starting || self.computer_state.started || owner == 0 {
            return;
        }
        if !computer {
            if owner < self.players_in_use {
                self.loaded_catch_up(owner, epoch);
            }
            return;
        }
        assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch tech");
        // The research manager's hook (`FUN_00486977`) empties the reached epoch's counter on a
        // load too, where the stored counters are then put back (`restore_advance_counters`).
        self.player_state_mut(owner).epoch_progress[usize::from(epoch)] = 0;
        self.research_nodes(owner, epoch, Some(super::military::UPGRADE_LINE_KIND));
        use super::intelligence::{AIR, LAND, SEA};
        // Each pick stores a class only when one passes (00430492: `+0xba8` is left as it was
        // when none does), so an earlier epoch's stands.
        let before = self.computer_state.drawn[usize::from(owner)].unwrap_or_default();
        let first = super::military::first_favorites(self);
        let land =
            super::military::draw_favorite(self, owner, epoch, LAND).or(before.land).or(first[0]);
        let sea =
            super::military::draw_favorite(self, owner, epoch, SEA).or(before.sea).or(first[1]);
        let air =
            super::military::draw_favorite(self, owner, epoch, AIR).or(before.air).or(first[2]);
        self.computer_state.drawn[usize::from(owner)] = Some(Drawn { land, sea, air, epoch });
        // A generated game's start runs with the loading flag down, so the refresh goes on to
        // the personnel's retirement (`FUN_00482b10`); its people are those already in the
        // world's slots (`RTSWorld::SetPlayer` 0053ba03 fills them in `CreatePlayers`' order),
        // the slots below this one **[likely: the slots above are still empty]**.
        if self.recording.creating_players && !self.recording.loading {
            let below = (1u32 << owner) - 1;
            let people = below & !1 & !self.computer_kinds;
            self.retire_unseen_by(owner, people);
        }
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(land.is_some() || before.land.is_none(), "a pick is never dropped");
        assert!(air.is_some() || before.air.is_none(), "nor the air's");
        let classes = self.rules.classes.len();
        assert!([land, sea, air].iter().flatten().all(|c| usize::from(*c) < classes), "classes");
    }

    /// Computer player `owner`'s favorites as its file saved them (`EEComputerPlayer::Load`
    /// 004321de puts back `+0xba8`, `+0xbac` and `+0xbb0` before `CreatePlayers` starts its
    /// tree), which the load's picks then replace only where a class passes (00430492 leaves
    /// the field as it was otherwise). Only while a file loads, for a player made a computer
    /// player. An id that names no class of the rules is left out, so the class it was made with
    /// takes its place where no pick passes ([`World::loaded_epoch_researched`]). The load's
    /// repair (`EEComputerPlayer` slot 8 0043d8ed) does the same: it picks again for the epoch
    /// the tree's replay just failed to pick for, so finds and draws nothing, and takes the
    /// Clubman 20, the Stone Frigate 242 or the Sopwith Camel 72 **[likely: no file read so far
    /// names a missing class]**.
    pub(crate) fn load_favorites(&mut self, owner: u8, [land, sea, air]: [u32; 3]) {
        if !self.recording.loading || self.computer_state.started || !self.loaded_computer(owner) {
            return;
        }
        let classes = self.rules.classes.len();
        let class =
            |id: u32| u16::try_from(id).ok().filter(|c| usize::from(*c) < classes && *c != 0);
        let (land, sea, air) = (class(land), class(sea), class(air));
        self.computer_state.drawn[usize::from(owner)] = Some(Drawn { land, sea, air, epoch: 0 });
        assert!(owner != 0, "the world is no computer player");
        assert!(land.is_none_or(|c| usize::from(c) < classes), "a class of the rules");
    }

    /// Whether a file's player `owner` is made a computer player (`CreateGame_0052599b`): in
    /// use, and its record of the computer kind.
    pub(crate) fn loaded_computer(&self, owner: u8) -> bool {
        let computer = self.computer_kinds >> owner & 1 == 1 && owner < self.players_in_use;
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(owner != 0 || !computer, "the world is no computer player");
        computer
    }

    /// Human `owner`'s tree researched `epoch` while its file loads: its hook
    /// (`EEPlayer::OnTechResearched` 0055a569, for ids 0 to 13) walks the slots from 1 below
    /// the players in use and catches each computer player up (`ScheduleEpochCatchUp`
    /// 00431533), one draw each, whether or not its time is then replaced. `CreatePlayers`
    /// sets each player into its slot (`FUN_0053ba03`) just before its tree's start, so only
    /// the computer players below the human are there to find **[likely: the slots above are
    /// empty until reached]**.
    ///
    /// The draw is between the computer player's catch-up bounds (60 to 120 s when the human
    /// stands in epoch 9). Its value is never used: the catch-up only shortens the epoch time
    /// of a computer player behind the human, and the civilization manager's first update
    /// times the epoch afresh (`+0x79`, `Update` 0046e2c7, `crate::computer::economy`)
    /// **[likely: a file's computer player starts with `+0x79` set]**. So where the bounds are
    /// not yet lent (the computer players are made after the load), the shipped medium
    /// table's are drawn between, which moves the generator alike.
    fn loaded_catch_up(&mut self, owner: u8, epoch: u8) {
        assert!(!self.loaded_computer(owner), "a human's hook");
        assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch tech");
        let reached = self.player(owner).map_or(epoch, |p| p.epoch);
        for slot in 1..owner {
            if self.loaded_computer(slot) {
                self.loaded_catch_up_draw(slot, reached);
            }
        }
    }

    /// One catch-up of computer player `slot` while a file loads (`ScheduleEpochCatchUp`
    /// 00431533), for a human whose tree stands in epoch `reached`: its draw, the value dropped
    /// ([`World::loaded_catch_up`]).
    pub(crate) fn loaded_catch_up_draw(&mut self, slot: u8, reached: u8) {
        assert!(self.loaded_computer(slot), "a computer player's catch-up");
        let lent = self.computer_state.catch_up[usize::from(slot)];
        let (low, high) =
            if reached == 9 { (60_000, 120_000) } else { lent.unwrap_or(SHIPPED_CATCH_UP) };
        let delay = self.random_integer(low, high.max(low));
        assert!(delay >= low, "drawn in its bounds");
    }

    /// `RefreshForNewEpoch` (0043d330) for computer player `owner`: the epoch's upgrade lines
    /// researched for nothing, then the favorites drawn again, land, sea and air.
    fn refresh_for_new_epoch(&mut self, owner: u8, epoch: u8) {
        let Some(mut computer) = self.computer_state.players[usize::from(owner)] else { return };
        self.research_nodes(owner, epoch, Some(super::military::UPGRADE_LINE_KIND));
        let now = self.player(owner).map_or(epoch, |p| p.epoch);
        super::military::redraw_favorites(self, &mut computer, now);
        self.computer_state.players[usize::from(owner)] = Some(computer);
        // The research is never part of a load here (`DAT_00918e98` clear): the personnel.
        self.retire_unseen(owner);
        // Then the combat manager's new-epoch attack (`FUN_00470e16`, `computer::epoch_attack`).
        self.attack_for_epoch(owner, epoch);
        assert_eq!(computer.player, owner, "its own slot");
        assert_eq!(computer.favorite_epoch, now, "drawn for the epoch it stands in");
    }

    /// The personnel refresh (`FUN_00482b10`, on the combat manager's personnel `+0x54`): with
    /// at least one human player (slot 29, listed from the last slot down to 1) and the
    /// computer player's epoch above 8 (its tech tree's `+0x4e4`), each of its units of a
    /// retired object id ([`RETIRED`], `class+0x4b8`) whose class's tech is obsolete (node slot
    /// 2), with hit points left (`+0x3c`), and which some human does not see
    /// (`IsUnitVisibleToPlayer_00631b64` with 1, whole-map sight counting) is listed; then,
    /// last listed first, each is killed as by damage (slot 24 `Kill(1, 0, 0)`). No draw.
    /// Returns how many died.
    ///
    /// The units are met in the player's list order (`+0x450`). All are listed before the first
    /// dies, since a death can change what an ally sharing sight sees.
    pub(crate) fn retire_unseen(&mut self, owner: u8) -> u32 {
        let mut people = 0u32;
        for slot in 1..self.players_in_use() {
            if self.player(slot).is_some() && self.is_human(slot) {
                people |= 1 << slot;
            }
        }
        self.retire_unseen_by(owner, people)
    }

    /// [`World::retire_unseen`] with the people given, a bit each, walked from the last slot.
    fn retire_unseen_by(&mut self, owner: u8, people: u32) -> u32 {
        let mut humans = [0u8; PLAYER_COUNT_MAX];
        let mut human_count = 0usize;
        for slot in (1..self.players_in_use()).rev() {
            if people >> slot & 1 == 1 {
                humans[human_count] = slot;
                human_count += 1;
            }
        }
        let epoch = self.player(owner).map_or(0, |p| p.epoch);
        if human_count == 0 || epoch <= 8 {
            return 0;
        }
        let humans = &humans[..human_count];
        let mut listed = [0u32; RETIRED_MAX];
        let mut count = 0usize;
        for index in self.owner_list(owner) {
            let unit = &self.units()[crate::map::index(index)];
            if !unit.alive || unit.hit_points < 1 {
                continue;
            }
            if !RETIRED.contains(&unit.class) || !self.class_obsolete(owner, unit.class) {
                continue;
            }
            let visible = crate::triggers::conditions::visible_to;
            if humans.iter().any(|h| !visible(self, unit, *h, true)) {
                crate::room::push("units to retire", &mut listed, &mut count, unit.id);
            }
        }
        for id in listed[..count].iter().rev() {
            // One that died with another of them (a transport's) is past killing.
            let Some(index) = self.index_of(*id) else { continue };
            if self.units()[crate::map::index(index)].alive {
                self.unit_mut(index).hit_points = 0;
                self.kill(index);
            }
        }
        assert!(human_count < PLAYER_COUNT_MAX, "the world is no human");
        assert!(count <= RETIRED_MAX, "a bounded list");
        u32::try_from(count).expect("a short list")
    }

    /// Whether the tech of `owner`'s class `class` is obsolete for it (tech node slot 2,
    /// 005bf028: its `+5`, or its end epoch below the current one, [`World::tech_obsolete`]); a
    /// class with no tech has no node, and is not. A tech may end in the epoch it starts in.
    fn class_obsolete(&self, owner: u8, class: u16) -> bool {
        let Some(kind) = self.rules.classes.get(usize::from(class)) else { return false };
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else { return false };
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(tech.id == kind.tech_id, "the class's own tech");
        self.tech_obsolete(owner, tech.id)
    }

    /// `ScheduleEpochCatchUp` (00431533) for every computer player, from slot 1, when human
    /// `human` reaches an epoch.
    fn catch_up_with(&mut self, human: u8) {
        let reached = self.player(human).map_or(0, |p| p.epoch);
        let now = self.now_milliseconds();
        for slot in 1..self.players_in_use() {
            let at = usize::from(slot);
            let (Some(mut computer), Some((low, high))) =
                (self.computer_state.players[at], self.computer_state.catch_up[at])
            else {
                continue;
            };
            let (low, high) = if reached == 9 { (60_000, 120_000) } else { (low, high) };
            let delay = self.random_integer(low, high.max(low));
            let next = delay.wrapping_add(now);
            let own = self.player(slot).map_or(0, |p| p.epoch);
            if own < reached && (computer.epoch_ms < now || next < computer.epoch_ms) {
                computer.epoch_ms = next;
            }
            self.computer_state.players[at] = Some(computer);
            assert!((low..=high.max(low)).contains(&delay), "drawn in its bounds");
            assert!(own >= reached || computer.epoch_ms >= now || next < now, "not left behind");
        }
        assert!(self.player_count() as usize <= PLAYER_COUNT_MAX, "player slots");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::RETIRED;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// A fixture of computer player 1 and human 2 whose classes 11 (a Cavalry Archer's object
    /// id) and 54 (an Archery Range's) are fighters on tech 9300, of epoch 8 alone.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes.resize(400, crate::classes::Class::default());
        let fighter = crate::classes::Class { tech_id: 9300, ..fixture.classes[1] };
        fixture.classes[11] = fighter;
        fixture.classes[54] = fighter;
        let tech = crate::techs::Tech {
            id: 9300,
            object: 11,
            epoch: 8,
            end_epoch: 8,
            ..crate::techs::Tech::default()
        };
        fixture.techs.push(tech);
        assert!(RETIRED.contains(&11) && RETIRED.contains(&54), "retired object ids");
        fixture
    }

    /// A generated game's start in epoch 9 (`CreatePlayers_0052f327` with the loading flag
    /// down): computer 2's tree replay reaches epoch 9 and its refresh retires its unseen
    /// Cavalry Archer, human 1 being in the slot below; the one beside human 1's fighter lives.
    /// With the computer in slot 1, below the human, no person is in the world yet and nothing
    /// dies.
    #[test]
    fn a_generated_start_in_epoch_nine_retires_against_the_people_below() {
        for (computer, human, dies) in [(2u8, 1u8, true), (1, 2, false)] {
            let mut fixture = fixture();
            let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
            fixture.techs.splice(0..0, (0..10).map(epoch));
            let mut world = fixture.world(7);
            world.start_towns();
            world.spawn(human, 1, 5.5, 5.5, None).unwrap();
            let seen = world.spawn(computer, 11, 6.5, 5.5, None).unwrap();
            let far = world.spawn(computer, 11, 9.5, 6.5, None).unwrap();
            world.create_generated_players(&[(9, 13), (9, 13)], 1 << computer);
            assert!(world.unit(seen).is_some_and(|u| u.alive), "seen by the person");
            let alive = world.unit(far).is_some_and(|u| u.alive && u.hit_points > 0);
            assert_eq!(alive, !dies, "computer {computer}, human {human}");
        }
    }

    /// A tech is obsolete once its end epoch has passed, not in it (slot 2 005bf028 tests
    /// `end < current`), and a disabled one is not obsolete: nothing of it is retired.
    #[test]
    fn the_refresh_keeps_units_through_their_end_epoch() {
        for (end, disabled, retired) in [(9, false, 0), (10, true, 0), (8, false, 1)] {
            let mut fixture = fixture();
            fixture.techs.iter_mut().filter(|t| t.id == 9300).for_each(|t| t.end_epoch = end);
            let mut world = fixture.world(7);
            world.spawn(2, 1, 5.5, 5.5, None).unwrap();
            world.spawn(1, 11, 9.5, 6.5, None).unwrap();
            world.set_epoch(1, 9);
            world.set_tech_disabled(1, 9300, disabled, false);
            assert_eq!(world.retire_unseen(1), retired, "end {end}, disabled {disabled}");
        }
    }

    /// The personnel refresh (`FUN_00482b10`): at epoch 9, computer 1's Cavalry Archer in the
    /// four tiles from human 2's fighter, unseen, and its Archery Range as far die; the Archer beside
    /// the human's fighter, seen, lives, and so does a fighter of a class not retired. At epoch
    /// 8 nothing dies, nor with no human. No draw is made.
    #[test]
    fn the_refresh_retires_old_units_no_human_sees() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        world.spawn(2, 1, 5.5, 5.5, None).unwrap();
        let seen = world.spawn(1, 11, 6.5, 5.5, None).unwrap();
        let far = world.spawn(1, 11, 9.5, 6.5, None).unwrap();
        let range = world.spawn(1, 54, 6.5, 9.5, None).unwrap();
        let other = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        world.set_epoch(1, 8);
        let before = world.random_state();
        assert_eq!(world.retire_unseen(1), 0, "epoch 8 keeps them");
        world.set_epoch(1, 9);
        assert_eq!(world.retire_unseen(1), 2, "the two unseen old units");
        assert_eq!(world.random_state(), before, "no draw");
        let alive = |world: &crate::world::World<'_>, id| world.unit(id).is_some_and(|u| u.alive);
        assert!(alive(&world, seen), "a human sees it");
        assert!(!alive(&world, far) && !alive(&world, range), "retired");
        assert!(alive(&world, other), "not of a retired object");
    }

    /// A file's load replays computer player 1's starting epochs 0 and 1 (`CreatePlayers` →
    /// `SetUpAtGameStart` → `RefreshForNewEpoch`): epoch 0 draws its one land class (a kind,
    /// then a class: two draws), epoch 1 has none and keeps it. Human 2's replay catches
    /// computer 1 up once an epoch; a replay outside a load draws nothing. The first step hands
    /// the favorites over, so the
    /// first think draws none; they go through a save while held.
    #[test]
    fn a_load_draws_the_computer_players_favorites() {
        let make = || {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
            fixture.techs.splice(0..0, (0..2).map(epoch));
            fixture.classes[2].unit_class = 5;
            (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
            fixture
        };
        let (mut fixture, mut other) = (make(), make());
        let mut world = fixture.world(7);
        world.set_computer_kinds(1 << 1);
        let mut random = rts_engine::random::Random::with_state(world.random_state());
        let before = world.random_state();
        world.recording.loading = true;
        world.start_epochs(1, 1, 13);
        let _ = (random.next_in_series(), random.next_in_series());
        assert_eq!(world.random_state(), random.state(), "two draws, at epoch 0");
        let drawn = world.computer_state.drawn[1].expect("drawn");
        assert_eq!((drawn.land, drawn.sea, drawn.air, drawn.epoch), (Some(2), None, None, 1));
        world.start_epochs(2, 1, 13);
        // Human 2's epochs 0 and 1 each catch computer 1 up: a draw each (0055a569).
        let _ = (random.next_in_series(), random.next_in_series());
        assert_eq!(world.random_state(), random.state(), "a catch-up an epoch");
        assert!(world.computer_state.drawn[2].is_none(), "a human keeps no favorites");
        let words = super::drawn_words(&world.computer_state.drawn);
        assert_eq!(super::drawn_from_words(&words), Some(world.computer_state.drawn), "saved");
        world.recording.loading = false;
        let mut play = other.world(7);
        play.set_computer_kinds(1 << 1);
        play.start_epochs(1, 1, 13);
        assert_eq!(play.random_state(), before, "no load, no draw");
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        let computer = world.computer_state.players[1].expect("started");
        assert_eq!((computer.favorite, computer.favorite_epoch), (Some(2), 1), "handed over");
        assert!(world.computer_state.drawn.iter().all(Option::is_none), "and let go");
    }

    /// The refresh researches the reached epoch's upgrade lines before it picks (0043d330:
    /// `ResearchTechsOfKind_005bddbd` with 7, then 00430492). Computer 1 starts in epoch 0, whose
    /// tech 1010 makes the one land class's tech obsolete. As an upgrade line (kind 7) it is
    /// researched first, so no class is left: no favorite and no draw. As any other kind the
    /// class is still picked, with two draws. NeoEE's game 5036 lost its Heinkel so.
    #[test]
    fn a_start_researches_the_upgrade_lines_before_it_picks() {
        for (kind, picked) in [(crate::epochs::UPGRADE_KIND, None), (1, Some(2))] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[2].unit_class = 5;
            (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
            let effect = crate::effects::Effect {
                kind: 9,
                tech_id: fixture.classes[2].tech_id,
                ..crate::effects::Effect::default()
            };
            let first = u16::try_from(fixture.event_effects.len()).unwrap();
            fixture.event_effects.push(u16::try_from(fixture.effects.len()).unwrap());
            fixture.effects.push(effect);
            let research_event = i32::try_from(fixture.events.len()).unwrap();
            fixture.events.push(crate::effects::Event { first, count: 1 });
            let tech = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
            let line = crate::techs::Tech { kind, research_event, ..tech(1010) };
            fixture.techs.splice(0..0, [tech(0), tech(1), line]);
            let mut world = fixture.world(7);
            world.set_computer_kinds(1 << 1);
            let mut random = rts_engine::random::Random::with_state(world.random_state());
            world.recording.loading = true;
            world.start_epochs(1, 0, 13);
            let drawn = world.computer_state.drawn[1].expect("the hook ran");
            assert_eq!(drawn.land, picked, "kind {kind}");
            if picked.is_some() {
                let _ = (random.next_in_series(), random.next_in_series());
            }
            assert_eq!(world.random_state(), random.state(), "kind {kind}: two draws a pick");
        }
    }

    /// The file's saved favorites (`EEComputerPlayer::Load` 004321de) stand where the start's
    /// picks find no class: computer 1 saved land 3, sea 4 and air 5; its epoch 0 picks land
    /// class 2 (two draws) and nothing at sea or in the air, so it keeps 4 and 5. A human's
    /// saved words are none of its own, and an id past the rules is left out.
    #[test]
    fn a_load_keeps_the_saved_favorites_no_pick_replaces() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
        fixture.techs.splice(0..0, (0..2).map(epoch));
        let count = fixture.classes.len().max(8);
        fixture.classes.resize(count, crate::classes::Class::default());
        fixture.classes[2].unit_class = 5;
        (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
        let mut world = fixture.world(7);
        world.set_computer_kinds(1 << 1);
        world.recording.loading = true;
        world.load_favorites(1, [3, 4, 5]);
        world.load_favorites(2, [3, 4, 5]);
        assert!(world.computer_state.drawn[2].is_none(), "a human has none");
        world.start_epochs(1, 1, 13);
        let drawn = world.computer_state.drawn[1].expect("drawn");
        assert_eq!((drawn.land, drawn.sea, drawn.air, drawn.epoch), (Some(2), Some(4), Some(5), 1));
        world.computer_state.drawn[1] = None;
        world.load_favorites(1, [3, 4, 9000]);
        let drawn = world.computer_state.drawn[1].expect("loaded");
        assert_eq!((drawn.land, drawn.sea, drawn.air), (Some(3), Some(4), None), "past the rules");
    }

    /// A human's load-time catch-up (0055a569 under `CreatePlayers`) finds only the computer
    /// players below it: human 1 below computer 2 draws nothing, human 3 above it draws once
    /// for each epoch its tree replays; a slot past the players in use is not made and draws
    /// nothing; and an epoch-9 human draws between 60 and 120 s.
    #[test]
    fn a_loaded_human_catches_up_the_computer_players_below_it() {
        let make = || {
            let mut fixture = Fixture::new();
            fixture.players = 4;
            let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
            fixture.techs.splice(0..0, (0..10).map(epoch));
            fixture
        };
        let (mut fixture, mut other) = (make(), make());
        let mut world = fixture.world(7);
        world.set_computer_kinds(1 << 2);
        world.set_players_in_use(4);
        world.recording.loading = true;
        // Computer 2's own epoch draws its favorites first.
        world.start_epochs(2, 0, 13);
        assert!(world.computer_state.drawn[2].is_some(), "computer 2 picked");
        let before = world.random_state();
        world.start_epochs(1, 1, 13);
        assert_eq!(world.random_state(), before, "nothing below human 1");
        let mut replay = rts_engine::random::Random::with_state(before);
        world.start_epochs(3, 1, 13);
        for _ in 0..2 {
            replay.integer_stored(60_000, 720_000);
        }
        assert_eq!(world.random_state(), replay.state(), "two epochs, a draw each");
        let mut nine = other.world(7);
        nine.set_computer_kinds(1 << 1);
        nine.set_players_in_use(3);
        nine.recording.loading = true;
        let before = nine.random_state();
        nine.start_epochs(3, 1, 13);
        assert_eq!(nine.random_state(), before, "slot 3 is not in use");
        nine.start_epochs(2, 9, 13);
        let mut replay = rts_engine::random::Random::with_state(before);
        for epoch in 0..=9 {
            let (low, high) = if epoch == 9 { (60_000, 120_000) } else { (60_000, 720_000) };
            replay.integer_stored(low, high);
        }
        assert_eq!(nine.random_state(), replay.state(), "epoch 9's minute or two");
    }

    /// With no human in the game nothing is retired, whatever the epoch.
    #[test]
    fn the_refresh_needs_a_human() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        let far = world.spawn(1, 11, 9.5, 6.5, None).unwrap();
        world.set_epoch(1, 9);
        assert_eq!(world.retire_unseen(1), 0, "no human to hide from");
        assert!(world.unit(far).is_some_and(|u| u.alive), "kept");
    }

    /// An epoch that comes in play without research (`AdvanceOneEpoch` 005bc15d, the
    /// `IncrementEpic` message) tells the computer players as a researched one does, since
    /// `EETechTreeEpoch::Research` (005bde0f) runs `OnResearched` either way: human 2's advance
    /// to epoch 1 makes one draw (epoch 0, already researched, makes none) and brings computer
    /// 1's epoch time in from an hour; computer 1's own ends its advance and empties the
    /// counter of epoch 1; and before the computer players start nothing is told.
    #[test]
    fn an_epoch_given_in_play_tells_the_computer_players() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let epoch =
            |id| crate::techs::Tech { id, advance_required: 2, ..crate::techs::Tech::default() };
        fixture.techs.splice(0..0, (0..3).map(epoch));
        let mut world = fixture.world(7);
        (1..3).for_each(|player| world.start_epochs(player, 0, 13));
        let before = world.random_state();
        world.advance_one_epoch(2);
        assert_eq!(world.random_state(), before, "nobody to tell yet");
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        world.computer_state.catch_up[1] = Some((60_000, 720_000));
        let mut computer = world.computer_state.players[1].expect("started");
        (computer.epoch_ms, computer.advancing) = (3_600_000, true);
        world.computer_state.players[1] = Some(computer);
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        world.advance_one_epoch(2);
        let delay = replay.integer_stored(60_000, 720_000);
        assert_eq!(world.random_state(), replay.state(), "one epoch, one draw");
        let computer = world.computer_state.players[1].expect("still playing");
        assert_eq!(i64::from(computer.epoch_ms), i64::from(delay), "caught up from now");
        assert!(computer.advancing, "a human's epoch is not its own");
        world.advance_one_epoch(1);
        let computer = world.computer_state.players[1].expect("still playing");
        let state = world.player(1).expect("in the game");
        assert!(!computer.advancing && computer.retime, "its own advance is over");
        assert_eq!((state.epoch, state.epoch_progress[1]), (1, 0), "epoch 1, its counter emptied");
    }
}

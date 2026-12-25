//! Teams (`EETeam`, `notes/players.md` 10): the world's list of player groups that win
//! together, kept from the stances as the original keeps them.
//!
//! The world holds a vector of teams (`EEWorld+0x9b4`, 0x18 bytes each: a vector of player
//! slots at `+8` and the team's wonder condition at `+0x14`). A game whose file lists no teams
//! forms them before the first tick (`FUN_0052df23`): one team for each player in the game,
//! then, for each pair at peace (the first toward the second), the pair's team
//! (`FUN_0052d27f`). Stances change them as they are ordered (`FUN_0052d5d7`): mutual peace
//! merges, the end of mutual peace splits (`FUN_00530f24`), and a player going out leaves every
//! team it is on (`FUN_00530c2f`). A team that loses members is rebuilt from what is left
//! (`FUN_0052d075`), which takes in every team whose members are all at peace with all of its
//! own both ways, and every empty team, testing each against the team as it has grown. So a
//! remainder with nobody in it takes in the first team in the list, then those at peace with
//! that one **[sure: read from the disassembly at 0052d075]**; the victory check reads the
//! list (`crate::victory`).
//!
//! Each player also keeps its own list of allies (`EEPlayer+0x884`), which a flare, a computer
//! player's aid and its idle transports walk. The start fills it in slot order
//! (`EEGameState::CreateGame_0052599b`); from then on a peace made mutual puts each of the two at
//! the back of the other's, and its end takes them out (`SetDiplomaticStanceToward` 0055b8e1). So
//! the port keeps when each pair's peace became mutual ([`Alliances`]) and orders by it
//! ([`World::allies_of`]). Nothing else takes a player out: one out of the game stays on the lists
//! of those at peace with it (`EEWorld::MarkPlayerOut_0052e2b7` leaves them alone), and each caller
//! that wants only those still playing asks.

use crate::world::{PLAYER_COUNT_MAX, World};

/// The most teams the world keeps. The original's vector has no limit; forming makes one per
/// player and at most one per pair (17 + 136), and each merge takes in at least the two teams
/// it starts from when they are mutually at peace, so the list stays near the players' count.
/// The scenario reader accepts as many from a file (`scenario::world::TEAM_COUNT_MAX`).
pub const TEAM_COUNT_MAX: u16 = 256;
const _: () = assert!(TEAM_COUNT_MAX as usize >= PLAYER_COUNT_MAX * (PLAYER_COUNT_MAX + 1) / 2);

/// The slots a team can hold: every player slot once.
#[allow(clippy::cast_possible_truncation, reason = "17 slots, checked below")]
const MEMBERS_MAX: u8 = PLAYER_COUNT_MAX as u8;
const _: () = assert!(MEMBERS_MAX as usize == PLAYER_COUNT_MAX && PLAYER_COUNT_MAX <= 32);

/// What hands a team to [`World::load_teams`].
pub type Push<'a> = &'a mut dyn FnMut(Team);

/// One team: its members in the order they joined (`EETeam+8`). Most of what reads a team tests
/// all of its members, whatever their order; the computer players' wonder check walks them from
/// the last (`FUN_00472120`, `computer::wonder_response`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Team {
    /// The first `count` are the members; the rest are 0.
    order: [u8; PLAYER_COUNT_MAX],
    count: u8,
}

impl Team {
    pub const EMPTY: Team = Team { order: [0; PLAYER_COUNT_MAX], count: 0 };
    /// The bit of a team's word that says its members' order follows, as it does when they did
    /// not join in their slots' order.
    const ORDERED: u32 = 1 << 31;
    /// How many members an order's word holds, and the bits of each.
    const PER_WORD: usize = 6;
    const MEMBER_BITS: usize = 5;

    /// The members, the first to join first.
    pub fn members(&self) -> impl DoubleEndedIterator<Item = u8> + '_ {
        assert!(self.count <= MEMBERS_MAX, "each slot once");
        assert!(self.order[usize::from(self.count)..].iter().all(|m| *m == 0), "no more");
        self.order[..usize::from(self.count)].iter().copied()
    }

    /// The members as a bit per slot.
    pub fn mask(&self) -> u32 {
        let mask = self.members().fold(0u32, |mask, member| mask | 1 << member);
        assert!(mask >> MEMBERS_MAX == 0, "only slots are members");
        assert_eq!(mask.count_ones(), u32::from(self.count), "each once");
        mask
    }

    /// The team of the slots of `mask`, lowest first.
    fn of(mask: u32) -> Team {
        assert!(mask >> MEMBERS_MAX == 0, "only slots are members");
        let mut team = Team::EMPTY;
        (0..MEMBERS_MAX).filter(|m| mask >> m & 1 == 1).for_each(|m| team.add(m));
        assert_eq!(team.mask(), mask, "those asked for");
        team
    }

    /// How many members it has.
    pub fn count(&self) -> u8 {
        assert!(self.count <= MEMBERS_MAX, "each slot once");
        assert!(self.order.len() == usize::from(MEMBERS_MAX), "room for every slot");
        self.count
    }

    /// Whether `player` is a member (`FUN_004413d0`, a find over the members).
    pub fn contains(&self, player: u8) -> bool {
        let found = self.members().any(|member| member == player);
        assert!(!found || self.count != 0, "a member makes a team non-empty");
        found
    }

    /// Whether both players are members (`EETeam::Contains` 0052bd63).
    pub fn contains_both(&self, first: u8, second: u8) -> bool {
        let both = self.contains(first) && self.contains(second);
        assert!(!both || self.count() > u8::from(first != second), "both listed");
        both
    }

    /// Adds `player` at the back unless it is a member already (`EETeam::AddPlayer` 0052bca0).
    pub fn add(&mut self, player: u8) {
        assert!(player < MEMBERS_MAX, "a player slot");
        if !self.contains(player) {
            self.order[usize::from(self.count)] = player;
            self.count += 1;
        }
        assert!(self.contains(player), "added");
    }

    /// The members but `player` (`EETeam::RemovePlayer` 0052bcfb, which copies the members out
    /// and erases the player from the copy), the others keeping their order.
    pub fn without(&self, player: u8) -> Team {
        let mut rest = Team::EMPTY;
        self.members().filter(|member| *member != player).for_each(|member| rest.add(member));
        assert!(!rest.contains(player), "the player is gone");
        assert_eq!(rest.count() + u8::from(self.contains(player)), self.count(), "only it");
        rest
    }

    /// Adds each member of `other`, from its first (`EETeam::Merge` 0052bc6c).
    pub fn merge(&mut self, other: &Team) {
        let before = self.mask();
        other.members().for_each(|member| self.add(member));
        assert_eq!(self.mask(), before | other.mask(), "the union");
        assert!(self.count() >= other.count(), "it holds the other's members");
    }

    /// Its words: the members a bit a slot, then, when they did not join lowest first, their
    /// order.
    fn words(&self, put: &mut dyn FnMut(u32)) {
        let mask = self.mask();
        if *self == Team::of(mask) {
            put(mask);
            return;
        }
        put(mask | Self::ORDERED);
        for part in self.order.chunks(Self::PER_WORD) {
            let member = |word: u32, m: &u8| word << Self::MEMBER_BITS | u32::from(*m);
            put(part.iter().rev().fold(0, member));
        }
        assert!(self.count > 1, "two to be out of order");
        assert!(usize::from(MEMBERS_MAX) < 1 << Self::MEMBER_BITS, "a slot in its bits");
    }

    /// Reads what [`Team::words`] wrote, `None` for a team no game writes.
    fn from_words(next: &mut dyn FnMut() -> Option<u32>) -> Option<Team> {
        let word = next()?;
        let mask = word & !Self::ORDERED;
        if mask >> MEMBERS_MAX != 0 {
            return None;
        }
        let sorted = Team::of(mask);
        if word == mask {
            return Some(sorted);
        }
        let mut team = Team { count: sorted.count, ..Team::EMPTY };
        for part in team.order.chunks_mut(Self::PER_WORD) {
            let mut word = next()?;
            for member in part {
                *member = word.to_le_bytes()[0] & ((1 << Self::MEMBER_BITS) - 1);
                word >>= Self::MEMBER_BITS;
            }
            if word != 0 {
                return None;
            }
        }
        // Each of the mask's members once, out of order, and nothing after them.
        let (own, rest) = team.order.split_at(usize::from(team.count));
        let held = own.iter().fold(0u32, |held, member| held | 1 << member);
        let known = held == mask && rest.iter().all(|m| *m == 0) && team != sorted;
        assert!(!known || team.mask() == mask, "the same members");
        known.then_some(team)
    }
}

/// The pairs of players, each once.
const PAIRS: usize = PLAYER_COUNT_MAX * (PLAYER_COUNT_MAX - 1) / 2;

/// When each pair's peace became mutual, counted in alliances made in play: 0 for a pair at
/// peace since the start. A pair at war keeps its last count, which nothing reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Alliances {
    made: u32,
    pairs: [u32; PAIRS],
}

impl Alliances {
    const EMPTY: Alliances = Alliances { made: 0, pairs: [0; PAIRS] };

    /// Where the pair of `one` and `other` is kept.
    fn at(one: u8, other: u8) -> usize {
        let (low, high) = (usize::from(one.min(other)), usize::from(one.max(other)));
        assert!(low < high, "two players");
        assert!(high < PLAYER_COUNT_MAX, "player slots");
        high * (high - 1) / 2 + low
    }

    /// The pair's peace became mutual now.
    fn make(&mut self, one: u8, other: u8) {
        self.made = self.made.saturating_add(1);
        self.pairs[Self::at(one, other)] = self.made;
        assert!(self.made > 0, "after every alliance of the start");
        assert!(self.pairs.iter().all(|at| *at <= self.made), "none later");
    }
}

/// The world's teams, in order, and whether they have been formed for this game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Teams {
    list: [Team; TEAM_COUNT_MAX as usize],
    count: u16,
    /// Whether the game's teams exist: loaded from the file or formed before the first tick.
    pub(crate) formed: bool,
    alliances: Alliances,
}

impl Teams {
    pub const EMPTY: Teams = Teams {
        list: [Team::EMPTY; TEAM_COUNT_MAX as usize],
        count: 0,
        formed: false,
        alliances: Alliances::EMPTY,
    };
    /// The bit of the words' head that says alliances made in play follow the teams.
    const ALLIANCES: u32 = 1 << 31;

    /// How many teams there are.
    pub fn len(&self) -> u16 {
        assert!(self.count <= TEAM_COUNT_MAX, "within the list");
        assert!(self.formed || self.count == 0, "no teams before they are formed");
        self.count
    }

    pub fn is_empty(&self) -> bool {
        assert!(self.count <= TEAM_COUNT_MAX, "within the list");
        self.len() == 0
    }

    /// The teams in order.
    pub fn all(&self) -> &[Team] {
        assert!(self.count <= TEAM_COUNT_MAX, "within the list");
        &self.list[..usize::from(self.count)]
    }

    /// Appends a team (`VectorPushBack_EETeam_00531e72`). A full list keeps what it has
    /// **[port: the original's vector grows]**.
    pub(crate) fn push(&mut self, team: Team) {
        assert!(self.count <= TEAM_COUNT_MAX, "within the list");
        if self.count == TEAM_COUNT_MAX {
            return;
        }
        self.list[usize::from(self.count)] = team;
        self.count += 1;
        assert_eq!(self.list[usize::from(self.count - 1)], team, "appended");
    }

    /// Erases team `at`, moving the later ones down (`VectorErase_Stride24_00531e9e`).
    fn erase(&mut self, at: u16) {
        assert!(at < self.count, "a team in the list");
        let (at, end) = (usize::from(at), usize::from(self.count));
        self.list.copy_within(at + 1..end, at);
        self.count -= 1;
        self.list[usize::from(self.count)] = Team::EMPTY;
        assert!(self.count < TEAM_COUNT_MAX, "one fewer");
    }

    /// Empties the list, for a world whose teams are about to be loaded.
    pub(crate) fn clear(&mut self) {
        *self = Teams::EMPTY;
        assert_eq!(self.count, 0);
        assert!(!self.formed);
    }

    /// The teams' words for the checksum and the save: the count, then each team's members,
    /// then, once an alliance was made in play, how many were and each pair's.
    pub(crate) fn words(&self, put: &mut dyn FnMut(u32)) {
        let made = self.alliances.made;
        let follow = if made > 0 { Self::ALLIANCES } else { 0 };
        put(u32::from(self.formed) | u32::from(self.count) << 1 | follow);
        self.all().iter().for_each(|team| team.words(put));
        if made > 0 {
            put(made);
            self.alliances.pairs.iter().for_each(|at| put(*at));
        }
        assert!(self.count <= TEAM_COUNT_MAX);
        assert!(made > 0 || self.alliances == Alliances::EMPTY, "nothing left out");
    }

    /// Reads what [`Teams::words`] wrote, `None` on a word out of range.
    pub(crate) fn from_words(next: &mut dyn FnMut() -> Option<u32>) -> Option<Teams> {
        let head = next()?;
        let (formed, count) = (head & 1 == 1, (head & !Self::ALLIANCES) >> 1);
        if count > u32::from(TEAM_COUNT_MAX) || (!formed && count > 0) {
            return None;
        }
        let mut teams = Teams { formed, ..Teams::EMPTY };
        for _ in 0..count {
            teams.push(Team::from_words(next)?);
        }
        if head & Self::ALLIANCES != 0 {
            teams.alliances.made = next().filter(|made| *made > 0)?;
            for pair in &mut teams.alliances.pairs {
                *pair = next().filter(|at| *at <= teams.alliances.made)?;
            }
        }
        assert_eq!(u32::from(teams.count), count, "every team read");
        Some(teams)
    }
}

impl World<'_> {
    /// The world's teams.
    pub fn teams(&self) -> &Teams {
        assert!(self.teams.count <= TEAM_COUNT_MAX);
        &self.teams
    }

    /// A person's seat replacing `seat`'s computer player (`ReplaceComputerPlayerWithHuman_
    /// 0052da13`): the new player takes the old one's list of allies in its order, and every
    /// other player that listed the old one drops it and appends the new one at its back. The
    /// pairs are restamped in the seat's own list's order, which keeps that order and puts the
    /// seat behind every older ally in each other list. Returns how many lists it moved in.
    pub(crate) fn seat_goes_to_the_back(&mut self, seat: u8) -> usize {
        let mut list = [0u8; PLAYER_COUNT_MAX];
        let count = self.allies_of(seat, &mut list);
        for other in &list[..count] {
            self.teams.alliances.make(seat, *other);
        }
        let mut again = [0u8; PLAYER_COUNT_MAX];
        assert_eq!(self.allies_of(seat, &mut again), count, "the same allies");
        assert_eq!(again[..count], list[..count], "in the same order");
        count
    }

    /// `player`'s allies in its list's order (`+0x884`): those at peace with it both ways, the
    /// start's in slot order and then each as the peace became mutual, a defeated one still among
    /// them (only `RemoveFromList888_0055940d` takes one out, for war or a seat's new player).
    /// A player whose own file turns its shared sight off starts with none (`EEPPlayerHelper::
    /// Restore` 0053f0d5 asks the list's owner `+0xb3f`), and lists those it makes in play.
    /// A file's record past the players in use is in no list (`GameStateTakePlayerHelper_0053e2a3`
    /// takes it out of every one). Returns how many it wrote to `out`.
    pub(crate) fn allies_of(&self, player: u8, out: &mut [u8; PLAYER_COUNT_MAX]) -> usize {
        let pairs = &self.teams.alliances.pairs;
        let unshared = !self.players[usize::from(player)].shared_sight;
        let mut count = 0usize;
        for other in 1..self.players_in_use() {
            if other == player
                || self.player(other).is_none()
                || self.at_war(player, other)
                || self.at_war(other, player)
                || (unshared && pairs[Alliances::at(player, other)] == 0)
            {
                continue;
            }
            out[count] = other;
            count += 1;
        }
        out[..count].sort_unstable_by_key(|ally| (pairs[Alliances::at(player, *ally)], *ally));
        assert!(count < PLAYER_COUNT_MAX, "others only");
        assert!(out[..count].iter().all(|a| *a != player), "never itself");
        count
    }

    /// The position of the first team holding `player`, 0 when none does
    /// (`EEPlayer::GetTeamIndex_0055701a`).
    pub fn team_index(&self, player: u8) -> u16 {
        let found = self.teams.all().iter().position(|t| t.contains(player));
        let index = found.map_or(0, |at| u16::try_from(at).expect("under TEAM_COUNT_MAX"));
        assert!(index < self.teams.len().max(1), "a position in the list");
        index
    }

    /// Whether slot `player` holds a player (`EEWorld+0x74` is not null).
    fn exists(&self, player: u8) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(player < MEMBERS_MAX, "a player slot");
        self.players[usize::from(player)].present
    }

    /// Out of the game (`EEPlayer+0x467`): defeated, resigned or decided.
    pub(crate) fn out(&self, player: u8) -> bool {
        let state = self.player_state(player);
        let out = state.defeated || state.won || state.resigned;
        assert!(!state.resigned || state.defeated || state.won, "leaving is going out");
        out
    }

    /// Forms the teams of a game whose file lists none (`FUN_0052df23`): a team for each player
    /// in the game, then the pair's team for each pair whose first is at peace toward the
    /// second.
    pub(crate) fn form_teams(&mut self) {
        assert!(!self.teams.formed, "once a game");
        self.teams.clear();
        self.teams.formed = true;
        // The players in use (`+0xcc`), not a file's records past them (`notes/players.md` 10.7).
        let count = self.players_in_use.min(self.player_count());
        for player in 1..count {
            if !self.out(player) {
                let mut team = Team::EMPTY;
                team.add(player);
                self.teams.push(team);
            }
        }
        for first in 1..count {
            if self.out(first) {
                continue;
            }
            for second in first + 1..count {
                if !self.out(second) && !self.at_war(first, second) {
                    self.merge_teams(first, second);
                }
            }
        }
        self.declare_the_world_hostile(count);
        assert!(self.teams.formed, "formed");
        // Every player may be out (a game saved after its end), which leaves no team; each
        // player starts one and each pair at peace may append another (`FUN_0052d27f`), so a
        // team a player and a pair is the most.
        let pairs = u16::from(count) * u16::from(count.saturating_sub(1)) / 2;
        assert!(self.teams.len() <= u16::from(count) + pairs, "a team a player and a pair");
    }

    /// The end of forming (`FUN_0052df23`, read from the disassembly at 0052e03d): the world's
    /// player (`EEWorld+0x74`, held in a local as `this`) sets its stance toward every player
    /// slot below the count to 1, then every slot holding a player sets its stance toward the
    /// world to 1, each through `SetDiplomaticStanceToward` (0055b8e1). Stance 1 is war. Only
    /// a game that forms its teams does this: one whose file lists teams keeps the stances the
    /// file gives toward the world.
    fn declare_the_world_hostile(&mut self, count: u8) {
        for player in 1..count {
            self.set_war(0, player, true);
        }
        for player in 1..count {
            if self.exists(player) {
                self.set_war(player, 0, true);
            }
        }
        assert!((1..count).all(|p| self.at_war(0, p)), "the world toward every player");
        assert!((1..count).all(|p| !self.exists(p) || self.at_war(p, 0)), "and back");
    }

    /// Makes the team of `first` and `second`, taking in every team whose members are all at
    /// peace with both of them both ways (`EEWorld::MergeTeamsWithoutHostility_0052d27f`).
    fn merge_teams(&mut self, first: u8, second: u8) {
        assert!(
            usize::from(first) < PLAYER_COUNT_MAX && usize::from(second) < PLAYER_COUNT_MAX,
            "two player slots"
        );
        let mut team = Team::EMPTY;
        team.add(first);
        team.add(second);
        let mut at = 0u16;
        for _ in 0..TEAM_COUNT_MAX {
            if at >= self.teams.len() {
                break;
            }
            let other = self.teams.list[usize::from(at)];
            let hostile = other.members().any(|member| {
                self.at_war(first, member)
                    || self.at_war(member, first)
                    || self.at_war(second, member)
                    || self.at_war(member, second)
            });
            if hostile {
                at += 1;
            } else {
                team.merge(&other);
                self.teams.erase(at);
            }
        }
        self.teams.push(team);
        assert!(team.contains_both(first, second), "the pair's team");
    }

    /// Makes a team of `rest`, what a team kept when it lost a member, taking in every empty
    /// team and every team whose members are all at peace with all of its own both ways
    /// (`FUN_0052d075`); a member slot with no player is passed over on the one side the
    /// original tests it.
    fn regroup(&mut self, rest: Team) {
        let mut team = rest;
        let mut at = 0u16;
        for _ in 0..TEAM_COUNT_MAX {
            if at >= self.teams.len() {
                break;
            }
            let other = self.teams.list[usize::from(at)];
            if self.at_peace_with(&other, &team) {
                team.merge(&other);
                self.teams.erase(at);
            } else {
                at += 1;
            }
        }
        self.teams.push(team);
        assert!(team.mask() & rest.mask() == rest.mask(), "it keeps what was left");
    }

    /// Whether every existing member of `other` is at peace with every member of `team` both
    /// ways (the test of `FUN_0052d075`); true when either is empty.
    fn at_peace_with(&self, other: &Team, team: &Team) -> bool {
        for member in other.members().filter(|m| self.exists(*m)) {
            for own in team.members() {
                if self.exists(own) && self.at_war(own, member) {
                    return false;
                }
                if self.at_war(member, own) {
                    return false;
                }
            }
        }
        assert!(other.count() <= MEMBERS_MAX && team.count() <= MEMBERS_MAX);
        true
    }

    /// Ends the teams `first` and `second` share as their mutual peace ends: each becomes the
    /// two remainders without one of them, each rebuilt (`FUN_00530f24`).
    fn split_teams(&mut self, first: u8, second: u8) {
        assert!(
            usize::from(first) < PLAYER_COUNT_MAX && usize::from(second) < PLAYER_COUNT_MAX,
            "two player slots"
        );
        let mut rests = [Team::EMPTY; 2 * TEAM_COUNT_MAX as usize];
        let mut count = 0u16;
        let mut at = 0u16;
        for _ in 0..TEAM_COUNT_MAX {
            if at >= self.teams.len() {
                break;
            }
            let team = self.teams.list[usize::from(at)];
            if team.contains_both(first, second) {
                rests[usize::from(count)] = team.without(first);
                rests[usize::from(count) + 1] = team.without(second);
                count += 2;
                self.teams.erase(at);
            } else {
                at += 1;
            }
        }
        assert!(count <= 2 * TEAM_COUNT_MAX, "two remainders a team");
        for rest in &rests[..usize::from(count)] {
            self.regroup(*rest);
        }
    }

    /// Takes `player` out of every team it is on, each rebuilt from the rest (`FUN_00530c2f`, from
    /// `EEWorld::MarkPlayerOut_0052e2b7` and `EEWorld::PlayerLeft_00530bf8`).
    pub(crate) fn drop_from_teams(&mut self, player: u8) {
        if !self.teams.formed {
            return;
        }
        let mut rests = [Team::EMPTY; TEAM_COUNT_MAX as usize];
        let mut count = 0u16;
        let mut at = 0u16;
        for _ in 0..TEAM_COUNT_MAX {
            if at >= self.teams.len() {
                break;
            }
            let team = self.teams.list[usize::from(at)];
            if team.contains(player) {
                rests[usize::from(count)] = team.without(player);
                count += 1;
                self.teams.erase(at);
            } else {
                at += 1;
            }
        }
        assert!(count <= TEAM_COUNT_MAX, "a remainder a team");
        for rest in &rests[..usize::from(count)] {
            self.regroup(*rest);
        }
        assert!(count == 0 || !self.teams.all().iter().any(|t| t.contains(player)), "gone");
    }

    /// `player` sets its stance toward `other` in play (`FUN_0052d5d7`, from the ordered
    /// message and scenario triggers): the stance, then the teams. Making peace when `other`
    /// already was makes the pair's team; going to war from a peace `other` kept splits theirs.
    pub(crate) fn change_stance(&mut self, player: u8, other: u8, war: bool) {
        assert!(
            usize::from(player) < PLAYER_COUNT_MAX && usize::from(other) < PLAYER_COUNT_MAX,
            "two player slots"
        );
        let was_peace = !self.at_war(player, other);
        let answered = !self.at_war(other, player);
        // `SetDiplomaticStanceToward` 0055b8e1 takes its sight and stamp steps only when both
        // players' sight is on (`+0x466`), which the world's slot alone has off (`notes/world.md`).
        let sighted = player != 0 && other != 0;
        if sighted && !war && !was_peace && answered {
            // Peace made mutual restamps both players' wonders (`RestampUnitGainTimes_0055cba4`).
            self.restamp_wonders(player, other);
            // Each goes to the back of the other's list of allies.
            self.teams.alliances.make(player, other);
        }
        if sighted {
            self.set_war(player, other, war);
        } else {
            self.set_war_unseen(player, other, war);
        }
        if sighted && war && was_peace && answered && player != other {
            self.stop_viewing(player, other);
        }
        if self.teams.formed {
            if !war && !was_peace && answered {
                self.merge_teams(player, other);
            } else if war && was_peace && answered && player != other {
                self.split_teams(player, other);
            }
        }
        assert_eq!(self.at_war(player, other), war && player != other, "the stance is set");
    }

    /// Sets every standing wonder of both players to now (`RestampUnitGainTimes_0055cba4`, the
    /// gain stamps of each player's wonder list `+0x900`), so an alliance restarts its wonders'
    /// half hour.
    fn restamp_wonders(&mut self, first: u8, second: u8) {
        // The game clock in milliseconds, as `crate::victory` stamps them.
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        let both = 1u32 << first | 1 << second;
        for unit in &mut self.units[..crate::map::index(self.unit_count)] {
            if unit.wonder_listed && both >> unit.owner & 1 == 1 {
                unit.wonder_since = now;
            }
        }
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(units.iter().all(|u| !u.wonder_listed || u.wonder_since <= now), "none later");
        assert!(now > 0, "a stamp of the running clock");
    }

    /// Takes the teams a file lists (`EEWorld::SetUpGame_0052e7c8` copies the record's
    /// teams), each member a slot below [`PLAYER_COUNT_MAX`] (others are passed over), then
    /// takes every slot past the game's players out of them (`FUN_00530c2f` for each).
    pub fn load_teams(&mut self, teams: &mut dyn FnMut(Push<'_>)) {
        self.teams.clear();
        self.teams.formed = true;
        teams(&mut |team| self.teams.push(team));
        let count = self.player_count();
        for absent in count..MEMBERS_MAX {
            self.drop_from_teams(absent);
        }
        assert!(self.teams.formed, "the file's teams stand");
        assert!(self.teams.all().iter().all(|t| t.mask() >> count == 0), "only players");
    }
}

#[cfg(test)]
mod tests {
    use super::Team;
    use crate::world::tests::Fixture;

    fn team(members: &[u8]) -> Team {
        let mut team = Team::EMPTY;
        members.iter().for_each(|m| team.add(*m));
        team
    }

    fn masks(world: &crate::world::World<'_>) -> std::vec::Vec<u32> {
        world.teams().all().iter().map(Team::mask).collect()
    }

    extern crate std;

    /// `EETeam`'s members: adding keeps one of each, the remainder drops only the one, and a
    /// merge adds the other's members.
    #[test]
    fn a_team_keeps_its_members_in_order() {
        let mut first = team(&[3, 1, 3]);
        assert_eq!(first.mask(), 0b1010);
        assert!(first.contains_both(1, 3) && !first.contains_both(1, 2));
        assert_eq!(team(&[3, 1, 2]).without(1).mask(), 0b1100);
        first.merge(&team(&[2, 1, 4]));
        assert_eq!(first.members().collect::<std::vec::Vec<_>>(), [3, 1, 2, 4], "as they joined");
        assert_eq!(first.without(1).members().collect::<std::vec::Vec<_>>(), [3, 2, 4]);
    }

    /// A team's words keep the order its members joined in, one word for a team in its slots'
    /// order as every older save has it; an order that is not its members' is refused.
    #[test]
    fn a_team_is_saved_in_its_order() {
        let words = |team: &Team| {
            let mut words = std::vec::Vec::new();
            team.words(&mut |word| words.push(word));
            words
        };
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            let team = Team::from_words(&mut || words.next());
            team.filter(|_| words.next().is_none())
        };
        assert_eq!(words(&team(&[1, 3])), [0b1010], "the mask alone");
        assert_eq!(read(&[0b1010]), Some(team(&[1, 3])));
        let mut all: std::vec::Vec<u8> = (0..17).rev().collect();
        all.swap(2, 9);
        for members in [&[16, 1][..], &[3, 1, 2, 5, 4, 8, 7], &all] {
            let team = team(members);
            let mut words = words(&team);
            assert_eq!(read(&words), Some(team), "{members:?}");
            words[1] ^= 1;
            assert_eq!(read(&words), None, "another's order");
        }
    }

    /// Forming (`FUN_0052df23`) three players: 1 and 2 at peace both ways, 2 at peace toward 3
    /// only. Players 1 and 2 are one team; 3 keeps its own, and 2 and 3 share a third, since
    /// the pair's team is made from the first one's stance.
    #[test]
    fn forming_follows_the_first_ones_stance() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        world.set_war(2, 3, false);
        world.form_teams();
        assert_eq!(masks(&world), [0b1000, 0b110, 0b1100]);
        assert_eq!(world.team_index(3), 0);
        assert_eq!(world.team_index(2), 1);
    }

    /// A file holds 17 player records whatever its players in use (`+0xcc`, the player vector's
    /// size as the chunk's handler 0053e2a3 makes it): `FUN_0052df23` walks only those in use,
    /// so the slots past them join no team and their stance toward the world stays as it was.
    #[test]
    fn forming_walks_the_players_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_players_in_use(3);
        for (a, b) in [(1, 2), (2, 1), (1, 3), (3, 1), (2, 3), (3, 2), (3, 0)] {
            world.set_war(a, b, false);
        }
        world.form_teams();
        assert_eq!(masks(&world), [0b110], "one team, and none for slot 3");
        assert!(!world.at_war(3, 0), "the slot past those in use is left alone");
        assert!((1..3).all(|p| world.at_war(p, 0) && world.at_war(0, p)), "the world is hostile");
    }

    /// A game saved after its end lists no team and has every player out: forming makes none
    /// (`FUN_0052df23` adds only players not out), and nothing more is asked of it.
    #[test]
    fn forming_with_everyone_out_makes_no_team() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        for player in 1..4 {
            world.player_state_mut(player).defeated = true;
        }
        world.form_teams();
        assert!(masks(&world).is_empty(), "no team");
    }

    /// Three players at war. When player 1 goes out its team is left empty; the empty
    /// remainder takes in the first team (tested against nobody, `FUN_0052d075`), player 2's,
    /// and then refuses player 3's, at war with what it has grown to. Two teams stay.
    #[test]
    fn a_lone_player_going_out_leaves_one_team() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.form_teams();
        assert_eq!(masks(&world), [0b10, 0b100, 0b1000]);
        world.drop_from_teams(1);
        assert_eq!(masks(&world), [0b1000, 0b100], "player 3's, then the regrown one");
    }

    /// Stances in play (`FUN_0052d5d7`): peace answered makes the pair's team, taking in the
    /// two lone teams; war between them splits it into the two remainders, each rebuilt.
    #[test]
    fn mutual_peace_merges_and_war_splits() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.form_teams();
        world.change_stance(1, 2, false);
        assert_eq!(masks(&world), [0b10, 0b100, 0b1000], "one way is no team");
        world.change_stance(2, 1, false);
        assert_eq!(masks(&world), [0b1000, 0b110], "answered: one team");
        world.change_stance(2, 1, true);
        assert_eq!(masks(&world), [0b1000, 0b10, 0b100], "split: each alone, the setter's first");
    }

    /// A player's list of allies (`+0x884`): slot order for those of the start, then each at the
    /// back as the peace with it becomes mutual (0055b8e1), so player 1, allied with 3 from the
    /// start, has 3 and then 2 after making peace with 2; an ally lost and won back goes behind
    /// the rest. The order is saved with the teams, and hashed.
    #[test]
    fn allies_are_listed_in_the_order_they_were_made() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_war(1, 3, false);
        world.set_war(3, 1, false);
        world.form_teams();
        let list = |world: &crate::world::World<'_>, player: u8| {
            let mut out = [0; crate::world::PLAYER_COUNT_MAX];
            let count = world.allies_of(player, &mut out);
            out[..count].to_vec()
        };
        let peace = |world: &mut crate::world::World<'_>, other: u8| {
            world.change_stance(1, other, false);
            world.change_stance(other, 1, false);
        };
        assert_eq!(list(&world, 1), [3]);
        // Without its own shared sight a player lists only the peace made in play (0053f0d5).
        world.set_shared_sight(1, false);
        assert!(list(&world, 1).is_empty(), "nobody from the start");
        assert_eq!(list(&world, 3), [1], "the other lists it still");
        world.set_shared_sight(1, true);
        peace(&mut world, 2);
        assert_eq!(list(&world, 1), [3, 2]);
        assert_eq!(list(&world, 2), [1], "each has the other");
        world.change_stance(1, 3, true);
        assert_eq!(list(&world, 1), [2], "war takes it out");
        peace(&mut world, 3);
        assert_eq!(list(&world, 1), [2, 3], "back at the end");
        world.change_stance(2, 1, true);
        peace(&mut world, 2);
        assert_eq!(list(&world, 1), [3, 2], "and again");
        // Defeat takes nobody off: in mixed game 309's branch 2 NeoEE's player 4 still had the
        // defeated player 1 on its list at tick 10,561.
        world.player_state_mut(3).defeated = true;
        assert_eq!(list(&world, 1), [3, 2], "the defeated ally stays");
        world.set_shared_sight(1, false);
        assert_eq!(list(&world, 1), [3, 2], "both were made in play");
        world.set_shared_sight(1, true);
        let mut words = std::vec::Vec::new();
        world.teams().words(&mut |w| words.push(w));
        let mut rest = words.iter().copied();
        assert_eq!(super::Teams::from_words(&mut || rest.next()).as_ref(), Some(world.teams()));
        assert_eq!(rest.next(), None, "every word read");
    }

    /// Teams are saved state: the words round-trip, and two worlds that differ only in their
    /// teams have different checksums.
    #[test]
    fn teams_round_trip_and_are_checksummed() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        let before = world.checksum();
        world.form_teams();
        assert_ne!(world.checksum(), before, "the teams are hashed");
        let mut words = std::vec::Vec::new();
        world.teams().words(&mut |w| words.push(w));
        let mut at = 0;
        let read = super::Teams::from_words(&mut || {
            at += 1;
            words.get(at - 1).copied()
        });
        assert_eq!(read.as_ref(), Some(world.teams()));
    }
}

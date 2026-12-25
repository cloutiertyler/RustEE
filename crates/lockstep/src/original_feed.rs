//! The one executor of a game in the original's format: a communications tick run on a world
//! as `EEPhysics::ProcessCommunicationsTick` (005470b0) and `EEPhysics::Update` (00546c63) run
//! it (`notes/parity.md` 5.1). The app's LAN game, `cargo lan won-join` and `won-serve`, and
//! `cargo capture replay` all call [`Feed::run`], so they differ only in where their ticks come
//! from and in what they do with its [`Event`]s. In order:
//!
//! 1. the checksum or the out-of-sync dump the tick asks for, of the state the last tick left;
//! 2. the tick's rate (`SetRate` 00553663);
//! 3. every input in the order the host sent them, each run on the world before the next is
//!    read ([`World::execute_message`]), also when the tick grants nothing;
//! 4. the physics ticks granted, the players thinking inside each.
//!
//! Each input for everyone, from the network slot that sent it, is the sender's world player's
//! selection change or order (`original_orders`); a removal (0x2b) is the removed player's
//! leaving (`EEWorld::PlayerLeft` 00530bf8, the port's resign); a migrated host's slot info
//! (0x7c) naming no slot marks a player who did not come back out and lost (004b9a20). Chat
//! (0x7d) fills the triggers' chat buffer (`game::chat`) and, with the chat audience (0xa1,
//! 0xa2) and a save request (0x64), is handed to the caller with the speaker's world player,
//! since what a line shows is the interface's. Every input for everyone counts toward the
//! checksum's messages term (`game::parity::OriginalCounters`). A host also runs the inputs for
//! its own slot (0xfe), which no peer counts (`DAT_00919b68` counts those for everyone,
//! 005470b0): of them the port reads a civilization request (0x7e,
//! `crate::original_civilization`), whose answer is [`Event::Send`].

use crate::original_chat::{SELECT_CHAT_TYPE, SELECT_CUSTOM_PLAYER};
use crate::original_civilization::{ANSWER_BYTES_MAX, REQUESTED, Request};
use crate::original_engine::FROM_HOST;
use crate::original_game::{self, ENGINE_REMOVE_PLAYER, IN_GAME_CHAT};
use crate::original_migration::{GAME_RESTARTING, MIGRATION_SLOT_INFO, NO_SLOT};
use crate::original_orders::{ACTIONS_MAX, Error, InWorld, NO_ACTIONS, SLOTS, Selections};
use crate::original_save::LOAD_OR_SAVE;
use crate::original_server::{CLIENT_SLOTS, Server};
use crate::{Players, original_encode};
use game::command::Action;
use game::parity::OriginalCounters;
use game::world::World;

/// The slot byte that addresses everyone.
const EVERYONE: u8 = 0xff;
/// Network slots a byte names.
const NETWORK_SLOTS: usize = 256;

/// A communications tick of the game, as the host sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn<'t> {
    /// Physics ticks a second.
    pub rate: u8,
    /// Physics ticks to run after the inputs, none included.
    pub grant: u8,
    /// The state before the inputs is checksummed; with `dump`, which may come alone,
    /// it is written out instead.
    pub checksum: bool,
    pub dump: bool,
    /// The inputs, back to back, and their count.
    pub count: u8,
    pub inputs: &'t [u8],
}

/// What a tick asks of the caller, told as it happens, with the world as it then stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'e> {
    /// The checksum to send the host.
    Checksum(u32),
    /// The out-of-sync dump to write, which no checksum goes with (005470b0).
    Dump(OriginalCounters),
    /// A chat line, a chat audience or a save request world player `player` sent.
    Said { player: u8, message: &'e [u8] },
    /// An input for everyone was run: its sender's world player, if it has one, and how many of
    /// the world's actions it stood for.
    Ran { player: Option<u8>, message: &'e [u8], actions: Result<u32, Error> },
    /// A message this host sends everyone, as an input of its own.
    Send(&'e [u8]),
    /// This host refused player `player` the civilization it named `name`.
    Refused { player: u8, name: &'e [u8] },
}

/// Who plays what, and each player's selections: the state between two ticks.
#[derive(Clone, Debug)]
pub struct Feed {
    selections: Selections,
    /// Network slot (0xfe the host) to world player; 0 for a slot nobody plays from.
    players: [u8; NETWORK_SLOTS],
    /// The world player this peer plays, whose own removal ends its game instead.
    pub own: u8,
    /// Inputs for everyone the game ticks executed: the checksum's messages term.
    pub messages: u32,
    /// Physics ticks the loaded file counts on from: the checksum's other term
    /// ([`ticks_loaded`]).
    pub loaded: u32,
    /// The same of the ticks run (`EEPhysics+0xb4`), for the out-of-sync dump alone.
    pub run_loaded: u32,
    /// World players a person plays, a bit each, for who is missing at the start
    /// ([`Feed::absent_at_start`]).
    pub people: u32,
    /// World players removed by a 0x2b or lost by a 0x7c, one bit each.
    pub removed: u32,
    /// Whether this peer hosts: it then runs the inputs for its own slot (0xfe).
    pub hosting: bool,
    /// Whether the host is changing: from the election ([`Feed::migrated`]) until the new
    /// host's restart (0x91) runs, which clears the client's `+0xf5` or the server's `+0x34b`
    /// (`EEMGameRestarting::Execute` 004b6af8). It decides nothing in the world.
    pub migrating: bool,
    /// The premade civilizations a request is checked against (`dbpremadecivs`).
    pub premades: game::civilization_request::PremadeTable,
    /// Each player's last civilization request, kept for its answer.
    requests: [Option<Request>; SLOTS as usize],
}

/// What the checksum adds to `world`'s own tick for a file whose physics had counted
/// `physics_tick` ticks (`EEPhysics+0x80`, which the original restores and counts on from). A
/// scenario's world starts at tick 0, so it is the file's whole count; a saved game's starts at
/// the tick of its clock, so it is only what the count is past that (the two part when the
/// game's rate or speed ever gave ticks of another length).
pub fn ticks_loaded(physics_tick: u32, world: &World<'_>) -> u32 {
    let loaded = physics_tick.wrapping_sub(world.tick());
    assert_eq!(loaded.wrapping_add(world.tick()), physics_tick, "the file's count as it starts");
    assert!(world.tick() != 0 || loaded == physics_tick, "a world at 0 takes it whole");
    loaded
}

impl Default for Feed {
    fn default() -> Feed {
        Feed {
            selections: Selections::default(),
            players: [0; NETWORK_SLOTS],
            own: 0,
            messages: 0,
            loaded: 0,
            run_loaded: 0,
            people: 0,
            removed: 0,
            hosting: false,
            migrating: false,
            premades: game::civilization_request::PremadeTable::default(),
            requests: [None; SLOTS as usize],
        }
    }
}

impl Feed {
    /// Network slot `slot` plays world player `player` (a 0x6a, a 0x5e, a migrated host's
    /// slot info).
    pub fn seat(&mut self, slot: u8, player: u8) {
        assert!(player != 0, "nature plays from no slot");
        assert!(u32::from(player) < SLOTS, "one of the sixteen players");
        self.players[usize::from(slot)] = player;
    }

    /// Every client's seat as `server` knows it, taken as the game starts: a client that loaded
    /// while the host was still connecting sent its 0x5e before any feed was there to hear it,
    /// and a feed without that seat runs none of its orders.
    pub fn seat_clients(&mut self, server: &Server<'_>) {
        for slot in 1..=CLIENT_SLOTS {
            if let Some(player) = server.player_of(slot) {
                self.seat(slot, player);
                assert_eq!(self.player_of(slot), Some(player), "seated");
            }
        }
        assert!(self.player_of(0).is_none(), "nobody plays from slot 0");
    }

    /// Every player's selection and saved groups as the last messages left them.
    pub fn selections(&self) -> &Selections {
        assert!(self.selections.selected(0).is_empty(), "nature selects nothing");
        &self.selections
    }

    /// The world player network slot `slot` plays, if any.
    pub fn player_of(&self, slot: u8) -> Option<u8> {
        let player = self.players[usize::from(slot)];
        assert!(u32::from(player) < SLOTS, "a kept player");
        (player != 0).then_some(player)
    }

    /// Forgets every seat but the host's own (a migrated host seats the others as they
    /// return).
    pub fn keep_only_host(&mut self, own: u8) {
        self.players = [0; NETWORK_SLOTS];
        self.seat(FROM_HOST, own);
        self.own = own;
        assert_eq!(self.player_of(FROM_HOST), Some(own), "the host's seat");
    }

    /// This peer elects a new host, between two ticks: every selection and its stamp start again
    /// ([`Selections::migrated`]), on every peer alike, so what each sends next is judged the
    /// same by all. The sender's part is `original_guest_orders::Orders::migrated`.
    pub fn migrated(&mut self, world: &mut World<'_>) {
        let before = (world.tick(), self.messages);
        self.selections.migrated(world);
        self.migrating = true;
        assert_eq!((world.tick(), self.messages), before, "no tick and no message");
        assert!(world.selection(self.own).is_empty(), "the person's selection too");
    }

    /// Runs one communications tick on `world`, `players` thinking inside each physics tick and
    /// answering as its inputs run, and tells `hear` what the caller has to do: [`Feed::open`]
    /// and the physics ticks it grants, all at once.
    pub fn run(
        &mut self,
        turn: &Turn<'_>,
        (world, players): (&mut World<'_>, &mut dyn Players),
        hear: &mut dyn FnMut(&World<'_>, Event<'_>),
    ) {
        let before = world.tick();
        self.open(turn, (&mut *world, &mut *players), hear);
        for _ in 0..turn.grant {
            self.physics_tick((&mut *world, &mut *players), hear);
        }
        assert_eq!(world.tick(), before + u32::from(turn.grant), "the ticks granted, no more");
    }

    /// The communications tick without its physics ticks: the checksum of the state the last
    /// one's left, the rate and the inputs. The caller then runs the `turn.grant` physics ticks
    /// ([`Feed::physics_tick`]) before it opens another, at its own pace: the original's physics
    /// thread runs them by a timer of the rate (`RTSPhysics::Main` 005532fb).
    pub fn open(
        &mut self,
        turn: &Turn<'_>,
        (world, players): (&mut World<'_>, &mut dyn Players),
        hear: &mut dyn FnMut(&World<'_>, Event<'_>),
    ) {
        let before = world.tick();
        // The dump byte alone asks for the dump: `Tick::checksum` is what a vote waits for.
        if turn.checksum || turn.dump {
            let counters = self.counters();
            let event = match turn.dump {
                true => Event::Dump(counters),
                false => Event::Checksum(world.original_checksum(counters)),
            };
            hear(world, event);
        }
        world.set_tick_rate(turn.rate);
        self.inputs((turn.count, turn.inputs), (&mut *world, players), hear);
        if self.hosting {
            self.send(world, hear);
        }
        assert_eq!(world.tick(), before, "no physics tick yet");
    }

    /// One of the physics ticks the communications tick opened last grants.
    pub fn physics_tick(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        hear: &mut dyn FnMut(&World<'_>, Event<'_>),
    ) {
        let before = world.tick();
        world.step_with(&mut |w| players.think(w));
        if self.hosting {
            self.send(world, hear);
        }
        assert_eq!(world.tick(), before + 1, "a step is a tick");
    }

    /// The terms of the original's checksum the world does not hold.
    pub fn counters(&self) -> OriginalCounters {
        assert!(self.messages < u32::MAX, "a count");
        OriginalCounters {
            messages: self.messages,
            physics_ticks_loaded: self.loaded,
            ticks_run_loaded: self.run_loaded,
        }
    }

    /// A tick's `count` inputs, each run before the next is read.
    fn inputs(
        &mut self,
        (count, mut inputs): (u8, &[u8]),
        (world, players): (&mut World<'_>, &mut dyn Players),
        hear: &mut dyn FnMut(&World<'_>, Event<'_>),
    ) {
        let before = self.messages;
        let mut actions = NO_ACTIONS;
        for _ in 0..count {
            let Ok((input, rest)) = original_game::next(inputs) else { break };
            inputs = rest;
            if input[2] != EVERYONE {
                if self.hosting && input[2] == FROM_HOST && input[1] == REQUESTED {
                    self.request((world, players), input[3], input, &mut actions);
                }
                continue;
            }
            self.messages += 1;
            self.migrating &= input[1] != GAME_RESTARTING;
            let player = self.player_of(input[3]);
            let ran = match (input[1], player) {
                (ENGINE_REMOVE_PLAYER, _) => {
                    self.remove((world, players), input.get(4).copied().unwrap_or(0));
                    Ok(0)
                }
                (MIGRATION_SLOT_INFO, _) => {
                    if input.len() >= 7 && input[6] == NO_SLOT && world.mark_out_lost(input[5]) {
                        self.removed |= 1u32.checked_shl(u32::from(input[5])).unwrap_or(0);
                    }
                    Ok(0)
                }
                (_, None) => Ok(0),
                (
                    IN_GAME_CHAT | SELECT_CHAT_TYPE | SELECT_CUSTOM_PLAYER | LOAD_OR_SAVE,
                    Some(player),
                ) if self.selections.stamp_agrees(player, input) => {
                    // Every peer's line fills the triggers' chat buffer, whoever hears it
                    // (`EEMInGameChat::Execute` 004b78c7).
                    let line = crate::original_orders::chat(input).map(|line| {
                        line.map_or(0, |line| {
                            world.execute_message(player, &[line], &mut |w| players.think(w));
                            1
                        })
                    });
                    hear(world, Event::Said { player, message: input });
                    line
                }
                // Another selection's stamp (`ExecuteSelectionMessage_004b1a29`) empties the
                // sender's selection instead, as the decoder gives it, for those above too.
                (_, Some(player)) => {
                    let read = self.decode(world, player, input, &mut actions);
                    if let Ok(count) = read {
                        let actions = &actions[..count as usize];
                        world.execute_message(player, actions, &mut |w| players.think(w));
                    }
                    read
                }
            };
            hear(world, Event::Ran { player, message: input, actions: ran });
        }
        assert!(self.messages - before <= u32::from(count), "at most the tick's inputs");
        assert!(actions.len() == ACTIONS_MAX as usize, "fixed");
    }

    /// Message `input` of `player` as the port's actions on the world as the last message left
    /// it, each selection message keeping only the units its `Execute` keeps ([`InWorld`]). The
    /// world's own selections are taken up first: the original keeps one, which the ticks and
    /// the messages before this one changed (`Selections::follow`).
    fn decode(
        &mut self,
        world: &World<'_>,
        player: u8,
        input: &[u8],
        out: &mut [Action; ACTIONS_MAX as usize],
    ) -> Result<u32, Error> {
        assert!(player != 0, "nature sends nothing");
        self.selections.follow(world);
        self.selections.hosting = self.hosting;
        let count = self.selections.apply_with(player, input, out, &InWorld::by_player(world))?;
        assert!(count <= ACTIONS_MAX, "within the buffer");
        Ok(count)
    }

    /// A civilization request for the host (0x7e) from network slot `slot`: kept for its
    /// answer, and given to the world as parts in this tick's order. The command is the
    /// sender's, or the named player's when the slot plays nobody; one naming the world's
    /// player is not run **[port]**.
    fn request(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        slot: u8,
        input: &[u8],
        out: &mut [Action],
    ) {
        let Ok(request) = Request::read(input, &self.premades) else { return };
        if request.player == 0 {
            return;
        }
        let sender = self.player_of(slot).unwrap_or(request.player);
        self.requests[usize::from(request.player)] = Some(request);
        let parts = request.actions(out);
        world.execute_message(sender, &out[..parts as usize], &mut |w| players.think(w));
        assert!(parts >= 1, "a part at least");
        assert!(self.hosting, "only a host runs a request");
    }

    /// What the tick left a host to send everyone: the civilization timer's messages
    /// (`FUN_0054778a`, `game::civilization_timer`), then the answers to the civilization
    /// requests it ran (`SendCivUpgradesPurchased_00668783`, `game::civilization_request`): a
    /// granted one's 0x7f; a refused one is the caller's to word.
    fn send(&self, world: &mut World<'_>, hear: &mut dyn FnMut(&World<'_>, Event<'_>)) {
        let (messages, warnings) = world.take_civilization_timer_messages();
        for warning in &messages[..warnings] {
            let action = Action::CivilizationTimerExpired { warning: *warning };
            let mut out = [0u8; original_encode::ACTION_BYTES_MAX as usize];
            if let Ok(length) = original_encode::encode(&action, FROM_HOST, &mut out) {
                hear(world, Event::Send(&out[..length as usize]));
            }
        }
        let (answers, count) = world.take_civilization_answers();
        for answer in &answers[..count] {
            let mut out = [0u8; ANSWER_BYTES_MAX];
            if !answer.granted {
                let name = self.requested_name(answer.player).unwrap_or(b"");
                hear(world, Event::Refused { player: answer.player, name });
            } else if let Some(length) = self.answer(answer.player, &mut out) {
                hear(world, Event::Send(&out[..length as usize]));
            }
        }
        assert!(warnings <= game::civilization_timer::OUTBOX_MAX, "a bounded outbox");
        assert!(count <= game::civilization_request::ANSWERS_MAX, "a bounded outbox");
    }

    /// The answer to player `player`'s last request, which the world granted
    /// (`game::civilization_request::Answer`), into `out`: a 0x7f for everyone from the host.
    /// Its length, or none without a kept request.
    fn answer(&self, player: u8, out: &mut [u8]) -> Option<u32> {
        let request = self.requests.get(usize::from(player))?.as_ref()?;
        let length = request.answer(out).ok()?;
        assert_eq!(request.player, player, "the player's own request");
        assert!(self.hosting, "only a host answers");
        Some(length)
    }

    /// The civilization's name in player `player`'s last request, which a refusal says.
    fn requested_name(&self, player: u8) -> Option<&[u8]> {
        let request = self.requests.get(usize::from(player))?.as_ref()?;
        assert_eq!(request.player, player, "the player's own request");
        assert!(self.hosting, "only a host keeps requests");
        Some(request.name())
    }

    /// A removal: its first byte is the removed world player (`RemovePlayerFromGameInProgress`
    /// lle:1005499e writes the player whose network slot is the removed one), which leaves
    /// (`OnPlayerDropped` 004c34ad on the host, 004b02fc on a client: `PlayerLeft` on that
    /// player). The host's removal (0xfe) and a client's own end its game instead, with no
    /// `PlayerLeft`.
    fn remove(&mut self, (world, players): (&mut World<'_>, &mut dyn Players), player: u8) {
        if player == 0 || player == FROM_HOST || player == self.own {
            return;
        }
        if world.player(player).is_some_and(|p| p.present && !p.defeated) {
            world.execute_message(player, &[Action::Resign], &mut |w| players.think(w));
            self.removed |= 1u32.checked_shl(u32::from(player)).unwrap_or(0);
        }
        assert!(player != 0, "nature never leaves");
        assert!(u32::from(player) < SLOTS || world.player(player).is_none(), "bounded");
    }

    /// The start of the game (0x2d): each world player of [`Feed::people`] whom no 0x6a
    /// seated (`seated`, a bit each) was lost while the others loaded, so it leaves (`PlayerLeft`), as every
    /// peer finds for itself: `EEServer::HandleMessage_004c3f1a` on the host and
    /// `EEClient::HandleStartGame` 004b100a on a client, which then say so (0x7794). Then the
    /// physics ticks the file owes run, before the first communications tick
    /// ([`World::run_owed_ticks`]). Returns those who left.
    pub fn absent_at_start(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        seated: u32,
    ) -> u32 {
        let absent = self.people & !seated & !1 & !(1u32 << u32::from(self.own).min(31));
        for player in 1..u8::try_from(SLOTS).expect("a few players") {
            if absent >> player & 1 == 1 {
                self.remove((world, players), player);
            }
        }
        world.run_owed_ticks(&mut |w| players.think(w));
        assert_eq!(absent & seated, 0, "nobody seated leaves");
        assert!(absent & 1 == 0, "nature never leaves");
        absent
    }

    /// How many players were removed or lost.
    pub fn removed_count(&self) -> u32 {
        let count = self.removed.count_ones();
        assert!(count <= 32, "a bit a player");
        assert_eq!(self.removed & 1, 0, "nature is never removed");
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seats map slots to players, the host's slot among them, and keeping only the host's
    /// forgets the rest.
    #[test]
    fn seats_are_kept_by_slot() {
        let mut feed = Feed::default();
        feed.seat(1, 2);
        feed.seat(FROM_HOST, 1);
        assert_eq!((feed.player_of(1), feed.player_of(FROM_HOST)), (Some(2), Some(1)));
        assert_eq!(feed.player_of(3), None, "an empty slot");
        feed.keep_only_host(1);
        assert_eq!((feed.player_of(1), feed.own), (None, 1));
        assert_eq!(feed.removed_count(), 0);
    }
}

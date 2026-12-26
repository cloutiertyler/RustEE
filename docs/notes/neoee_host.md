# Hosting a game NeoEE joins

Scope: the port as the original's host of a WON LAN game, for NeoEE (or base 1.13) players and
port clients to join and play, the reverse of `notes/neoee_join.md`. Read from the server's
code in `Low-Level Engine.dll` (`NESynchronousServer`, addresses `lle:`) and the game's
`EEServer` and `EEHost` (`Empire Earth.exe`), and from `notes/network_messages.md` 4 to 7.
Ported as `lockstep::original_server` (the join and the start), `lockstep::original_server_game`
(the running game) and `cargo lan won-serve` (`tools/xtask/src/won_serve_command.rs`, with the
lobby in `won_command::WonLobby` and every tick run by `lockstep::original_feed`).

Tags: **[sure]** read in the code; **[likely]** one clear reading; **[gap]** not settled. No
NeoEE client has joined the port's host yet; the procedure for the first try is section 8.

## 1. The lobby **[sure for the messages, `notes/network_transport.md` 3b and 3c]**

The port's host is `LanHost` (the WON lobby and Empire Earth's room) behind the same sockets
the parity harness uses (`won_command::WonLobby`: UDP 8585 for browsing, UDP and TCP 33336 for
pings and the lobby connection). Its own controls are the room's: `set_option` (0067a268, a
0x64 to everyone), `set_slot_option` (0067a4e6: computer and closed seats, an empty seat's team
or colour, citizens; a 0x65 to everyone, applied when it comes back to the host's own room,
007cd790), and `choose_file` (0067b2b2: a scenario or saved game, then the whole state, 0x67).
Joiners choose their own team and colour through 0x66, which the room grants (00679ec1).
Civilizations are not the room's: each player's choice travels in the game as game messages
(0x7e, 0x7f, `notes/network_messages.md` 3.4), which the host orders like any input.

`cargo lan won-serve` sets the map type, size, starting epoch (ending 13, victory allowed) and
difficulty (for `--scenario`, it chooses the file only once every person is seated: a room
playing a file seats a joiner only in an absent slot of its name, 0067984f, whose test
`FUN_00679212` is any game type but the random map **[sure]**; the people press Ready after the
choice; `notes/private/parity-runbook.md` 12), makes the seats after the people's computers or closed, and starts once every seat
for a person is taken and its client ready (Start, 007dac40); the lobby stays served so the
connecting dialog's 0x68 and 0x69 go through.

- **The keep-alive [sure].** A client that has sent nothing for 120 s sends a lobby frame of
  type 7 with no body; the host's same timer closes a client it has not heard from for more
  than 300 s (`LanLogic`'s timer 007cb7a0, its handler 007cb660, `time()` seconds;
  `original_won::KEEP_ALIVE`). NeoEE sent one to the port's host in the room (2026-11-28,
  `original-lan-room-joiner.png`'s session), which the host ignored and the log printed as
  `Err(Kind)`; it now reads as `KeepAlive`. The port's joiner sends one after 120 s quiet
  (`lan::join::Lobby::pump`). The port's host stamps each client's last receipt in `time()`
  seconds on every frame (`LanHost::stamp`, as 007cc420 does) and closes the first client
  silent for more than 300 s (`LanHost::silent`, then the lobby closes the connection and
  `LanHost::disconnect` tells everyone), in `lan::host::WonLobby::poll`.
- **The options `won-serve` leaves at 0** show in NeoEE's room as their first entries:
  resources Tournament - Low, starting epoch 0 (NeoEE names it Stone Age), variant Tournament,
  no wonders, speed Slow, as seen from NeoEE's side (`original-lan-room-joiner.png`); they are
  what the port sends, not a misread code.
- **The options a new room opens with** are the last game's **[likely: the export has no call
  of 0067f1d4, which a pointer must make; what it sets is sure]**: 0067f1d4 hands the global
  options record (`DAT_00918eac`) to 0067eea4, which sets option by option through `SetOption`
  0067a244, and that drops a value past its limit (5 for the resources, so the loader's own
  default of 5 leaves the first, Tournament - Low). The loader (0052a19a) reads the registry's
  `Game Options` with its defaults (Continental, Medium, epochs 0 to 13, 500 units, 3 wonders,
  variant 2, difficulty 1, speed 1, custom civilizations on) and ends by setting victory
  (`+0x400`) to 1 whatever `Victory Allowed` held. The port's app does the same from
  `game/game_options.txt` (`game_options::Remembered::room_options`). Until 2026-12-20 its
  room opened with every option 0: a unit limit of 0, under which nobody trains anybody, an
  ending epoch of Prehistoric and no victory. The original hides the Victory box from everyone;
  the port shows it to the host **[port]**. A random
  map the host starts writes its options back for the next room (`Remembered::after_room`)
  **[port: where the original's LAN room saves them is not read]**.
- **The map type** is an index into the generator list. The port takes the position of the map
  among the top-level `Random Map Scripts\*.rmv` sorted without case **[likely: the original's
  list is the scan, `notes/random_maps.md` 1; NeoEE's own scripts may reorder it,
  `notes/neoee.md` 4]**. The 0xa9 the game join sends carries the map's name, which is what
  the joiners generate from. It is the generator's name, the script's file name **without
  `.rmv`** and in its own case (`EERandomMap::Initialize` 0066d6ac). A joiner that finds no
  generator of exactly that name plays its first, Continental (`AssignChecked` 00524b8f,
  `FindGeneratorIndex` 0066d65e) **[sure]**. Until 2026-12-21 the port sent `Highlands.rmv`, so
  NeoEE played Continental in every game the port hosted: two games of one seed, one named each
  map, gave the same dump byte for byte (Night901 and Night904).
- **A map type this computer lacks.** NeoEE installs 28 more scripts than the seven standard
  ones, and lists the 35 by display name: the standard seven at 0 to 6, `_X` 7, `_Z` 8,
  `_Dryterranean` 9 and so on to `_zzPerfect Island4` 34 **[measured in the emulator's
  memory]** (`won::room::NEOEE_MAPS`). The original's joiner without the script drops an index
  past its own list (0067a244) and goes on showing the last map, with no warning; at Start it
  generates its first map (above) and is out of sync from the first tick **[sure from the code,
  not run]**. The port's joiner keeps the index (`Room::missing_map`), names the map in the
  room's list as "(not here)", says so once in the chat and a dialog, takes its Ready back and
  refuses another while that map stands **[port]**. If the host starts all the same, it finds the
  0xa9's name among its scripts before loading and leaves with the same words
  (`won::game::missing_map`). The index reads as a name by NeoEE's own list, so a host with
  other scripts installed may be shown another name; the game itself goes by the 0xa9's. The
  port's own rooms list the scripts in that order too (`won::room::map_types`). A map type the
  port is known to make otherwise than NeoEE (`won::room::NOT_ALIKE`, from
  `notes/random_maps.md` 6.1) is refused the same way, whether the port joins or hosts.
- **A scenario's file** goes in the room as its UTF-16 name, its size and a word the joiner
  compares with its own copy's to decide whether it holds the file (`IsFileHere` 00678232:
  both size and word equal). `EELobbyGetSavedGameInfo` (0067e829) takes the size from
  `FSFileSpec::GetLength` and the word from the `EEPSaveGameHeader` it loads, at `+0x4ec`
  (the frame's `ebp-0x70` with the header at `ebp-0x55c`) **[sure]**: the last word
  `FUN_0053f4ec` reads, after the scenario's texts, so the header's last four bytes. It is not
  a checksum of the file (`notes/saved-games-format.md` 1 gates the camera chunk on it).
  `won-serve` sends it (`won_serve_command::lobby_file_word`), and the port's joiner compares
  it with its own copy's (`original_transfer::Transfer::is_file_here`).

## 2. The join (`EEHost::HandleClientConnectionRequest` 004c26ff, WON mode) **[sure unless marked]**

A connection request (0x22) is tested in this order: the version string (result 4), the content
checksum (8), a game already loading (0x2751); in WON mode the host then looks for the human
block (kind 1 or 2) whose name is the request's (the room put every joiner in a block by its
name), and without one answers 3. Otherwise the client takes a network slot: in the original
the protocol's connection index (TCP Protocol.dll's `NPIMReceiveFrom` 1000264c: a new address
gets the next index of a list that starts empty and only grows, so the first client is 0, and
an index is never reused) **[sure]**; the port's server takes the lowest free slot from 1
**[port: a joiner takes the slot its 0x23 names; a live run checks NeoEE does from slot 1,
`notes/neoee_join.md` 9]**, and the join goes as the puppet sends it
(`notes/network_messages.md` 6.2): the 0x23 with result 1 as a datagram (its block, its slot,
the next tick), then in pre-game ticks the options (0xa9), the sixteen blocks with the
joiner's ready byte (`+0x35`) set, its block again for every occupied slot (004c26ff's second
loop), and the 0x23 with result 0. The join is complete when the client acknowledges that
tick. A refused peer gets the 0x23 alone and no slot. From the first join the host sends a
connection check (0x29) every 3 s before the game and grades the echoes (0x2a) as each block's
ping statistic (0x7a, 004c4c7c).

## 3. The start **[sure unless marked]**

`Server::start_loading` (the room's hand-over then `StartLoadingGame_0067e1d6`): 0x5d with the
human blocks' count and a seed for everyone; `+0x2c` is that count and `+0x2e` (more than one
player) whether it is above one (`EEMStartLoading::Execute` 004bee57). The host loads too, as
block 0's world player. When every client's 0x5e is in, a 0x6a for every human world player
from 1 (`FUN_004c483a`: the host's at slot 0xfe with its address, a client's at its slot with
its behind-firewall byte and address) and the game screen (0x97); when every 0x98 is in, the
start (0x2d, the host's clock) **[likely: `EEServer` sends it when the last 0x98 arrives]**.
The game runs (state 3) once every client acknowledged the tick that carried the 0x2d. At the
0x2d each peer looks for people no 0x6a gave a slot, lost while the others loaded: they leave the
world (`PlayerLeft` 00530bf8) with the line 0x7794 (004c3f1a on the host, 004b100a on a client;
`Feed::absent_at_start`).

## 4. The running game **[sure unless marked]**

**The send period** (`NESynchronousServer::Send` lle:10055d2e, `SendCommunicationsTick`
lle:10054ab8). Every interval (350 ms, `+0x19c`) the lag handling decides whether a tick goes;
if not, a keep-alive (0x3a) goes instead. A tick carries the queued inputs that fit 0x23f bytes
with 0x1c to spare, the physics ticks to run (the grant while running; 0 while paused, while a
pause is being sent, or on the dump's tick; 0xff before the game), the rate byte, the checksum
flag (from tick 40 on, `+0x184`/`+0x180`, when it grants ticks or a dump is due, and only while
more than one person plays) and the dump flag. Once everyone has answered what held the ticks
back, the next goes at once (`notes/network_messages.md` 4.2). The host runs every tick it sends itself, its
checksum first, as each client does. Inputs from a client, as datagrams or on its 0x27
(`ProcessCommunicationsTickResponse` lle:100544f9), are queued from the slot they came from (the
host writes the sender's slot itself, lle:10054652), except the votes 0x41 and 0x42 and 0x9a,
which `EEServer::FilterPlayerInput` (004c3b92) handles. The host's own inputs come from slot
0xfe (`ProcessLocalUserInput` lle:10054578).

The port's host grants 7 physics ticks a tick at rate 20 (50 ms ticks at speed setting 0, so
350 ms of game a tick). As the original, it tunes the interval, and the grant with it, to the
slowest client's answers (`TuneForSlowNetwork` lle:100551b1; the formulas and their settings are in
`notes/network_messages.md` 4.1 and 4.3). The rate, which the original fits to the slowest CPU
(`TuneForSlowCPU` lle:10055099), stays fixed **[port]**: the clients follow the rate and grant
each tick carries, so a game it hosts is as valid.

**Lag** (`TuneForSlowNetwork`, `+0x1d4` the state). A tick someone has not
acknowledged holds the next one back: after two periods it is resent to whoever is missing, then
every third period, and the period grows from 350 to 2250 ms; after ten more periods the round
ends. Before the game the first round's end boots them, 23.85 s after the tick; in a game the
second's (`+0x1e0` reaching 2), after 57.6 s. A boot is
`RemovePlayer(slot, true, false)` (`BootAllLaggers` lle:10053ea0). Each period of waiting is a
period without a tick, which the players see as the "waiting for players" stall.

**The vote** (`LogChecksumResponse` lle:10054154). Checksums (0x32: the reporter's game counter,
which is the tick's number, and the value) are kept by tick while more than one person plays;
when as many reports as players are in, one value is agreement; more than one marks players:
with two players every slot but the host's, otherwise the reporters of every value but the most
reported, ties going to the host's value, the values compared in ascending order (a `std::map`).
Then the next tick asks for the dump (`+0x203`), grants nothing and carries the checksum flag,
and after it each marked player is removed as booted and out of sync
(`RemovePlayerFromGameInProgress(slot, true, true, false)`). Ballots for older ticks are dropped.
The original counts each such removal twice **[sure]**: `RemovePlayerFromGameInProgress`
(lle:1005499e) takes one from `+0x2c` as it unregisters the slot, and `SendCommunicationsTick`
then takes the length of the marked list away again. So after a NeoEE host removes one of four,
its votes close on two reports instead of three, and after one of three it holds no more votes.
That only makes its votes weaker, never different for a client, so the port counts each removal
once **[port]**.

Who goes, with several NeoEE machines and one port **[sure]**: the port if it alone differs,
whoever hosts. A host that differs from a majority is marked like anyone (slot 0xfe): the next
tick's 0x2b names 0xfe, every client takes the host as lost at once and elects the next. With
two people left the host is always right, and at an even split (two against two) the host's side
is.

**Pauses** (`PauseGame` lle:1005449f, `UnpauseGame` lle:10055789, `Main` lle:1005581d's cases 1,
5 and 10). A pause or unpause is a send-to-all-and-wait message: at the next period it goes to
everyone (0x33 or 0x35: the tick's number as its id, then the counter again), the interval
becomes 3000 ms while others play, ticks grant nothing and carry no inputs, and it is resent
every 3 s to whoever has not answered (0x34 or 0x36 with the id), 40 times, then they are
booted. When everyone has answered, the game is paused (state 4) or running again, and the
interval returns. A client asks for a pause with 0x39, which `FilterPlayerInput` posts as an
action for the host's interface (vtable 008297d0, whose `Execute`, slot 1, is 00649f9a, the
host's own F3: it toggles the pause and the host person's flag, `notes/interface.md` 9.3; read
from the binary 2026-12-21);
`won-serve` toggles the pause on it. While paused only the host's messages whose class answers
`GetCanSendWhilePaused` (slot 2) with 1 pass (`ProcessLocalUserInput` lle:10054578): read from
every message vtable in the binary, the selections, tribute, in-game chat (0x7d, not the lobby's
0x5a), the stance, resources, resigning and the session's own; no order
(`original_server::SENT_WHILE_PAUSED`) **[sure]**.

**Leaving and dropping.** A client's 0x24 is not answered (no 0x25 is ever built to send, lle:10008b34 has no caller)
**[sure]** and removes it for
everyone (`EEServer::RemovePlayer(slot, false, exiting)`, 004c2ff7, through the action 008297c0
whose `Execute` is 00404da1). A removal in a game is a 0x2b queued for everyone as the host's
input (`RemovePlayerFromGameInProgress` lle:1005499e sends it through `ProcessLocalUserInput`,
so it rides in a tick, which `original_game` now sizes): its first byte is the removed
client's **world player**, or 0xfe for the host; then out of sync, exiting, booted **[sure,
2026-11-28]**. The loop walks keys from 1 below the server's `+0x1fc` and writes the key whose
`GetSendToSlot` is the removed slot; that virtual is `EEServer`'s vtable `00829718` slot 0x58,
which is **004c379b**, not 004c37c4: for a valid player (slot 0x64, 004c3e96: below the player
count `DAT_009183cc` and present in the table) it returns `DAT_00918374[key] + 0x464`, the
world player's network slot (read from NeoEE's unwrapped executable, whose code is base
1.13's, with `objdump`; neither function is in the export). 004c37c4 is a different table,
keyed by lobby block (filled in `HandleClientConnectionRequest`, 004c26ff), and `+0xa8` a third,
world player to slot, filled as each 0x5e arrives (004beffb at 004bf102). Each peer's
`OnPlayerDropped` (the host's 004c34ad, a client's 004b02fc) then takes the byte as a world
player: 0xfe is the host's leaving (no `PlayerLeft`), a client's own player ends its game,
and any other runs `EEWorld::PlayerLeft` (00530bf8, the port's resign) on
`DAT_00918374[byte]`. The port's host writes the client's world player from its 0x5e
(`original_server_game`, nothing when it has not loaded yet **[likely]**), and the feed
(`lockstep::original_feed`) resigns that player, and nobody for 0xfe or its own.

## 5. A migrated host **[sure unless marked]**

`Server::migrated` is the server the election's chosen peer builds (004c2536, "Migrated
Server"): its ticks continue the peer's game counter, it plays its own world player, and it
waits for the others (`notes/network_messages.md` 7.3): a 0x37 from a new peer is taken while
some are missing (the next free slot, the named world player's seat, a 0x38 with the slot and
the next tick); its ticks before the resume are pre-game ones, since the server is not
running. When everyone expected is back (the wait cut to 3 s) or the 20 s pass, it resumes
(`RestartGame` 004c45bd): a slot info (0x7c) for every person and the restart (0x91) in the
first running tick, and the game goes on with those back. `cargo lan won-join` does this when
the port is elected with others to wait for: it hosts on the game port with the world it was
playing, every selection and stamp started again at the election (`Feed::migrated`,
`notes/network_messages.md` 7.2). The 0x7c that names a player with no slot
(0xff: it did not come back) marks it out on every peer, the new host included, as the tick's
inputs run: when the player is not yet out (`+0x467`), `MarkPlayerOut(0, player)` (0052e2b7)
and its `SetGameResult(2)` (0055bcea), lost (`EEMMigrationSlotInfo::Execute` 004b9a20)
**[sure]**; the port's feed runs `World::mark_out_lost` (`game::victory`), out of its team and
lost, as a conquest marks a player. The new host's
ticks before the resume advance its numbers, while a returning client's game counter (the
0x32's first word) counts only the ticks it received, since a 0x38 resets only the engine's
counter (lle:10052b68). So the reports key different numbers, and the original's vote would set
one tick's checksum against another's **[likely; `EEClient`'s handling of the 0x38 is not
read]**. In the port that removed a player who agreed: a party of five whose host left lost a
healthy player 600 ticks later, as soon as two numbers met in the ballots. The port's host now
adds to each report what its sender's count lacks, known from the count its 0x37 names and the
tick its 0x38 told it to begin at (`Server::reported`) **[port]**; nothing on the wire changes.

**A host that leaves [port].** Its last communications tick carries its own removal (the 0x2b of
0xfe), and no tick goes out before everyone answered the one before, so a client that answered
the last one has both. A client that missed it costs somebody the game: elected, it runs that
tick without its orders while the others ran it with them, and the vote then removes them; or it
hears only silence, for 25 s (80 s in base 1.13), while the new host waits the original's 20 s. The
port's host stays up to 3 s and sends that same tick again every 100 ms to whoever has not
answered it (`Playing::leave`, `Server::repeat_farewell`). Seen over a simulated bad network
(2026-12-20): two survivors whose worlds differed from tick 1204. A host that crashes, or whose
cable comes out, as that tick goes out still leaves the survivors one tick apart, as the
original's does (`notes/network_messages.md` 7, "a peer ahead of the new host").

**A host voted out [port].** An original host tells everyone that it is out of sync in a tick's
0x2b and goes on ticking all the same. The client elected leaves it after half a second and the
others only after 7 s (`notes/network_messages.md` 7.2), and an
original client runs what comes meanwhile, so they part: two port players who had agreed on every
checksum did, one 15-tick grant apart, with NeoEE hosting (2026-12-22), and the next vote removed
one of them. The original does nothing about it (the same notes, "a peer ahead of the new host").
A port client runs the tick that carries the 0x2b, does not answer it and takes nothing further
from that host (`original_guest::removes_host`). Since the host waits for every answer before its
next tick, one port player is enough to hold it there for the NeoEE players too. The host only sends
that tick again, for the 7 s. A port host voted out takes the checksums they report of that tick as their answer, and goes (`Server::reported_last`). Tests:
`party_tests::a_host_voted_out_of_three_leaves_the_two_in_step` and
`original_server_tests::a_host_voted_out_sends_nobody_another_tick`; not seen live yet.

While everybody waits for a silent person, the others' orders pile up at the host, and go out
afterwards a tick's worth at a time, in order, so a removal comes to the others some seconds after
the host made it. The original's list has no bound; the port's holds 64 KB and keeps a part of it
for the server's own messages, because a removal lost there (as happened with 16 KB, 2026-12-20)
leaves a player in everybody's world for good. A host that leaves drops the orders beyond the next
tick, which nobody has run, so that its word goes at once **[port]**.

Over loopback on a Mac mini (2026-11-27, with base 1.13's silence), three ports: the host killed after the start, the two
clients heard nothing for 80 s, both elected Alice (world player 2), Alice hosted on UDP 33334
with the world it was playing, Bob waited 7 s, reconnected, took the three slot infos, and
both played on to tick 1400.

**Who left before is out of the election [sure].** A removal (0x2b) runs `OnPlayerDropped`
(004b02fc), whose `PlayerLeft` (00530bf8) sets the player's slot `+0x464` to 0xff, and the election
(0040529a) skips whoever has none. The port's guest kept the slot until 2026-12-22: live
(MarkHost2), with one player gone earlier, the new host waited 18 s for two others when one was
left; and with the lowest seat gone, the port would have chosen a player who was not there
(`Guest::unseat`, `one_who_left_is_not_elected`).

**Who saves as the host is lost.** Seen live (2026-12-22): a NeoEE that joined the port that took
over made no autosave, and made one as soon as it was hosting alone; the two NeoEE elected with
others left saved at once. So NeoEE saves only as the peer elected **[likely]**, and the port
saves nothing at a lost host: a save changes the world (`game::saving`), and a port that made one
parted from NeoEE within 245 ticks. Replayed without it, the port's generator is the one in
NeoEE's dump.

**A NeoEE elected with others left does not go on.** Seen twice live (Drop3 and Drop4,
2026-12-22): it saves, answers each 0x37 with a 0x38, sends pre-game ticks for minutes, and never a
0x7c or a 0x91, so `RestartGame` (004c45bd) never ran **[sure]**. Its server's loop (`Main`,
lle:1005581d) calls `RestartGame` only while it waits for reconnections, at a look or a datagram
past the deadline, and datagrams kept coming; so it had left that wait. Two things end it: the
start's event, after which the ticks are no longer pre-game ones, and a `SendToAllAndWait`
(event 5, lle:10050013), whose own wait ends in no wait at all **[sure for the reads]**. An
automatic save is sent that way (00545b79) and the next communications tick takes it, always after
the election's own event, so the save NeoEE makes as its host is lost (`WhenTheHostCrashed` in its
`dreXmod.config`) is what stops it **[likely: NeoEE's code is packed]**. It happens within a tick of
the election, 7 s before anyone is back, and depends on nobody's messages: a game of NeoEE players
alone would stop the same way **[likely; not seen]**, and no message of a guest's was found that
brings the wait back. Left alone it calls `RestartGame` at once and plays on.

### 5.2 Whom a port host marks as unable to host **[port]**

So a port host keeps NeoEE from being elected while a port is there to do it. The flag of the
0x6a, which the original sets for a player behind a firewall, goes into the player's `+0xb43`.
In the base game's code the election (0040529a) is all that reads it, the 0x6a's two handlers
(in `EEClient`'s message switch and 004c3f1a) write it, and a player's reset clears it; nothing
at that offset was found in NeoEE's own dlls. A marked player is passed over while anyone unmarked
could host, by every peer alike, and by the same marks at a second loss, since a slot info (0x7c)
changes the slot alone. With only marked players left the first of them is elected, as before.

The host tells its own guests by the UDP port they write from: the port's guest binds one of 33340
to 33839 (`lan::guest_port`), or any port when the system gives none of them, while NeoEE's client
takes what Windows gives, 49152 or more (50063 to 65290 in the live games' logs). Nothing a NeoEE
is sent changes but that flag. Whoever else is marked by it (a port of an older build, one behind
a router that changes ports) is only passed over. A NeoEE host marks nobody, so there the lowest
seat after the host still takes over. The host's log names each player marked. The 0x23's first
byte would not do for a mark: it is the player's lobby block, which a reconnecting client keeps
(004b0580).

Seen live (Drop6, 2026-12-22) **[sure]**: the port's host was killed at tick 3,000 with a marked
NeoEE in the lower seat and a port behind it. The port took over, NeoEE elected it too and was back
within two seconds, and its checksums agreed for the 303 communications ticks up to an attack
goal's recorded tile (0060b931), which had nothing to do with the host's change.

Seen again (Drop7, 2026-12-22) **[sure]**: a marked NeoEE as world player 2 and a port as player 3.
The port hosted 22 s after the host was killed, NeoEE was back a second later and play went on 31 s
after the kill; all 1,561 checksums of the nine minutes that followed agreed.

**Under a NeoEE host**, which marks nobody, the port's guests do it (`Guest::mark_originals`)
**[port]**. Each sends the host's own 0x6a again, its flag set, for every other NeoEE player, just
before its 0x98. In the base game's code the host passes a client's 0x6a on to everyone
(`FilterPlayerInput` 004c3b92), and neither handler asks who sent it (004b0cbe, 004c3f1a). It runs
before the start, which waits for that 0x98. NeoEE is known by its loading, as host and as client:
the 0x94s 21, 42, 60, 60, 80 and 100 in all 135 whole recordings of random maps. The port never says
60 twice. What NeoEE says loading a file is **[gap]**, and nobody is marked there. Nothing is sent
unless the host is known so, nor once the game has started, so a game a port hosts is unchanged on
the wire; nor for a player whose flag is set already, though the others are still marked, since the
flag comes and goes by itself: NeoEE set it on its own row in 54 of the 95 recordings of games it
hosted and not in the other 41, whatever the game **[sure]**. The first build tried live (MarkHost1)
took any flag for a reason to send nothing, and held back. Where NeoEE gets it is **[gap]**; its
client's byte in the 0x22 varies too (`notes/neoee_join.md` 3). Not seen live yet.

**When only NeoEE players are left** the game stops at the host's loss, by NeoEE's own doing (5, "A
NeoEE elected with others left does not go on"): read from the base game's code, and seen with a
NeoEE elected over a port in Drop3 and Drop4 **[likely: not seen with NeoEE players alone]**. No
port is there to help.

**What else the flag does: nothing found.** `+0xb43` is an operand of six instructions in the base
executable, found by its bytes: the election's three reads, the two handlers' writes and the
player's reset. NeoEE's `Empire Earth.exe` has the same six and no more. Its `neoee.dll` and
`dreXmod.dll` have none as they lie on disk, but they are packed, so that proves little
**[likely]**. The marked NeoEE of Drop6 and Drop7 played on, reconnected and showed nothing unusual
in the pictures taken.

## 5.1 Hosting: seats, colours and the local network

- **Seats [sure].** A scenario's player marked CPU Only (`+0x36`, the editor's box) takes no
  person; `CreateGame` (0052599b, the walk at 00525fe1) gives the first person block 0 whatever it
  holds and each later one the next block without the mark, and crashes past the last
  (00526016). The app's host and `won-serve` count the seats and refuse the file
  (`lockstep::original_lobby::file_places`) **[port]**.
- **Colours.** The original's host leaves a newcomer in colour 0 (0067fef8); the newcomer gives
  its own slot the lowest free one in its own room and tells nobody (00679a65). A recorded game
  the port hosted had both people in colour 0. The port's host gives that colour itself and
  sends it to everyone (0x65) **[port]**. A NeoEE host does give a newcomer the lowest colour
  nobody holds, and says so to nobody: four games it hosted on 2026-12-23 started with colours 0,
  1, 2, 3 in the order people sat down (rows 1, 9, 10 and 2), and 0, 15, 1 where the second had
  chosen 15, with no colour in any message about a newcomer. The port's guest works the colour out
  the same way (`Room::seat_newcomer`), and the start's player blocks agree with it.
  The join reply's eight slots leave out the teams and colours of rows 9 and 10, and nothing sent
  later gives them. The port gives those people the colours they sat down with, team 0, until a
  0x65 says otherwise **[port]**; what a NeoEE guest shows for them has not been seen **[gap]**.
- **The Game Name column was empty in NeoEE.** The port announced the wrong LAN version (0x8d7d
  for NeoEE's 0x8b57: `notes/network_transport.md` 3a), so NeoEE's reader refused the summary
  (007923e0) before its name. The row was there all the same **[likely]**: the lobby keeps the
  games a person added by address and puts them in the list with no summary (007ce600, from
  00748ba0's list), which is why it showed epoch 0 and map 0 (Prehistoric Age, Continental) and
  why the joiner's chat said "Entering " with no name. The port announces 0x8b57 since
  2026-12-21, and at a LAN that day NeoEE's list showed the port's game by its name and the
  port's list a game NeoEE hosted **[sure: seen in play]**.
- **macOS's Local Network privacy [sure: measured on macOS 27.2.1, 2026-12-20].** A program
  started on its own may not send to 255.255.255.255 (error 65, "no route to host") and does not
  receive such broadcasts, though it receives the subnet's (10.0.0.255) and what is sent to it
  alone; the same program run from ssh may do all of it. So a host started that way is in
  nobody's list. The app says so with a box and a chat line, and `won-serve` prints it; the
  person allows it in System Settings, Privacy & Security, Local Network. `cargo mac-app` makes
  an application with `NSLocalNetworkUsageDescription` in its Info.plist, which the system's
  question needs **[likely: nobody has yet seen it ask]**.
- **A firewall on the host's machine [port].** Windows' firewall drops what nobody allowed
  (measured 2026-12-20: the port listened on a PC whose rules allow NeoEE and not it, and a
  Mac's connection timed out), and neither side is told. After a minute without a question, a
  ping or a connection from anyone, the host's room says in its chat that nobody has been heard
  from and that a firewall may be asking (`WonLobby::unheard`). An empty network looks the same.
- **A joiner may load before the host does.** The app's host goes on sending for 1.5 s after
  "load" (0x5d), and a fast joiner's 0x5e arrives in that time. The server keeps each one's
  player, and the host's feed takes every seat from it as the game starts
  (`Feed::seat_clients`); a seat missed there ran none of that person's orders, and the first
  votes removed the person.

## 6. What the port checks

- `lockstep::original_server_tests`: the host against the port's original-format client
  (`original_guest`) in memory: two clients join by name, load, play and agree from tick 40;
  orders from a client and the host run on every peer in the same tick; a client out of sync
  (three players) and the client with two are removed; a pause waits for everyone and holds the
  game; a leave and a drop; the refusals in order; the join's sequence; a migrated host's
  resume; a pause request.
- `lockstep::original_server_game_tests` (the same host, one datagram at a time with the
  original's bytes built by hand): the tick's grant, rate and number, the 0x3a keep-alive and the
  resends to a late slot alone (`TuneForSlowNetwork` lle:100551b1: keep-alive in the second and
  third periods, the resend in the fourth, then every third, and the times a silent client is
  booted at; one back after 10, 30 or 50 s is kept, its tick goes at once, and the interval
  shrinks again; an interval that follows slow answers); the checksum flag from tick 40 and never alone;
  the vote's outcomes (everyone agrees, a minority marked, the host's value winning ties and
  else the lowest, two people marking only the client, one report a slot, tick 0 and sixteen
  ballots; `LogChecksumResponse` lle:10054154); the dump tick and its removal (0x2b naming the
  world player); a pause's twelve bytes and id, its 39 resends and the 40th boot
  (`SendToAllAndWait` lle:10054e7c); a leave's removal; packing under 0x23f less 0x1c;
  the queue's bound; a joiner's options and sixteen blocks (`EEHost::HandleClientConnectionRequest`
  004c26ff); and every type byte at many lengths, over the datagram limit too, without a panic.
  `original_client_tests`, `original_vote_tests`, `lobby_tests` and `original_guest_tests` do the
  same for the synthetic client, the edict vote (`StartVote` 004c4503, `CastVote` 004c4adb), the
  port's lobby and the guest's silence, map inputs and orders. They found four inputs that
  tripped an assertion and now return an `Err` or are ignored: a 0x27 with a zero count and bytes
  after it (`Server::response_inputs`), an old tick before any answer was made
  (`Synthetic::receive`), a vote cast with no proposal open (`Vote::open`), and a datagram over
  the client's receive limit (`Guest::receive`).
- Over loopback on a Mac mini (2026-11-27): `cargo lan won-serve Host Loop --map continental
  --people 2 --address 127.0.0.1` with `cargo lan won-join Alice 127.0.0.1`: the join, the
  random map generated on both, 700 ticks played, 66 checksums agreed, and the leave answered.

## 7. Open

The interval and grant tuning (4); the pause request's
action (4); NeoEE's own traffic the host must accept (dreXmod's messages, `notes/neoee_join.md`
4): the host drops a client's message whose size it does not know, so it never reaches the
others. The app plays the game after Start itself (section 11); only random maps can be
hosted from its room until it has the file dialog.

## 8. Trying it live

The procedure for the game is in `notes/neoee_join.md` 8; the app's LAN screen's is section 10.

## 9. The LAN screens in the app (2026-11-28)

The user's decision (2026-11-28): the port's LAN room should look and behave like NeoEE's.
Those screens are not the game's `dbuicontrols` forms. They are the WON lobby's
(`WONAPI\WONLobby`), built at run time from text scripts under `Data\WONLobby Resources`
(`_LobbyMaster.cfg` includes `_GameResource.cfg`, `_LobbyResource.cfg`, `_LobbySkin.cfg`,
`LanScreen.cfg` → `RootScreen.cfg`, `MainLanTab.cfg` → `ServerListCtrl.cfg`,
`GameStagingCtrl.cfg` → `ChatCtrl.cfg`, `GameUserListCtrl.cfg`, `GameOptionsCtrl.cfg` →
`PlayerOptionsCtrl.cfg`; the dialogs `StatusDialog.cfg`, `EELobbyConnectDialog.cfg` →
`GenericDialog.cfg`). NeoEE's theme (`Data\dxm\mods\dxm\WONLobby Resources\_LobbyMaster.cfg`,
UTF-16, dreXmod's `drexmod.cfg`) sets defines, then includes the original master, so the same
interpreter draws it once its files are in the user's install. The port has only the base
1.13 resources and some of NeoEE's text files (`game/neoee-pc/`), not the theme's images.

**What exists** (`crates/app/src/won`, built and drawn only by its tests so far):

- `won::script` reads the scripts into statements. Comments are `//`, `/* */` and a `#` line,
  and a line can continue with `\`.
- `won::build` and `won::props` run them as the WON config classes do. They handle defines and
  `$X$`, `IfDefined`/`else`, groups, `IncludeFile`, resource scopes (the first definition wins,
  `AddResource_0077d800`), integer expressions, `MapComponent`, `Modify`, and each control's
  properties. `SizeAtLeast` grows the component at once, and `SetDesiredSize` gives the desired
  size plus padding (00772980, 006dff90, 006dfcc0). A container's desired size is the extent of
  what it holds (006e13d0).
- `won::tree` holds the components and the layouts. `Layout:` runs exactly as the instruction's
  `Execute` (00722210, read from the binary's disassembly since the export lacks it), and a
  container re-runs its layouts when it is resized (00721e30). `ChainLayout`/`RepeatLayout` work
  as in `ParseLayoutInstruction_00773d00`.
- **Layout points [sure].** `NewLayoutPoint` (00774ec0) makes a bare `LayoutPoint` (vtable
  00839cf4, a plain component's), `SetPosSize(0, 0, 0, 0)`, and adds it to the container
  (`Container::AddChild` 006e1200 → 00721fa0). Only a layout moves one, or the screen's own
  code: `RootScreen::InitComponent` (007af210, not in the export) keeps `LowerLayoutPoint`,
  `LowerDivider`, `SierraLogo`, `LowerBanner`, `LowerBannerFrame` and `BackButton` at
  `+0x98..+0xac`, and `RootScreen::SizeChanged` (007af9a0, vtable 0083de24 slot 2) places the
  point at the top of the lower bar before running the scripts' layouts
  (`won::tree::Tree::place_lower_point`): with the bar hidden (`+0xb0`) the five parts hide
  and the point goes to the bottom; otherwise the bar is the divider plus the banner at its
  first height (a static, 00944aa0) and twice the frame's thickness, or, with banners off
  (the lobby options' `+0x56`, 007495d0), the taller of the logo and the back button; the
  point sits that far above the bottom less `(divider − 2) / 2`. `HorzSpaceEvenlyLayout`'s
  `lp1`/`lp2` are such zero-sized points.
- **Standard colours [sure].** `ColorSchemeConfig` (007738xx) numbers the scheme's names:
  0 `3DDarkShadow`, 1 `3DFace`, 2 `3DHilight`, 3 `3DShadow`, 4 `Scrollbar`, 5 `ButtonText`,
  6 `GrayText`, 7 `Hilight`, 8 `HilightText`, 9 `ToolTipBack`, 10 `ToolTipText`,
  11 `MenuBack`, 12 `MenuText`, 13 `Back`, 14 `Text`, 15 `Link`, 16 `LinkDown`; a colour
  `0x80000000 | n` is standard colour `n` (`won::controls::STANDARD_COLOURS`).
- `won::room` is Empire Earth's code on the room tab: `EELobbyGameOptionsCtrl` and
  `EELobbyPlayerOptionsCtrl` bound to `lockstep::original_room::Room` (bind, show an option,
  show all with the enabling, show a row, a changed option or row option handed to the
  room). A row's own-person lock reads the person's lobby record byte `+10`
  (`FUN_0074c650`), taken to be the ready flag **[likely]**.
- `won::input` is the mouse and keys: the topmost component under the pointer, hover and
  pressed states, clicks on buttons, tabs and check boxes, a combo's open list (rows 8
  pixels less than the combo, `ListBoxHeight:` or 200 at most, a scroll bar 20 wide when more:
  `original-lan-dropdown.png` **[measured]**; it opens at the chosen entry, and above a combo
  whose list the window's foot would cut **[likely]**), the colour chooser (00677203's
  hover, 00677270's pick, opened centred under its button by 0067706e), and an input box's
  typing with Return. Its `Action`s go to `RoomPanel::act`.
- `won::scroll` is the scripts' `WONScrollContainer` with `ScrollbarConditions: Conditional`:
  the games, people and file lists and the chat get a bar when their rows do not fit
  (`Scrollbar.png`'s arrows, gutter and thumb). Its arrows move a row, its track a page, and
  its thumb drags. The wheel moves
  three rows a notch **[port]**. The chat wraps its words and shows its newest line until
  somebody scrolls up **[likely: the container's code is not read]**. The game list's horizontal
  bar (`across_bar`) moves the header's columns, and the rows follow them: its thumb drags, its
  track moves a page and its arrows 20 pixels **[port]**. The file dialog's list has none **[gap]**.
- `won::skin`, `won::draw` and `won::controls` draw. The skin's cut and stretched images,
  button states with their text colours, tab frames, 3D frames, combo and input boxes, check
  boxes, list rows, the colour button, an open combo list and the colour chooser (006772c3)
  are covered. Text uses the system's TrueType faces at `MulDiv(points, 96, 72)` pixels
  (`FUN_007ba0d0`).
- `texture::png` and 2×2-subsampled JPEG (fancy upsampling, pinned to libjpeg's output) decode
  the lobby's pictures.
- `won::tests` builds `LanScreen` at 800×600, binds the room panel to a hosted room, and
  writes `port-lan-games.bmp`, `port-lan-room.bmp` and `port-lan-room-chooser.bmp` (the host's
  colour chooser open) under `game/compare/ui-screens/`. With `WON_PRINT_CAPTURE=1` set it
  prints them instead, as numbered base64 lines (`CAPTURE name index chunk`), for a build
  machine; run it with the standard output dropped (`>NUL`) so nothing splits a line.

**NeoEE's screens (2026-11-28, `game/compare/ui-screens/original-lan-list.png`,
`original-lan-direct-connect.png`, `original-lan-options.png`, all 3840×2160).** NeoEE draws
the lobby at the screen's full resolution, unscaled: the tab buttons keep their 140×70. It
does not draw the base 1.13 scripts: its LAN list has no Game Address column (the base
scripts' has; NeoEE's Direct Connect tab has it, with Add and Remove beside Join, Host and
Refresh), Logout and an "Empire Earth Community" logo sit at the top right, the lower bar
(divider, Sierra logo, banner) is gone, as with `RootScreen+0xb0` set, the background is
darkened on the list tabs, the Game tab is dimmed outside a game, a status line ("Games: 1
(1)") sits at the bottom left, and the Options tab's first check is "Show Avatars" where the
base has "Show Banners". So NeoEE ships its own `Data\WONLobby Resources` (and dreXmod's
`Data\dxm\mods\dxm\WONLobby Resources\_DreXmod.cfg` and its includes), which the port does
not have: only `_LobbyMaster.cfg` and `drexmod.cfg` are in `game/neoee-pc/`. The port draws
whatever folder `won::resource_folder` finds, so matching NeoEE needs those folders copied
from the PC under `game/` (images included). What sets `+0xb0` is not found **[gap: NeoEE's
scripts or dreXmod]**; `Tree::lower_bar_hidden` holds it.

**NeoEE's room as host (`original-lan-room-host.png`, 3840×2160).** The chat log fills the
left two thirds of the upper part (to about 0.79 of the height) with its input and Send below,
the user list the right third with Kick below it, Start Game and Dissolve Game stacked between
them at mid-height; the bottom strip holds the Game Options and Team Chat tabs, the options in
two narrow columns of combos plus a column of four checks (Reveal Map, Use Custom Civs, Lock
Teams, Lock Speed; no Victory, as `InitComponent` hides it), a NeoEE line under the unit limit
("Tips: ..."), and the player table at the far right with the base columns (Players, Team,
the colour button, Citizens, Observe) and **ten rows**, the tenth closed.

**Ten rows, eight slots on the wire [sure for the wire, 2026-11-28].** The executable's room
holds eight slots: `EELobbyPlayerOptionsCtrl::InitComponent` (0068029a) binds eight rows, the
0x67 state (0067a43b) and the join reply (006799d9) write eight slots' six bytes, the readers
(0067a36e, 00679a25) read eight with nothing after them for more, and a 0x65 or 0x66 for a
slot past them is refused; NeoEE's executable keeps all of it byte for byte
(`notes/neoee.md` 2). The two more rows are dreXmod's: its theme's `PlayerOptionsCtrl.cfg`
adds `Option9` and `Option10` when `PlayersExtension` is "10", a define dreXmod sets from
`dreXmod.config` (`<EnablePlayersExtension>1`). NeoEE joined the port's eight-slot room
(`original-lan-room-joiner.png`) and showed rows 9 and 10 "Open": a reader expecting ten
slots would have run out of bytes in the join reply, whose room state is its last field, and
refused the join. So the 0x67 and the join reply carry eight.

**Rows 9 and 10 on the wire [sure, 2026-12-23].** Read from a live NeoEE host with six headless
guests (`won-join --lobby-log`): dreXmod's host sends the two rows by the original's own 0x65,
with slots 8 and 9. A computer put in row 9 is `65 08 00 01`, emptied `65 08 00 00`, closed
`65 08 00 02`; its team 2 `65 08 01 02`; its citizens 7 `65 08 03 07`. The base executable leaves
a 0x65 past its eight slots alone (006791f7 finds none, 00679ffc then only redraws), so it does
no harm there. A guest that joins later is told nothing of the two rows, by the join reply or
after it, and a 0x67 (sent when the host picks the game type again) holds eight still: its room
shows them open until the host changes them. The port's
joiner does not say so: a row it has heard nothing of reads "Unknown", whatever its host, and
"Open" only once a message says it is **[port]** (`Room::told`). The game's start is whole all the same, as the
sixteen 0x5b blocks carry blocks 8 and 9. A person is another matter: with rows 2 to 8
closed, NeoEE seated one guest in row 9 and the next in row 10, and the join reply's records and
the `03` that tells the others gave their slots as 8 and 9, so a later guest knows of the people
there, and only of them. The port's joiner takes such a record (`Room::accept_reply`).
After its join reply the host also sends `0xe7` with `{"dr":0,"mz":0}`, which the port ignores
**[gap: its meaning]**.

The port's room holds ten rows (`original_room::ROWS`), eight of them on the original's messages
(`SLOTS`). A joiner's room has the two once a message or a record names one. The port's
own host still offers eight.

**NeoEE's colour picker (`original-lan-colour-picker.png`).** A light grey panel straight
below the swatch with the 4×4 grid; the cell of the colour the player holds is empty, as
`AddedToParent` marks every held colour with no row excepted (`RoomPanel::chooser_opened`). In
order the colours are blue (held), red, yellow, magenta; orange, green, cyan, dark red; dark
grey, purple, grey, light grey; pale yellow, lime, periwinkle, pink: the game's player colours
(`EELobbyGetPlayerColors` 0067f125: each times 255.0, truncated; `won::room::player_colours`).

**An open combo list (`original-lan-dropdown.png`).** It drops straight below its field over
whatever lies there, the scheme's text on its back (NeoEE's: white on black), the chosen line
on the highlight (solid blue), with a scroll bar at the right; the port draws all but the
scroll bar (`Painter::overlay`). Above the option tabs a one-line chat input runs the full
width.

**A confirmation (`original-lan-dissolve-confirm.png`).** Dissolve Game asks first: a small
modal box centred on the screen (307 by 190 at 3840×2160) with a title
bar ("Dissolve Game") and a close box, the question, and OK and Cancel, in the dialog back's
bevelled frame over a dark body. It is the lobby's `OkCancelDialog.cfg`; the port shows it
and asks before dissolving ("Kick and the dialogs", below).

**Scale.** The lobby is laid out in the window's own pixels: the root screen takes the
window's size, layouts place in pixels (00722210), fonts are `MulDiv(points, 96, 72)` pixels
whatever the resolution (`FUN_007ba0d0`), and images are drawn at their size or tiled; nothing
read in the layout or drawing code scales with the resolution **[likely: the WON drawing code
was not read in full]**. So at 3840×2160 the controls keep their pixel sizes and the background
fills the rest, as NeoEE's screenshots show; the port does the same (the screen is resized to
the frame, `won::tests`).

**The Help tab (`original-lan-help.png`) is left as a frame.** It is WON's HTML browser
(`GameBrowserCtrl`: a page of `help/HelpRoot.html`, browser buttons, a status line, a Find box),
an engine outside the port's scope, and LAN play does not depend on it. The port builds the
tab's controls from the scripts as for any tab and draws no page in it: the page area stays
empty **[decision, 2026-11-28]**. A static rendering of the help page can be added later if the
user wants it.

**NeoEE's own folders [sure for the layering's files; likely for dreXmod's rules].**
`game/neoee-pc/WONLobby Resources` is NeoEE's base (147 files), and `dreXmod.config` names the
lobby theme: `<LobbyTheme><Enabled>1` and `<Name>dxm` (the other shipped themes are `yukon`
and `energycube`). The theme's `_LobbyMaster.cfg` includes its `_DreXmod.cfg` (defines,
`LobbyGlobal` strings and images, `_DreXmodFont.cfg`) and then `$DefaultLobbyPath$_LobbyMaster.cfg`,
the base's; each theme file that changes a base one includes the base's through
`$DefaultLobbyPath$` and then modifies it (`Modify GameBackground { Stretch: true }`). The
port reads a script from the theme when the theme has it, else from the base
(`won::lan_folders::Folders`), and defines what dreXmod defines before the scripts run:
`DefaultLobbyPath`, `LobbyAspectRatio` (16x9 or 4x3, the nearer), `LobbySizeSupOrEq4K`, `2K`,
`FHD` and `HD` as the window reaches 3840×2160, 2560×1440, 1920×1080 and 1366×768,
`LobbyLanguage` "EN", and `PlayersExtension` "10". A container's `ChainLayout:` follows that
container's own last `Layout:` (the theme's row 9 is chained after the base's row 8 with row
9's own layouts run between, and NeoEE draws it below row 8) **[likely]**.

**The screens in play (2026-11-28, `won::lan::LanSession`, `cargo game --lan NAME`).** The
LAN screen is built once at the window's size from those folders and driven every frame:

- **The game list** is a browser's (`lan::browse::Browser`: "who is hosting?" to UDP 8585 every
  5 s and at Refresh List, each answer kept until 30 s silent); a click picks a row and a
  double click joins it (`FUN_007b2d30`: the left button, right of the first column) **[sure]**.
  - A click in a row's first column opens it (`ServerDetailsItem` 007b02a0, hit test
    007b0260): the list pings the game's lobby with the details flag
    (`notes/network_transport.md` 3a), says "Querying", then "Query Failed." or the details
    (007b0da0). Empire Earth's own drawing (`EELobbyServerDetailsItem` 0067b9cd, nine lines
    high, 0067beb9) puts eight options and seven more in two pairs of columns and the
    players' names after them; the texts are 0067b879, 0067b8bf, 0067b8f6, 0067b93c and
    0067b994 and the answer is read at 0067962e **[sure]**. Port: `lan::details::Asker`,
    `won::lan::games`, `won::game_rows`.
  - A click on a column's name sorts by it, a second click the other way (006edd10, 006eec30);
    the column sorted by before decides between equals. The columns compare at 007b0360 to
    007b0410, the epoch by its number (0067c37b) and the map type by its name (0067c48e). The
    box under a name filters (007b1db0): a name, epoch or map type that holds the text in any
    case (007b07d0, 0067c3a2, 0067c4de), a skill in a range of numbers (007b0500). Its list
    holds "(No Filter)", "(Add "x")" or "(Remove "x")" (007b2e10, 007b30b0), then the
    column's filters, which for the map type are the map types and "Saved Game" (0067f0b9,
    0067bece) **[sure]**. Port: `won::lan::header`; filters added there last until the screen
    closes, where the original keeps them in the person's options (00749160) **[port]**.
- **Host Game** opens the lobby (`lan::host::WonLobby`: UDP 8585, UDP and TCP 33336) as
  `NAME's game` from the machine's LAN address, requiring NeoEE's version as `cargo lan
  won-serve` does, and shows the room tab as its host.
- **Join Game** joins the selected game (`lan::join::Lobby` with `LanGuest`, claiming NeoEE's
  version and sending dreXmod's hello as `cargo lan won-join` does); the room tab shows once
  seated.
- **The room** shows the room's state through Empire Earth's panel (`RoomPanel::update_all`,
  `update_players`), the people in the user list, the chat in the chat area, Start Game and
  Dissolve Game for the host, Ready (Not Ready) and Leave Game for a joiner. A change on a
  control goes to the room as the original's would (`LanHost::with_room`,
  `LanGuest::with_room`); chat goes out on Return or Send (the host's own lines through
  `LanHost::say`). Start waits for every person to be ready.
- **After Start** the screen connects to the game and the app plays it (section 11).
- **Kick and the dialogs (2026-11-28, `won::dialogs`, `won::lan::modals`).** Kick is the
  host's, enabled only with another person chosen in the user list (NeoEE draws it grey
  otherwise, `original-lan-room-host.png`); it closes that person's lobby connection
  (`lan::host::WonLobby::kick`), so the room drops it and tells the rest, and the joiner shows
  `StagingLogic`'s `KickedTitle` and `KickedDetails` ("Kicked", "You were kicked from the
  game."). The original's code that shows them is 007dbf90 (it logs the chat line and, when
  the removed person is the viewer, calls the box at 00744170 with `StagingLogic`'s Kicked pair,
  or its Banned pair for a ban); `GameStagingLogic` has a `KickedDetails` of its own ("The
  captain has removed you from the game") that nothing in the code reads, which the port's
  first version used. On the wire a kick is the room message 10 to everyone, the client's `u16`
  id and a bool for a ban (007dc270; read 007dac80) **[sure]**. The client named leaves the room by
  itself, so until 2026-12-20, when the port did not read it, a port kicked by a NeoEE host could
  stay in a room it was no longer in. The port's host now sends it before it closes the
  connection, and a closed connection alone still counts as a kick. A seat the
  host closes or gives to a computer under a person kicks that person the same way (0067a4e6),
  which the port dropped before: the person stayed connected without a seat. Dissolve Game asks first (`DissolveGameConfirm`, an
  `OkCancelDialog.cfg` box, Leave Game's `LeaveGameConfirm` likewise **[likely]**); OK sends
  the joiners the staging message that closes the game (`Staging::Closed`, which their rooms
  read as `Notice::Closed`) and they show `GameDissolvedTitle` and `GameDissolvedDetails`.
  A refused join shows what the code at 007cf300 and 007dbab5 shows: a join reply's status 2 is
  `LobbyGameStatus`'s "The password is invalid." under `GameStagingLogic`'s "Join Game Error",
  status 3 is `LANLogic`'s "Registering..." over "You are not on the same subnet as the host.",
  status 1 says nothing; the room's status goes through the table at 00792ffc (2 "The game is
  full.", 3 "The game is already in progress.", 4 "Failed to unpack message.", 5 "You are not
  invited.", 6 "The captain rejected you.", 7 "The password is invalid.", 8 "The name you
  have chosen is already being used by another player.") under "Join Game Error". The
  **A game behind a password** (summary flag bit 0) is asked about before anything is sent
  (007cefa1 to 007cefdf): `PasswordDialog.cfg`, "Enter Password...", a box of 32 characters shown
  as stars (`PasswordChar: *`) and emptied each time (007e3730). Cancel ends the join; status 2
  shows its message and goes round to the question (007cf322, 007cf357) **[sure]**. The port does
  so (`LanSession::join_with`); Host Game's own password box has no `PasswordChar` and shows what
  is typed. Host Game and Join Game pressed in a room first ask to leave it (007dbde0), after
  which the original goes on and the port shows the list **[port]**. The
  `JoinResponse` strings ("You are not on the same local area network as the server.") are
  registered but nothing reads them. Any other room status (the port's 10000 and 0x2711) goes to
  a virtual call whose text is not read; the port shows `JoinResponse`'s "Your attempt to join
  the game was rejected." **[inferred]**. After Start the
  connecting dialog (`EELobbyConnectDialog.cfg`: the list of what the connection says, and
  Cancel) shows until the game loads, and a joiner waiting for the host's answer sees the
  status box "Connecting to Game... Please Wait...". The dialogs are the lobby's scripts' own
  containers, shown centred over the screen, only they taking the pointer and keys (Escape
  cancels, Return answers OK). Sized as `GenericDialog.cfg`'s `Size:` says,
  evaluated twice: the second time the close box (`SameRight this -10-Back.RightPad`) sits 30
  inside the first pass's width, so the box is 30 wider than one pass gives, which is exactly
  the screenshot (pixel-measured: 310 wide, 190 high, its buttons 100 wide and 20 apart, its
  body label 84 high). The body label (`AdjustHeightToFitText`) sets its height from the
  wrapped text when the text is set (`Label` 006e5190: text height plus vertical pads, which
  are 0 by default, 006e4e80) and so keeps the height of a narrow first wrap: 84 is five lines
  of the 16.8 pitch, where the final width wraps two. The port wraps the first time at 80
  **[inferred: any width from 72 to 95 gives five lines; the width at that moment is not
  read]**. The buttons' 100 width is **[inferred]**: `OkCancelDialog.cfg` sets none (the
  skin's `OptionButtons.png` frames are 51 wide).
- **The file dialog (`EELobbyFileDialog`, `ListFiles` 006779db, `LoadSelectedFile`
  00677c4b).** Choosing "Saved Game" or dreXmod's "Scenario" in the host's game type opens it;
  Cancel puts the game type back (0067b2b2). It lists `*.ees` under `Data\Saved Games` or the
  user's `*.scn` (`won::game::SCENARIO_FOLDERS`), the help text above, Load (a double click
  loads too), Delete and Cancel (`HandleComponentEvent` 00677d6c). Delete asks "Delete File?"
  and deletes the saved game; for a scenario the port keeps it disabled, since those it lists
  are the user's original files too **[port]**. A scenario goes into the room as
  `cargo lan won-serve` puts one (its name, size and the header's last word,
  `host.choose_file(true, ...)`); a saved game is refused with a note, since the app plays
  scenarios and random maps.
- **The look, against the ten screenshots at 3840 by 2160.** A stretched background
  (`Modify GameBackground { Stretch: true }`) is drawn as it is, and what stands over it with
  `+Translucent` halves it (below); the tab control's bevel frame is drawn over its page, so it shows round the
  content; the parchment top bar and edges draw because the theme's progressive 4:2:0
  `MainBackgroundTile.jpg` now decodes (`texture::jpeg`: refinement scans and subsampled
  progressive frames, equal to libjpeg's output); the fonts the theme names (Cascadia Mono,
  Consolas) are read from the theme's own `fonts` folder when the files are there ("Lobby 8"
  below), and Andale Mono (and Courier New Bold) stand in without it **[port]**; lists and chat have no row chosen until one is picked (a
  text area never shows a choice); a scroll container is drawn with a two-line sunken frame
  (the pixel colours are the scheme's 3DDarkShadow, 3DShadow and 3DHilight); the LAN list
  shows Info, Skill, Game Name, Starting Epoch, Map Type and, past its right edge, the players,
  without an address or ping column **[measured, "Lobby 8"]**, each game's epoch and map type from its broadcast's options
  (`lan::browse::Listed::options`), "Games: n (n)" under it and Join Game grey until one is
  chosen; the room's "Game: name" label shows. **Columns, measured.** The LAN list's Info
  and Skill are 85 and 121 wide at 3840 (separators at 96 and 217, the list starting at 11),
  against the scripts' `AddColumn: Icon,40` and `Skill,50`; the Direct Connect list's are 129
  and 159, and Address, Starting Epoch and Map Type are exactly the scripts' 140, 150 and 150,
  so the rule that widens the first two is not read: the port sets the measured widths
  on both lists **[measured]**. **The user list**: the captain's row has `UserListCtrl`'s captain icon
  (`icons/captain.png`, the red star), its left edge 8 in and the name's left edge 89 in,
  where `GameUserListCtrl.cfg` gives columns of 23 and 23 and dreXmod's theme 43 and 43
  (below, "The engine"). **Still different:**
  chat colours, and the chat's first line is the port's own note.
**Side by side at 3840 by 2160 (2026-11-28, `WON_LOOK_CAPTURE=1 cargo test -p app
every_screen_is_captured`, writing `port-lan-look3-*.bmp`).** Fixed from the scripts: the Logout
button is 120 wide (`SetDesiredWidth: 0` then `SizeAtLeast: 120,50`; the later size now grows a
fixed one); the LAN tab starts chosen and the Game tab is dimmed outside a room; the list's Join,
Host, Refresh and summary are the LAN page's own (the first name match was the Direct Connect
page's, so Join stayed lit and Refresh List had no text); the Options page's two
`MSEtchedFrameGroup`s (`ContainedComponent:`) are sized round their part and drawn as a dark
veil (0.6 of the picture, `0D0D0D,4`) inside a grey and a white line, 8 round the part
**[measured]** (the rule is in "Lobby 8"). **Left, per screen (after `port/lobbylook4`, below).** List and Direct
Connect: no horizontal scroll bar or black bottom bar, the selected tab not raised (NeoEE draws it 3 px taller above; the tab bar places every tab at
its top, `FUN_006f33e0`, so the raise is the tab button's own drawing, not read), glyphs
lighter and shorter than Cascadia Mono's, and the Info and Skill widths still measured. Room:
row 10 starts left of the panel and its "10." is cut (NeoEE's panel shows it whole; the
port's wider "9." moves it 10 left where NeoEE's moves 4). Options: the ping combo's value
(NeoEE's saved 25) and the broadcast port in a test (any free port). Help: frame only
(decision). Dropdown and picker: match; the dropdown has no scroll bar. Dissolve: right
layout, 12 px shorter than NeoEE's, the text lighter.
**The columns.** `AddColumn` is `FUN_007b36f0`: it takes the column named from the header's
list, and shows it only when the column's flag byte (`+0x20`) matches the list's mode (the
list's `+0x94` of 1, 2 or 3 tests bit 1, 0 or 2), which is how the LAN list has no Address
column while Direct Connect has it. A width of 0 marks the column that takes the rest
(`+0x18c`); any other goes to `FUN_006ee950` (the column's width set, the columns after it
moved along, and a width past the list's `+0x19c` limit cut back), and then `FUN_006ede20`
puts the header part in the column and, only when the column is still 0 wide, gives it the
part's desired width [sure]. Neither widens a column of 40 or 50, so what makes Info 85 and
Skill 120 on the LAN list (129 and 157 on Direct Connect) is still unexplained: the two pages
run one script, so it happens after the scripts, perhaps when the list is first sized
**[gap]**.

**The engine, 2026-11-28 (`port/lobbylook4`).** Read from the original and now as it does:

- **Expressions** (`ParseIntExpression_0076e9c0`): `+` and `-` bind loosest, `*` and `/`
  tighter, both left to right, and `(` where a term is due opens an expression its `)` closes;
  a term is letters, digits, `@`, `_` and `.` (`FUN_0076e3a0`). So the theme's row 10 offset
  `0 - (Option9.Position.Width / 2)` is evaluated (the parenthesis made it no value before).
- **`ClearRightLayout: target, dx, others...`** (parsed by `FUN_007744d0`, run by 007229e0, the
  `Execute` of vtable 0083bf9c, read from the binary): the target's left goes `dx` past the
  rightmost right edge of the others (0 at the least), its top and size kept. The Options
  page's default-tab combo uses it to clear the checks, which it overlapped.
- **`Pos: x, y` and `PosSize: x, y, w, h`** (`ComponentConfig::HandleInstruction` 00772980:
  `SetPos` 006dfc70, `SetPosSize` 006dfcf0), which place the options' titles; **`SetCheck:`**
  (`ButtonConfig` 0076d2e0).
- **Button sizes** (`WONButton::GetDesiredSize` 00703880): the text's size, grown to every
  state image's unless `ScaleImage` is set (`+0xf9`), plus the text paddings (`+0xcc` left,
  `+0xd0` top, `+0xd4` right, `+0xd8` bottom). A `WONButton` starts at 8, 4, 8, 4 (00702e80;
  a `WONHeaderButton` at 4 each, 007043e0); `TextPadding:` sets all four, `HorzTextPad:` the
  left (and the right when given, 0078328b). The check box skin's 20 square images, its
  `HorzTextPad: Bitmap.width/8 + 4` and 4 above and below make a check 28 high, which is
  NeoEE's: the options' checks are 34 apart (28 and `ChainLayout`'s 6), and the room's rows
  33 (28 and 5), where the port had 29.
- **A list's own columns** (`MultiListArea`'s `NumColumns:`, `ColumnWidth: n, w`,
  `DynamicSizeColumn: n`): dreXmod's `GameUserListCtrl.cfg` sets the first two to
  `$InGameIconWidth$+7`, and its `<Icons><AutoDetect>` picks the 32 icon set at 3840 by 2160
  (`Icons\32`, images 32 by 36; `$InGameIconWidth$` is 36), so columns of 43 put the names
  86 and the cells' 3 in, the measured 89. The captain's star is `UserListCtrl`'s
  `CodeImage: CaptainInGame` (`icons/32/captain.png`), centred in the first column. Which set
  AutoDetect picks below 3840 by 2160 is not read **[inferred: 24 from 1920 by 1080, else 16]**.
- **`SizeAtLeast:`** first gives each way not yet sized (0 wide or high) the desired size
  (`FUN_00771510`), then grows (`GrowSize` 006dfcc0): the Change, Start Game and Dissolve
  Game buttons are their text's width, where the port had kept the minimum alone.
- **Combo and input boxes** (`WONComboBox::GetDesiredSize` 00704c90, `InputBox`'s 006e3630
  read from the binary): an input box is 100 wide and its font's height and 6 high; a combo
  box its input box's height and 2, and 100 wide while it has no entries (the default-tab
  combo, whose entries a later `Modify` adds: NeoEE's is that wide), else its widest entry,
  10 and its button.
- **Tab pages** sit 5 inside the page area on every side (`TabCtrl`'s constructor 006f37b0
  sets its margins `+0x98` to `+0xa4` to 5; `FUN_006f3d80` places the chosen page by them):
  the game list now starts 10 in where NeoEE's starts 11, and the room's options strip where
  NeoEE's does.
- **Header buttons** (`WONHeaderButton`, 007043e0) set their text alignment to 0, so 00703ff0
  draws the text at the left padding: the list's headers read from the left, as NeoEE's.
- **The Options page's values:** the address labels show the machine's LAN address (the
  public one is the Internet's answer, which LAN play does not ask **[port]**), the broadcast
  label the port, and every check is on as NeoEE shows **[likely: the options' defaults were
  not read; 007a9530 binds the checks and labels by name]**. The Direct Connect tab is
  "Direct Connect" below.

**Lobby 5, 2026-11-28 (`port/lobbylook5`).** Read from the original and now as it does:

- **The raised selected tab [sure].** A tab button is a plain `WONButton` (the component factory
  at 007821b0 jumps to the skin's `Duplicate`, 00703f80) and draws nothing special; the raise is
  the tab control's layout. `WONTabCtrlConfig::HandleInstruction` (00780b50) maps `TabHorzOffset`
  to `+0xa8` (default 2), `TabVertOffset` to `+0xac` (3), `TabBarHeight` to `+0xb0` (0) and
  `TabBarOverlap` to `+0xb4` (1), and `TabOverlap` to the tab bar's `+0x9c`. `AddTab` (006f4530)
  gives the bar its first tab's height when `+0xb0` is 0 (20 if that is under 1). `FUN_006f33e0`
  puts each tab at the previous one's right edge less the overlap, at the top of the tab bar
  (`+0x84`). The tab control's layout (`FUN_006f3f00`) makes the bar `bar height - bar overlap -
  vertical offset` high and places it, and the container beside it that keeps the chosen tab,
  at the top of the control, the bar's container `TabVertOffset` lower and (`FUN_006f3fc0`)
  `TabHorzOffset` further right. So with 140 by 70 tabs, overlap 4, bar overlap 1 and offsets 2
  and 4 (NeoEE's `LanScreen.cfg`), a tab not chosen starts 4 lower, 2 further right and is cut
  at 65, and the chosen one is whole, 70 high, at its own place; the page area starts at
  `70 - 1 = 69` where the port had put it at `4 + 70 - 1`. Checked against all four tab
  screenshots (the chosen tab's top border at 6, the rest's at 10; its left edge at 4, 140,
  276, 412 for tabs 1 to 4, the rest 2 further right). `Tree::tab_shift`; a tab control starts
  with the skin's spacing `[2, 0, 1, 2]` (`WONTabCtrlSkin TabCtrl`).
- **The page area's `3DFace` margin [measured].** Every page of the tab control sits in a band of
  the scheme's `3DFace` (79, 71, 75) 2 pixels wide on each side (the frame is 3, the margin 5);
  the port fills the area with it before the pages.
- **The list's frame and bottom bar [sure for the pieces, measured for the overflow].** The
  server list (`WONListCtrl`) draws the two-line sunken frame and keeps its header and rows 2
  inside it (the frame at 9 and 10, the header from 11, the bar's bottom at the frame). Its
  `ScrollbarConditions: Conditional,Conditional` shows the horizontal bar when the content is
  wider than the view: the skin's `LeftArrow` (`Scrollbar.png` piece 1), `RightArrow` (5),
  `HorzGutter` (29, edges 1) and `HorzThumb` (23, borders 9, 9, 10, 10), 20 high, the thumb as
  long as the view is of the content. NeoEE's thumb is 3663 of a track of 3776 where the view
  is 3816, so the content is 3816 + 115, and 115 is exactly how much wider Info (85 for 40) and
  Skill (120 for 50) are than their scripts say: the rest column was sized before they grew.
  The port gives the header that overflow (`column_extra`) and draws the bar.
- **Info and Skill's widths [gap, narrowed].** `FUN_006ee950` (`MultiListArea::SetColumnWidth`)
  sets exactly the width given (a column of flag 2 shares with its neighbour, the list's limit
  `+0x19c` cuts the total), `FUN_006ede20` (`MultiListHeader::SetColumnComponent`) takes the
  component's desired width only for a column still under 1 wide, and `FUN_006eed50`
  (`SizeChanged`) gives the whole growth to the rest column. None widens a column of 40 or 50,
  and the Direct Connect list (129 and 157) has no rows either, so the growth is not the rows'
  cells (`FUN_006eefc0` widens a column to a row's cell, but only with rows). It happens after
  `AddColumn`, whatever it is; the port still sets 85 and 120 **[measured]**, now as growth
  after the rest column's size.
- **The substitute font's advance [likely].** The theme's faces are monospaced, so the port
  advances every glyph of a substituted face by the theme face's width, 1200 of 2048 units for
  Cascadia Mono and 1126 for Consolas, rounded to whole pixels as GDI does, not Andale Mono's
  0.6 em: the room's "9." and "10." then move as NeoEE's do. The faces' tables are in NeoEE's
  `Data\dxm\mods\dxm\fonts`, which the port has not read; the figures are the published
  ones.
- **The icon set below 4K [gap].** The scripts only use `$InGameIconFolder$`, `$InGameIconWidth$`,
  `$InLobbyIconFolder$` and `$InLobbyIconWidth$` (`_drexmod.cfg`, `GameUserListCtrl.cfg`); none
  defines them, so dreXmod's code does (packed, unread), from `<Icons><AutoDetect>1`, with
  `InGameIconSize` 32 and `InLobbyIconSize` 24 only for `AutoDetect` 0 and sizes 16, 24 and 32
  (the folders `Icons`, `Icons\24`, `Icons\32`; the root holds the 16 set). Its log shows no
  icon line. Which set it picks below 3840 by 2160 stays **[inferred]**.
- **The dissolve box.** 190 high once lines have the theme font's own height ("Lobby 8").

**Lobby 6, 2026-12-02 (`port/screens17`): what the lobby remembers.** The Options tab's controls
are `LobbyOptionsCtrl` (vtable 0083d4a4), bound to the global `LobbyPersistentData` (constructor
00746f70, vtable 0083bb80, the instance behind `FUN_00747bc0`, which every getter and setter
checks for null). Read from the binary's disassembly where the export lacks the code (the
control's `HandleComponentEvent` 007a9c50, its refresh 007aa0c0 and the LAN fill 007a9f50;
`objdump -D -j .text` reads `Empire Earth.exe`):

- **Fields [sure].** Flags at `+0x54` (FilterDirtyWords, setter 007496d0, Internet), `+0x55`
  (AutoAway, 007496f0, Internet), `+0x56` (CrossPromotionCheck, "Show Banners", 00749710), `+0x5c`
  (LobbySoundEffects, 007497a0), `+0x5d` (LobbyMusic, 00749810), `+0x5e` (ChatSoundEffects,
  007497d0), `+0x5f` (StagingSoundEffects, 007497f0), `+0x60` (ShowConfirmations, 00749840), `+0x61`
  (AutoPingGames, 00749860, Internet), `+0x62` (ShowGamesInProgress, 00749880), `+0x63`
  (AnonymousToFriends, 007498a0, Internet); the ping limit `u16` at `+0x64` (setter 007498c0), the
  broadcast port `u16` at `+0x66` (007496b0, 0x2189 = 8585), the default tab's text at `+0x58`
  (00749730), the name in use at `+0x68` (00748980) and the list of names with the second each was
  last used (a `std::map<string, time_t>`) at `+0x114c`. A setter writes only a different value
  and sets the changed flag `+0x7d`; 00749940 saves a changed object to `wonlobbypersistent.dat`
  (008c33bc, 0074ba30).
- **Defaults [sure].** `RestoreDefaults` (007479e0, run by the constructor and by the Restore
  Defaults button through 00749960): every flag on but `+0x63`, limit 25 (0x19), port 8585, the
  default tab the LAN one. It leaves the names alone; with none, the name is "Unknown" and four
  digits from the clock (007477e0), which is NeoEE's "Unknown1500". The port plays under the most
  recently used listed name, else such a name, as the original does.
- **The combos [sure].** Max Ping Query (`ConnectionSpeedCombo`) has six entries, "5" to "55"
  (NeoEE's `Speed1`..`Speed6`), standing for 5, 15, 25, 35, 45 and 55 (`FUN_007a9c00`); the page
  shows the entry before the first limit above the value (`FUN_007aa200`, which leaves 5 for 55).
  Default Tab (`TabSelectCombo`) holds the text of LAN, Direct Connect, Options and Help.
- **Names [sure].** Using a name (00748980) needs a non-empty one, sets it as `+0x68` and
  stamps the list with `time()`; a list over 50 (0x32) drops the oldest (00749aa0). Remove
  (00748a30) takes the name in use out and 00749d00 puts the most recently used of the rest in
  use, or a fresh "Unknown" name when none remain. Add opens `LANNameDialog` ("Enter Name...",
  an input box of up to 80 characters over OK and Cancel).
- **What follows the fields.** The lobby's click sounds are the lobby sound effects' (`+0x5c`),
  the room's arrivals the staging ones' (`+0x5f`), and the screen opens on the default tab.
- **Port.** `won::options` holds the object and keeps it in `game/lobby_options.txt` (the
  original's binary file is not read **[port]**); `won::lan::options_page` binds the page's
  controls to it (checks, both combos, the name combo, Add, Remove, Restore Defaults), and
  `Kind::LanName` is the dialog (its size is inferred: no screenshot **[inferred]**). Tests
  `won::options::tests` and `won::lan::options_page::tests`. Still not driven: the Internet-only checks (not on the LAN page). The old multiplayer form's "# of Players" combo
  and its remembered boxes belong to form 30, which the Multiplayer button no longer opens
  (`notes/interface.md` 8.1); the WON list's `NumPlayers` filter ("Open, >0 NotFull, >=2 <6",
  `ServerListCtrl.cfg`) is a column NeoEE's LAN list does not have (`remove_columns`). The lag
  button of 8.2 sits on the setup form (26), which a WON game never shows, so it has nothing to
  show in a LAN game; the lag line in the game's chat stays.

**Lobby 7, 2026-12-03 (`port/screens18`): Change, Reset Filters, Show Games in Progress.**
Read from the binary (`objdump -D -j .text`; the export lacks these).

- **Ids [sure].** `LobbyOptionsCtrl`'s constructor (007a9680 to 007a9a50) gives each control the
  id its handler's switch (007a9c50, jump table 007a9f1c) uses: Remove 7, Reset Filters 8,
  Restore Defaults 9, Show Confirmations 10, Show Games in Progress 11. Change is
  `ChangeLANBroadcast` (0x30d54, registered in 00762ad0), handled by the LAN screen's switch
  (007cd8e0, ids 0x30d49 to 0x30d54) at 007cd9d0.
- **Reset Filters [sure].** Case 8 (007a9d7b): 007491c0 empties the persistent object's saved
  filter list (`+0x48`, a `std::map`), then posts message 0x186c2 so the lists refill. The port
  keeps no list filters, so a click only refills the list.
- **Show Games in Progress [sure].** Case 11: setter 00749880, then message 0x186db. The port
  refills the list and drops games whose broadcast says they are in progress (`Listed.in_progress`)
  unless the check is on.
- **Change [sure].** 007cd9d0 fills the dialog (`LanPortDialog.cpp`, vtable 00840500): the box
  with the lobby's port (7e3920, "%d"), the game-port label with the lobby port `[0x944254]+0xb8`
  (74c6c0, 7e3a10; the config's `LobbyPort`, 33336 in NeoEE), focuses the box and validates
  (7e3900), runs it, and on OK (0x186a1) with a different value sets the port (7496b0), sends
  0x186d2 and rebuilds the screen (7d0660, which asks on the new port). OK is enabled only
  while the box's number is over 0x1387 and under 0x10000 and not the game port (7e3b10, run
  on every change of the box, event 0x15, 7e3b80). Port: `Kind::LanPort`, `won::dialogs::port_content`,
  `LanSession::{good_port, check_port, set_broadcast_port}`. The dialog's own size is inferred
  (no screenshot) **[inferred]**. Tests `won::lan::options_page::tests`.

`won::lan`'s test plays both sides in one process over loopback on the real ports: the joiner
finds the host's game, joins, chats, the host changes the map size, the joiner its colour,
the joiner says ready and the host starts; it captures `port-lan-list-live.bmp`,
`port-lan-room-host-live.bmp` and `port-lan-room-joiner-live.bmp` at 1920×1080.

**Screenshots still needed from NeoEE** (into `game/compare/ui-screens/`): the connecting
dialog after Start; a refusal or error box (for example "game full"). All at the window size
the user plays at, noted with the size.

**Lobby 8, 2026-12-20 (`port/ui1`): the look, pixel by pixel at 3840 by 2160.** Each screen was
drawn headless (`won::lan::tests::every_screen_is_captured_for_the_side_by_side` with
`WON_LOOK_CAPTURE` a folder) and its pixels laid beside `original-lan-*.png`.

- **Fonts [sure].** The theme's faces are files, `dxm/mods/dxm/fonts/<Face>-Regular.ttf` and
  `-Bold.ttf`; the port reads them from there (`lan_folders::Folders::font`), then from the
  system, then draws a stand-in with the face's advance. A line is as GDI rounds it: the OS/2
  table's `usWinAscent` and `usWinDescent`, each scaled to the em and rounded (Cascadia Mono at
  10 points: 17 pixels), so rows, boxes, dialogs and the dissolve box come out NeoEE's height
  without the line of 1.5 em the port had guessed. The glyphs are
  ClearType's (`notes/interface.md` 4.4), as in the pictures; a Windows machine with ClearType
  turned off would show NeoEE's lobby in grey, and the port does not ask **[port]**.
- **Combo boxes [sure]** (layout 00704d20, `Enable` 006df900). The button is the skin's own width
  (18) beside the field, not inside it; a combo that is not enabled keeps its button greyed
  unless the script says `ShowButtonWhenDisabled: false` (the room's), and then the field takes
  the whole width with its text as bright as before. `DrawFrame: false` with the input box's
  `Background: None` (the filters under a list's headers) draws neither frame nor black.
- **3D frames [sure].** Outside, dark shadow and light; inside, shadow and face; a raised frame
  has its inner pair at the bottom and right. The etched group's frame is 10 round its part
  (006ebbe0) and draws grey lines with white ones a pixel right and below (006ebd30).
- **Veils [sure for the pixels; the code that darkens is not read].** A component with
  `ComponentFlags: +Translucent`, its own or its skin's, halves the brightness of what is behind
  it, and one over another halves it again: the game list, its headers over it (a quarter), the
  room's chat, its input box and the players' list, the option buttons, and the `Back` under the
  room's options, which lies over the tab control's frame too. Between them the background is
  whole. `skin::translucent`, `Canvas::halve`.
- **Tabs [sure for the pixels].** Each tab covers the left edge of the next, and the chosen one
  covers its neighbours and the frame, so its own right and bottom edges show.
- **Splitter [sure].** The split stands at its share of the width, cut to a whole pixel and kept
  `MinLeftRight` from the edges (`Splitter::SizeChanged` 006f2f20, `SetSplitPos` 006f2dd0), and
  the middle piece takes half its width, rounded down, either side of it (0xf4, 0xf8; the
  quadrants placed by 006f2c10). The room's 65 percent of 3825 is 2486, so the chat ends at
  2406 and the players' list begins at 2566, on NeoEE's pixels; taking the share of the width less
  the middle piece had put them 24 left.
- **The players' rows [measured].** A row is as tall as its icons when they are taller than the
  line: dreXmod's 32 set is 32 by 36, so NeoEE's rows at 3840 by 2160 are 36 apart with the name
  centred on them. The rows stand 4 in from the list's place, left and top: the
  list area's margins of 2 (`ListArea`'s constructor 006e5670, `+0xc0` to `+0xcc`) in its scroll
  container's frame of 2 **[the frame likely]**; the icon at its column's left and the name at
  its own (`GameUserListItem::Paint` 007a8130) (`scroll::rows_inset`).
- **Options and Help, part by part (2026-12-20) [measured].** The Options page's Common Options
  group is as wide as `CommonOptions.cfg` leaves it: `LanOptions.cfg` adds the name's label,
  combo and buttons to it without the `SetDesiredSize: 0,0` it gives the network options, so the
  Username label runs 2 pixels nearer the frame than the 10 round the others. The network
  options' frame is measured with `DummyAddress` in its labels and does not follow the
  addresses put in later. Remove is greyed only because the test's options hold no saved name.
  On Help, the page itself is left empty by decision (above); the browser's buttons, the status
  line and the Find group, laid out as 006ebbe0, 006ebb90 and 006ebd30 do, fall on NeoEE's
  pixels (`won::props`, `finish_frame_group`), but for the group's `WONInputBox`, which
  port/push-lan-compat reads as an `InputBox` (`won::tree`).
- **Clipping [sure].** `Container::Paint` (006e14b0) cuts a child to its rectangle only when the
  child has the flag 0x2000, which labels, splitters, list headers and tab pages set on
  themselves. Plain containers do not, so the player table's row 10, laid out 8 left of its
  panel, shows its "10." whole.
- **List columns.** The LAN list takes out Address and Ping only; its players' column (70) stands
  past the right edge, which is the reason for the horizontal scroll bar. The cell is `%d/%d`, the
  players and the most, or the players alone without a most, centred (007b0c50); the column sorts
  by the players (007b03e0), and its filter takes `Open`, `Full`, `NotFull` and numbers (007b08a0)
  **[sure]**. The name column is 4 less than what is left, on both lists **[measured]**. The
  scroll bar scrolls (`won::scroll::across_bar`), and its thumb is 2 longer than NeoEE's.
- **A scenario's options.** A scenario's game plays by the file's own options, not the room's, so
  as the host picks one the room takes them from its header and sends them to everybody
  (`original_room::Room::choose_scenario`); the boxes and lists are disabled as for a saved game,
  and Reveal Map shows off, since it acts on a random map alone. The seats stay as they are
  **[port: modelled on the saved game's room; what NeoEE's own room shows is not known]**.

**Direct Connect (2026-12-21; `won::lan::direct`, read from the code).**

- **The control.** `DirectConnectCtrl` (vtable 0083ce70; `InitComponent` 007a6180 binds
  `ConnectionList`, `AddButton`, `RemoveButton`; 007a61f0 handles them) fires
  `ChangeDirectConnectEvent` (type 0x186a8): 0 to add, 1 with the chosen item to remove.
  `LanLogic`'s handler (007cd940) passes it to 007cda50.
- **The dialog.** `DirectConnectDialog` (007e2c60 binds the two boxes and buttons; 007e2ce0
  focuses the name and clears both, each time; 007e2d10 and 007e2d20 read them). Its layout is
  `DirectConnectDialog.cfg`'s, the boxes `MaxChars` 80 and 256.
- **Add.** The address is `host[:port]`, the port the config's `LobbyPort` (33336) without one
  (006ad5c0); a host that is no dotted quad is looked up behind a status box, and one that
  does not resolve adds nothing. Without a name the address is the name. An address already in
  the list is renamed (00793660), and address and name are kept in `LobbyPersistentData`
  (00748ab0, saved by 0074ba30), from which the list is filled as the screen opens (007ce600).
  Remove takes it from both (00748b30, 00793b00).
- **Pings.** The list is of game type 3 (`FUN_00793020(3)`; the LAN list's is 1). Its games are
  pinged as the screen opens and on Refresh (007ce410, 00746bc0, `PingLogic` 007d1cd0), for the
  summary, and the details when a row is open; the summary's name replaces the saved one and
  another LAN version's answer is dropped (007923e0). A host answers only pings of its own game
  type (007d1820).
- **Hosting from the tab** makes a game of type 3 (007ce920, 007ceea0). Only type 1 announces
  itself (007cf780 tests game `+0x2c` = 1), so it sends no broadcast and answers no "who is
  hosting"; and only a type 1 game refuses a joiner of another network (007cb8e0), so it is the
  way in from one. The `CDKeyCheck` a type 3 game would ask for is off as shipped.
- **Join** needs no ping first (`AllowJoinGameWithoutPing` is the Internet's, 007db860): it
  is the LAN join at the saved address.

**The port's differences [port]:** the saved games are `Direct=` lines of
`game/lobby_options.txt`, at most 64; a name is looked up without the status box, IPv4 only;
the hosted game's pings are answered by presenting them to the room as LAN pings, and the other
network's joiner to it as one of its own (`lan::host`, so the protocol crate is untouched).
**[inferred: no picture]** the dialog's sizes. Not tried against NeoEE.

**Team lines and whispers (2026-12-21, `won::lan::chat`).** The room's lower tabs have a Team
Chat tab (`GameStagingTabs.cfg`: a `ChatCtrl` of `GroupType: Team`); what is typed there is a
chat with flag `0x100`, and `/w name message` (`/whisper`, `/t`, `/tell`; the name quoted when
it has spaces) is one with flag 4 to that client, `/r message` (`/reply`) to whoever whispered
last (`ChatCommandLogic`'s words and `WhisperHelp`). Received lines take `ChatCtrl`'s strings:
`TeamChat` ("(Team) name: text"), `SomeoneWhispersToYou`, `YouWhisper`,
`YouWhisperToYourself`; a name nobody has, or several begin with, `RoutingLogic`'s
`ClientNotFound` and `ClientAmbiguous`. Who is sent what is the host's relay
(`notes/network_transport.md` 3a). **[likely]**: a team line shows in the main chat as well as
in the tab, the tab keeps team lines alone, and a name is matched whole, then by its beginning
(the control's filter, 007a3880, tests the line's flags against the control's mask, and where
the mask is set was not found). **Emotes and the ignore list [sure for the flag and the toggle].** The typed command reaches
`007ce1d0` as a kind: 1 a line, 3 an emote, sent with flag 2 (and 0x100 from the team tab), 2 a
whisper (flag 4), 5 ignore, which turns the client's `+0x22` over (`00746a70`) and keeps the
name in the options' set (`007483c0`, `+0x1c`). A line from a client so marked is dropped as it
arrives (`007cd520`). Emotes show by `Emote` and `TeamEmote`; `/ignore` alone shows
`IgnoreList`, its names parted by commas **[likely]**; the user list shows the `Ignored` icon.
The words are `ChatCommandLogic`'s (`e, em, me, emote`; `i, ignore`).

**A guest with only the base game's files** **[port]**. The base scripts name five resources and
two variants where a room may hold NeoEE's seven and five (a port host starts a new room on the
loader's 5, Unlimited, which NeoEE's table keeps and 1.13 would drop), so the box was blank:
NeoEE's names are added to the shorter list (`RoomPanel::bind`, `NEOEE_CHOICES`). The base's
room picture (`GameStagingCtrl.cfg` `ImageComponent GameBackground`, no `Stretch:`) is drawn at
its own 1014 by 600, which covered a corner of a wide window; past 1024 the port stretches it,
as dreXmod's `Stretch:` has NeoEE's do (`draw::DESIGNED_WIDTH`).

## 10. Live: the app's LAN screen with NeoEE

Both machines on the same LAN (the lobby refuses a joiner from another network; Tailscale
addresses will not do). The Mac must accept UDP 8585, UDP and TCP 33336 (allow the incoming
connections when macOS asks for `empire-earth`, or turn the firewall off for the test).
`game/neoee-pc` holds NeoEE's lobby folders, so the app draws NeoEE's own scripts.

**A. NeoEE joins the app hosting on the Mac.**

1. On the Mac, from the repository: `cargo game --lan Tyler`. The window opens on the LAN
   screen; press Host Game. The Game tab shows the room as host ("Tyler's game") and the chat
   says the address it hosts from.
2. On the PC: NeoEE, Multiplayer, Other Multiplayer (LAN). "Tyler's game" is listed; join it.
3. Check, one at a time: NeoEE's name in row 2 and the user list on the Mac; a chat line each
   way; on the Mac, change the map size and type, a computer seat, citizens: NeoEE shows each;
   in NeoEE, change colour and team: the Mac shows them; rows 9 and 10 show "Open" on the Mac;
   NeoEE presses Ready, then Start Game on the Mac.
4. After Start NeoEE opens its connecting dialog and joins the app's game on UDP 33334; the
   Mac's chat says who joined and "loading the game", its window closes and the game's opens
   on the random map. Play it as section 11 says.
5. Leave NeoEE idle in the room for more than five minutes once: its keep-alive (every 120 s)
   keeps it in; a NeoEE killed abruptly leaves the room after 300 s.

**B. The app joins NeoEE hosting.**

1. On the PC, NeoEE hosts a LAN game ("Other Multiplayer", Host).
2. On the Mac: `cargo game --lan Tyler`; within a few seconds NeoEE's game shows in the list
   (Refresh List asks again). Select it, Join Game.
3. Check: the app is seated and shows NeoEE's options and seats; NeoEE's changes show on the
   Mac; the Mac's colour and team reach NeoEE; chat both ways; Ready on the Mac shows in
   NeoEE. Once, with the room open, fill nine or ten of NeoEE's seats (computers) and take a
   packet capture on the PC of TCP 33336 (`pktmon`, `notes/private/parity-runbook.md` 11): it shows
   what dreXmod sends for the extra rows.
4. NeoEE's Start: the app joins NeoEE's game on UDP 33334, its chat says "admitted", and
   when NeoEE starts loading the window closes and the game's opens. Play it as section 11
   says.

**What to send back:** a screenshot of the Mac's window in the room (as host and as joiner),
NeoEE's matching screens, anything the terminal printed, and the capture of step B.3.

`cargo lan won-serve` and `won-join` (`notes/neoee_join.md` 8) still play the same game
headless, for logs and orders from a file.

## 11. The game after Start, in the app (2026-11-28)

The app plays the game the room started over the original's protocol, hosting or joining, in
the process that ran the room, so the lobby's connections stay open for the connecting
dialog's 0x68 and 0x69 and the keep-alives (`notes/neoee_join.md` 4 step 4).

- **Connecting** (`app::won::game::Connecting`, `lan::game`). The host's Start opens the game
  port with a `Server` made from the room as `won-serve` makes it (the options over the base
  ones, the sixteen blocks with each person's name and its ready byte, a seed from the clock,
  rate 20 and 7 physics ticks a tick); every person's connection request is matched to its
  block by name, and when all are in it starts loading. A random map is first generated on a
  thread of its own (`won::game::try_map`), and loading waits for it: a script that asks for
  more than the generator's lists hold (`Error::TooLarge`, which the original's growing lists
  never give) puts everybody back in the room, as the dialog's Cancel does, and tells the host
  why **[port]**. A joiner of a game NeoEE hosts has no such warning: its own build fails and
  the program says so and ends. A joiner's screen, at the host's Start,
  sends its request to the host's lobby address at the game port, claiming NeoEE's version,
  reports 0x68 over the lobby once admitted, and waits for the 0x5d. Each side then knows the
  game: a random map is the app's setup settings (`won::game::settings_of`: the script by name
  without case among the user's scripts, the playing blocks in block order with their colours
  and teams, the 0x5d's seed for the map and the synchronized generator), a scenario is the
  file of the options' name under `Data\Scenarios` or `game/`, its people's world players the
  human blocks in order.
- **Building.** The LAN screen closes and the app builds the world as `--random-map` or
  `--scenario` would, in the same process (`main::play_lan`); the computer players run every
  playing slot that is not a person's. A scenario's generator starts from its multiplayer
  chunk's state, else the 0x5d's seed, and its load's physics ticks join the checksum
  (`won::game::Started::scenario_start`, `notes/parity.md` 7.9). A thread of its own
  answers the others while the world builds (`won::progress::Serving`), as the original's
  loading screen does, so a long build does not outlast NeoEE's 25 s.
- **Playing** (`app::won::playing::Playing`, held in the session by `won::peer::Peer`). The host
  says it loaded (as block 0's world player), then each frame its person's orders (encoded by
  `original_guest_orders`, within the client's rate limit) and chat lines go in as its own
  inputs, and every tick it sends is run on its own world, its checksum first and voted. A
  joiner sends its 0x5e, answers each tick's checksum, runs the tick's inputs and physics ticks,
  and sends its person's orders and lines as the original's client. Each tick runs through
  `lockstep::original_feed`, as the headless tools' and the capture replay's do, which hands the
  chat (0x7d, the line's bytes as `original_messages` writes a string) and the chat audiences (0xa1, 0xa2) to the app: lines show on
  the chat line when the person's channels hear them (`original_chat`). The person's chat
  audience goes out as an 0xa1 and an 0xa2 for each custom box changed.
- **Pause, leaving, migration.** A client's pause request toggles the host's pause, the host's
  F3, Pause Game and in-game screens pause it, and both sides show "GAME PAUSED" while it holds
  (`notes/interface.md` 9.3); a joiner leaving
  the game sends 0x24; removals show as the original's messages; a silent host is lost after
  25 s and the election follows: the joiner reconnects to the chosen peer, plays on alone, or
  hosts the others on UDP 33334 with a migrated server (`Server::migrated`), as `won-join` does.

Checked by `won::lan`'s test `the_apps_host_and_joiner_play_over_the_originals_protocol`: two
LAN screens in one process over loopback (the real lobby ports, a free game port), the room
started, both build the random map from the host's seed and play 400 physics ticks with
computer players, each person moving a unit and saying a line; every checksum the host voted
on agreed and both worlds end on the same tick and state.

**Live, step by step** (both machines on one LAN, the Mac's firewall open for UDP 8585, UDP
and TCP 33336 and UDP 33334, or off):

A. NeoEE joins the app.
1. On the Mac: `cargo game --lan Tyler`, Host Game. In the room pick a small map
   (Continental, size Tiny or Small) and leave the other seats open or computers.
2. On the PC: NeoEE, Other Multiplayer (LAN), join "Tyler's game", Ready.
3. On the Mac: Start Game. The Mac's chat shows "joined the game (network slot 1)" and
   "loading the game"; NeoEE's connecting dialog marks both rows and loads. The Mac's LAN
   window closes and the game opens on the same map.
4. Play a minute: give orders on both sides (each side's units should move the same on
   both), chat both ways (Enter), pause from NeoEE (both stop, then go on when asked again),
   and leave from NeoEE once (the Mac says it left; NeoEE's player resigns).
5. Watch the Mac's terminal: a line "tick N: out of sync" means the worlds parted; NeoEE then
   writes its out-of-sync dump (`notes/parity.md` 7.9). Send both.

B. The app joins NeoEE.
1. On the PC: NeoEE hosts a LAN game, a random map, small.
2. On the Mac: `cargo game --lan Tyler`, select NeoEE's game, Join Game, Ready.
3. NeoEE's Start: the Mac's chat shows "admitted", the LAN window closes when NeoEE loads,
   and the game opens. Play as in A.4; also quit NeoEE (the host) abruptly once: after 25 s
   the Mac runs the election and plays on alone (two players) or hosts the others.

What may part the worlds against NeoEE (not the protocol, which the loopback test agrees):
the random map's world as the app builds it against the original's (`notes/players.md` 9.14,
read from the code with no trace), and the computer players. The checksum of the first tick asked (40) is the first
to tell.

## 12. The network save **[sure for the messages and the order, gaps marked]**

The request carries the host's millisecond clock (`+0x18`, `TMGetTime`), and every peer's copy
keeps it as its header's last word (`+0x4ec`: `SaveGame` 00540aca, `WriteSaveGame` 0054086a), the
word by which the room later knows a joiner's copy for the host's. `+0x1d` is `SaveGame`'s quiet
flag, which leaves the save form alone. The port's host sent 0 for the clock until 2026-12-25, and
each port wrote its own.

Read from the save screen's Save (`EEUIESLESaveFile::ProcessEvent` 005d60cd), the message
(`EEMLoadOrSaveGame` 0x64: constructor 00547e87, `ImportMessage` 004b8698, `Execute` 004b876d),
the physics' queue (`FUN_00546f57`, `EEPhysics::AnswerPendingQueries` 005478bb) and the save
(`SaveGameFromMessage_004b890f`, `SaveGame` 00540aca). `lockstep::original_save` reads and
writes the two messages.

1. **Who asks.** The session's `+0x13c` (`DAT_009197a0`) is the scenario editor, not the
   network: the save screens take `data\Scenarios\` and the scenario extension when it is set
   (0059a8c4, 0059f49e). In the editor or before the game is under way (`DAT_00918e94` byte 3
   clear) Save writes at once (`EEASaveGame::Execute` 00405000). Otherwise, alone or over the
   network, it acts only on the communications server (`DAT_0091984c` slot 4, as the pause):
   it asks 0x2743 when the name's file exists, then builds a 0x64 with the name and the layer's
   `+0x10` as its wait id (`+0x14`) and sends it with `NESynchronousServer::SendToAllAndWait`
   (15,000 ms, `SendToAllAndWaitThenFlag_005d60ae`). A client's Save does nothing.
2. **Every peer's part.** The request travels on its own, before a communications tick, to every
   peer, the host included (5). `Execute` queues a save on the physics (`+0x70`) and logs string 0x77c5 with the
   name; a load request is loaded only by the server (unless its `+0x2e`), which logs 0x77c7,
   reads `data\Saved Games\` and the name (`EELoadSavedGameFile`) and logs its own answer, and
   is queued as a save anywhere else.
3. **Between ticks.** When no tick is granted (`+0xb8` clear), the physics saves every queued
   request (`data\Saved Games\` and the name), then answers once with 0x9a carrying the last
   request's wait id: a client to the host (0xfe), the host to its own log
   (`NESynchronousServer::LogResponse`, lle:1005448d, which marks the sender answered for the
   waited message). A request with `+0x1e` set (an automatic save) is then followed by the trim:
   no second copy is written (an earlier reading said so; the strings are the pattern
   `AutoSave` `*` `.ees`, `DAT_008a4df0` being `*`), and `TrimAutoSaves` (0054062b) lists
   `AutoSave*.ees` in `data\Saved Games\`, inserts each before the first kept file written
   after it (`FSFileSpec::operator<`, lle, compares the last write times) and deletes the first,
   the oldest, whenever more than `Number Of AutoSaves` (`DAT_00919438`) are kept.
4. **The name.** The save screen's name with the extension the screen appends (`DAT_00919728`,
   `.ees`) **[likely: the decompiled concatenations are out of order]**; `+0x1d` and `+0x18` are
   the name's conversion arguments **[gap]**.
5. **The wait** **[sure, settled 2026-11-28]**. `SendToAllAndWait(message, period, count)`
   (lle:10054e7c) only queues the message. The next `SendCommunicationsTick` (lle:10054ab8),
   before it builds the tick, takes it: it writes the tick's number into the message (the
   message's slot 5, `SetSendToAllAndWaitMessageID`, which for the 0x64 is 004c0a11, `mov
   [ecx+0x10], arg`: the request's `+0x10`), sends it on its own (`FUN_10050013` through
   `FUN_1004feae` with the reliable flag, which also keeps the message manager's `+0x1a8`, the
   period `+0x1ac` and the count `+0x1b0`), and sets `+0x206`. While that is set every
   communications tick grants no physics tick and takes none of the queued inputs (the
   drain loop is skipped), so the request never rides inside a tick, and the orders queued
   meanwhile wait for the end of the wait. `FUN_1004feae` sends to every slot but 0xfe over
   the wire and hands the message to the host's own client at once (`FUN_1004f4f4`): **the
   host's own copy** is executed and saved exactly as a client's, between the same two ticks,
   and its answer goes to its own log. An answer matches the waited message by the message's
   slot 9 (004b8754): type 0x9a and the answer's word equal to the request's `+0x14`. The save's numbers are 15,000 and 12
   (the pause's 3,000 and 40), so the host waits for every client's 0x9a, 15 s at a time, twelve
   times, then boots the silent ones as the pause's wait does **[likely: the count read as the
   pause's]**.
6. **The automatic save.** At the end of each physics tick the server (only) adds the tick's
   milliseconds (`+0x54`) to `+0xcc` while `AutoSave In Milliseconds` (`DAT_0091943c`) is not 0;
   past it, unless a replay plays (`DAT_00918ea0`) or the scenario manager's `+0x237` is set,
   the counter is cleared and `FUN_00547676` posts 0x50a (when `+0x34` is set), which
   `EEPhysics::HandleMessage` answers with `AutoSaveGame_00545b79`: with `Number Of AutoSaves`
   not 0, the name `AutoSave yyyy.mm.dd - HHh.MMm.SSs.ees` by the local clock, kept as the
   options' `Last Auto Save` and saved to the registry, sent to everyone with `+0x1e` set and
   waited for as above.

**The port.** A joiner (`crate::won::playing`) hears the request on its own
(`Guest::receive`'s `save_request`), as it hears a pause, or, should one come, among a tick's
inputs (the feed hands it to the caller, `lockstep::original_feed`), writes its copy between the
ticks (`main::save_shared`: the original's format over the game's file, or the port's own for
a random map, in `game/data/Saved Games/`, the request's `.ees` taken off and put back), logs the
line, trims the automatic saves after an automatic one (`crate::autosave::trim`), and answers 0x9a
with the wait id from its slot (`Guest::saved`). The port's host asks with the name and `.ees`
(`Playing::request_save`, numbering its wait ids): the request goes on its own before the next
tick, stamped with that tick's number (`lockstep::original_save::stamped`), and is handed to the
host's own game (`Heard::save_request`), which saves its copy then; that tick and every one after
grants no physics tick and carries no queued input until every client's 0x9a carries the id
(`Server::save`, `Server::save_answered`), also while the game stands paused, as the save
screen's own pause leaves it (`SendCommunicationsTick` takes the queue's next message in states 3
and 4 alike; the port refused it until 2026-12-22, so the screen's Save did nothing once the
pause had taken effect), an unpause asked meanwhile following it; the request resent to the silent every 15 s, twelve
times, then the silent are booted. The automatic
save (`crate::autosave`, `main::autosave_frame`) runs on the server: alone it saves and trims at
once, as host it sends the request with `+0x1e` set; the tick's length is `1000 / rate` real
milliseconds **[likely]**. A save changes the game
that goes on (`game::saving`), so every peer makes that change with the request, at the same tick
(nothing is granted until all answered), whether or not its own file could be written; a request
heard again, by its tick (`+0x10`) and wait id, is answered and changes nothing
(`won::playing::new_save`), and no peer saves alone: a joiner's Save, F4 and its own automatic
save do nothing. Checked by `won::lan::party_tests::saves`. A load request (`+0x1c` set) is never built in base 1.13: the
three builders, the save screen's Save (005d60cd), the quick save (`EEUIEMGInGameLoadAndSave`
00649d51) and the automatic save (00545b79), all pass 0 as the constructor's load byte
(00547e87's fourth argument, stored at `+0x1c`) **[sure]**, so `Execute`'s load branch is dead
code, and a network game is loaded only from the room (13).

**What a save on one machine alone does [sure, in the emulator].** A save changes the game that
goes on (`game::saving`: the planner's timer 0043ded9, the building counts' wait 0046dc72, a
gather goal's mode 00611268). Of six random maps with people and computer players, each played
by NeoEE's code twice, with saves from tick 1,000 on and with none, all six part from
themselves, at ticks 1,201 to 1,219. The port without saves agrees with NeoEE without for all
12,000 ticks of each. Two games of people only (97006, 98012), played the same two ways, agree
with themselves for all 12,000 ticks: the gather goal's mode changed no checksum there, which
two games do not prove for every game. So the base game's order for everyone is what keeps a saved game in step.

**NeoEE's own saves [by its log and the recordings; its code is packed and not read].** Its
`dreXmod.config` has `<Autosave WhenAPlayerCrashed="1" WhenTheHostCrashed="1"/>`. As host it
writes an `AutoSave` about 0.7 s before it drops a silent player, and as a client about 6 s after
its host has left. None of over a hundred recordings of its games holds a 0x64 of its making, so
these look like saves on one machine alone. In every recording nobody else played on, so whether
such a save parts a game that goes on with others and computer players is **[gap]**. In a
recording `cargo capture read` prints a 0x64 as "asked to save the game before tick #N", and its
0x9a as a game input of 9 bytes from the client. `cargo capture replay` makes the save there too:
until 2026-12-25 it did not, and two live games saved with computer players (at ticks 4,242 and
32,872) parted from their recordings soon after the save, though both machines had agreed to the
end. `cargo parity replay` asks NeoEE for each recorded save, always into `Replayed.ees`
**[not yet run with NeoEE]**. The port makes no save on a drop.

## 13. A saved game in the room, and how it restarts **[sure unless marked]**

Read from the host's file dialog (`LoadSelectedFile` 00677c4b), `EELobbyLoadSavedGame`
(0067e901), `EELobbySetupSavedGame` (0067eb62), `EELobbySetSlot` (0067edc6),
`EELobbySetGameOptions` (0067eea4) and the game's `CreateGame` (0052599b). Ported as
`lockstep::original_room::saved` (the room), `lockstep::original_lobby::saved_players` (who
plays whom), and in the app `won::lan::modals` (`choose_saved_game`) and `won::game` (`Build::SavedGame`).

1. **The check.** The dialog lists `*.ees` in `data\Saved Games`. Load reads the file's header
   (`EEPSaveGameHeader::LoadFromFile` with the build's version, 0 and 0xe7); a file that does not
   open or whose header does not read shows `EELobbyInterface`'s `LoadGameError` over
   `ErrorReadingFile`. The people of the game are the header's first eight blocks of kind 1 (a
   player) or 2 (an observer), by name. Every slot of the room in state 3 (a seated person)
   must hold one of those names, else `PlayerNotInGame` names the first that does not and the
   game type goes back (0067b2b2). Nothing else is compared: a computer or open slot of the
   room is overwritten.
2. **The room** (0067eb62). The game type becomes 1 (saved game), the file is set and served
   (`SetGameFile` with its serve flag: the name, the size, the header's last word `+0x4ec`), and
   the options come from the header (`EELobbySetGameOptions`, each through `SetOption`
   0067a244, which drops a value past its limit): map size `+0x3dc`, resources `+0x3ec`, epochs
   `+0x3e0`/`+0x3e4`, variant `+0x3e8` less one, difficulty `+0x3f8`, speed `+0x3d4` (only 0 to
   3), the unit limit `+0x3f0` (a NeoEE game's 2700 is past base's 1200 and is dropped there; NeoEE and the port keep it), the
   wonders `+0x3f4`, and the flags reveal `+0x403`, custom civilizations `+0x406`, locks
   `+0x401`/`+0x402` and victory `+0x400`. Option 2 is the generator the options' map name
   `+0x3a8` finds, and the header holds no such string (`EEGameOptions::Save` 00525538 writes
   `+0x380`, `+0x394` and `+0x3bc` only), so it is the first **[likely]**. Then a map from each
   person's name to their block (the last of a name wins), and two sets, of the room's slots and
   of the game's blocks, each 0 to 7. Each seated person's slot takes the block of its name and
   both leave their sets; the remaining slots then take the remaining blocks, both in rising
   order. The host then sends the whole state (0x67), on which every room gives its colour
   holders distinct colours.
3. **A slot from a block** (0067edc6). Kind 0: a computer. Kind 1 or 2: a seated person stays,
   an observer if the block is one; a slot nobody sits in becomes absent (4) under the block's
   name, an observer as the block says, or closed when the name is empty. Kind 3: open; kind 4:
   closed, both without the rest. Then a player's block (kind 1) gives its colour `+0x24`, and
   any but an observer's its team `+0x28` and citizens `+0x2c` (so a computer keeps the slot's
   colour). In the user's saved games the blocks hold the people (kind 1), the computers (kind 0)
   and, past them, closed blocks.
4. **Joining.** A joiner of a file game is admitted only into the absent slot of its name
   (0067984f, `JOIN_NOT_IN_SAVED_GAME` otherwise), and a person who leaves leaves their slot
   absent under their name (00679bf7). The file reaches a joiner that lacks it as a scenario does
   (`notes/network_transport.md` 3d).
5. **The game.** The hand-over gives the 0xa9 game type 2 and the file's name, and blocks whose
   saved kind is their kind (0067d57f); an absent slot is an open block. Every peer then loads
   `data\Saved Games\` and the name (`CreateGame` 0052599b, game type 2) and leaves its players and
   blocks as the file has them: the walk of the lobby's blocks over the file's (00525fbd) is the
   branch of a scenario only (game type 1). Who plays whom goes **by name**: `SetUpGame`
   (0052e7c8), with more than one player, takes for the machine's own player the
   first of the file's with its person's name, letter for letter (`UWideString`'s `==`, lle
   100807d9), in place of the local player the file names, and then starts the camera at the
   map's middle when the two differ; and the host's `SendPlayerSlotInfos` (004c483a) announces in
   the 0x6a's, for each player, the connection of the block with that name (`_mbsicmp`, any
   case), whatever player the client answered with. Seen live on 2026-12-23: a NeoEE host in
   block 0 answered as player 2 and announced player 1 for its guest in block 1, whom the port,
   walking, had on player 2: two people for one player. A person absent at the start leaves their
   player to stand (a human player with no AI).
   The generator is the file's (the multiplayer chunk's state, restored over the 0x5d's seed),
   and the clock goes on from the file's.

**The port.** The host's dialog loads a saved game into the room by the rules above
(`Room::check_saved_game`, `Room::load_saved_game`); the room's file is served and fetched as a
scenario's; after Start both peers look for the file in their downloads folder (the install's
`Data/Saved Games`) and play it with `--saved-game` (`won::game::Build::SavedGame`), each
person's world player and the people by name (`original_lobby::saved_players`). Scenarios
use the walk (`file_players`). Tested between the app's host and joiner over
loopback on one of the user's saved games (`won::lan` tests).

A scenario's walk also writes the people into the game (00525fbd to 0052609a): the walked player
takes the person's name (`+0x24`), and the world's option block of
the *lobby* block's number, not the walked one's, takes the lobby block's kind and name, the rest
of it staying the file's. A saved game's header is written from those blocks, so they are what
lets a room seat the people of a scenario's saved game. The port does the same
(`saved_players::Sitting`, `save_options::optioned`); before, a save of a LAN scenario game named
nobody, and nobody could meet over it.

Checked by `won::lan::party_tests::resume`, the port against itself: a random map (three people
and two computers), a scenario (two people) and a game NeoEE saved, each saved by the app in the
original's format and met over twice, from the last joiner's file; and the user's NeoEE saves of
two, three and four people. **[gap]**: none of it between the port and a running NeoEE.



### 13.1 The port's own save of a random map in the room **[port]**

A LAN game on a random map is saved in the port's own format (`.eesv`, 12), which no original
reads. `crate::lan_saves` puts in front of it what the room and the map need: the setup's
settings, the map script's name and the name of the person in each slot (`EELT`, a length, then
lines). The room's dialog lists these files beside the `.ees` ones, from `game/data/Saved Games`
and the install's folder, and a save from before that front, or of another `game::save::VERSION`,
is refused in words.

- **In the room** it travels as a saved game: the same game type, options, absent slots and file
  transfer, its check word an FNV-1a of the whole file. The host says in the room that only the
  port opens it. An original could take a seat, but has nothing to load.
- **Seats** (`lan_saves::Table::seats`). Each person plays the slot that had their name, the first
  free one when several had it; whoever is left takes the slots nobody claimed, in order. So,
  unlike the original's walk by order (5), changed seats and computers between people change
  nothing. A newcomer may take an absent slot of such a save
  (`original_room::plays_own_save`), which the original refuses. More people than slots is
  refused at the dialog.
- **Who is missing** is named to the host at the dialog and said in the room at Start. Their player
  stands with nobody playing it and no AI, as in the original (5).
- **Who had left.** The original's saved game keeps a leaver out. Here a person who comes back to
  a player that had left is in again (`World::come_back`), unless it was beaten or the game was
  decided.
- **The start.** Every peer builds the map from the settings, loads the state over it
  (`main::resume_table`), and the host's 0x2d then draws once on the file's generator, as at the
  start of every game (`FUN_004b0cbe`, `notes/parity.md` 7.10). So a resumed game is never draw
  for draw the game that was not interrupted; it is the one that goes on from its own save and
  makes that draw, which the tests require tick for tick.
- **In play**, Load and the quick load refuse such a save and say to host it from the LAN screen.

Checked by `won::lan::party_tests::resume` over the app's own host and join code (four people and
two computers; changed seats, hosts, a newcomer, a missing person, a leaver; 20,000 ticks), and
between a Mac that hosted and a PC that fetched the file (2026-12-20: 20,000 ticks, every checksum
equal). The two machines' own copies of one save differ in one byte, the civilization timer's
flags, which only the host's timer sets (`game::civilization_timer`), as in the original. **[gap]**:
a PC hosting a Mac is not tried, since the PC's firewall has no rule for the test program.

## 14. Kicks and removals before the game, and what the removed are told **[sure unless marked]**

`lockstep::original_kick` (tests `original_kick_tests`).

- **The kick.** On the multiplayer setup screen the host changes a person's slot type
  (`EEUIELEChangePlayerType::ProcessEvent` 005ca51d). In a network host game a person's slot
  (type 1 or 2) changed asks "Boot this Player" (0x2716, `ShowErrorFormQuestion_0065c6e5`), and
  its Yes (`LobbyOnPlayerTypeYes` 005ca733) resets the block under the type chosen: no name,
  `+0x1c` 0, team 0, not ready, citizens `dbworld` row 48's integer (5 in the shipped data); the
  colour stays. With WON it lowers the game info's count (and the closed count for type 4).
  `EEServer::RefuseClient` (004c3407) then sends the block's client a 0x23 with result 5 and
  slot 0xff as a datagram, unregisters the slot, drops it from the slot list and sends everyone
  the block (0x5b, `FUN_004c4be4`, which builds the message from a fresh block and copies every
  field but the saved type and the local flag, so the message says saved type 3).
- **`EEServer::RemovePlayer` (004c2ff7)** has two branches by the server's state (`+0x174`).
  In a game (state 3 or later, or 0 when its slot `+0x2c` says so) it is
  `RemovePlayerFromGameInProgress`, the 0x2b of section 4, and the WON count drops. Before (0
  in the lobby, 1 and 2 loading) it finds the block whose network slot is the removed one; in
  the lobby the block is reset to open (kind 3, its file transfer aborted, local and ready
  clear), and in a random-map game (`DAT_00918bf4` 0) also saved type 3, no name, `+0x1c` 0,
  team 0, `+0x36` 0, citizens row 48 and the colour of its index in `DAT_008a55f0` (`0 1 4 9 2
  15 5 6 8 9 10 11 12 13 14 15`, read from the user's binary), then sent to everyone (0x5b
  from 0xfe) with the screen's row refreshed (0x436). The removed client is sent a 0x23 with 6
  when it left itself, else 5 when booted, else nothing, as a datagram: `RemovePlayer(slot, a,
  b)` passes a game's removal on as `RemovePlayerFromGameInProgress(slot, a, 0, b)`, whose 0x2b
  carries `a` as booted and `b` as exiting, and a lagger is removed with `(slot, 1, 0)`, a 0x24
  with `(slot, 0, its byte)` **[sure, 2026-12-14; the port had the two the other way]**. While loading, the host is
  handed the client's 0x5e (state 1) or 0x98 (2) and counts it (`+0x337`), already ported in
  `original_server_game::remove`. The host's own removal (slot 0xfe) sends every client a 0x23
  with 7 and unregisters it, then hands itself a 0x23 with 6 or 5
  (`EEServer::FilterPlayerInput` 004c3b92 rebuilds the host as a client on it).
- **The client** (`EEClient::HandleMessage` 004b0580) reads a 0x23 by its block byte `+0xe1`.
  Before admission (0xff): in a WON game any result but 1 fails the connecting dialog
  (`PostUserEvent_0067c6a0(0)`); otherwise 2 shows 0x2711 ("Player name already exist in
  game."), 8 0x76ed (the files differ), 3 0x2712 ("No open slots left in game!"), 4 the format
  0x2718 with the host's version and its own, each through `ShowLobbyRefusalMessage_0065c6a9`,
  and then disconnects. Any other result does nothing, not even disconnect: **the host's 0x2751
  for a started game is read by no branch**, so an original joiner of a game in progress waits
  for its connecting dialog's own end **[sure for the code; what the dialog then shows is
  not read]**. Seated: 5 queues the message box 0x2717 ("The server has removed you from the
  game."), 7 0x271b ("The host of this game has gone away!"), 9 the lobby refusal 0x2751 ("The
  Game Is In Progress", formatted as 0x2718 is), 6 nothing; each then disconnects. No host code
  sends 9.
- **The port's own protocol** follows the same rules where it has them: a hello the room or the
  game turns away is answered with `wire::KIND_REFUSED` and the original's result (0x2751 for a
  newcomer to a game under way, `HostSession::refusal`; 3 for no room, `HostLobby::refusal`)
  before the connection closes, and the port's guest says it in the original's words
  (`room::refusal_message`; the port shows 0x2751's words for a game in progress, where the
  original's client shows nothing **[port]**). The room's kick (`HostLobby::kick`,
  `room::HostRoom::kick`) sends the kicked guest `Removal::Kicked`, shown as 0x2717's words,
  and tells the others. The setup screen's control for it (the slot type combo and its
  question) is `crate::lobby`'s, not yet wired.
- **Not done:** the WON game info's counts on a removal (the caller's, through
  `Heard::removed`), and the in-game host's own 0x23 to itself (the port's host does not
  rebuild as a client).
- **Two faults put right (2026-12-20), both the port's:** a scenario of sixteen players could not
  be hosted (`set_world_players` allowed sixteen with nature), and in a saved game loaded over the
  network the app counted the time before the save twice in its checksum: the clock term is the
  physics object's tick, which the port's world already holds from the save, so only the
  difference of the two is added (`original_feed::ticks_loaded`). A saved game's peers would have
  disagreed with the original from the first checksum **[from the code; not yet seen live]**.

## 15. Telling two builds of the port apart **[port]**

Every build of the port claims NeoEE's version and content in the room (`v2.00.3750`,
`0x140f4ea6`; `won::lan`), because NeoEE asks for them, so the room cannot tell an old copy of
the port from a new one, and two different builds fall out of step later, in the game. Two
numbers tell them apart (`fingerprint`, `fingerprint_shown`, `crates/app/build.rs`):

- **Build**: FNV-1a over the manifests and Rust source of the crates a network game depends on,
  line endings aside, so one commit has one number on a Mac and on Windows. It changes with any
  line of those crates, also one that changes no game.
- **Data**: the same over the user's files that decide a game: the databases a world is made
  from, the civilizations, unit AI scripts, models and random map scripts
  (`world_builder::rule_files`), read on a thread of its own. The same reading finds files that are no
  copy we know (`known_files`), which the room's chat tells that person (`notes/network_transport.md` 6).

The program prints both as it starts, and the LAN screen shows them at its foot, on the list and
in the room. **Nothing is sent**: people compare them by eye.

### The next step, after 2026-12-23: not built, not tried

The machines can compare the numbers themselves, with one datagram of the port's own:

- A joining port, once seated, sends the host's lobby port (UDP 8585) a datagram whose first
  byte is `0xEE`, then a format byte, the build's and the data's 32 bits; a few times over some
  seconds, since nothing answers for a lost one. A hosting port answers the sender alone with its
  own, and never sends one unasked.
- Each side that finds a difference says so in its own chat box, naming the other person. It
  warns and refuses nothing: an intended difference (a build that changed only the screens) must
  still be playable.
- With an original as host, two guests that are both the port are not compared.
- An original should drop the datagram: its handler for that port, 007d0380, switches on the
  first byte's types 1 to 4 and has no default **[sure for base 1.13; NeoEE's is not read]**. It
  must be tried against a live NeoEE, both hosting and browsing, before any release sends it.

# Joining a game NeoEE hosts

Scope: what the port must do to join a WON LAN game that NeoEE (or base 1.13) hosts and play it
as a lockstep client, the reverse of `cargo parity host --won` (`notes/parity.md` 7.8). Read
from the code (`notes/network_transport.md` 3b and 6, `notes/network_messages.md` 6) and checked
against the traffic NeoEE sent to the port's host in `game/parity/neoee-1.log` to `neoee-11.log`
(2026-11-27). Ported as `lockstep::original_won_join` (the lobby), `lockstep::original_guest`
(the game) and `cargo lan won-join` (`tools/xtask/src/won_join_command.rs`).

Tags: **[sure]** read in the code and seen on the wire; **[likely]** one clear reading;
**[gap]** not settled. NeoEE has hosted the port since 2026-12-22 (section 9); the other host-side
claims are from the base code and the port's host, which NeoEE's client accepted.

## 1. Versions **[sure]**

The version string is `v2.00` then `.%04d` of the content checksum's low 13 bits
(`original_join::version`, 00537fe5). Both values travel twice: in the room join (game data
type 1: the string as UTF-16, the checksum as the version number) and in the game's connection
request 0x22 (the string narrow, the checksum as a `u32`).

| Copy | Content checksum | Version string | Seen in |
| --- | --- | --- | --- |
| NeoEE 2.00.3466 | `0x140f4ea6` | `v2.00.3750` | every `neoee-*.log` |
| base 1.13 (retail) | `0x140c98c9` | `v2.00.6345` | `live-13.log` |

So `notes/network_transport.md` 6's "base string **[gap]**" is closed: it is `v2.00` in both. A NeoEE
host refuses base 1.13's values (room status `0x2711`, then join result 4), so the port claims
NeoEE's (`original_won_join::NEOEE_*`) unless told `--base`.

## 2. What NeoEE's joiner sends, in order **[sure]**

From `neoee-1.log` (the same bytes in every run, "Unknown1500" joining):

1. Lobby type 1, join request: the name, an empty password.
2. Game data `e6 14 00` and 20 bytes of JSON, `{"f":3,"v":50593792}`: dreXmod 3.4's message
   (`v` = `0x03040000`), sent before the room join. Not the base game's: `StagingLogic`
   (007dacd0) passes types from 0x64 up to Empire Earth's room (`EELobbyGame` slot 24,
   00679cb2), whose table ends at 0x6a. What a NeoEE host does without it is a **[gap]**; the
   port sends the same bytes (`DREXMOD_HELLO`), and its own host now ignores mod types instead
   of refusing them.
3. Game data type 1, room join: ping `0xfffe` (never pinged), the version string, the number.
   The client sends it right after the lobby admits it and blocks until the room's reply
   (007dba30: 00792690 then 007daee0).
4. After Start and its game join: room message 0x68 (slot, connected) when the 0x23 result 1
   arrives (`PostUserEvent_0067c6a0(1)` → 00679e10).

## 3. The game, client side **[sure]**

Every answer `original_guest` makes was compared byte for byte with NeoEE's in `neoee-5.log`
(the test `it_answers_as_neoee_answered_the_ports_host`):

- 0x22 header `for 0xff, from 0xff`; the behind-firewall byte varied between runs (0 and 1).
- 0x27: `for 0xff, from` the client's slot; the client's counter, the tick's number, a `u16` 0
  (the "average PT time" is 0 throughout) and no inputs. **The counter**: a pre-game tick counts
  at once, so its 0x27 carries the count including it (`#1` → 2 after a 0x23 at tick 1); a game
  tick is acknowledged before physics runs it, so its 0x27 carries the count before it (`#20` →
  20, `#21` → 21 in `neoee-10.log`), the same word its 0x32 carries.
- On a tick holding 0x6a and 0x97 the client's 0x98 (`for 0xfe`: slot, block) goes before that
  tick's 0x27.
- 0x5e (`for 0xff`: slot, world player, 0) and 0x32 (`for 0xff`: counter, checksum) go as their
  own datagrams.
- NeoEE also sent 0x71 (`LoadUnitData`, `u32` 0x92, `u8` 1) as it entered the game screen,
  before its 0x98 (`neoee-10.log` to `neoee-19.log`, every run); base 1.13's client sent none
  (`live-13.log`), so it is NeoEE's or dreXmod's. Its `Execute` (004b8e06, vtable 00828b60
  slot 10, read from the binary: the export has no body for it) finds the sender's player
  (`FindPlayerByNumber` 0052e6ef) and, when `player+0xa2c` differs, posts the interface's 0x409
  for each player, sets `+0xa2c` (`FUN_0055bbe0`) and posts 0x404: the unit-hack tool's chosen
  unit (`EEUIFMGUnitHack::LoadUnitData` 0064c74d builds it; `HackANewUnit` reads `+0xa2c` for
  object 0x300). Nothing the checksum reads **[likely]**. The port sends the same bytes when it
  claims NeoEE (`original_guest::Config::neoee`).
- A NeoEE client never opens the transfer connection (TCP 33335): `NPIMConnectForXfer` fails in
  its `TCP Protocol.dll` (`notes/neoee.md` 3). The port does not open it either; in WON mode the
  host sends no file anyway (004c26ff), so the scenario must already be on the joiner.

## 4. The host's side, as the port expects it **[likely]**

From the base host's code (no NeoEE host captured): the lobby admits (type 2 with the client
list), the room replies (type 2 with every record and the room state), players and ready
changes follow (3, 5) and the room's 0x64..0x67; Start (7). Then on UDP: 0x23 result 1, pre-game
ticks with 0xa9, the 16 0x5b blocks, the new block again and 0x23 result 0, then (once every
connecting-dialog row is marked) 0x5d, then after every 0x5e the 0x6a's and 0x97, then 0x2d,
then game ticks with the checksum flag from tick 40 on. While pinging, 0x29 every 3 s, which
the client echoes as 0x2a.

Open on the host side:

- **Its game port.** 33334, except in one case (`notes/neoee.md` 3): a NeoEE host whose
  internet hole punching succeeds plays on a port the system gave it, which only NeoEE's server
  knows, so nothing but NeoEE finds it on the LAN. `Active: false` in the host's `NeoEE.cfg`
  rules that out. The port sends its request to 33334 (`--game-port` to change), twelve times
  over 65 s, which outlasts the seconds `punch_hole` takes before it binds, and then follows
  whatever port the host's address answers from.
- **What the host sends a client in the game** besides the base messages (dreXmod pause,
  timeout and cheat-detector traffic) **[gap]**: a game message whose type the port does not
  know ends the reading of that tick's inputs (`original_game::next` cannot size it), and an
  order the port lacks gives no command. That is what the original does with a type its own
  factory lacks **[sure]**: `NEMPlayerInput::ImportMessage` (lle:1004e01c) makes each input with
  `ConvertMemoryToMessage` (1004cfee) at the current offset and, when none is made, does not move
  on, so the rest of the count fails at the same byte; the tick is kept, run and acknowledged. A
  datagram the factory makes nothing of is dropped (`NESynchronousClient::Receive` lle:10052d3f).
  Since 2026-12-21 the port does both before the game too (`Guest::run_inputs`, the app's
  connecting phase): before, a pre-game tick holding such a message went unanswered and one
  unreadable datagram ended the join.
- **The connection check (0x29) rides in a tick [sure].** `SendCommunicationsTick` (lle:10054ab8)
  queues it like any input, so a host that takes more than 3 s before it loads packs one among
  the options and blocks; the original's client answers it from there (004b0cbe) with a 0x2a. It
  stops at the load (`StartLoadingGame` 0067e1d6 clears `+0x202`). Until 2026-12-23 the port could
  not size it and lost what followed it in the tick: a join failed at the load, without the
  options, or waited for good when the load itself was behind it. A join that ends after Start now
  says why in a message box and in `game/log.txt` (`app::won::game::Waiting`: ten seconds after
  the lobby closed on a silent host, or after the others began to load without it) **[port]**.
- **Random maps.** Ported (section 6), the start in the original's order (`game::agreed`,
  `notes/players.md` 9.14); neoee-29, a random map NeoEE played with two people and two computer
  players, replays in the port in sync to its end (`notes/parity.md` 9.5).
- **Slot 0.** An original host gives its first client network slot 0
  (`lockstep::original_server::CLIENT_SLOTS` says why), where the port's gives 1, so no game
  between port machines ever seats a joiner there. `lan::numbering` renumbers a joiner's
  datagrams on their way, one lower from the host and one higher to it, and the parties
  `a_joiner_in_slot_0_plays_like_any_other` and
  `people_numbered_from_0_leave_and_take_the_game_over` play so from the join to the end.
- **Longer messages.** The original's readers take their fields and never ask whether bytes are
  left: the lobby's (007cc110, `EELobbyGame::HandleGameState` 0067a36e) work on a buffer that fails
  only when read past its end, and `NEMessage::ConvertMemoryToMessage` (lle:1004cfee) is not given
  the length **[sure]**. So a host whose release or mod writes more than the retail game's fields
  is still joined; since 2026-12-21 by the port too, which refused such a message whole.
- **The world player.** The 0x5e names the world player the client's block became; the port
  counts human blocks before its own, from 1 (`CreateGame` 00525fe1) **[likely]**.

## 5. The port's own orders **[sure for the wire; likely for the window]**

NeoEE's client sends each order the moment it is given, as its own datagram between its tick
answers, from its slot, for everyone: 0x4e and 0x4d in `neoee-6.log`, 0x4b and 0xa6 in
`neoee-15.log`. None rode a 0x27 (every 0x27 in the captures is 15 bytes, no inputs), though
the engine could (`ProcessUserInputMessage` lle:10052903's third argument queues them for the
0x27 instead). The host puts them in a later communications tick for everyone; the sender runs
its own order only then, like everyone else. The `+0x0c` byte (byte 4) is the selection stamp
(`notes/network_messages.md` 1.1, corrected 2026-12-14): in `neoee-6.log` the 0x4e messages carry 1
to 6 in turn and each 0x4d the stamp of the selection before it. Since 2026-12-14 the port
stamps its own the same way as they leave (`Orders::flush`), and sends a move's or an order's
packed selection only when the members changed since the last one it queued (and no other
selection message went in between), as NeoEE sent one 0x4e and then four 0x4d alone. A right
click's listed orders (attack, gather, repair, drop off, smart farmers, heal, the selection's
load, and the return to base as `game::group_move::RETURN_TO_BASE` members) go as one packed
selection and one order (`app::orders::on_list`), as the original's
client sends them; before, each unit went as its own 0x48 and order. Since the later pass the same day: each selection change goes when the frame's messages go,
as the original's interface sends it (`Orders::tell_selection`: 0x4b for nothing left, 0x76 for
one added, 0x49 for one taken out, 0x48 for one alone, 0x4e for the rest; a look at another
player's unit at once as 0x48), and the smart farmers' message carries Shift's byte. Byte 0:
the message's own byte is 0 (`FUN_00404b58` sets `+0x0b` to 0, `NEMessage::ExportHeader`
1004d025 copies it), and the transport writes the datagram's RC4 key byte over it
(`notes/network_transport.md` 1), which is the varying value the logs show; the port's transport does
the same, so it matches. The person's gesture goes with the change (`Action::Gesture`, made by `app::select::Selection`
at the click, the box, the digit or the group button, and ignored by the world), so the change
goes as the original's own message: a click's 0x48, 0x49 (Control) or 0x76 (Shift, into an empty
selection too), 0x4b on nothing; a box's or double click's 0x4e, 0x4f (Shift) or 0x50 (Control)
with the units it carries, the empty box as the empty 0x4e; a saved group's 0x82, 0x83, 0x84
(the camera flag on a digit's second press) and 0x93 (a right click on a set button). The
rules above stand in only for the changes with no gesture (the hot keys' cycles, the idle
buttons). No recording holds an original player's attack, gather or rally, so those were compared
with the code (00403cf1's builds, the encoder's field order), not with bytes.

`ProcessUserInputMessage` limits the client: in a window of 1000 ms from a first message
(`TMGetTime() - +0xc4 < 0x3e9`), ten more pass (`9 < +0xc8` refuses) and the rest are dropped;
a message after the window opens a new one. Ported as `lockstep::original_guest_orders`: the
port keeps a refused order queued for the next window instead of dropping it, and counts only
orders (the original also counts 0x5e, 0x98 and 0x32). `cargo lan won-join --orders FILE`
plays a plan of `TICK ACTION ...` lines (`order_plan::plan`; `group X Y FORMATION UNIT...`
is a move on a selection; `own/CLASS/N`, `near/CLASS/N`, `x+6` and `y-4` name units and tiles by
where they stand when the order is due, for a map the host has yet to generate).

**Moves (2026-11-27, `port/subtile4`).** A move on the selection goes as the original's client
sends one (neoee-6: 0x4e, then 0x4d): the port's `Action::GroupMove` members wait in
`original_guest_orders::Orders` for the last, which queues the selection's packed ids (0x4e,
the first 63; 0x4f for more), a change of formation (0x78) when the formation differs from the
last move's (a fresh selection's is the short line), and the move (0x4d). The host then runs
one group move with one acknowledgement draw per kind, which every peer decodes the same
(`original_orders::Selections`), the sender included. The move's byte 17 (no-engage, `+0x1c`)
is 1, as a right click sets it with bit 1 of its key state clear (`IssueRightClickOrder`
00403cf1); before, the port wrote 0, which the original runs as an attack move
(`notes/actions.md` 5.2) while the port's goals never engage on a player's walk. Byte 18
(facing required) is 0 in the port's own moves; a NeoEE player's move with it set is carried
(`game::group_move::FACING_REQUIRED`, since `port/heroes11`, `notes/network_messages.md` 3.1). The port's own player's moves are
`GroupMove`s too (`app::select::Selection::walk_group`), so its local game and the port's own
protocol run them as the original would.

## 6. Random-map games **[sure for the inputs, the options and the order, read from the code; no trace]**

`lockstep::original_guest_map` reads the room's 0xa9, its sixteen 0x5b blocks and the 0x5d's seed
as one description, `game::agreed::Agreed`; `world_builder::agreed_game` builds and starts it, the
same for the app's LAN games and for `cargo lan won-join` and `won-serve` (`won_join_map`). The
0xa9's map name is the script (`.rmv` dropped, matched without case). Blocks of kind 0, 1 and 2
are world players 1 up in block order (CreateGame 0052599b walks them once), and the 0x5d's seed
is both the map seed and the synchronized generator's (`EEMStartLoading::Execute` 004bee57,
`notes/random_maps.md` 2.1). What each option becomes, and the order of the start, is `notes/players.md`
9.14.

## 7. Pauses, leaving and losing the host **[sure unless marked]**

- `NESynchronousClient::ProcessMessage` (lle:10052b68): a 0x33 is answered 0x34 with its id
  and sets the paused byte (`+0x2d`); 0x35 is answered 0x36 and clears it; each answer's slot
  byte is the client's (`+0xd8`). 0x3a is dropped after it has reset the silence. A 0x38 sets
  the slot (when not 0xff) and the engine's counter to its tick less one, as a 0x23 does.
  Ported in `original_guest`.
- Leaving: 0x24 (is-exiting 1) for the host, which tells the others 0x2b and sends no 0x25
  (`notes/network_transport.md` 7). Neither side waits: a joiner sends its 0x24 once and goes.
- Silence (`NESynchronousClient::Receive` lle:10052d3f): 10 s slices, each silent one adding
  10 s; under 75 s the warning hook gets the time left; at 75 s or more, the eighth slice (80 s),
  a connected client that has had a tick reports the host lost, and the count starts again.
  NeoEE's DLL has 5 s and 25 s in those places, and so has the port when it claims NeoEE
  (`Silence::neoee`, 2026-12-20). Before, it waited base 1.13's 80 s: with a NeoEE machine
  elected, that one's 20 s for the others ended long before the port even missed the host, and
  the port's player was marked out; with the port elected, the NeoEE machines asked for a host
  that did not know it was one.
  Then the migration of `notes/network_messages.md` 7: 500 ms, the election on the 0x6a's seats, and
  for a client 7 s and a 0x37 (its game counter, its world player) from slot 0xff to the chosen
  player's 0x6a address. Ported as `lockstep::original_guest_migration` and `Guest::elect`,
  `Guest::reconnect`; the migration's 0x7c's inside game ticks update the seats. The port,
  elected with nobody to wait for, plays on alone; elected to wait for others, it hosts them
  with the world it was playing (`won_serve_command::host_migrated`, `notes/neoee_host.md` 5). The new host's game port after a NeoEE migration is
  33334 with the same exception (its new server's socket goes through `punch_hole` too
  **[likely]**); the port tries the address's 33334.

- **What a paused client may send** **[sure]**. `ProcessUserInputMessage` (lle:10052903) drops a
  message while the game is paused unless its class's `GetCanSendWhilePaused` says otherwise, it
  asks for a pause (0x39) or it leaves (0x24); the host's `ProcessLocalUserInput` (10054578) tests
  the same. Chat (0x7d), its type (0xa1) and its recipients (0xa2) pass
  (`original_server::SENT_WHILE_PAUSED`). The port's guest lost what its person said while the game
  was paused until 2026-12-21; its orders wait for the game to go on **[port: the original drops
  them]**.

- **A network that drops and comes back.** Two clocks run: the client loses the host after its
  silence (NeoEE 25 s, base 1.13 80 s, above), and the host boots a client that has not answered a
  tick after 57.6 s (`notes/neoee_host.md` 4, "Lag"). Back before the first, everyone goes on from
  the tick that waited **[sure for the code]**; the port does so after 5 and 15 s, a guest's
  network or the host's. Between the two, the client has already elected a new host and cannot come
  back: it ends alone, as a player voted out does (`notes/network_transport.md` 7, "Whom a removal
  does not reach"), and the others stand still until the host boots it. Tests, port against port:
  `party_tests::a_cable_back_in_time_costs_nobody_the_game`,
  `a_cable_back_too_late_leaves_its_person_alone` and
  `won_loopback::tests::a_joiner_whose_network_drops_for_a_while_plays_on`. Against NeoEE it is not
  seen yet: `cargo lan won-join ... --network-out TICK,SECONDS` has the port's own socket send and
  take nothing for that long, and changes nothing on either machine.

## 8. Live: NeoEE on the PC joins the port hosting on the Mac

The port hosts with `cargo lan won-serve` (`notes/neoee_host.md`); NeoEE joins it from "Other
Multiplayer" as it would join a friend's game. Both machines must be on the same LAN (the
lobby refuses a joiner from another network, `same_network`; Tailscale addresses will not do,
and LAN broadcasts do not cross it).

1. **The Mac's address and firewall.** Find the Mac's LAN address (`ipconfig getifaddr en0`).
   The Mac must accept UDP 8585, UDP and TCP 33336 and UDP 33334: allow the incoming
   connections when macOS asks for the `xtask` binary, or turn the firewall off for the test.
2. **Host on the Mac**, from the repository, a random map first:

       cargo lan won-serve Tyler "Port game" --map continental --people 2 --address MAC_IP

   Options: `--computers N` adds computer seats after the people's; `--size 0-5`, `--epoch
   0-13`, `--difficulty 0-2`; `--ticks N` ends after N physics ticks (default 72000, an hour);
   `--seconds N` the deadline; `--base` hosts for base 1.13 instead of NeoEE; `--orders FILE`
   gives the host's own orders (lines `TICK move UNIT X Y`, as `won-join`). It prints
   "waiting for joiners". A scenario instead of `--map`: `--scenario PATH` (relative to the
   repository) with the same file in NeoEE's `Data\Saved Games` (not `Data\Scenarios`: live on
   2026-12-19 NeoEE showed 0% and kept Ready disabled until the file was in Saved Games
   **[sure]**). The room sends its size and header word (`notes/neoee_host.md` 1), so NeoEE
   finds its own copy. `won-serve` also serves the file on TCP 33335 as the app's host does;
   whether NeoEE then fetches it is not tested. A file with players for fewer people than
   `--people` is refused (CPU Only, `notes/parity.md` 7.8).
3. **Join from NeoEE on the PC**: Multiplayer, Other Multiplayer (LAN), wait for "Port game" in
   the list, join it. In the room pick a colour and team if wanted (the room grants them),
   then press Ready. The port starts as soon as every seat for a person is taken and ready:
   NeoEE's connecting dialog should mark both rows and load the map.
4. **Watch the Mac's output**: "joined the game: network slot 1, lobby block 1", "network
   slot 1 loaded as world player 2", "the game started", then nothing while checksums agree
   (from communications tick 40, about 14 s in). A mismatch prints "out of sync, slots
   0x0002" and the dump tick follows; NeoEE then writes its out-of-sync dump, which
   `notes/parity.md` 7.9 explains how to read.
5. **Things to try, one at a time**: give orders in NeoEE (they run on both sides); press
   pause in NeoEE (the port toggles the pause on its request, and NeoEE should show the game
   paused until it asks again); leave the game from NeoEE (the Mac prints the removal; the
   port resigns NeoEE's player); quit NeoEE abruptly (the Mac boots it after the lag rounds,
   about 10 to 20 s).
6. **For the LAN screens** (`notes/neoee_host.md` 9), while NeoEE is in the room: a screenshot
   of the room as joiner; and, once, a packet capture on the PC of the lobby connection (TCP
   33336) while NeoEE hosts a room with nine or ten seats used, which settles whether NeoEE's
   room carries ten slots on the wire. Copy NeoEE's `Data\WONLobby Resources` and
   `Data\dxm\mods\dxm\WONLobby Resources` folders, images included, under
   `game/neoee-pc/`, so the port can draw NeoEE's own lobby scripts.
7. **What to send back**: the Mac's whole output, NeoEE's out-of-sync dump if one was
   written, and a packet capture on the PC if the join stalls (`pktmon`, as in
   `notes/private/parity-runbook.md` 11, filtered to UDP 33334); `cargo capture read` opens it.

What may go wrong, from the open questions: NeoEE's room may show a different map name than
the one generated (the map type index, `notes/neoee_host.md` 1); a NeoEE message the port does
not size is dropped by the host, which would show as a missing order on the other side; the
world player a leave resigns is not settled (`notes/neoee_host.md` 4).

## 9. Live: a saved game over the network with NeoEE (steps for the user)

What the port does is in `notes/neoee_host.md` 13; what only a live run can settle: whether
NeoEE's room and loader follow base 1.13's (the absent seats by name, each person the player of
their name: both seen on 2026-12-23), and whether NeoEE fetches a saved game it lacks over the room's file port (TCP 33335,
`notes/network_transport.md` 3d). Same LAN and firewall as section 8, and the same name on each
side every time: the room seats people by the names the saved game holds.

1. **Make a saved game both can load.** Play a short LAN game between NeoEE on the PC and the
   app on the Mac (`notes/neoee_host.md` 11 A or B), a scenario rather than a random map: the
   app writes the original's format only over a file it loaded, and its own format for a random
   map, which NeoEE cannot read. During play, save from the host's game menu as `nettest` (only
   the host's Save acts, section 12 of `neoee_host.md`). NeoEE writes
   `Data\Saved Games\nettest.ees`; the app writes `game/installed/Empire Earth/Data/Saved
   Games/nettest.ees`. Quit both. Keep a copy of each under `game/saves/net/` (git-ignored).
2. **NeoEE hosts the saved game, the app joins.** On the PC: Other Multiplayer, host, game type
   "Saved Game", pick `nettest.ees`. Screenshot the room: the Mac's name should sit in an absent
   seat with its saved colour and team, computers where the game had them. On the Mac:
   `cargo game --lan NAME` (NAME as saved), select NeoEE's game, Join. The chat should say
   whether the file is here (same size and header word: 100% at once) or downloading; if it
   downloads, note whether it completes (a capture of TCP 33335 on the PC settles what NeoEE
   serves). Ready; NeoEE's Start. Both should resume where the game was saved; watch for "out of
   sync" from the first checksum (communications tick 40 of the resumed game).
3. **The app hosts the saved game, NeoEE joins.** Copy NeoEE's `nettest.ees` into the app's
   `game/installed/Empire Earth/Data/Saved Games/` (or keep the app's own copy). On the Mac:
   `cargo game --lan NAME`, Host, game type "Saved Game", Load `nettest.ees`; a name in the
   room that the game does not hold shows "The player (NAME) does not exist in the saved game."
   and the type goes back. NeoEE joins under its saved name (another name is refused with
   "You are not a member of the saved game."). If NeoEE lacks the file, the app serves it on
   TCP 33335: note whether NeoEE fetches it. Ready, Start, and watch as in 2.
4. **Try once**: hosted by another person than the first game's, and seated in another order:
   each still has the player of their name (`notes/neoee_host.md` 13.5). Also leave one person
   out at the start: their player stands idle on both sides.
5. **Send back**: the Mac's chat and terminal output, both room screenshots, NeoEE's
   out-of-sync dump if one was written, and the PC's `pktmon` capture of UDP 33334 and TCP
   33335 if the transfer or the start stalls.
6. **A kick and a leave before the game** (`notes/neoee_host.md` 14). With the app hosting
   (`cargo lan won-serve` or the app's Host) and NeoEE seated, the room's Kick: NeoEE should
   show the room's "Kicked" box. After Start, while NeoEE loads, a NeoEE that quits (or is
   booted for silence) should get a 0x23 with 6 and close quietly; capture UDP 33334 on the PC
   to see the 0x23 and its result byte. NeoEE hosting, the app joined: NeoEE's Kick should end
   the app's room the same way, and the app's terminal should print the 0x23's result if one
   arrives (5 is "The server has removed you from the game.", 7 "The host of this game has
   gone away!"). Also Dissolve Game with the app joined: the app should report 7 or the room's
   close.
7. **Joining a game in progress.** With a LAN game running between NeoEE and the app, try to
   join it from a third copy (or the app again, `cargo lan won-join NAME GAME`): the WON room
   should refuse with status 3 ("The game is already in progress.") before any game datagram;
   if a joiner reaches UDP 33334 instead (`-joinbyip`), the host's 0x23 should carry 0x2751,
   which NeoEE's client reads by no branch (no message, no disconnection), so note what its
   connecting dialog does and for how long.
8. **Things read from the code that a run confirms on the wire** (2026-12-03). With the app
   hosting (`cargo lan won-serve` or the app's Host) and NeoEE joined, the terminal's "joined
   the game: network slot 1": NeoEE should play from slot 1, though the original's server
   would have given it 0 (`lockstep::original_server::CLIENT_SLOTS`, `notes/neoee_host.md` 2).
   NeoEE's Pause Game (not F3) while joined: the app should show the game paused, the 0x39
   coming from NeoEE's slot (`EEUIEMGOEPauseGame::ProcessEvent` 005d0890, `notes/interface.md`).
   A line typed in NeoEE's room while it hosts should reach the app under NeoEE's own client id
   (the host's line goes out as a relayed 6, `notes/network_transport.md` 3a).
9. **The app's own room plays a file** (port peers only, no NeoEE): two copies of the app on
   the Mac or the Mac and a second machine, `cargo game`, Multiplayer, the port's room. The host
   picks Scenario or Saved Game on the setup form and a file with at least two players the file
   does not mark free (a multiplayer save such as one from step 1); the guest fetches it and
   both start: the scenario from tick 0, the saved game from its clock, each person on the next
   of the file's players (the host the first). A campaign scenario seats one person, so a
   second refuses the start with "The game file has no player for seat 2." in the room.

## 9. Seen live: the port in games NeoEE hosts (2026-12-22)

NeoEE v2.00.3750 hosted small Continental random maps from its own menus and `cargo lan won-join`
played in them, with nobody at either machine. **[sure: seen on the wire, unless marked]**

- NeoEE answers the browse on UDP 8585 with its lobby at TCP 33336, and its game answered from
  UDP 33334. It gives its first client network slot 0 and lobby block 1, and numbers its ticks
  from 0 (the port's host starts at 1): 0x23 with tick 0, then tick #0.
- A game with a password refuses a join without it with lobby status 2, and takes one with it
  (`--password`).
- Two people: 6,000 physics ticks, and with a computer player besides 3,000, NeoEE neither
  dropping the port nor writing a dump. When the port left with 0x24, NeoEE played on.
- With the port playing by orders (`--orders`: gathering, building, training, moves on a selection,
  attacks, stances) and no computer player: 9,000 physics ticks, nobody dropped.
- The same NeoEE process hosted a second game after quitting the first, and the port joined it.
- NeoEE's vote: in that second game the worlds parted, and the tick after the port's checksum
  for physics tick 570 granted nothing and asked for the dump (section 4.5 of
  `notes/network_messages.md`). It then sent the port nothing more: no 0x2b in the recording,
  though its screen showed the port's player as gone. `won-join` took the silence for a lost
  host, elected itself and played on alone. What the original's client shows there is a
  **[gap]**.

- Three people, two of them the port's: the ports agreed with each other and NeoEE did not, so the
  vote went against the host. Its dump tick went to both, then a tick with the 0x2b for 0xfe, out
  of sync; NeoEE's own screen said "You are out-of-synch with the game and have been dropped. Game
  will exit when you click OK." It went on sending ticks after that 0x2b, two to one port and one
  to the other, and both ran them, so the port elected host stood a tick behind its guest and
  voted it out.

`--record FILE` keeps such a game for `cargo capture` and, since the replaying host numbers from
the recording's first tick, for `cargo parity replay`.

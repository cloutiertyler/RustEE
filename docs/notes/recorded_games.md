# Recorded games

How the original records a game and plays it back, read for the milestone "replays compatible
with the original". Addresses are `Empire Earth.exe` unless they start with `100` (then
`Low-Level Engine.dll`, the engine's `NE*` networking layer). Tags: **[sure]** read in the code,
**[likely]** read but with an inference, **[guess]**, **[gap]** not found.

## 1. Summary

The retail game has **no reachable recorded-game feature**. The engine carries a message
recorder, `NERecordPlayback`, that can write the network message stream to a file and feed it
back, and the game carries a "Record Game" setting, but nothing connects the two: no code in
either game executable or in the engine ever switches the recorder out of its pass-through
mode. The user's install has no recorded-game files (`find game -iname '*.rec' -o -iname
'*record*'` finds nothing), and the game declares no file pattern for one (the patterns it
declares are `*.scn`, `*.ees`, `*.rmv` and data types). So "the original's recorded games" do
not exist to be read; what exists is the engine's file format, documented below in case a
debug build or a tool produced such files, and the message encodings a compatible replay would
have to carry. **[likely]**: absence is shown by search (call sites, imports, strings), which
cannot rule out a call through `GetProcAddress`; no string names the functions for one.

## 2. The "Record Game" setting **[sure]**

- Stored in the registry under the game-options key as the value `Record Game` (read
  `FUN_0052a19a`, write `FUN_0052b80c`), into its object's `+0x409`, beside `Victory Allowed`
  `+0x404`, `Lock Teams` `+0x405`, `Lock Speed` `+0x406`, `Reveal Map` `+0x407`, `Cheat Codes`
  `+0x408` and `Allow Custom Civs` `+0x40a`. Default off. That object is the game options 4
  bytes early: its `Starting Resources` (`+0x3f0`), `Game Unit Limit` (`+0x3f4`) and `Wonders For
  Victory` (`+0x3f8`) are the options' `+0x3ec`, `+0x3f0` and `+0x3f4` (`notes/players.md` 6),
  and its seven flags the options' `+0x400..+0x406`, which `EEGameOptions::Save` (00525538)
  writes together. So Record Game is the options' `+0x405` (the header's `flags[5]`) **[sure]**:
  the lobby's copy confirms it, as `DAT_00918c21` below is the lobby's options `DAT_0091881c`
  plus `0x405`.
- The lobby checkbox `EEUIELEGameRecordGames::ProcessEvent` (005cef89) sends an
  `EEMGameOptions` (0x60) change with option index 0xb; `EEMGameOptions::Execute` (004b6859)
  stores it in the global `DAT_00918c21`, which nothing else reads (all five references are
  writes or the checkbox's own compare). `EEMFullGameOptions::Execute` (004b642f) also writes it.
- The world's `+0xb9f`, which `EEWorld::SetUpGame` (0052e7c8) sets from the game-state record's
  `+0x409` (the options' `+0x401`, the record holding them 8 bytes in) and `EEPWorldHelper`
  (0053fc80) saves as helper `+0x39`, is therefore Lock Teams, not Record Game (an earlier
  reading took the registry object's `+0x409` for the options') **[sure]**. Record Game itself
  is carried in the header's options as `flags[5]` and read by nothing found.
- `ESBeginRecording`/`ESEndRecording` (1001bf13, 1001c03c), which the game imports, are not
  games: they rotate the engine's error log (three numbered files). **[sure]**
- `EEMRecordFrames` (message 0x6d) is not game recording either: when the communications layer
  is in a particular state (mode 3 on the client or server object) and the message's originating
  slot is the local player, it posts window message 0x40a with its byte and sets the physics rate
  to that byte (004bb007). It looks like a frame-capture (movie) mode that ties the simulation to
  a fixed number of ticks per captured frame **[guess]**.

## 3. `NERecordPlayback` (engine) **[sure]**

One object per `NESynchronousClient` (`+0xb4`) and per `NESynchronousServer` (`+0x16c`), built
with a callback (the owner's `RecordPlaybackCallback`) and a context pointer (10051a3a).
Fields: `+0x00` callback, `+0x04` playback thread, `+0x08` stop event, `+0x0c` finished event,
`+0x10`/`+0x14` slow/normal events, `+0x18` record file, `+0x1c` playback file, `+0x20` context,
`+0x24` record start time, `+0x28` mode (1 pass, 2 record, 3 play), `+0x29` record sink and
`+0x2a` playback source (1 file; 2 "memory string", asserted unimplemented).

Where messages pass through `Process` (10051d2d):
- Client: every message received from the server (`LagReceiveLossCallback`, 10052623): the
  communications ticks and everything else the host sends.
- Server: local player input (`ProcessLocalUserInput`, after setting the input's originating
  slot to 0xfe and its target slot), input received from clients (`ProcessPendingPlayerInputs`,
  originating slot from the sender), and inputs carried back in a CT response.

In pass mode `Process` calls the callback. In record mode it also wraps the message in an
`NETimestampedMessage` stamped with the wall clock (`TMGetTime`, milliseconds) and appends its
bytes to the file. `RecordMode(FSFileSpec*)` (10051e34) recreates the file, opens it for
writing and writes the start time. `PlaybackMode(FSFileSpec*)` (10051f09) opens it for reading
and starts a thread named `CommRecPlay` (10051ad8).

**Callers: none.** `RecordMode`, `PlaybackMode`, `PassMode`, `SetSlowPlayback`,
`SetNormalPlayback` and both `GetRecordPlayback` getters are exported but no binary imports them
and no call in the DLL targets them (the one internal call is `PlaybackComplete`, from
`SwitchModes`). **[sure]** for the binaries in `binaries/`.

## 4. The file layout (if one existed) **[sure]**

All integers little-endian, written raw by `FSFileSpec::Write(const unsigned long&)` (four
bytes) and `Write(bytes, count)`. No magic, no version, no game settings, no seed, no scenario.

| Bytes | Field |
| --- | --- |
| 4 | start time: wall clock in ms when recording began |
| repeated to end of file: | |
| 4 | timestamp: wall clock in ms when the message passed `Process` |
| 4 | message size in bytes |
| size | one exported `NEMessage` (section 5) |

Playback reads the start time, then records until a timestamp read fails (end of file). It
waits until `timestamp - start` ms have elapsed since playback began (in 10 ms steps; slow mode
multiplies the remaining wait by 45), rebuilds the message with
`NEMessage::ConvertMemoryToMessage` and hands it to the owner's callback, as if it had come off
the network. A message type with no constructor yields nothing and is skipped. The thread forces
x87 precision and round-to-nearest each iteration, as the physics thread does.

Because the start state is not in the file, a replay needs the game set up identically by other
means (same scenario or random-map settings, players and seed) before playback starts. **[gap]**:
where a recording would have taken that from; nothing in the code says.

## 5. Message encoding **[sure]**

Every message starts with a four-byte header (`NEMessage::ExportHeader`, 1004d025):

| Byte | Field |
| --- | --- |
| 0 | flag at `+0x0b` (fourth constructor argument; 0 for every game message) |
| 1 | type (`+0x08`): the index into `NEMessage::sConstructors` |
| 2 | for-specific-slot (`+0x09`; 0xff = everyone) |
| 3 | originating slot (`+0x0a`): the player who issued it; `Execute` acts for this slot |

Types 0x20–0x3c are the engine's (`BuildNEMessage`, 1004d0cf): 0x26 `NEMCommunicationsTick`,
0x27 its response, 0x28 `NEMPhysicsTick`, 0x31/0x32 world checksum and response, 0x33–0x36
pause/unpause, 0x2d–0x30 start/stop game, 0x20 add player, 0x3b/0x3c file transfer.
Types 0x41–0xfd are the game's (`FUN_004b18a8` installs `EEMessage_cpp_004b1b31` for all of them;
it builds by type).

- `NEMCommunicationsTick` (0x26, 1004e0a0): header, `u32` (`+0x1c`), four bytes (`+0x21`,
  `+0x20`, `+0x22`, `+0x23`), then a `u8` count (at most 255) and each player input exported in
  full, back to back (`NEMPlayerInput::ExportMessage`). Field meanings **[gap]**
  (probably CT number, PT count and rate, checksum and dump requests, per `notes/world.md` 6.2).
- `NEMPhysicsTick` (0x28, 1004e4e3): header, `u32` input count, `u8` PTs, `u8` checksum request,
  `u8` dump request. The rate byte at `+0x11` is not exported **[sure; why is a gap]**.

Game messages: header, then a `u8` from `+0x0c` (in every game message; meaning **[gap]**), then
the fields below in order. Sizes in bytes; `p` = 8-byte point (two 4-byte values). Each class's
fixed total is its `ExportSize` (vtable slot 7). Read from each `ExportMessage` (vtable slot 6).

| Type | Message | Fields after the `+0x0c` byte |
| --- | --- | --- |
| 0x41/0x46 | EdictProposal / EdictPreProposal | 2 |
| 0x42 | EdictVote | 2, 1, 1 |
| 0x43 | NewEdictEnacted | 2, 2, 2, 1 |
| 0x44 | PayTribute | 4, 4, 4, 4, 4, 1 |
| 0x47 | EdictPreProposalResponse | 2, 2 |
| 0x48, 0x4a, 0x76 | SelectUnit, RemoveUnitFromSelectedGroup, AlwaysAddUnitToSelectedGroup | 4 (unit) |
| 0x49 | AddUnitToSelectedGroup | 4 |
| 0x4b, 0x55, 0x58, 0x62, 0x63, 0x6c, 0x79, 0x87, 0x8a, 0x91, 0xa3, 0xa4, 0xa5 | UnselectAllUnits, MakeWorldVisible, HaltSelectedGroup, ToggleDayNight, SnapToDaylight, IncrementEpic, Explore, ClearAirportCommands, StopActiveGroup, GameRestarting, Resign, Disband, SelfDestruct | none |
| 0x4c, 0x51, 0x57, 0x70, 0x71, 0x78, 0x8f, 0x90, 0xa2 | AttackUnit, GatherResource, RepairUnit, AttackPlayers, LoadUnitData, ChangeFormation, SmartFarmers, ReturnToBase, SelectCustomPlayerForChat | 4, 1 |
| 0x4d | PathTo | 4, 4, 4, 1, 1, 1, 1 |
| 0x4e, 0x4f, 0x50 | SelectUnits, AddUnitsToSelectedGroup, (third variant) | `u8` n, then n bytes of unit data (`+0x34`) |
| 0x52, 0x67, 0x7b, 0x95 | ResearchTechnology, LoadTransport, LoadGarrison, ImmediateCargoUnload | 4, 4, 1 |
| 0x53 | RemoveTechnology | 4, 4, 1, 1 |
| 0x54, 0x5c, 0x82, 0x83, 0x93, 0x8c, 0x8d, 0x8e, 0x97, 0xa7, 0x6d | SetWaterLevel, KillUnit, SavedGroupAddSelection/Create/Clear, LockUnlock, ChangeSelectedUnitCollisionSphere, IncrementRallyTimer, LoadMainScreen, CivTimerExpired, RecordFrames | 1 |
| 0x84, 0x98, 0x7c | SavedGroupSelect, LoadMainScreenResponse, MigrationSlotInfo | 1, 1 |
| 0x56 | BuildUnit | p, 4, 1 |
| 0x59 | BuildWall | p, p, 4, 4 |
| 0x5d | StartLoading | 1, 4 |
| 0x5e | StartLoadingResponse | 1, 1, 1 |
| 0x61, 0x6f, 0x73, 0x74, 0x81, 0x88, 0x89, 0x92, 0x9a, 0x9e, 0xa1 | DropoffResource, ZoomInfo, Patrol, SelectPatrolGroup, ReplantFarms, Enter/ExitShiftMode, HealUnit, LoadOrSaveGameResponse, SetUnitBehavior, SelectPlayerChatType | 4 |
| 0x65, 0x77, 0x8b, 0x85, 0x99, 0x9c, 0x9f, 0xa6 | ToggleCollisionDetection, ImproveUnit, RemoveImprovement, CheatCode, SetDiplomaticStance, SendFlare, AttackGround, ReportStatistics | 4, 4 |
| 0x66, 0x80 | SetRallyGoal, SetAirportCommand | p, 4, 4, 1 |
| 0x68, 0xa0 | UnloadTransport, ScrambleAircraft | 4, 4, 4 |
| 0x6b | HackANewUnit | 4, p, 1 |
| 0x6e | CameraLocationInfo | 12 |
| 0x72 | AddPatrolPoint | p |
| 0x75 | CastCalamity | 4, 4, 4, 4, 4 |
| 0x7a | UpdatePingStat | 1 (`+0x14`), 4 (`+0x10`) |
| 0x86 | BuildGate | p, 4, 4, 4 |
| 0x94 | LoadPercent | 4 (`+0x14`), 4 (`+0x10`) |
| 0x9b | AddRemoveResources | 4, 4, 4, 1 |
| 0xa8 | LagStatus | 2, 1 |
| 0xaa | PlayerInformation | 4 (`+0x1c`), 4, 4, 4 |

Built by constructor, layouts not read **[gap]**: 0x5a `EEMChat`, 0x5b `EEMFullPlayerInformation`,
0x60 `EEMGameOptions`, 0x64 `EEMLoadOrSaveGame`, 0x6a `EEMPlayerSlotInfo` (import: 1, 1, 1, 1 at
`+0x0c`, `+0x24`..`+0x26`), 0x7d `EEMInGameChat`, 0x7e/0x7f `EEMCivUpgradesRequested`/`Purchased`,
0x96 `EEMSelectTheseUnits`, 0xa9 `EEMFullGameOptions`; 0x5f's class is unnamed. Field meanings for
most are in `notes/actions.md`, `notes/economy.md` and `notes/command_panel.md`.

## 6. Checks and timing

- Playback makes no checks of its own: no checksum, no version, no end marker. The lockstep
  checksums (`NEMWorldDatabaseChecksum` 0x31/0x32, CT checksum requests) are messages like any
  other, so a played-back client would recompute and send them but nothing compares them against
  the recording **[likely]**.
- Timing is wall-clock pacing of messages; simulation timing comes from the CTs inside, as live:
  PTs per CT and PT rate from the host, 1000/rate ms per PT (`notes/world.md` 6.1–6.3).

## 7. What a compatible replay needs

There is nothing to be bit-for-bit compatible with in the retail game. The nearest original
artefact is the saved game (`crates/scenario`), which stores the record flag and the state. A
replay of our own should record the start (saved game or scenario plus settings and seed) and the
ordered CT stream; reading this engine format would need the game state from elsewhere.

The port's replays (`lockstep::replay`, version 8) do: the header carries the seed and a hash of
the start (the app hashes its start snapshot, so a scenario, a resumed saved game and a random
map are all tagged the same way), and a settings record after it names the start in words for a
person (the app's `--record` writes the scenario or saved game's path, or the random map's
settings, and the player). Watching one (`--replay`), the person's pause acts as in a game:
`Session::tick` stops the time that `sim::advance` plays the recorded turns to; the game speed is
the recording's, from its `GameSpeed` commands, which set the world's game time per tick on every
peer and so are played back like any other command. The original gives a watched replay no speed
control of its own: it has no reachable playback (section 1), and the engine's unused
`NERecordPlayback` offers only a playback-side slow mode (`SetSlowPlayback`, the remaining wait
times 45, section 4) that changes when messages are fed, never the world's speed, and that nothing
calls. So while watching, the keypad's + and − change how fast the recording is shown, 25% to 400%
of its own time, and never the world's speed (`tape::Playback::set_pace`) **[port]**. With Shift
they move it a minute on or back (`tape::Playback::seek_to`) **[port]**: on, the frames run up to
`tape::SEEK_TICKS_PER_FRAME` ticks until they are there; back, Restart Game's own way takes the
world to its start first, since a world only runs forward, and the recording is run up to the
turn asked for the same way. Nothing else a
watcher does reaches the game either: orders, Escape in a cinematic or at a message, and loading a
saved game (refused as F4's is, string 0x77c8). Restart Game shows the recording from its start
(`crates/app/src/tests/replays.rs`).

Version 8 adds what the peers said, beside what the game did (`replay_network::Step`, kinds 10 to
13): this peer's own checksum in the original's format for each communications tick that asks for
one, and where it stood; to a host, each checksum another peer reported, with its network slot; the
vote that found somebody out, or the dump a joiner was asked for; and the host's request to save,
whole, with the file's name, ahead of the save it made. They run nothing. A joiner hears no other
peer's checksum, since the original sends them to the host alone.

Every LAN game is recorded, asked or not (`app::recordings`): `game/recordings/LAN` and the date,
`.rec`, with a copy of the saved game or scenario it started from beside it under the same name,
the newest 60 games kept. The file only ever grows, and each thing is written before the game does
it (`tape::Log::keep`), so a program that dies in a tick leaves that tick's orders on the disk.
`--record FILE` names the file; one that exists is left alone and the next game gets a dated name.

Version 7 holds what the older versions could not:

- **What the person's Escape ends.** The end of a cinematic (`EEMEndCinematic`, 0x9d) and of a
  message (thread message 0x508) are no commands of the port's, and both change the triggers, so
  they are records of their own.
- **A LAN game.** Its ticks are the host's, so the app records what the network made this peer's
  game do (`lockstep::replay_network`): the seats, the start's draw and who was missing at it, each
  communications tick's rate and inputs, each physics tick with the checksum it reached, the saves
  and an election. A playback runs the same executor (`original_feed`) through them, with no
  network.
- **How to start the same game.** The command line words that build it, so `--replay FILE` needs
  nothing else. A start that has changed since (an edited scenario, a campaign's carried
  civilization) is refused by its hash.

Restart Game while recording starts the recording over, and loading a saved game into the game
recorded ends it there. A damaged file is refused as it is read, or stops where it parts; a
version below 3 or above 8 is refused.

A recording made before 2026-12-25 of a game on a file that owes physics ticks (`notes/world.md`
6.5: the Learning Campaign's Advancement and Improvement and Food Gathering and Economy, and files
made from them) does not play back the same: those first 15 ticks are shorter now, as the
original's are.

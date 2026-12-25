# The original's saved games

Read from the loader and the persistent helpers; the layouts were checked against all 37
campaign scenarios in the user's data, which share the container, and against 52 saved games
the user played in the original (autosaves and named saves, multiplayer and against computer
players, some on hard), kept git-ignored in `game/saves/original` (section 8). Ported as
`scenario::world`, `scenario::physics`, `scenario::small`, `scenario::map`, `scenario::rewrite`
and `game::original`.

## 1. One container, one loader **[sure]**

**One version.** All 257 `.scn` and `.ees` files of the user's game and campaigns are 0.0xe7
(0.231) in the header and in every chunk, and both the executable on the October 2001 disc and
1.13 write that version. The loaders' branches for older files are therefore not ported, and the
port refuses such a file.

A saved game is a scenario file written in the middle of play. `LoadSavedGameFile_0053dfe7`
takes the world's write lock, restores the `EEPSaveGameHeader` (`0053f477`: name, description,
version, then `FUN_0053f4ec`: two strings, a word, the game options, a word, the chunk list,
the scenario texts, a word), assigns the options through the checked assignment
(`EEGameOptions::AssignChecked_00524b8f`), and hands every chunk to `FUN_0053db9c`, which loads
it as a persistent object and dispatches on its kind:

| Kind | Class | What `FUN_0053db9c` does with it |
| --- | --- | --- |
| 1 | `EEPChecksum` (14 bytes) | `FUN_00526bcf` on its `+4`; its byte `+0x14` to the record's `+0x434` (section 7) |
| 2 | (4 bytes) | its word to the record's `+0x4e4` (section 7) |
| 3 | camera (3 x f32) | to the record's `+0x414..+0x41c` when the header's minor version (`+0x28`) is at least 0x43 |
| 4 | map | `FUN_0053e4fe` |
| 5 | `EEPPlayerHelper` | `FUN_0053e2a3` (`notes/scenario-players-format.md`) |
| 6 | scenario (triggers) | `FUN_0053e51c` |
| 7 | `EEPWorldHelper` | `FUN_0053fe1f` (section 2) |
| 8 | `EEPMultiplayerHelper` | restored in place (section 3) |
| 10, 11, 12 | effects, calamities, environment | `FUN_0053e4e0`, `FUN_00526aaa`, `FUN_00526ae1` |

Any other kind, or a chunk whose object is not of the expected class, fails the load with
"Load game file is corrupt". The dispatch loops over a list's entries (its argument's vector at `+4..+8`, which
`LoadSavedGameFile_0053dfe7` passes from the header's restore) **[likely: the header's chunk
list]**, so a chunk the list names past the file's end fails too, and bytes after the last
are not read. The port refuses such a file before it builds anything
(`scenario::Scenario::check_dispatch`, from `app::sim::Sim::load`). Every campaign file holds kinds 1, 2, 4, 3, 6, 10, 12, 5, 7, 8, 11
in that order, all at version 0.231. Since a scenario and a saved game go through the same
code, the fields that play changes are the ones a scenario sets: what differs is only their
values (a clock past zero, damaged units, researched techs, units off their tiles' centres).
The folder is `data\Saved Games\` (`s_Saved_Games__008a406c`, with an `AutoSave` name beside
it); the extension is `.ees` in both builds (`s___ees_008a91f0`; Art of Conquest's beside it).

**Which build writes which version [sure].** `WriteSaveGame` (0054086a) hands
`EEPSaveGameHeader::Save` the format version from two words in `.rdata`: base 1.13 reads
`DAT_0082c90c`/`DAT_0082c910`, which hold 0 and 231 (0.0xe7) in the user's `Empire Earth.exe`;
Art of Conquest's `WriteSaveGame` (0054ce06) reads `DAT_008420ac`/`DAT_008420b0`, which hold 0
and 250 in `EE-AOC.exe` (both read from the binaries). Every chunk is written at the same
version. The export in `decomp/` is of base 1.13 (`decomp/metadata/input-sha256.txt`, the
`EE Complete English 1.13` installer), so a 0.231 file is one the decompiled code wrote.

**A scenario's file loads its units at their class's scale [sure].** `EEGameStateLoader::Load`
(0053dee3) raises `DAT_009198c8` while it loads a file whose name ends in the scenario extension
(`EEIsScenarioFile` 0053db0c: the name's last letters lowered against `DAT_00919718`'s, `.scn`),
and lowers it after. Under the flag, `EEComplexUnit::Restore` (005e191d, its five copies of the
step) gives the body's scale `+0x174` the class's model scale whatever the file stored; a saved
game keeps its stored scale unless it is 0 (then the class's, or 1 without a class). The same
flag makes the scenario manager read its extra effects and drop them
(`IsSkippingExtraEffects_0053db96`). The port passes the flag from the file's name
(`game::original::load_named`, `is_scenario_file`; the app's `Sim::from_path` and the tools'
`Peer`): before, a scenario's units kept whatever scale the editor stored.

## 2. The world chunk (kind 7, `EEPWorldHelper::Restore` 0053fd52) **[sure for the layout]**

1. Teams (`FUN_0053ff94`): `u32 n`, then n team objects of 0x18 bytes, each restored through
   its own slot 1 (`EETeam::Restore` 0052bda2): `list<u32>` of player numbers, then the
   stream goes to the object at the team's `+0x14` (vtable 0082c8d8, slot 2 at 0052c559),
   which for major 0 below minor 0xe1 reads one more `list<u32>` into a temporary and drops
   it, and reads nothing from 0.0xe1 on. `EETeam::Save` (0052be02) writes no such list.
   `scenario::world` keeps an older file's lists so it writes back whole. Campaign files have 7
   to 14 teams, some with one member and some with many, overlapping **[gap: what a team is]**.
2. `u32` (+0x2c), `f32` (+0x1c), `bool` (+0x36), `f32` (+0x20), `u32` (+0x28), `f32` (+0x24),
   four `u8` (+0x37..+0x3a), `u32` (+0x30), `u16` (+0x34).
3. `LoadColoredStringEntries_005c2c10`: `u32 n`, then n x {`u32`, string, colour (3 x
   `f32`), string, `u32`}. It clears the chat log form's history (`ClearChatLog_005c2bfa`)
   first and hands each entry to `EEUIECLEFormManager::AddEntry` (005c2b74), which keeps the
   last 40: they are the chat log's lines, restored with the game **[sure]**. The first word is
   the line's kind (the entry's `+0x34`: 1 the game's own, and a line of kind 2 is shown but
   never logged, 00661e91's message 8), the first string the speaker's name (`+0xc`), then its
   colour (`+0`), the words (`+0x20`) and how long it showed (`+0x38`). The port:
   `chat_history::History::restore`. Empty in every campaign file.
4. `FUN_0064f69a`: two `u8` into the main game form (`+0x5e2`, `+0x5e3`), read only for a
   major version above 1, or major 0 from minor 0xd2. Major 1 reads neither.

The saving constructor (`EEPWorldHelper::EEPWorldHelper` 0053fc80) fills the helper from the
world (at `0x918300`), and `FUN_0053fe1f` copies it back into the game-state record that game
setup reads, after the header's options were assigned, so the chunk wins:

| Helper | From the world | To the record | Meaning |
| --- | --- | --- | --- |
| +0x2c | `+0xb88` | `+0x3fc` (options word 8) | wonders needed **[sure]** |
| +0x1c | `+0xb74` | `+0x4d8` | time of day **[likely]** |
| +0x36 | written 0 | `+0x4fa` | "water level" **[gap]** |
| +0x20 | `DAT_00918db0` | `+0x4d4` | zoom **[likely]** |
| +0x28 | `+0xd0` | `+0x3f8` | population limit **[sure]** |
| +0x24 | `+0xc0` | `+0x4dc` | game speed **[sure]** |
| +0x37 | `+0xb96` | `+0x408` (options flag 0) | victory allowed **[sure]** |
| +0x38 | `+0xb9b` | `+0x4ff` | unit improvements **[likely]** |
| +0x39 | `+0xb9f` | `+0x4fe` | teams locked **[sure]**, see below |
| +0x3a | `+0xb9a` | `+0x40c` (options flag 4) | cheat codes allowed **[sure]** |
| +0x30 | `+0xb6c` | `+0x4f4` | town id counter **[sure]** |
| +0x34 | `+0xb68` (u16) | `+0x4f8` | herd id counter **[sure]** |

The meanings marked likely come from the static strings `EEPWorldHelper_The_Teams`, `..._The_
Number_Of_Wonders`, `..._Time_Of_Day`, `..._Water_Level`, `..._Zoom`, `..._Population_Limit`,
`..._Game_Speed`, `..._Victory_Enabled`, `..._Unit_Improvements`, `..._Teams_Locked`,
`..._Cheat_Codes_Allowed`, `TownID_Counter`, `HerdID_Counter` (initialisers 0053f895 to
0053fbb9), which name the fields one for one in the order they are restored. The sure ones
are also checked by data: in all 37 campaign files the limit equals header word 7 (Waterloo
334), the wonders word 8, and victory flag 0.

The game-state record holds the game options 8 bytes in: its `+0x408` is the options' `+0x400`
(victory, the header's `flags[0]`; `EEGameOptions::Save` 00525538 writes `+0x400` to `+0x406`,
then `+0x408`). `EEWorld::SetUpGame` (0052e7c8) sets the world's `+0xb9f` from the record's
`+0x409`, the options' `+0x401` (the lobby's teams locked, `lockstep::original_lobby`), and
`+0xb9a` from `+0x40c`, the options' `+0x404` (cheat codes); the record word the chunk's `+0x39`
fills (`+0x4fe`) is read by nothing, nor are the zoom's (`+0x4d4`) and the water byte's
(`+0x4fa`). In all 37 campaigns and the user's 52 saved games the chunk's `+0x39` and `+0x3a`
equal the header's `flags[1]` and `flags[4]` **[sure]**, and the water byte is 0 (`scenario`'s `the_world_chunks_flags_agree_with_the_header`).
The options' `+0x401` is teams locked **[sure]**: the registry's game-option reader
(`LoadRegistryGameOptions_0052a19a`) puts `Lock Teams` there and `Record Game` at the options'
`+0x405` (`notes/recorded_games.md` 2), agreeing with the lobby's message
(`lockstep::original_lobby`) and the helper's string order; the port carries the byte. The town counter numbers each new `EETown` (`FUN_00554f11`, `++DAT_00918e6c`); the world's
reset (`FUN_0052ccc9`) starts unit improvements and cheat codes at 1, teams locked and the
counters at 0.

The port loads every field the record passes on (`game::original::apply_settings`: the
population limit, wonders, victory, time of day, game speed, teams, the three flags and the
town and herd counters, the last four into `World::options`, `game::world_options`), and
writes the same back over the file it loaded, with the water byte 0 as the constructor
writes it (`save_settings`, `scenario::world::set_settings`); the zoom is the camera's and
stays as the file had it. The port's own saves carry the flags and the town counter (version
141). Nothing in the port reads the flags yet (the per-unit upgrades panel, the chat's cheat
codes and the lobby's locked teams), and its towns are rebuilt without ids **[gap]**; a game
started from the lobby leaves the reset's values.

## 3. The multiplayer chunk (kind 8, `EEPMultiplayerHelper::Restore` 0053e982) **[sure]**

The physics object (`DAT_00919774`) restores itself first (its slot 0, `EEPhysics::Restore`
0054664b, which begins with `RTSPhysics::Restore` 005531fc), then eight words follow; the third
goes to the client's `+0xbc` and the eighth to the server's `+0x178`, by which one this machine
is **[gap: their meaning]**. 140 bytes in every campaign file.

- `RTSPhysics` (31 bytes): `u32` (+0x18), `u32` (+0x28), a byte read and dropped, `f32` (+0x50,
  seconds per tick), `u32` (+0x54, the timer interval, `floor(1000 / rate)` ms), `u32` (+0x58,
  the rate in ticks per second), `u32` (+0x5c, ticks run), `u32` (+0x64), `u8` (+0x68), `u8`
  (+0x69). It then restarts the timer at the interval.
- `EEPhysics` (77 bytes; 76 before version 0.0xcf, without the last byte): `u32` (+0x80, the
  current physics tick), `f32` +0x84, +0x88 (ticks per game second), +0x8c (game seconds per
  tick), +0x90, +0x98 (game milliseconds per tick; also truncated into `+0xa4`), `u32` +0xa8,
  +0xac (timestamps), six `u32` +0xb4..+0xc8, **`f32` +0x94, the game clock in milliseconds**
  (truncated into the integer clock `+0xd0`; `notes/units.md`, `notes/world.md` 6.3), `u32`
  +0xd8, +0xdc, `u8` +0xe0, `f32` +0x9c, `u8` +0xe3, +0xe4, +0xe5, and `u8` +0xe6.

Checked by data in every campaign file: the clock is 0 (a scenario starts at time 0), the
interval is `1000 / rate`, and `+0x88` and `+0x98` equal `rate / speed` and `1000 · speed /
rate` with the world chunk's game speed (Waterloo: rate 44, speed 1.5, 29.33 ticks per game
second, 34.09 ms per tick). The current physics tick is not zero (Waterloo 202,926): the editor
runs the physics, so it counts the editor's ticks and is no clock of play.

The synchronized generator's state is the chunk's first word, `RTSPhysics+0x18` **[sure]**:
`RTSPhysics::Restore` stores the word it reads there, and that is the state word the start
message seeds and the checksum sums (`notes/parity.md` 4, 5.4). In a saved game it is the live
state at the moment of saving; in a scenario it is whatever the editor left, and the start
message's seed replaces it. The port (`scenario::physics::Physics::random_state`) restores it
when the file's clock is past zero and writes it back with the clock (`save_clock`). Since
2026-12-14 the port also restores the civilization timer's flags (`+0xe3..+0xe5`,
`Physics::civilization_timer`, `World::resume_civilization_timer`) and writes back, with the
clock, the area effects' beat (`+0x9c`), those flags and whether the game ended (`+0xe6`,
`scenario::physics::set_play_state`): before, a game the port saved over its starting file kept
that file's beat, so its area effects beat at other ticks once loaded again.

## 4. For the port

`game::original::load` builds a saved game (or scenario) into a world that holds only its map:

1. The clock first (`World::resume_clock`, only on an empty world): the tick is the number of
   `f32` sums of the file's step that make the game clock exactly (as `+0x94` grows by one
   `f32` sum a tick, which past 2^24 ms no longer adds the step exactly: 300,000 steps of 75 ms
   sum to 22,576,304 ms), or, when no number does (the speed changed in play), the clock over
   the step, rounded down in `f64` (`original::tick_at`, 2026-12-14; before, an `f32` quotient,
   a thousand ticks off for a long game at speed 1.5). The original's step varies with speed and rate; the port's does not.
   For a file saved past time 0, the generator's state (section 3, `World::resume_random`) is
   put back last, once the units, the players, the settings and the goals' orders are in: the
   multiplayer chunk (kind 8) follows the players (5) and world (7) chunks in every file
   (section 1), so whatever the original's unit and player loads draw is overwritten, and its
   load leaves the generator at the file's word **[sure for the order]**. The port's placing
   and orders drew 10 to 744 times in the user's saves; they are overwritten the same way, so
   a loaded game draws on from the saved word, and a save written at once and loaded again
   keeps it.
2. Every unit with its id and its saved share of hit points (`EEUnit::Save` writes hit points
   over the class maximum), where it stands (section 5) or on its tile's centre, or held when
   off the map; a complex unit turned to face where its transformation sends +y.
3. Every player: stances, stockpile, current and starting epochs, disabled then obsolete techs,
   then the researched techs granted in file order, skipping epochs, disabled techs and kinds 3
   and 5 (`notes/economy.md` 4.6 step 3). Units are placed first so that research rescales
   their hit points as it does for units in play.
4. The world chunk: population limit (capped at the options' 1200), wonders needed, victory.
5. Last, as the original's `RepairPointers` run once every object exists, each complex unit's
   current goal (the front of goal queue 0, `notes/actions.md` 1) as the port's order for it
   (`World::resume_order`, applied at once, outside the command stream; every peer loads the
   same file): Location to Move to the point's tile, AttackUnit to Attack, AttackGround,
   BuildRepair to Construct, Gather, LoadTransport to Load, LoadGarrison to Garrison,
   UnloadTransport to Unload at its tile, Explore, HealUnit to Heal. A goal whose target the
   world lacks, a patrol and a calamity cast give no order and are counted as dropped
   (`Loaded::dropped`). All 45 goals in the campaigns (31 location, 14 gather) resume; every
   gather goal's first word is a living unit's id, which supports reading it as the resource
   **[sure for the campaigns]**.

6. Then, once the start has run for a file at time 0, the rest of each complex unit's record
   the port's unit keeps (`game::restore`), over whatever the orders and the start set, since
   the original's `Restore` (005e191d) gives the unit its fields and orders nothing
   **[sure for the fields, from the reads; the offsets' meanings as their notes give them]**:
   - the last attacker (`+0x1dc`, step 7), kept when it names a living unit, as
     `ResolveReferences` (005e6024) looks it up;
   - the kills (`+0x332`, step 12), the wonder clock (`+0x31c`, step 13), locked (`+0x33c`,
     step 8), the hit-point regeneration countdown (`+0x290`, step 5 word 20; a regenerating
     class only), a healer's search countdown (`+0x22c`, word 21), a ship's water mode
     (`+0x2e0`, step 13), and an airplane's flight time (`+0x28c`, word 14), a ratio of the
     stats' that `ConvertLoadedRatios` (005e5e7a) turns back as it does the mana
     (`maximum · ratio + 1e-5`, floored, at least 1 for a ratio above 0);
   - a gate's opening (`+0x228`, step 8, the float itself), and a gate's or an airplane's action
     (the word step 3 hands `FUN_005efcf0`), any its script has, whatever its first action
     was: a gate's four, Idle for a post, Generic Death's (save 15 holds a dying gate's five
     parts in Dying), and an airplane's Circle, Idle or landing. Before 2026-12-03 only the
     gate's four came back, so that gate loaded with its posts Idle and its doors Closed, and
     every airplane took its first action (Circle, or Idle when held) whatever the file said.
     Other units' actions come from the orders their goals resume;
   - goal queue 0 behind its head as the port's `Unit::queued`, and the head's player flag
     (`EEUnitGoal+0x1c`). Each goal is read as `game::restore_goals` reads it from its class's
     `Restore` and `RepairPointers`: a location, an attack, an attack on the ground and a heal
     by their targets; a gather by its resource `+0x38`, its storage `+0x3c` and its modes
     `+0x40` (at the resource) and `+0x41` (at the waiting spot) (00610679); a build by its
     site `+0x3c` and its repair flag `+0x5a`, the last byte (0060ca61); a cast by its target
     unit `+0x24`, tile `+0x28`, `+0x2c` and tech `+0x30`, the power its `dbcalamity`
     position (0060e8da); an exploration by its place (`+0x3c`, `+0x40`) and its search window
     `+0x44` (0060f3fd, `FUN_0060eda9` widens it by 5); a patrol by its group id `+0x20`,
     looked up among the owner's groups (`EEPlayer::FindGroupById_00556dcf`, the group's
     `+0x18`), its point unit `+0x24` and its direction `+0x28` (set: the next point,
     `FUN_0061573b`). A queued goal has not begun, so its target is all it keeps.
   - **A goal that fails to resolve empties its whole queue** **[sure for the control flow]**:
     `ResolveReferences` (005e6024) runs each goal's `RepairPointers` (slot 0x50) and, when any
     returns non-zero, calls `FUN_005f5ac9`, which releases every goal of that queue (slot
     0x68) and clears the deque; for queue 0 the unit then goes to Idle (`FUN_005efcf0(5000)`,
     which sets the action without its entry) and its physics action `+0x264` to 3. A goal
     fails without the unit its lookups name (`FUN_0053b889` by id): an attack's target
     `+0x30` (0060b3ee), a build's site (0060cc3a), a gather's resource or storage when named
     (-1 is none, 00611117), a patrol's point unit or a named group the owner lacks (00615867),
     and a cast's caster `+0x20` **[likely: the decompiled return is garbled]**. The heal's and
     the transports' are not read **[gap]**. 432 units' queues fail so in the files.
   - goal queues 1 to 3 of an airport or carrier (its commands for fighters, bombers and the
     rest) and queue 1 of an airplane, every goal in order (`game::restore`
     `restore_launch_goals`, `game::queue_tails`), with the airplane's queue timer;
   - the physics action (`+0x264`) of a gate or airplane whose action is restored, since an
     entry that writes none keeps the last (`game::behavior::physics`).
   - the heads no order gives: a patrol on its group, which becomes current as a patrol goal
     does (`World::activate_patrol`), a cast (`World::order_cast_goal`), and a build: the
     Construct order only puts its site first in the citizen's build queue and sends it Idle
     (`World::order_construct`), which would drop the goals behind it (137 citizens' gathers in
     the files), so the record's build goal heads the queue with the work it has done
     (`EEUGBuildRepair::Restore` 0060ca61 reads the site `+0x3c`, counted `+0x58`, smoothed
     `+0x59`, the first action's hit points `+0x54` and the repair flag `+0x5a`), its site taken
     out of the build queue, in MoveToRepairSite as BuildingInBuildQueue leaves it;
   - the patrol groups those goals name (`EEPlayer::Load` step 8, `FUN_005529cd`: the id
     `+0x18`, the points as `PathPoint` units, the loop flag `+0x1c`), each made once in the
     port's table with its points' tiles (`game::restore_goals::make_groups`). No file holds a
     patrol goal, so this is pinned by `patrols_take_their_groups` only. `EEPlayer::Save`
     (0055aaa8) skips a group with `+0x1d` set, a town's, so step 8 is empty in all the user's
     saves and a town's group never outlives a save: a patrol on one resolves to nothing, and
     takes the group the load made the town (`CreatePatrolGroupsForUnits_0055c631`,
     `patrols_at_set_up`) **[sure]**;
   - the path (`game::restore_path`): the waypoints with their cumulative lengths, an
     airplane's heights, the nearest exact point as the snapped one, the order code `+0x330`
     and the reached flag `+0x33f`. The record lists the deque from its front
     (`EEComplexUnit::Save` 005e6c29), so its first waypoint is the next, each with its
     cumulative length `+0xc` and the length before it `+0x10` (the first's kept as
     `Unit::waypoint_base`), the lengths growing along the path as `crate::motion::path_lengths`
     makes them. A record with no waypoint leaves the path the order planned; a restored path
     drops the search or route the order asked for, which would lay another
     (`World::remove_path_requests`, `World::cancel_routes`). The port keeps the whole
     path (`game::unit_paths`), with one exact point among the nearest `WAYPOINTS_MAX`
     **[port]**;
   - the stance `+0x208` (step 12, the word after the float `+0x214`; `None` in the port when
     it is the class's own `unit_behavior`) and the reload countdown `+0x2a0` (step 5 word 15,
     integer milliseconds) as ticks, `ceil(ms / step)`, held at the port's longest reload
     **[port]**. Positions 3 and 4 (Harass, Cautious), and a word that names no stance, give the
     class's own, or 5 where it has none (`ResolveReferences` 005e6024 **[sure]**): a hard
     computer player's explorers hold 3 (0047b395);
   - a building's rally points: the location goals of its goal queue 1, the first as
     `Unit::rally` and the rest behind it (`EEMSetRallyGoal`).

   Over the 37 campaigns (at time 0 and as saved games 90 s in) and the user's 52 saved games,
   165,477 complex units are compared field by field with their records after loading, and
   again after a save in the port's own format and a load (`every_file_restores_its_units_field_by_field`):
   none differs. 16,543 queued goals, 15,670 paths, 3,734 buildings' rally points and 60
   airports' commands come back. A cast names its power by tech (`+0x30`), whose `dbcalamity`
   position the world's catalog must hold: the test loads the calamity classes as the app does.
   A passenger's load onto a transport or into a garrison (types 7 and 12, its clone of the
   container's `EEUGLoadContainer`) waits as `Target::Board` with the passenger's rendezvous
   tile (`+0x5c`, `+0x60`, the second tile `FUN_0061382c` reads; `ComputeRendezvousPoint`
   00614939 and 006141b6 wrote it), and coming to the head it becomes the walk there with the
   passenger bound for its container (`game::boarding`; `GetDestination` 006132b4 leads to that
   tile). A scripted transport's own load (type 7 naming the transport itself, the goal
   `EEMLoadTransport::Execute` 004b9446 gives it) heads its queue as `Target::Load` with its
   rendezvous tile (`+0x54`, the record's first tile) and its passengers' (`+0x5c`, the second),
   the transport in PrepareToMove (PickedUpLoadableUnits when it cannot move), as
   `World::load_goal` leaves one; an unload (type 8, `EEUGUnloadTransport`) queued behind it is
   `Target::Unload` at the record's point (`+0x34`, `+0x38`). The user's save 5 holds two such
   ships, each waiting at its load with an unload queued. A passenger
   already aboard keeps its goals too: its head is the goal its record holds, as it is, with its
   progress and its action (`game::restore`'s `resume_aboard`), and those waiting go behind it, so
   that it goes on with them once it is let out (`World::idle_keeps_goals`; this is for a game
   saved in play, `World::held_in_play`). Until 2026-12 they were dropped. Of the 515 units the user's saves hold off the map, 466 go back
   aboard their transports and airports (`Loaded::carried`). The goals behind a head lie in the world's arena (`game::goal_queues`),
   whose bounds (255 a unit, 8,192 in all) sit past the longest queue in the files (35) and the
   most goals in one (1,585); the original's deque has none. A gather naming neither a resource
   nor a storage (both -1) is kept as such. Every goal queue a goal fails to resolve in is
   emptied (`ResolveReferences` 005e6024), and only queue 0's failure idles the unit: a heal
   fails with a named healee not found (00612d52), a load onto a transport or into a garrison
   without its container (006139e8); an unload never fails (00615e03).

The goal types are those of `CreateGoalByType_0062841c`, read by `scenario::players::goal` as
`notes/scenario-players-format.md` 3 lays them out: the base (18 bytes, `EEUnitGoal::Restore`
006285c3 in the current format: `u32 +8`, `u8 +0x1c`, `u32 +0x14` the goal's id, `u8 +0x1d`,
`u32 +0xc`, `u32 +0x10`) and the type's own fields; type 15 (`EEUGHealUnit`) reads no base.
Which word is the target was read from each class's `RepairPointers`: the one it looks up by id
first (`+0x30` for an attack, `+0x3c` for a build, `+0x38` for a gather, `+0x50` for a
container goal, `+0x20` for an unload or a cast, `+0x38` for a heal). Types other than 1 and 6
are decoded from the code only.

The app resumes one with `empire-earth --saved-game PATH` (`Sim::resume_saved_game`): the
header's limit, variant and victory, then the load, then each player's civilization bonuses
as a scenario's start gives them. The in-game screens save a game started from a file as the original's
saved game over that file and load one as a new game (`notes/interface.md` 12); the original's
loader needs a fresh world, so a load starts a new run with `--saved-game`. Over the network
every peer saves its own copy (`notes/neoee_host.md` 12).

A game saved over its file writes its triggers' progress into chunk 6
(`app::original_triggers`): each trigger's on, fired and hold-start fields, each object's
members, the queue, the clocks, the waiting messages, the briefing's pages and the recorded
effects. The last listing (`EESMObject+0x1c`) of an object that is not frozen is written whole
where an AI effect aims by it, the only reader (005abb58, 005ac03f); any other keeps the file's,
which nothing reads, since `Resolve` (005b5cae) clears it before it lists again
**[sure]**. A cinematic under way is not in the chunk, as in the original.

The triggers' progress comes back through the scenario path, which already reads it from chunk
6 (`game::triggers::Triggers::load`): each trigger's on, fired and hold-start fields, the
pending delayed effects with their due times, and the scenario clock and pass timer.

The user's 52 saved games load the same way (`every_saved_game_resumes` in
`crates/game/tests/users_campaigns.rs`): 258,559 units placed and 515 held, none refused;
46,816 current goals resumed as orders and 329 dropped; each file's clock and generator as
saved, and two loads agree on the original checksum at load and after a second. A transport's
own load goal names itself (it waits to be boarded); the port has no order for that and drops it.

A building site still being built comes back as a foundation: the construction byte `+0x340`
(step 6's fourteenth byte, the one `SetConstructionFinished_005eff65` sets; `scenario::players::
Unit::finished`) is clear for 1,266 complex units of the user's saves, every one a building
being raised, which the loader lays unfinished at their saved hit points
(`World::spawn_site_with_id`: no class tech researched, no finished sight), and writing a world
back over its file sets the byte from the unit (`scenario::rewrite::Placement::finished`).
Every unit's byte is compared with the world after loading (`game::restore::Mismatches::
foundation`). A site's paid byte `+0x338` (step 7's flag) is read as `Unit::unpaid` for a site:
`EEComplexUnit::Reset` (005ecd26) clears it for a building and sets it for anything else, a site
laid in play is paid at once but a Farm (`CreateBuildingFoundation_0062ef8a`, the wall lines, the
random map's start), the Farm's first builder's first action pays it (`virtual_29` 0060d7a5: at
one hit point with the byte clear, the byte set and the price paid), and finishing sets it on
every part (`SetConstructionFinished_005eff65`); `IsRefundableFoundation_004b7e84`, the
builders' `BuildingNotPaidFor` (4030) and their site orders read it.

Since then the rest is restored too: every word of `EEComplexUnit::Restore` (005e191d) is
restored, derived, or was found read by nothing (step 7 below); the computer players' managers
(`game::computer::loaded`); active calamities and contagions (chunk 11,
`game::calamity_restore`); the effects (chunk 10, `scenario::effect_fields`; the simulation takes
the Farms', and the app keeps the others to write them back); and the players' remembered units
(the map's doppelgangers, `game::remembered_saves`). A later waypoint's `+0x10` is still taken from
the one before's `+0xc`, which is what it holds **[port]**.

7. **A game saved in play goes on; nothing is ordered** **[sure]** (`game::restore_state`,
   since 2026-12-12). `EEComplexUnit::Restore` (005e191d) puts the saved action back
   (`FUN_005efcf0` with the word after `+0x1d8`, 5000 for 0, and no entry), so for a scripted
   unit on the map of a file saved past time 0 the port no longer gives step 5's order. It
   takes back, over what step 6 lists: the action and the physics action (`+0x264`); the speed
   (`+0x238`) and the yaw rate (`+0x17c`), these two and the pitch rate (`+0x180`) in a scenario
   too (`World::restore_motion`); a flier's or ship's pitch, pitch rate, cruise
   altitude and bob phase; the target-scan (`+0x2ac`) and work (`+0x2b8`) countdowns; the
   sliding time (`+0x248`); the conversion clock (`+0x300`); the initial contact (`+0x118`)
   with its yaw (`+0x214`, -10000 for none); the last-seen hit points (`+0x29c`) and the
   garrison's count (`+0x284`), both ratios; the turrets' angles (`+0x204`), the marks
   (`+0xd0`), the lane (`+0x2dc`), the weapon mount (`+0x2e8`), an airport's chosen airplane
   (`+0x294`, by id); frozen, cloaked, hidden, clearance and opacity; the last gathered
   resource (`+0x1f4`), the worker place (`+0x1f8`), the sites to build (`+0x58`; the
   original writes only those still in the world, and crashes loading one that is not:
   `EEComplexUnit::Save` 005e6c29, `ResolveReferences` 005e6024), a site's begun byte
   (`+0x345`) and the crowding count (`+0x318`, which an earlier reading had starting at 0).
   - **Goals.** The head is the record's goal with its progress: a build's own actions, a
     heal's milliseconds (`+0x3c`), a garrison's own load (its count `+0x6c`,
     then its class to become `+0x68`, 0 for none, in the file's order: 006145c2, 00614437; accepting
     `+0x70`), a gather's two points, the no-engage byte (`+0x30`), the clock of its last entry (`+0x0c`) and whether it was routed (`+0x1d`). Location goals with
     `+0x32` set are auto waypoints, the port's `routes::Chain`: at the head they lead to the
     goal after them, and behind a routed attack no player ordered they wait for it.
   - **Bodies.** The hit points are `maximum * ratio + 1e-5` rounded, and 1 only when the ratio
     was not 0 (00616e4d): a complex unit saved at 0 is a body in its death action (1,650 in the
     user's saves, which the port raised to one hit point before), and a tree at 0 is felled.
     So is one off the map (tile -10000): whoever died aboard or inside lies in Dying (6000) for
     good, since the start's active list leaves off what stands at -10000 (00530ae3). Late games
     of the user's hold up to 31. The port loaded them alive at 1 hit point until 2026-12-23, and
     a save it wrote left them out.
     One in Dead (6003) is queued for delete (`+0x28`, the first flag after the id), as a unit
     killed at once is until a physics tick ends. The load queues a complex unit
     with the flag again (`EEPlayer::RestoreUnit` 00558daf, `QueueUnitForDelete` 0055fd76), so it
     is on the complex-unit list, its tile in the first checksum, and `DeleteQueuedUnits`
     (0055f947) takes it as the first tick ends **[sure]**. A simple unit's flag is read and not
     acted on.
     The action is the record's whatever the hit points (005e191d, 0 read as Idle 5000): the
     campaign map "Changing of the Guard" holds 23 scenery buildings at 0 in Idle, which stand
     for good, with no draws, where one in Dying sinks with two a tick **[sure, NeoEE]**.
   - **Searches that waited.** Step 12's flag is clear for a unit whose path search waited
     (`GetPathGoal` 004a156e answers 1 for none), and the tile after it is the search's goal:
     each such unit asks again, the last loaded first (`ReissuePendingPaths_004a3136`).
   - **Production** (`game::restore_production`): the item being made (`+0x25c`, 100000 for none)
     with its timer (`+0x27c`), then the waiting units (`+0x4c`). Waiting researches are lost:
     `ResolveReferences` (005e6640 to 005e673e) drops them and leaves their nodes' `+0x1d`
     clear, so they cannot be queued again until the next save and load **[sure]**.
   - **The weapon mount** (`+0x2e8`, word 28) is the first when past its animation's mounts, and
     the rot timer is held to the class's rot time (`+0x548`).
   - **Explorations** keep their place, window (`+0x44`), modes (`+0x48`, `+0x49`). `Restore` (0060f3fd)
     reads the tiles tried too, but `Save` (0060f4be) always writes a count of 0 (the `and` at
     0060f501), so a loaded game tries them again **[sure]**; neoee-29-end.ees holds none for
     an explorer the port, in the same game, knows to have tried three.

   **An airport's runway** **[sure]**: the way it runs (`+0x26c`, step 5's ninth word) is read from
   the file; nothing in the load works it out (00600e64 is never called: probed 2026-12-22). In the
   user's 52 saves the word of all 134 airports is the one 00600e64 gives for their tile. The
   port's writer left it 0 until then, so NeoEE landed the airplanes of any airport that faces
   another way from the north.

   A file at time 0 still takes its goals as orders, since the start gives its units their
   first actions. The original saves neither the blocker, the avoided tiles, the unreachable
   targets, the push, the active groups nor the goals' path attempts, so its own loaded game
   starts those afresh.

8. **Then the game is set up, as any file's** **[sure]** (since 2026-12-20, `game::original`'s
   `set_up`). Nothing from `CreateGame_0052599b` to the start asks the clock. The physics
   chunk's generator word is back before `CreatePlayers_0052f327` makes the players, so the
   draws of its first pass (the starting epochs replayed, `SetUpAtGameStart` 005bc173: each
   computer player's favorites) and of its second (each town's group made anew at the end of
   `EEPlayer::Update` 0055a091, three draws a point) go on from it. A save keeps no path point
   (none of the user's saved games holds one, whatever their towns), so `FindPatrolGroup`
   (004a6cb4) finds no group, and a patrol on a town's group does not resolve. Then
   `SetUpGame_0052e7c8`, over the records: the pending paths (the port counts what blocks each
   tile before them, whether or not any waits, since the patrols below search too), the players'
   passes (slot 36, or
   the AI's slot 55, which sends its pooled units off), the ratios,
   `CreatePatrolGroupsForUnits_0055c631`; and the start (`RestartLoadedGame_0065f4c6`). Until
   then the port gave a game saved in play none of it, and ended with the file's word, so a
   resumed game with a computer player or a town of two buildings split from the original at its
   first checksum. No recording of a resumed game exists yet to confirm it. A check against the
   file itself loads with `World::keep_as_saved`, which leaves this step out.

## 5. Where a unit stands **[likely]**, checked by data **[sure]**

`RTSUnit::Restore` (00628d9e) puts the saved tile into `+0x1c` and `+0x20` and nothing else.
`EEComplexUnit::Restore` (005e191d, from `LAB_005e5047`) reads, after the waypoints, a point
(zero in every campaign unit) and the transformation, and hands the transformation to the
physical model (`GEPhysicalModel::SetLocation`, the call right after `GETransformation::Load`);
`EEComplexUnit::Save` (005e6c29) writes the same pair back. So the transformation, not the
tile, is where a complex unit is **[likely: the argument Ghidra dropped from the call is read
as the transformation, the only value loaded just before it]**. Its translation (slots 3 and 7,
row by row) is in tiles.

Measured over the 20,779 complex units on the campaigns' maps **[sure]**: 16,258 stand exactly
at their tile plus half their class's `tile_size` on both axes (2,939 two-tile buildings at
+1.0, 18 three-tile at +1.5, 19 four-tile at +2.0, 3 six-tile at +3.0, every other one-tile
unit at +0.5); about 3,400 one-tile units stand elsewhere inside their tile; the rest are mostly
the world's `Camera Object`s, whose tiles say nothing of where they are, and a few buildings
and ships a fraction of a tile off. So the saved tile of a building is the lowest tile of its
footprint and the translation its centre, which is what the port's `footprint_corner` already
assumes. A plain unit (`EEUnit`) stores no transformation, and has no place but its tile:
`CreateUnitAtTile` (0061ed60) hands `NewSimpleUnit_00616776` the tile alone, the lowest of the
footprint as for a complex unit (a dying building's own tile is its debris's, `game::debris`),
so the port loads and writes it as the footprint's lowest too **[sure]**.

The original works neither out from the other, so a unit whose two disagree keeps both: on the
Napoleon map 93 units do (69 buildings half a tile off, 24 camera objects), and their tiles are in
the first checksum. The port keeps the file's tile (`Unit::kept_tile`) until the unit moves
**[sure: with it, every tile of that map agrees with NeoEE's dumps at ticks 175 and 231]**.

The port places a complex unit at its translation when that is on the map and on its
footprint's centre otherwise; 7,449 campaign units then stand off their tile's centre.

## 6. Writing a saved game **[likely]**

The savers mirror the loaders field for field: `EEPWorldHelper::Save` (0053feb8) writes the
teams (`FUN_0053ffe5`), then the same twelve scalars with the same widths in the order
section 2 reads them, then `FUN_005c2ce9` and `FUN_0064f6e0`; `EEUnit::Save` (00616ebf) writes
`+0x38`, then hit points over the maximum at the class object's `+0x144` (the unit's `+0x34`;
whether that object carries the player's upgrades **[gap]**), `+0x40` and a zero word;
`RTSUnit::Save` (00628e8e) writes the tile and the id (in that order from format 7 on).

The port does not know every field the savers write, so `game::original::save_players` writes
over the players chunk of the file the world was loaded from, as `scenario::rewrite` does it:

- each unit entry whose unit the world has: its tile (the footprint's lowest tile for a
  complex unit, the tile it stands on for a plain one), its share of hit points over the
  player's class maximum, and a complex unit's translation; `OFF_MAP` when held;
- each complex unit's record (`game::save_record`, the inverse of section 4's steps 6 and 7):
  its goal queues with the auto waypoints in them, path, action, timers, production, animation,
  flags, references and counters;
- a unit deleted since, or made anew under another id: its entry emptied (its class id and a zero
  byte), as the campaigns' own empty entries are, so no count changes. Until 2026-12-23 the entry
  of one made anew was kept beside the new one, and both came back (only over a file older than
  the original's own format, whose players are not written from the world alone);
- a unit the file lacks: the entry the original writes for a unit its class has just made
  (`game::save_fresh`, `scenario::fresh::add_units_as`, all of them in one pass), under the id
  the world gave it, the owner's serial counter moved past it, then placed and written as above.
  Until 2026-12-20 it was a copy of an entry of its class, and a unit of a class the file had no
  entry of was left out: in two minutes of play from each campaign scenario 328 units were lost;
- each player: stockpile, stances toward every slot in the game, the serial counter, and the
  tech tree whole (`World::saved_tree`, `EETechTree::SaveState` 005bc632). A file lists only the
  techs that had a state when it was written, so until 2026-12-20 a tech researched in play that it did
  not list was not in the save, nor was the count toward the next epoch.

`save_settings` writes the population limit, the wonders needed and victory allowed into the
world chunk in place; `save_clock` the tick as game milliseconds into the multiplayer chunk (the
same tick reads back while it is exact in an `f32`: below 335,544 ticks) and the generator's
state into its first word, so a game saved in the port resumes with the same draws. `scenario::
replace_chunks` writes the file again with those three chunks stored and the rest copied as they
were, packed.

An airplane's airport (`+0x1d4`) is written, and read back since 2026-12-20
(`World::restore_home_airports`; `ResolveReferences` 005e6024 looks it up beside the holder): an
airplane that waited in no queue came back with none. The reference `+0x1e0` is let go once its
unit is gone, or the load would strand and kill the unit that keeps it. A tilt that is not
its ground's (`Unit::held_tilt`: a push or a snapped facing left it) is in the transformation, for
a unit on the map and one held alike, and `World::restore_tilt` takes it up for a walker or a
vehicle on the map. Not kept: such a tilt of a unit held at the save, which the port writes and
does not read back **[gap]**. Since 2026-12-23 a goal at a body is kept, as `RepairPointers` finds
the dead by id too (0053b889, 006139e8), and so are the goals behind it; a unit held off the map
takes back its countdowns and its other plain words (`World::restore_held`: `Restore` 005e191d
reads them for every unit); and a container's set lists its dead whose bodies still lie there
(00613a5c).

**A reference of 0** names the world's first unit, gaia's, whose id is 0: the files write -1 for no
unit, and `ResolveReferences` (005e6024) and the goals' `RepairPointers` look every other id up
(0053b889), each only keeping a unit of the kind it casts to **[sure]**. Two words are none at 0 as
well, the reference `+0x1e0` and a heal's patient (00612d52), so those two forget the first unit.
The user's files hold no 0 in any of them but the gathering place `+0x1f8`
(`the_games_files_write_minus_one_for_no_unit`). Until 2026-12-22 the port read every 0 as none
and dropped such a goal, attacker or holder on load.

**Checked** on every campaign scenario played two minutes with its computer players and saved each
minute (`every_campaign_s_game_saves_whole`): every unit, its fields the record keeps, and every
player's stockpile, epoch and techs come back. And on the user's 52 saved games (`users_campaigns`): each written as it was loaded and
loaded again holds the same world field by field but for the searches in progress
(`every_saved_game_round_trips`), and plays on 300 ticks beside the world that was never saved
with the same checksum and draws in 49 (`every_saved_game_goes_on_after_a_save`). The other three
hold goals whose path attempts (`EEUnitGoal+0x18`) the load already counted, which
`EEUnitGoal::Save` leaves out, so the original's own game parts there too **[likely]**. Written in
the middle of play, every scripted unit on the map keeps its fields
(`every_game_in_play_keeps_its_units`), but a goal on a unit deleted since fails as section 4 has
it and the unit idles.

Each player's own records are written too (`game::save_player`): the statistics
(`EEPlayerStatistics::Save` 0055df33: 31 rows, each its highest value, its flag and its pairs),
the two air traffic controls (`EEAirTrafficControl::Save` 00543cf3: each airport in the order it
joined, its airplanes waiting to land and then those waiting to take off as pairs of id and 1 or
0, the control's room and its airplanes' size) and the herds (`EEHerd::Save` 0049ebf2), with each
member's mother, size and timers in its unit's record. A save written as it was loaded holds the
file's own records (`own_records_kept` in `users_campaigns`). The port keeps how often rows 13 to
16 rose and not their pairs, so a row that changed takes pairs made up at the present time that
rise as often, which is all `CountIncreases` (0055dd02) reads **[port]**. So are the upgrade
levels of every class the file lists a record for and the upgrades queued (steps 2, 3 and 18),
the events (23), the tribute records (21), the scenario variables (1), the result (4, 22), the war state (14, `+0xa28`) and the
elevation bonus and healing countdown (24). Hit points above the
class's maximum are a ratio above 1, which `ConvertLoadedRatios` (00616e4d) multiplies back
without a limit, and the port's loader and writer keep.
- **When the ratios are turned back.** Last of all: `SetUpGame` (0052e7c8) asks every player's
  units for it (`NotifyPlayersLoaded` 00531079, only for a game loaded from a file, the options'
  `+0x4fc`) after the players, their techs, the civilizations (`ApplyDeferred` 00521da5) and the
  variant have made each class's maximum what it was at the save. Until then nothing touches a
  unit's word: a tech's hit points raise the class and rescale no unit while the loading flag
  `DAT_00918e98` is up (`TechEffectChangeAttribute` 005ba67e, its case 6). The port converted as it placed a
  unit and then rescaled with the civilizations, so a Capitol saved whole under Tournament came
  back with 5000 of 3000, and other buildings likewise; `World::convert_loaded_ratios`
  now runs after the civilizations (`app::users_saves` checks every unit of the user's saves).

Everything else in a player record is the file's: the AI's plans and the groups are those of the
moment the file was saved, not of the world's present **[gap: whether the original accepts goals
that name units since dead is untested]**. A unit converted to another player stays in its first owner's list
**[gap: where the original keeps a converted unit]**. No real saved game has been written by the
original to compare against; the round trip is checked through the port's reader and loader on
all 37 campaigns (each as a saved game 90 s in, played a second, written, loaded again: the
clock, every living unit's id, place and health to a hit point, every stockpile).

**What a saved game the original accepts needs** **[gap: untested against the original]**.
Since 2026-12-21 every chunk but the effects of a file in the original's own format (0.231) is
written from the world and what the app holds beside it, and a random map needs no file at all
(section 12); only a file in an older format is still written over in place. The effects chunk
says that there are none.

**The savers ported so far [sure, checked by data].** Each writes the fields its loader reads,
in the same order and widths, so a field read and written again is the same bytes:

- the header (`scenario::header`; a saved game's name, description, players and date are its own,
  `BuildSavedGameDescription_005404a1`, `original_saves::headed`): `EEPSaveGameHeader::Save` (0053f67e) is `SaveHeader`
  (0053f69d: name, description, the two version words) then `SaveBody` (0053f6e6: the player
  names and date strings, `+0x4e4`, the game options, `+0x4e8`, the count and the chunk kinds,
  the seven texts by `SaveSevenWideStrings_005b571e`, `+0x4ec`). The options are
  `EEGameOptions::Save` (00525538): sixteen slots by `EEGameOptionsPlayer::Save` (005248d5: a
  word, the name, an `f32`, four words, three bytes), the ten words in `notes/players.md` 6's
  file order, eight flags, two strings, `+0x3fc`, `+0x409` and the last string (the loader
  reads it only from format 0.200). `RestoreBody` (0053f4ec) reads a negative kind count as no
  kind, and `EEGameOptions::Load` (0052501a) then puts the word at `+0x3ec` back to 0 when it is
  not below the count of the vector at `DAT_008d1f94`, and the game variant back to 0 when the
  variant list has no entry there (`GameOptions::check_loaded`). The vector at `DAT_008d1f94`
  is the starting resources (`notes/players.md` 6), so its count is the `dbstartingresources`
  records'. The app's start already puts a variant past the list back to 0 (`variant_factors`)
  and reads no starting-resources word from a scenario, so the check is not called yet;
- the checksum chunk (`EEPChecksum::Save` 0053d67e: the verbose byte, the count of 0x14-byte
  entries as a signed word, then each name and word), the generic word (`EEPTGeneric::Save`
  005398c9), the camera, and the environment with its storms (`EEEnvironmentManager::Save`
  005243ad, each storm by `EEEMStorm::Save` 00523b24) in `scenario::small`;
- the world chunk (`EEPWorldHelper::Save` 0053feb8) in `scenario::world::write`: each team by
  `EETeam::Save` (0052be02, a count and the player numbers), the twelve settings, the
  colour-string entries (`SaveColoredStringEntries_005c2ce9`) and the main form's two bytes
  (`SaveMainFormFlags_0064f6e0`).

- the multiplayer chunk (`scenario::physics_fields`): `RTSPhysics::Save` (00553593) and
  `EEPhysics::Save` (0054744b) write the fields section 3 lists in the same order. The byte
  `RTSPhysics::Restore` reads and drops is the physics' own `+0x2c`, which `Save` writes; the
  restore keeps the running physics' byte and restarts the timer when it is set. Then
  `EEPMultiplayerHelper::Save` (0053ead5) writes the eight words from the communications layer:
  a server's word from `PTR_00823b88`, a client's slot 2 and `+0xbc`, the layer's `+0x10` and
  `+4`, a server's `+0x1a0`, slot 2 and `+0x178`, zero where this machine's side has none. For a
  format below 0.0xd (major 0) it writes nothing at all;
- the calamities chunk (`scenario::calamity_fields`): `EEPCalamityHelper::Save` (0053d352)
  writes the count as a signed word and each calamity by `EECalamity::Save` (004a82ba), whose
  two ids are the units at `+0x44` and `+0x48` (their `+0x24`, or -1), restored into `+0x80`
  and `+0x84` and turned back into pointers on repair; then `EEContagionManager::Save`
  (004af749: the count, each contagion's calamity id, error 9 when the lookup fails) and
  `EEContagionHelper::Save` (004aeedf: the infected units' ids, `+0x1c`, `+0x20`, `+0x24`).

- the effects chunk (`scenario::effect_fields`): `EEEffectManager::Save` (004fc803) writes the
  next effect id, the count of effects marked to be saved (their `+0x2e`) as a signed word, each
  one's class code and its class's `Save`, then the ids of its vector at `+0x14`. Section 7
  lists the classes' layouts.

- the map chunk (`scenario::map_fields`): `RTSMap::Save` (00519136) writes the sides and the
  players' count, each tile row by row by `RTSTile::Save` (00519ff7: the elevation, the
  visibility block of `((K >> 1) + (K & 1)) * 4` bytes) and `EETile::Save` (00516d6b: the count
  of the objects `FUN_005f3b52` keeps, each by `EEDoppelganger::Save` 005f3ca1, a kind byte from
  the object's slot 0x30, the unit's `+0x24` and the player's `+0x45c`, and for a complex one
  `EEComplexDoppelganger::Save` 0040698f, which writes `+0x6c` whatever the format), then the
  terrain mesh (sides, terrain, vertices, the mesh's word); `EEMap::Save` (005138c9) ends with
  the default terrain, `+0x181730` and the colour set. The writer asks a `Source` for each cell
  in the file's order, so a world can supply it as well as a file.

- the scenario chunk (`scenario::triggers::write`, `notes/scenario-triggers-format.md` 8):
  `EEScenarioManager::Save` (005a4aca), with the dialog messages waiting to show
  (`SaveDialogMessages_005a5d42`).

- the players chunk (`scenario::players_fields`, `scenario::computer_fields`):
  `EEPPlayerHelper::Save` (0053f1b4: the count, `+0x1c`, `+0x18`, then each player's kind and
  save, error 9 with no players), `EEPlayer::Save` (0055aaa8) with `RTSPlayer::Save` (0055fdc0),
  every unit by `RTSUnit::Save` (00628e8e), `EEUnit::Save` (00616ebf) and `EEComplexUnit::Save`
  (005e6c29) with its goals, and a computer player's managers, tuning and closing scalars
  (`EEComputerPlayer::Save` 0043ded9). Each record is described once and read and written by the
  same code (`scenario::persist`: a `Field` persists itself through a reader, a writer or a
  measure), so a record read and written again is the same bytes and a record built from the
  world writes in the layout the loader takes. Lists borrow their bytes when read and are encoded
  into a caller's buffer when built. The note's tuning block string (section 4 of the players
  note) has 151 letters for 574 bytes; the loader reads 570, laid out as a byte, 109 words, nine
  bytes and 31 words, which the byte-for-byte test confirms on every computer player.

Every header and every chunk, all eleven kinds, in the 37 campaign files and the user's 52
saved games is written back byte for byte (979 chunks), the 15 calamities in play, the 451,438
doppelgangers and 61,619 effects among them, and the file assembled from them reads back the same
(`crates/scenario/tests/users_savers.rs`). Every empty string in them is stored as a length of
1 and a NUL, which is what `UString::Save` writes for an empty string.

**Round trips of the user's saves.** Each of the user's 52 saved games loaded, written over
itself at once (`save_players`, `save_settings`, `save_clock`) and loaded again into a fresh
world gives the same world, field by field (`game::save::compare`,
`every_saved_game_round_trips` in `crates/game/tests/users_campaigns.rs`). Two differences
were the port's and are fixed: the generator, which the port put back before placing the units
and so left 10 to 744 draws ahead of the file (step 1 of section 4 now puts it back last), and
a carrier's resource type with an empty load (`+0x38` outlives the drop-off: the reader keeps it
whatever the amount, `restore_resource`, and the writer writes the unit's type once it has
carried, `resource_of`).

**A save changes the game it is made in [sure, read and confirmed by a second reading].** Every
peer writes a network save (0x64, `SaveGameFromMessage_004b890f`, the automatic saves too), so
what `SaveGame` (00540aca) changes on the way is part of the game. Of the `Save` methods it
reaches, three write fields of the living object that later play reads, and the port makes the
same changes (`game::saving`, `World::game_saved`, called by every save the app makes and where
the network client takes the request, before the next tick):

- `EEComputerPlayer::Save` (0043ded9) clears `+0xef6`, so the next `Think` (0043f91a) times the
  plan again, `now` + attribute 68, after the resource centers and before the war state: a plan
  about to fall due waits its whole interval;
- `EECPCivilizationManager::Save_0046dc72` sets `+0x74`, so the next update (0046e2c7) takes its
  own time as the building counts' and they wait 30 s more;
- `EEUGGather::Save` (00611268) clears the modes `+0x40` and `+0x41` of a gather goal, at any
  place in its queue, whose resource is none or out of the world (`RTSUnit+0x2b` clear): the goal
  then leads to its storage.

`EECPWallManager::Save` (00499a82) would end a plan whose route is not found yet, but the
planner's query asks for no slices (the last argument of 004a1681 is 1) and so is always done.
`EEPCalamityHelper::Save` (0053d352) rewrites each calamity's `+0x80` with the target id it
already holds, and `EECPMilitaryAidPackage::Save` (004812a5) keeps a town's point nothing else
reads. No draw of the synchronized generator is made. One limit: a building's rally goal
(queue 1) is not cleared; the port decides a trained unit's goal from the resource as it is
then, so this shows only if the original's pointer to a resource outlives it there
**[unproven]**.

**Unit entries from the world alone [likely, measured on the user's saves].** `World::save_entry`
(`crates/game/src/save_entry.rs`) writes a unit's whole entry of the players chunk from the world,
taking no byte of the file it was loaded from: the fresh entry `World::fresh_entry` builds for a
unit of its class (`RTSUnit::Save` 00628e8e, `EEUnit::Save` 00616ebf, `EEComplexUnit::Save`
005e6c29), then the tile, the share of hit points (the integer over the owner's maximum,
`stats+0x144`, so the world must be loaded with its civilizations as the app loads it), the
resource and the complex record (`World::save_record`). `users_unit_entries` in
`crates/world_builder/tests` compares it with every present entry of the 52 saves and the NeoEE
saves, field by field and byte for byte. Six things the port did not keep and now does:

- the bob phase (`+0x220`), which `Reset` draws for every complex unit made, a walker's and a
  gate's too, and which the file keeps for them all. An airplane's and an air animal's word is
  their roll: their flight entries clear it (Taxi, Climb, Fly, Descend and Brake, Circle,
  WaitForLandingClearance, CircleAirTrafficController and ContinueToTaxi off a carrier's deck;
  `EEUCAirplane::EnterAction` 005fbba0 and `EEUCAirAnimal::EnterAction` 005fa9f2), so every
  eagle (class 327, read before as a fish) in the user's saves holds 0
  (`World::clear_roll`). A loaded file's units now take the file's phase, as `EEComplexUnit::Restore`
  005e191d reads `+0x220` in every version's branch, where before they kept the phase drawn
  as the port made them. Ships and helicopters move by it (`EEPMNaval::virtual_2` 0054ecf5,
  the helicopter's bob), so a scenario plays otherwise from its first tick: four campaign
  scripts written before it no longer win (Changing of the Guard and Jewel in the East, by the
  ships' and helicopters' phases; Warriors from the Sea and Operation 'Sea Lion', by the
  ships' alone, measured 2026-12-21 by restoring each in turn);
- the speed floor (`+0x21c`): `SetSpeed` 0054a55b writes `max(speed, stats+0xbc)`, and
  `stats+0xbc` is `min(stats+0xac, stats+0xa8)` set once from the class (00627942), so
  technologies never change it: the plain class, not the player's upgraded one;
- an ended contact's point (`+0x118`, `+0x120`): ending a contact sets only `+0x214` to -10000,
  so the point of the last contact stays and is saved (the port's own format, version 284,
  keeps it as `contact_points`);
- the number of goal queues (00620eed): 4 for object 0x42, 2 for objects 0x7e and 0x7f and for
  every unit whose class (`+0x4b4`) is a building (2) or an airplane (3), else 1;
- whether a unit takes commands (`+0x335`), which a death clears (`PlayDeathEffects` 00620122);
- whether it was made as a copy (`+0x343`, step 12's first byte): `CopyFrom` 005e979b sets it on
  the unit `ReplaceUnitForNewOwner_0062f2e5` builds (a change of owner, a tech's upgrade, a
  gate's part), `Reset` 005ecd26 clears it, and only `EEHerd::RestoreAfterLoad` 0049e6df reads
  it (`Unit::copied`, version 284's `copied_units`);
- an attack goal's attacker (`+0x2c`, the field read as its "group"): `EEUGAttackUnit`'s
  constructor 0060ad45 keeps the unit it is made for, and `RepairPointers` 0060b3ee looks it up
  to count the owner's attack goals (`crate::war`). Every attack goal NeoEE saves
  holds the id of the unit whose queue it is in: a unit's own, a building's rally and an
  airport's commands alike. The port wrote -1 in those two until 2026-12-23: NeoEE loads such a
  goal with no attacker, uncounted (0060b3ee), and crashes if it writes an out-of-sync dump of
  it (0060af9a);
- the place of a unit off the map (aboard, in a garrison): its transformation's x and y are -10000,
  the height kept, since `TakeUnitOffMap_005ef8a8` moves it by 005f033a, which writes tile and
  transformation together. The port wrote its carrier's place until 2026-12-23, and NeoEE kept that
  place after a load, so whoever asked where the unit stands (a medic on its way, a group's walk)
  got a point on the map and the port the one off it;
- the axes of a resting unit's or body's transformation (`Restore` 005e1b48), whole: `UMArcTan2`
  reads several yaws back as one, so the port loads the yaw whose sine and cosine are the file's
  (`World::restore_axes`). A leaning unit's pitch and roll
  are found the same way from the third row, which the yaw does not enter (`tilt_of_axes`). An angle's sine and
  cosine round to their entries apart, so angles a few last places either side of the halfway points between
  entries are tried too. By a roll read
  back one step off, an airplane sent at a soldier turned otherwise 276 ticks after the load. By the yaw read back alone, a citizen went 0.00007 tiles beside
  NeoEE's place at a horse's body and took another turn 500 ticks later. A unit that
  has since turned to just the heading the file's axes read back as is written with the axes it
  turned to (`World::save_pose`), as NeoEE writes the matrix it holds. Where no angles make the
  file's axes, the unit keeps the nine numbers themselves (`game::file_axes`) **[sure]**: the
  scenario editor turns units by sines and cosines of no table, and tilts camera objects
  (class 359), whose class leans no way. In the user's 37 campaign scenarios some 12,000 units
  have such axes: most level and apart by 0.00002, 1,126 of them camera objects tilted where the
  port had them level. The original writes
  the matrix again only in `CommitTransformation_005f043b`, `FUN_0063854f`, the flying and
  swimming models' steps (0054a6da, 0054ab8f, 00550b88) and a building's collapse (0054bf34), so a building keeps the
  file's until it falls. In NeoEE's memory, over 50 seconds of a campaign scenario played as a new game
  (2026-12-25), the file's numbers stood unchanged in every unit that had not moved, and one
  that stopped had the tables' instead;
- a herd animal's herd (`+0x200`, step 10's third word): `EEComplexUnit::Save` writes the
  herd's id (`+0xf6`), 0 for none (`World::save_member`);
- a body's reload countdown (`+0x2a0`), which `Restore` reads for the dead too: the port's
  body kept the class's reload from its making (`World::restore_kept`). So its target scan
  (`+0x2ac`) and its action countdown (`+0x2b8`), since 2026-12-22: an animal's scan is millions of
  milliseconds, above the 60,000 past which a unit threatens no tile (`IsResourceSiteThreatened`
  004660b9), and read as 0 a dead hippopotamus kept a computer player's citizen from a berry bush;
- the signs of a level unit's zeros: `SetOrientationYPR(yaw, 0, 0)` (`lle` 100472d3) makes
  the third column `−s(0)·s + (−s(0)·c)·c(0)`, −0 when the yaw's sine and cosine share a
  sign, which `crate::turrets::level` wrote as +0 (`crate::models::oriented` now makes it). A
  unit at a yaw of +0 keeps the identity it was made with, all +0, as neoee-30's Town Centers
  at tick 40 hold it **[likely: the port does not keep whether a unit was ever oriented]**;
- a gate's orientation (`+0x270`, step 8's word after the colour): its build and
  `EEUCGate::virtual_8` 00601fc5 set it on each of its five parts, 1 to 4 as
  `World::gate_orientation` reads it from the posts' tiles.

Measured 2026-12-21 over the 260,976 entries: 190,377 byte for byte, from 172,991. What still
differs and why, for the fields that play reads:

- the last attacker (`+0x1dc`, 9,707 entries): every one names a unit the file does not hold.
  `ResolveReferences` 005e6024 looks the id up (`LookUpObjectById_0053b889`) and keeps none
  when it finds none, so the original's own load drops it as the port's does, and a save after
  that load writes -1. In play the reference is counted and outlives the unit, as the port's
  id does;
- path lengths and waypoints (48,453 lengths): a unit whose path search waited asks again as
  the game is set up (`ReissuePendingPaths_004a3136`, `World::reissue_loaded_paths`), so its
  lengths run from where it stands, as the original's do after its load; and a unit with a goal
  and no waypoint in the file has the path its order planned **[port: the original plans it at
  the script's next ask]**, which only a save on the load's own tick would show;
- animation frames (18,517): the set-up replays each player's starting epochs
  (`SetUpAtGameStart` 005bc173), whose graphic effects carry every unit of a referenced class
  into the new graphic's animation by its share of the old (`FUN_005ba3d6` →
  `FUN_005f1463`, `World::keep_place`). A gatherer's frame of the file's graphic, read against
  the class's first graphic, comes out at the end of the animation, in the original's load as
  in the port's;
- the transformation's last bits (about 7,500 entries a column): a walker's matrix is the
  original's live state, composed over its turns; the port keeps the yaw and rebuilds it.

What no world holds: a goal's id (`+0x14`) comes from a counter (`DAT_009424d8`) that its
constructor 006283ab raises and only a load sets, never a new game, so it carries the history of
the whole process and two NeoEE machines in one game differ; the goal's time made (`+0x10`)
and resumed action (`+0x8`) go with it. The transformation (`+0x88`) is kept live by the
original and composed over many turns; the port recomputes it from yaw and tilt, so its last
bits differ until the port keeps the matrix as state.

**Projectiles in flight [sure, checked by data].** The original's projectiles are complex units
with records in the players chunk (2,416 entries in the user's saves); the port flies them as
`World::shots` and keeps what is left of a ground shot as `World::remains`, outside the unit
table. `crate::shot_entries` turns each record into the shot or remains the original's restore
leaves, and writes each shot and remains back as `EEComplexUnit::Save` (005e6c29) writes it,
from the world alone over a fresh entry of the projectile's class (`scenario::fresh`).
`world_builder`'s `users_projectile_entries` writes every projectile entry of the user's saves
again from the loaded world: 58 are the file's byte for byte (the rotting remains, which hold no
goal), 2,353 differ only in their goal's id, time made and `+0xc` (above: no world holds them),
one names as -1 a target the port's restore holds dead, and 4 hang in the air (below).

What the records hold, by action (`+0x1e8`'s id, written before the goals):

| Action | Records | Goal | `+0x260` animation | `+0x264` physics |
| --- | --- | --- | --- | --- |
| Advance (10003) | 2,281 + 7 missiles | AttackUnit (1,906) or AttackGround (375) | 13 | 0 |
| SelectNewTarget (14000) | 31 | AttackGround at the dead target's tile | 13 | 0 |
| Dying (6000) | 39 | AttackGround | 4 | 2 |
| ResourcesRotting (6001), UnitRotting (6002) | 35, 23 | none | 5 | 6 |

The fields that vary: the launch point (`+0x10c`; 0 for a missile, which keeps the facing
`CreateUnitAtTile` 0061ed60 gives, π, as its orientation), the course (`+0x188` yaw and
`+0x18c` angle, the second orientation), the transformation, the place before the last move
(`+0x118`, the motion's point), the launcher's class (`+0x1c0`) and id (`+0x1e0`), the launcher's
body height (`+0x210`, copied from the launcher's `+0x15c` by `LaunchProjectile_0062028b`), the
speed (`+0x238`) and the speed's floor (`+0x21c`, which `SetSpeed` 0054a55b keeps with it), the
bob phase `Reset` drew (`+0x220`), the rot timer (`+0x2a8`), the kills (`+0x332`: a projectile
counts the units its blast fells), the tile, and the goal: the target and its tile
(`EEUGAttackUnit+0x30`, `+0x34`, `+0x38`; `Save` 0060b4b6 writes -1 for a target under one hit
point), the attacker (`+0x2c`, the projectile itself), or the ground's point. The ground point
SelectNewTarget's entry (00607b11) pushes for a dead target is the corner of the target's tile
(its `+0x1c`, `+0x20` as floats, not the centre) at the tile's stored lowest height (`+0x10`).
Everything else is the fresh unit's.

What a load leaves, as the original's does [sure, from the code and every record]:

- The flight's milliseconds (`+0x28c`, a ballistic projectile's time aloft and a missile's boost)
  start again at 0: `Save` writes them as a ratio of the stats' `+0x130`, which is 0 for every
  projectile class, so every record holds 0.0, and `ConvertLoadedRatios` (005e5e7a) multiplies
  it back to 0. A ballistic projectile so flies its arc again from its launch point
  (`EEPMProjectile::UpdateMovement` 00550695 places it from `+0x10c` and `+0x28c` alone), and a
  missile has no boost left. **A game loaded with projectiles in the air therefore does not go
  on as unbroken play would, in the original as in the port**; what holds is that a game saved
  and loaded again goes on as the first load did (`users_campaigns`'
  `every_saved_game_goes_on_after_a_save`, and `every_game_in_play_goes_on_after_two_saves` for
  a save made in the middle of play, with the port's own projectiles in the air).
- A missile's goal point (`EEUGAttackUnit+0x20..+0x28`) is 0: the restore's constructor
  (00628755) clears it, and neither `Restore` (0060b38a) nor `RepairPointers` (0060b3ee) sets
  it; only the tile is read, set from the target when both its words are 0.
  So is that of a building's rally to an attack, whose goal never runs: a unit it trains after
  a load comes out toward the map's origin and faces it, where before the save it came out
  toward the target (`UpdateProduction_00624df8` asks slot 10 at 00624fd2; `Rally::Attack`'s
  `loaded`). NeoEE's horseman of sea game 4, saved at 12,000, does at tick 1,193 after the
  load.
  A building's rally to a gather keeps its point (`+0x20`), but names no resource when its own had
  left the world as the game was saved (`Save` 00611268 writes -1, `RepairPointers` 00611117 takes
  it as none and does not fail). A unit trained after the load comes out toward the point and walks
  there; a citizen takes the goal (`Clone` 0060fb02 keeps the point) and starts with
  FindNewResource (4006, goal slot 0x30, 0061058d). Seen in a player's own late game that NeoEE
  saved, 1,513 ticks after its load.
  The same holds of the attacks an airport's queues hold (`Unit::loaded_commands`), for the units
  that take them as they are trained. A building converted or rebuilt holds clones of its rally
  (`CopyFrom` 005e979b at 005e9f92, goal slot 4), and the clone's constructor (0060b017) sets the
  point again from where the target stands.
- The speed `+0x238` is the level share of the launch speed: `InitializeFlight` (00607e2b)
  stores the cosine of the solved angle times the launcher's stats' `+0xc0` (`FUN_0054a55b`),
  which `SetRange` (0062814d) sets from the range: a dropped projectile's class's maximum
  velocity, any other `sqrt(acceleration × range / (2cos²45°))`. The movement reads `+0xc0` anew
  at every update, so only what is left of a ground shot reads `+0x238` (it sinks at it).
  **[sure, checked by data]** Of the 2,279 arrows and shells in the air in the user's saves
  (Advance) that the port keeps, 2,268 carry exactly the port's launch speed for their
  launcher's class as the loaded world has it for their owner (civilization powers and upgrade
  levels both), so the port launches at the original's speed. The other 11 are one volley of one
  player's archers (class 187) at range 13.5 where the class now has 15: its owner's queue for
  the class had moved on to its first hit-point level (40,000 ms, `dbworld` row 66), 39,531.25
  ms left, so the second range level (+1.5) landed 468.75 ms before the save, while they flew.
  The load takes the launch speed back from the record (`+0x238` over the cosine of the angle),
  not from the class: the port gives the civilizations' powers after the units
  (`world_builder::scenario_game`), and an upgrade may have landed since. Taking it from the
  class at that point gave a speed whose square was 13/15 of the record's for 1,030 records, a
  launcher's range without its civilization's +2; the movement never read it.
- `RepairPointers` raises the war count of the projectile's owner for each attack goal whose
  target it finds (no family test), and the goal's end lowers it for a target outside the herds
  (`crate::war`).
- Each projectile takes its place on the world's list as the file is read, among the units in
  the file's order (`RelistUnitsAfterRestore_005313d6`), and its place on the start's active list
  by its tile and owner among them (`World::order_start_list_with`).

**Left hanging [sure].** A projectile whose attack goal names no unit (its target saved dead, -1;
4 records, in two of the user's saves): `ResolveReferences` (005e6024) clears its queue and puts it
in Idle (5000) with physics 3, where projectile.tai has no transition, so it hangs in the air for
the rest of the game and counts in the checksum. The port keeps it so
(`game::remains::HANGING`). NeoEE's own load of its neoee-31-auto, run in the emulator, has two;
with them left out, as the port did, every checksum after the load was 130 short.

**A projectile whose launcher is gone [sure, by NeoEE's own load in the emulator].** Its reference
`+0x1e0` is its launcher. One that names a unit the file lacks strands the projectile as any unit
(005e6024): `KillStrandedUnits` (00557585) kills it before the first tick, with no hit points, and
queues it for delete, and the port keeps such a projectile only until the first tick, with no hit
points. The original's own saves name a launcher long gone, for the projectile holds a counted
reference (005e6c29), and since 2026-12-23 so do the port's (`shot_entries::launcher_written`); an
explosion's launcher is itself (006239d1). Before, the port wrote none for one gone **[sure, read
from the code, not tried]**: NeoEE leaves such a projectile no launcher and flies it on, and
`FindReplacementTargetNearOldTarget` reads through it unchecked at a wall of its region cell
(0061f9f9), which closes NeoEE.

**Two more things a load does [sure, by NeoEE's own load in the emulator].** `ResolveReferences`
starts again an animation the file holds at or past its end. And a location goal past the map's
edge, as a member of a herd leaving the map has (`game::herd_leaving`), is kept: the port dropped
it, and the animal took another.

`cargo capture replay CAPTURE --save SAVE` writes the same entries from the world the recording
brought to the save's tick (`capture_records::units_alone`): of NeoEE's neoee-29 save at its end, 502
of 551 entries are the save's byte for byte (510 since 2026-12-21); what differs is the goals'
ids and times, the walkers' kept heading, a Town Center's state word and one production.

**The small chunks from the world alone [sure, checked by data].** `app::original_saves` writes
the world, multiplayer, environment, calamities, checksum and generic chunks from the world and
what the app holds beside it (`Beside`: the zoom, the chat log's lines with their kind, colour and
time, `chat_history::Marks`, the main form's two bytes and this machine's physics), not from the
file the game started from, and `save_over` uses them for a file in the original's own format
(0.231; an older file's chunks are still written over in place). `app::users_save_chunks` loads
each of the user's 52 saved games and NeoEE's four (`game/saves/neoee-*`) left as saved
(`Sim::keep_as_saved`), writes each chunk from the world and compares it with the file's, field by
field:

- the world chunk (teams in the world's order, the twelve settings, the chat lines, the form's
  bytes) and the generic chunk agree byte for byte in all 56;
- the environment agrees in all but `+0x50`, which the constructor (00523ffc) never sets: the
  original writes whatever its memory held there (one save holds an arbitrary word), so the port
  writes 0 **[sure: unknowable from any world]**;
- the multiplayer chunk agrees in the generator (every file saved past time 0), the clock, the
  area effects' beat, the civilization timer's flags and the end. It differs in the rate and all
  the step derives from it (`+0x50`, `+0x54`, `+0x58`, `+0x88`, `+0x8c`, `+0x98`): the original
  restores the file's rate (14 to 44 in the user's saves) and the port's world goes on at its
  standard 20. This does not change a resumed game: every physics tick is granted by a
  communications tick, and each communications tick sets the rate from its rate byte
  (`RTSPhysics::SetRate` 00553663, `notes/world.md` 6.5) before the ticks it grants run, so the
  restored rate steps no tick of the original's. The port's network client takes the same byte
  (`World::set_rate`), so what it writes is the host's rate of the moment, as a NeoEE peer's
  file holds it **[sure for the order]**. A single-player game's rate is its own server's, which
  is not a save's question. The rest is the machine's own and cannot come from a
  world: the timer's run count (`+0x5c`), the two `timeGetTime` stamps (`+0xa8`, `+0xac`), the
  physics tick (`+0x80`, which counts the editor's ticks too), the counters `+0xb4..+0xc8` and
  the eight communications words;
- **which of those counts two peers share.** The physics tick (`+0x80`) and the ticks run
  (`+0xb4`, "Dumped on PT") are restored by a load and go up by one a physics tick
  (`EEPhysics::Update` 00546c63), so every peer holds the same, and the port writes the file's
  plus the ticks it has run since. The eighth communications word is the physics tick again (the
  server's `+0x178`, the only one of the eight `EEPMultiplayerHelper::Restore` 0053e982 puts back).
  The interval (`+0x54`) is the rate byte's: byte 15 gives `floor(1000 × 1.0f/15)` = 66 ms and 14
  whole ticks a second. Only the checksum reads the physics tick (`notes/parity.md` 7.9), and
  only the timer reads the interval **[sure]**. The timer's run count (`+0x5c`) is each machine's:
  it starts again at 0 whenever the timer does (`RTSPhysics::HandleMessage` 005534f8), and
  counts every turn of the timer's loop, one that waits for the network with no physics tick to run
  included; the port writes the physics ticks since the load. The host's file and the port's
  of one moment (2026-12-23, 9,113 ticks after a load at 76,636) had shown 85,749 against 101,104,
  because the port read the loaded file's clock again at the network's rate of the moment;
- the checksum chunk differs in 52: its word sums each player's unit count (`+0x460`) and
  population (`+0xb10`), which the port's players do not hold as the file does (see
  `every_saved_game_keeps_the_checksum_of_its_players`); the players chunk's lane owns them;
- the calamities chunk differs in 14 of the 15 files with calamities: the target and caster ids
  (`+0x80`, `+0x84`), which the original's load leaves without their pointers
  (`game::calamity_restore`), so its own save right after a load would write -1 as the port does
  **[likely]**; and two things the port does not keep and must: each calamity's handle (`+0x78`,
  4 to 29 in the files, which the port numbers by its place in the list) and the rectangle, second
  point and `+0x58` that the port writes as zeros (`game::calamity_save`) **[gap]**.

**What a load drops [sure, by the records].** The original's unit records carry no repath
state: the avoided tiles (`+0x194`) and the sidesteps are not among the fields `EEComplexUnit::
Save` (005e6c29) writes, so a load from an `.ees` file starts every unit without them, and the
port's loader (`game::original::load`) reads none either. Only the port's own format
(`game::save`, the sidesteps and avoided words) keeps them, which a LAN game resumed from the
port's own save (`app::lan_saves`) still does **[gap: until LAN games save as `.ees`]**.

**The effects chunk is each machine's [sure for the gate, likely for the rest].** Every
effect the manager saves is made by a creation function that returns at once when the effect
record's `+0xe4` is above the Effect Detail option (`DAT_0091941c`: `004fae07`, `004fb4df`,
`004fb6d4`, `004fb842`, `004fbb11`, `004fbb82`, `004fbc68`, `004fbd2a`; `notes/interface.md`), and
`004fbec4` sweeps running ones when the option falls. The option is each machine's video
setting, so two peers of one game at different detail hold different effects and write different
effects chunks, ids and the next id (`DAT_008d26b8`) included. The effects update in the physics
tick (`EEEffectManager::Update_004fc94e`, `notes/parity.md` 5), and of all the kinds the
simulation is known to read one, the Farms' (below). So the others cannot be held in the
deterministic world (a world that depends on a machine's option is not lockstep's). A port peer
keeps those of the file it saves over while the units they name are there
(`app::original_effects`) **[gap: the app's own effects hold neither the original's ids nor
every saved field, and are not written]**.

**A Farm's effect is the simulation's [sure].** `EEE3DFarm` (code 0x29) gives its Farm the mesh
a shot meets, and nothing but the effects chunk gives a loaded Farm its effect, so a Farm the
chunk does not list has no stalks for the rest of the game (`game::farm_effects`: the lab's
scenario 120012, whose file lists none). Every Farm in the user's 52 saves and in the campaigns'
scenarios has its record: template 67, the sector of ten tiles under its middle, the Farm's id,
the effect's own, the frame at its middle with the ground's height and radius, the footprint, its
middle, whether its stalks still wait to grow (`+0xb5`, 1 while it is being built) and a byte
of 0. The port writes one a Farm from the world
(`World::farm_effect`), and as it loads a file leaves the Farms it does not list without.
Of 1,258 records in ten of the user's saves, 1,257 come out bit for bit; one Farm's height is
0.000016 of a tile off (the port's 0.408232, the file's 0.408248), and why is not read **[gap]**.
Only drawing uses it.
Until 2026-12-23 the port wrote none for a random map and copied the file's list otherwise, so
in its older saves the Farms have none, for it as for NeoEE.
No other kind of effect reaches the simulation **[likely]**. The effects' code (004d8000 to
004fb3ff) never takes the synchronized generator: its random calls use one of their own (0x8d2638,
through 004f8c48, 004f8c62 and 004f8c9c). Of the 1,095 functions it reaches by direct calls, only
SetModel (005f010d), from the Farm's `Update`, changes a unit. The virtual calls in the `Update`s
are on the effect itself or on another effect it made, but for the Farm's; those of the helpers
they call were not all followed.

**A random map saved in the original's format [port, checked by the port's reader].** A game
with no file behind it (a random map, alone or on a LAN) is written over a file made from the
world (`app::original_saves::fresh_source`): all eleven chunks in the original's order, the map
flat at the world's sides under the generator's seed (the generic chunk), blank players, an empty
triggers chunk (`editor::triggers::empty_chunk`), the Farms' effects, and the world, multiplayer,
environment and calamities chunks from the world; then the same writers as a scenario's fill it
(the players and their units by `save_fresh`, the map's terrain, heights, counters and
doppelgangers from the world, the header's names and date, the camera). It passes the original's
check (section 9) and resumes in the port with every living unit
(`a_random_map_saves_as_the_original_s_and_resumes`). A LAN game also keeps the port's own save
beside it, which its room resumes from. Its header and map are then made as the original makes
them (below); not yet the original's: the effects (none) and the lobby's ping grade **[gap:
whether NeoEE loads it is untested on a live machine]**.

**A saved game's header options and words [sure, checked by the user's saves].**
The description is "No game description provided." with its full stop (008ab41c), the same in every
saved game; the port left the stop out until 2026-12-25.
`BuildSavedGameDescription_005404a1` copies the world's options (`DAT_00918410`, assigned by
`FUN_00524b8f`) into the header, so a random map's header is the game's set-up as it started
and as play has changed it, not the lobby's last word (`app::save_options`):

- each of the sixteen blocks (`EEGameOptionsPlayer::Save` 005248d5) holds its kind (`+0`: 0 a
  computer, 1 a person, 2 a person who watches or a player out, 3 open, 4 closed), its person's
  name (a computer's is empty; the players chunk names it), the lobby's ping grade (`+0x1c`, 0,
  or 0.2 for some joiners in the user's saves) **[port: not kept by the set-up, written 0]**, its
  index, colour, team and starting citizens (the combo's entry plus one), and three bytes:
  `+0x34` the block this machine plays (each machine's own: NeoEE's save of a game with the port
  marks NeoEE's block), `+0x35` ready and `+0x36` free (open or closed; such a block has no team
  or citizens). Ready is 1 for every person of a game from a WON room, the host too: the host sets
  it in the block of each one it lets in (`EEHost::HandleClientConnectionRequest` 004c26ff, at
  004c2c29) and sends that block to everyone. Alone it is 0 for everybody: the set-up screen fills
  its blocks with 1 (005d817a), but its own server resets all sixteen as the person connects and
  takes the person's from the request, which is 0 (004c26ff; 004c3b12). A game resumed from a file
  keeps the file's bytes, as NeoEE's saves of a resumed game show. The port wrote 0 for a room's
  people until 2026-12-25. The blocks past the lobby's eight are closed. A LAN room's
  hand-over closes the open seats too (`EELobbySlotToPlayer` 0067d613, every peer from its own
  copy of the room), so only a game alone can have an open block; the port wrote a room's open
  seats as 3 until 2026-12-25;
- the colour of block `p - 1` is **player `p`'s**, whatever seat the block is: at the end of a
  new game's set-up (0052e7c8, `+0x4e8` 0 and `+0x4ec` below 0x99, which `Reset` 005258aa zeroes
  and only a loaded saved game sets) it becomes the first `dbcolortable` record with exactly the
  player's three channels (004d063f). The lobby itself leaves a computer's colour 0, and with a
  gap among the seats a closed block gets a later player's colour. Every save the original or
  NeoEE wrote agrees with its players chunk; the port wrote the lobby's colours until
  2026-12-25;
- the ten words are the speed, the game type (0, a random map), the variant, the size, the
  starting epoch **as drawn** (never the lobby's 14, random), the ending epoch, the resources,
  the population limit, the wonders and the difficulty; the flags victory, locked teams, locked
  speed, revealed map, cheat codes, recording, custom civilizations and the network game
  (`+0x408`, `DAT_00918c24`: 1 on a LAN, 0 alone); the strings, `+0x3fc`, `+0x409` and the last
  string are empty or 0;
- a player put out (`MarkPlayerOut` 0052e2b7, by defeat or victory) has its block rewritten
  with kind 2 by `FUN_00531233`, which copies the block at `DAT_009183d8 + 0x38·p`, block
  `p − 1` of the world's options, whatever seat it holds: in `neoee-31` both people won, and
  both blocks are 2. Every save marks those blocks, a scenario's too;
- `+0x4e8` is the players in use with the world (`DAT_00918e8c`), and `+0x4ec` is
  `WriteSaveGame`'s second argument, `TMGetTime`: the millisecond clock of the machine that asked
  for the save. Over a network that is the host's, which its request carries (0x64 `+0x18`), so
  every peer's copy holds the same word and the room can tell that a joiner's copy is the host's
  (`notes/neoee_host.md` 12). The loader of the chunks does not look at it.
  `+0x4e4` is 0.

This matters beyond the look: the original's room resumes a saved game from these blocks
(`lockstep::original_room::saved`, `EELobbySetGameOptions` 0067eea4) and seats its people by
their kinds and the free bytes (`lockstep::original_lobby::file_players`), which the blank
header (sixteen closed, free blocks) could not seat. `random_map_saves_hold_the_options_their_set_up_gives`
rebuilds each of the user's random-map headers from the set-up it describes, field for field.

**A random map's map chunk [sure, checked by the golden maps].** The original's random map
leaves in the mesh what the map chunk then keeps (`world_builder::map`, `app::original_map`):

- each tile's variant is its water byte: 0 dry, else 1 with the bits of its dry neighbours
  (`ApplyHeightsToMesh_0066f59d`, `GETerrainMesh::ComputeShorelines` 10038e18;
  `world_builder::map::shoreline`), recomputed from the heights as they stand: all 51,520
  tiles of each golden save match, and every random-map save but four tiles of one late save;
- each tile's terrain is its mesh entry's, the last tile painted over it or a cliff face
  (`random_map::paint::show`), not the tile's own paint;
- each vertex's colour byte is the colour set painting gave it last (`FUN_00512dfb`, only at or
  above `−k`), else its water colour (`SetWaterColorSet`), picked by the colour noise
  (`view::scene::vertex_colour`): vertex `(x, y)` takes the colour of whatever wrote entry
  `(x − 1, y − 1)`, and on the diamond's edge the last tile the painter reached, dry tiles
  before water ones. All but 0 to 10 of each golden save's vertices match; the rest are corners
  on the edge that a later repaint reached **[gap]**;
- the mesh seed is `TMGetTime` in `GETerrainMesh`'s constructor (and `EEMap`'s reset,
  `FUN_005123b3`): each machine's own, so the colour bytes are too, though made by one rule.
  The port writes the seed its scene draws with;
- the default terrain is `DAT_008d1fd0`, the first `dbterrain` record with a name and a slot
  (2), `+0x181730` the script's `MapCharacteristics`, and the cliff record the id its
  `CliffTexture` names (`SetCliffTexture_00513923`, `+0x181740`), all as the golden saves hold.


**The communications words, and the two copies of seven autosaves [sure, by data].** In all 56
files the two client words (second and third) are 0 and the server's are set, NeoEE's own saves
as a client of the port's host (`neoee-29`, `-30`, `-31`) included: the communications layer's
slot `0x10` answers as a server on every peer **[likely]**. The words hang together: the first
less one is the sixth, the fourth less one the fifth, the fourth equals the seventh, and the
eighth is the physics tick (`+0x80`). Seven pairs of files in `game/saves/original`
("AutoSave ... (1).ees" and its twin) are byte for byte the same, real-time stamps (`+0xa8`,
`+0xac`) and the timer's run count included. Those come from each machine's own clock, so two
peers could not have written the same bytes: each pair is one machine's file copied twice, and
says nothing about what a second peer writes. A port peer can match a NeoEE peer's file only in
the fields that are the game's; the stamps and counts are each machine's.

## 7. The smaller chunks **[sure for the layouts, gaps marked]**

Read by `scenario::small`; every campaign file's chunks read to their last byte
(`crates/scenario/tests/users_campaigns.rs`).

- **Kind 1, `EEPChecksum`** (14 bytes; restored by `FUN_0053d5bd`, saved by `FUN_0053d67e`): a
  byte, which `FUN_0053db9c` copies to the record's `+0x434`, then an `i32` count and that many
  pairs of a string and a `u32`; a count of zero or less loads none, since the restore's loop
  runs while its index is below the count (0053d5bd). Every campaign file holds the byte 0 and one pair with an empty
  name and a different word each. The class's static strings `EEPChecksum_VerboseMode`,
  `EEPChecksum_NumChecksums` and `EEPChecksum_Checksum` name the three parts **[likely]**. The
  word is the sum `EEWorld::AddChecksum` (0052e5ac) makes out of verbose mode: every player's
  name, roster, tree, stockpile and population, the player count and the map seed
  (`notes/players.md` 16, `game::saved_checksum`) **[sure]**.
- **Kind 2** (4 bytes): one word to the record's `+0x4e4`. Zero in 11 campaign files, between
  about 20,000 and 1,000,000 in the others: the map seed `DAT_0091977c + 0x54`, which
  `FUN_0054020b` writes into it and `EEWorld::AddChecksum` adds to the checksum **[sure]**.
- **Kind 3, the camera** (12 bytes): three `f32` to the record's `+0x414..+0x41c`, taken only
  when the header's minor version is at least 0x43 (otherwise `FUN_0053e4a4` places the camera).
  The test (0053dd25) reads the game state's `+0x4ec`, which 0053e06d fills from the header's
  `+0x28`, not the header's own `+0x4ec`, the clock.
  The first two are the point the camera looks at, in tiles, and the third its height, 0.4 over
  the ground **[sure]**: `FUN_0054020b` writes the camera's point (`CameraKeyLerpOffset_0051d56a`)
  and `EEWorld::SetUpGame_0052e7c8` opens the game there with `CenterOn` (0051ec85), the zoom at
  1 and the height taken again from the ground. A generated map gives the person's start instead,
  and a person in a network game who is not the file's own player (`+0x4e0`) the map's middle. The
  port: `camera_start`, and `original_saves::looking` and the editor's `camera_chunk`, which write
  it.
- **Kind 11, `EEPCalamityHelper`** (8 bytes when empty; `Restore` 0053d1b0): an `i32` count of
  active calamities, each an `EECalamity` (0x94 bytes in memory; `EECalamity::Restore` 004a8074):
  a rectangle of four words, two points (`pt3`), a `list<u32>` of unit ids (`+0x2c`), `u32
  +0x80`, the class index (`i32`, looked up through `EECalamityManager::GetClassByIndex`), four
  `f32` (`+0x58..+0x64`), `i32 +0x78`, `i32 +0x7c`, `f32 +0x68`, `u32 +0x84`, `u32 +0x88`, `f32
  +0x6c`, `f32 +0x70`, `i32 +0x3c`, `i32 +0x40`, `u32 +0x74` and five bytes `+0x8c..+0x90`. Then
  the contagion manager (`EEContagionManager::Restore` 004af5cb): a `u32` count, each a calamity
  id and an `EEContagionHelper` (`Restore` 004aec97, from 0.0xe7: a `list<u32>` of the infected
  units, `i32 +0x1c`, `f32 +0x20`, `f32 +0x24`). Both counts are zero in every campaign file;
  15 calamities are in play across the user's saved games, all framed to the last byte
  (`scenario::small::read_calamities`) **[sure for the framing]**; the port does not apply them
  yet.
- **Kind 12, `EEEnvironmentManager`** (56 bytes without storms; `Restore` 00524223, `Save`
  005243ad): a `u32` count of storms, each an `EEEMStorm` (0x74 bytes in memory; `Load`
  00523847, `Save` 00523b24): `list<pt2i>` of cells into `+0x18`, the rectangle `+0x28` (four
  words), the pairs `+0x38` and `+0x40`, the rectangle `+0x28` again (both functions read and
  write it twice, so the second read is the one kept), `i32 +0x48`, three `f32` `+0x54..+0x5c`,
  `u32 +0x60`, `u32 +0x64`, `i32 +0x68`, `u8 +0x70`, `i32 +0x6c`: 85 bytes and 8 a cell. No
  campaign file or saved game holds one. Then `u32 +0x30`, three `f32`
  `+0x34..+0x3c`, `u32 +0x48`, `u32 +0x54`, two colours (`GEColor::Load`, three `f32` each) and
  `u32 +0x50`. In the campaign files: 0; about 1.3e-6, 1.3e-6 and 1.3e-6 to 8.3e-7; 0 but once;
  5,000; white and white; 0 or an arbitrary word. `+0x30` is a state word the update
  clears from 2, `+0x34..+0x3c` the clouds' drift, its rest and its step, `+0x48` the clock of
  the next update, `+0x54` its interval (`notes/weather.md` 2); the colours and `+0x50`
  **[gap: their meaning]**. No storm can be in a file the retail game writes
  (`notes/weather.md` 3).
- **Kind 10, the effects** (`GameStateSetEffects_0053e4e0` keeps the object at the record's
  `+0x4cc`; `EEEffectManager::Restore` 004fbf64, `Save` 004fc803) **[sure, checked by data]**:
  `u32` the next effect id (`DAT_008d26b8`), `i32` count, then each effect as a `u32` class code
  and that class's `Load` (vtable slot 14); then `u32 n` and n words, of which the restore keeps
  those not 0 (`DAT_0082c234`) in the vector at `+0x10` **[gap: what they are]**. For a format
  of major 0 below minor 0xc9 an effect whose id is 0 or above the saved next id is given a new
  one (`EEEffectManager::AddEffect` 004fadab). A code with no class in the switch, and code
  0x11, make nothing and read nothing more. Every `Load` starts with `EEEffect::Load` (004f8d38:
  the template's id, `+0x24`, `+0x28`, the attached unit's id or -1, the effect's id `+0x1c`, a
  byte `+0x2c`) and then the flat frame (`EEEffect2D::Load` 004fa160: a point, `f32 +0x50`, an
  `i32` count of 25-byte marks: a point, two `i32`, an `f32`, a byte) or the solid one
  (`EEEffect3D::Load` 004fac5f: the transformation, `f32 +0x70`). Each class's own fields, read
  from its `Load` (found through the vtable the restore's constructor writes) and checked
  against its `Save`, are in `scenario::effect_fields::class`: 51 codes, 18 of which occur in
  the user's files (the 2D and 3D particles 0x2e and 0x39, the farms 0x29 and the damaged
  effects 0x3e most). Version branches: the particles' last float only from 0.0xda, the
  shield's last byte from 0.0xb4. The icon (2, and the goal marker 0x3c after it) stores its
  point only when its byte is 0; the marching line (0x2d) stores each of two words only when
  the byte before it is set; a damaged effect (0x3e) stores a byte saying whether each unit
  has a second id, then the count and the ids. Twelve bytes when empty; up to 230 KB in the
  user's saved games. The port keeps no effects in its world (the app's are presentation), so
  nothing is applied.

## 8. The user's saved games and the map's doppelgangers **[sure for the framing]**

The 52 files are all format 0.231 in the header and every chunk, so base 1.13 wrote them
(section 1). Each holds the eleven chunks in the campaigns' order, and every chunk with a reader
reads to its last byte (`crates/scenario/tests/users_original_saves.rs`, which names the files
by index only); 51 were saved past time 0. Three structures the campaigns never hold appear:

- **The map's tile objects (doppelgangers).** `EETile::Restore` (00516c5a) follows
  `RTSTile::Restore` (00519eb8: the elevation and the players' visibility words) with a `u32`
  count and that many objects, each through `FUN_0040dff9`: a `u8` kind, 0 for a plain
  `EEDoppelganger` and otherwise an `EEComplexDoppelganger` (the two pools of `FUN_0040e842`),
  then the object's restore. `EEDoppelganger::Restore` (005f3bd6) reads the unit's id (`u32
  +8`) and the remembering player's number (`i32 +0xc`), which `RepairPointers` (005f3c09) turns
  back into pointers; `EEComplexDoppelganger::Restore` (004067a0) adds the transformation (16
  `f32`), `i32 +0x50` (written as the graphic's `+0x304`), `i32 +0x5c`, `u32 +0x68`, `u32 +0x54`,
  `f32 +0x58`, `i32 +0x60`, `i32 +0x64`, and from 0.0xe6 a `u8 +0x6c`. They are what each player
  remembers of a unit it saw and lost to the fog: the user's files hold 451,438 in all.
  A complex one is in the file on its unit's own tile alone **[sure]** (`+4`, the low corner
  `+0x60`, `+0x64`; `EETile::Save` 00516d6b asks its slot 16; all 74,557 in the user's files are
  there, 13,302 of them a second one of the same unit and player on the same tile), and
  `RepairPointers` (00406909) lays it on the rest of its footprint. The port wrote it on every tile of the footprint until
  2026-12-22: NeoEE loaded a copy for each and played on, but clearing that world afterwards
  walks each copy's footprint from its own tile (`RemoveAllPlayerDoppelgangers_0040e926`), which
  leaves freed ones listed: a real NeoEE crashed there, on one with no unit **[likely the cause:
  read, and the crash's stack agrees]**.
  `scenario::map` frames them (`Map::doppelgangers`); the port keeps remembered units in the
  app's presentation, rebuilt from sight, so they are not applied. The visibility words are
  (`Map::counters`): the game's start marks explored every tile whose word gives the player a
  nonzero low byte (`notes/world.md` 4.1).
- **Attack sub-group members.** `EECPAttackSubGroup::Load` (0045cfea) reads a `u32` count of
  members, each an `i32` kind (`CreateAttackSubGroupUnit_00455442`: bomber, carrier, fighter,
  helicopter, hero, priest, prophet and their kin) and `EECPAttackSubGroupUnit::Load` (00463d6d,
  in every subclass's slot 14, read from the binary's vtables): an attack-group base (20 bytes),
  `u32 +0x44`, `u32 +0x48`, `u32 +0x78`, `u32 +0x7c`, three bytes `+0x80..+0x82`, `i32 +0x54`,
  four `f32` (`+0x6c`, `+0x64`, `+0x60`, `+0x68`), `u32 +0x50`, `i32 +0x58`, `i32 +0x5c`: 71 bytes.
  46 of the 52 files have computer players mid-attack.
- **Transport sub-groups.** Kinds 3 (`EECPASGSeaTransport::Load` 0044fe22) and 4
  (`EECPASGAirTransport::Load` 00445807) are the sea or air sub-group followed by
  `EECPASGTransport::Load` (00450bf5): the carried land sub-group's id (`u32`, looked up by
  `FindSubGroupById` on repair) and an `i32 +0xc`.

Chunk 10 (the effects in play, section 7) is up to 230 KB in these files; every one reads to its
last byte and writes back byte for byte (`scenario::effect_fields`).

## 9. The check before a saved game loads **[sure, checked by data]**

`ValidateSavedGameFile_0054139e` reads the file into memory, restores its header and calls
`CheckSaveGameHeader` (005414d4); any failure fetches 0x1bf1 into the caller's string ("the file
is damaged"), a file that does not open 0x1bf0. The check refuses, in order: a format newer than
the build's (`DAT_0082c90c`, `DAT_0082c910` in `.rdata`, 0 and 0xe7: either word above, 0x1bf2);
a kind 0 among the header's chunk kinds (0x1bf4); any of kinds 1 to 7, 10 and 11 listed other than
exactly once (0x1bf5; the multiplayer chunk 8, kind 9 and the environment 12 are not counted);
then it walks as many chunks as the header lists, each one's header read (`FSChunk::
LoadChunkHeader`), its size at most 0x80000000 and its body skipped, failing with the walk's error
and no string. Its reason goes to `DAT_00919ae8`, which the load screens do not show.
`scenario::check::saved_game` ports it; every one of the user's 52 saved games and every campaign
scenario passes (`crates/scenario/tests/users_saved_games.rs`), since the editor saves a scenario
through the same `Save` with the same kinds.


## 10. A player's record from the world alone **[sure where checked by data]**

`World::player_record` (`crates/game/src/save_player.rs`) writes a player's whole record as
`EEPlayer::Save` (0055aaa8) lays it out, in its order, from the world and two inputs that are not
the simulation's: what the game's set-up gave the player (`Identity`: its name and colour, and
the civilization's name written again at step 17) and what this machine's interface holds
(`Presentation`: the chat recipients `+0xb2c` and type `+0x9e0`, the selected and twenty saved
groups' units, and the purchase window's `+0xb45` and `+0xb46`; `INITIAL` is
`EEPlayer::InitializeState_00557182`'s). The units' part of the chunk (the count and buckets) is
the save-units lane's. Two checks compare it with the original's own records, field by field:

- `players_written` (an app test) loads each of the user's 52 saves in `game/saves/original`
  the app's way, kept as saved, and writes every player (305). Every field matches in every
  player but those of `GAPS`, below. The seven `AutoSave ... (1).ees` equal their pairs byte
  for byte, so they count once in what they show.
- `cargo capture replay CAPTURE --save SAVE` writes the records from the port's world at the
  save's tick beside NeoEE's own save (`tools/xtask/src/capture_records.rs`, "written from the
  world alone"). For neoee-29 (end) and neoee-30 (tick 40) only the goal counter and statistics
  row 14 differ. neoee-31's save is at physics tick 15,960, after the replay's first mismatch
  (tick 9,989), so its herds, events and serials differ with the world; the structural
  differences are the same two and the civilization name of player 2 (below).

What this found and the port now does as the original:

- **The upgrade records** (step 2): one for every class the player has (`present`), its 16
  levels and its points: `FUN_00626f9a` weighs the armour stats 2 to 7 at 1 and every other at 2,
  and points count only for a class with an upgrade (`+0x410`).
- **A civilization record's counters and flags** (`EECivilization`, step 15): a trigger's points
  go through `AddPoints` (00521b3f), which clears `+0x3c`; the lobby's go through `SetPoints`
  (00521ea7, from `CreateGame` 0052599b by 0055b8cf, `dbworld` row 0x4c for every seat but a
  spectator, outside a kind 3 game), which leaves it (`World::set_civilization_points`). A
  computer player's nation (0043d3ab) is loaded into its record by `FUN_00668465`
  (`Record::premade`: the name, the codes, their prices earned, none available), so neoee-29's
  computer players hold Byzantine Rome at 105 points and Carthage at 109. A load keeps the
  file's record (`keep_saved_civilizations`, `World::keep_loaded_civilization`).
- **The repair sites** (step 19) are restored at load (`World::restore_repair_sites`), and the
  bought flag `+0xb47` (step 24, `Civilizations::restore_bought`). The list `+0x8ac` also names
  other players' walls (save 0 of the user's, player 2 lists player 1's), finished ones too, and a
  citizen goes on to them as to its own player's (00556490) **[sure: NeoEE, a user's game saved at
  142,597, tick 1,038 after the load]**. Until 2026-12-23 the port left them out.
- **The stances toward slots past the game's players** are war: `InitializeState` sets every
  other slot's (00557182), and nothing changes a stance toward a slot with no player.
- **A statistics row's last report time** (`Statistics::reported`): `ReportStatistic_0055dc0d`
  stamps each pair with the game's milliseconds; a row that keeps one pair keeps the time of its
  last report. The port's own save keeps it (version 284), with the civilization record's
  points, flags and name. Every report in play is made inside a tick at the synchronized
  game time, so the times agree on every peer, but the end-of-game record (`FUN_0052f853`,
  called by `EEWorld::Shutdown` 0052d64b as each machine leaves the game) reports rows 13 and 14
  again at that machine's game time: after it the times are each machine's own (the LAN
  party test compares the summaries without them).

What still differs, and why:

- **The goal counter** (step 5, `DAT_009424d8`): a global the port does not keep; the
  save-units lane's goal ids.
- **Statistics rows 13 to 16** (step 9): the original appends a pair for every report of these
  rows (`ReportStatistic_0055dc0d`; the user's saves hold up to 2,009 a row), the port only how
  often each rose, so it writes a rise as 0 then the highest. Writing them needs the history
  itself, an unbounded list a player and row, which the port does not hold **[gap]**.
- **`+0xb14`** (step 10): a running count (below, `game::keep_alive`). A load counts it afresh
  (the post-load `EEPlayer::Update` 0055a091 calls slot 2, `CountPopulationAndKeepAliveUnits`
  005554fb, at 0055a27f), and the port does the same, so a loaded file's word never reaches play
  and the port writes back its fresh count. The user's files hold the count their game ran to:
  equal to a fresh count in the autosaves and the early saves (but eight players, one to five
  higher, with the population higher alike: a keeping simple object struck to no hit points, as
  Jewel's street lamps, is felled without `Kill` and so without `OnUnitKilled`, `EEUnit::TakeDamage`
  006172bc, which the port reproduces, `game::keep_alive`), and lower by 3 to
  72 in 20 players of saves 0, 4, 5 and 51, long games, with the population `+0xb10` and the
  tally `+0xb0c` (running counts with the same hooks) equal but in 5 of them. The missing units
  are not buildings alone (save 0's player 1 is 39 short with fewer keeping buildings than that)
  **[gap: what play adds without `AddUnit` or takes away twice]**.
- **A person's civilization name** in a lobby game: the request (0x7e) and purchase (0x7f)
  carry it, but no `Action` does (`lockstep::original_civilization`), so the port's record is
  unnamed (neoee-31's "Ancient Greece") **[gap]**.
- **Herds, step 24's floats and the war state `+0xa28` of two players** **[likely]**: a load
  changes them, in the port as in the original as far as it was read (the herds' rectangles, the healing countdown re-granted at
  load, the elevation bonus a civilization power adds again), so a file holds them as they were
  before the load and a loaded world cannot match them; neoee-29 and -30, played from their
  start, match in all three.
- **The units off the map** (step 25, `FUN_00553bfe`): the port keeps no such list.

Of these, what play reads:

- **Statistics rows 13 to 16**: play reads a row's last value (a trigger's player attribute
  `id + 30`, `GetPlayerAttribute_005aacc4`) and the port's rises, both of which the written pairs
  keep (`says_the_same`); the history itself is read by the statistics form and timeline
  (`EEUIFMGGStatistics::Update` 00651497, `ShowTimeLine` 005d22ac), the end-of-game record
  (`FUN_0052f853`) and the network report (0xa6), none of them the simulation. So a game resumed
  from the port's file plays on alike; its timeline lacks the history.
- **`+0xb14`** is read by play: the victory check (`FUN_00531913`, at 00531a5f) conquers a player
  whose count is below 1 when `+0xb96` is set. It is a running count (`game::keep_alive`,
  `notes/players.md` 1): `EEPlayer::AddUnit` (005549d1) adds a keeping unit that is no building,
  `OnUnitGained` (00555ce7) a keeping building, `OnUnitKilled` (0055c397) takes one away (a
  building only when finished), each only for a unit no part of another (`+0x1cc`), and slot 2
  (005554fb) counts afresh, from the post-load `Update` (0055a091) alone. `Load` reads the word
  (005578f2, 00557fc3, 00558719) only for that recount to replace it; `Save` writes it
  (0055ad45). The port keeps the count the same way since 2026-12-21 (before, it counted
  afresh each tick less the units waiting for the tick's end): a unit killed in the tick it was
  made is taken off at once and added back at the tick's end (`AddUnit` counts it dead), and the port's own save keeps the count (version 287). A
  game resumed from a file, the port's or the original's, starts from a fresh count in both, so
  the port's file plays on in NeoEE as the original's does; the drift some long games show
  (above) is the one part not reproduced **[gap]**. `+0xb10` (the population added, which the
  training check reads, 9.8 of `notes/players.md`) is the same kind of running count and the port
  still counts it afresh **[gap: the same change]**.
- **A person's civilization name** is shown, not played: the powers are the record's codes.
- **The units off the map** (step 25) were not followed further **[open]**.

## 11. A computer player's record from the world alone **[sure where checked by data]**

`Computers::computer_record` (`crates/game/src/computer/saved_record.rs`) writes what
`EEComputerPlayer::Save` (0043ded9) writes after `EEPlayer::Save`, from the world and the
attributes the computer players read through (`Computers`): the inverse of what a load takes
(`computer::loaded`), over a record it is given for the parts it does not make yet (a blank one
for a game of the port's own).

**The tuning block and the closing words** are fields `Initialize` (00431697) copies from the
attributes, read in the disassembly of the user's `Empire Earth.exe` (00431697..004321de): each
is an attribute's slot as `dbcpbehavior` holds it, its integers in minutes times 60000, `_ftol`
of its float (`FUN_0053ba92` after an `fld`, so the disassembly names the attribute the
decompilation's `FUN_0053ba92()` hides), that in minutes, or a hundredth of a slot (`fild` or
`fld`, then `fmul` by the `f32` 0.01 at 008265b4, stored as `f32`). `+0xc40` is attribute 48's
float, which the table's loader squares in place (`FUN_004d070e`) before `Initialize` copies
it. The drop-off distance `+0xe10` is attribute 14's first integer rooted. The difficulty
`+0xba4`, the favourites (`+0xba8`, `+0xbac`, `+0xbb0`, 0x14, 0xf2 and 0x48 before any is
drawn), the expansion time `+0xee8` (less the clock) and the island time `+0xef0` come from the
world. Set AI Variable's writes are kept as attribute overrides the sources read back, and as
the fields themselves where the attributes cannot hold them (`variables::Direct`: the later
attacks' bounds `+0xcf8`/`+0xcf4`, which the loader fills from the table's attribute 19, the
plan interval `+0xc5c`, the siege share `+0xc3c`, the replenish and town-guard intervals, and
attribute 48 as written, unsquared). The toggle bytes `+0xefe` and `+0xf01`, which no toggle
of the port's stands for, are written as `Initialize` left them, 1.

**The managers**: step 4's words and flags (`+0xef6` 0, as the save clears it); the
civilization manager's own flags and timers (`FUN_0046d4a7`'s order, the timers less the clock;
`+0x74` set, as its save sets it; `+0x79` set before the first update, as the constructor
leaves it); the resource manager's targets and demand; the build manager's fourteen queues and
the unit manager's fourteen lists from the port's one request list, each request filed by its
class's epoch; the research manager's candidates, queue (by each tech's epoch), timer
(`+0x110`, absolute, 0 before it is armed) and epoch; the wall manager's pairs, pieces, tiles
and timer; the resource centers; the combat manager's wonder marks, hit cells, personnel pool
and sub-group counter; the defense commander's timers; the activities; the explorers; the
resource manager's first-update byte `+0x187`. Its drop-site lists, bytes `+0x180..+0x186` and
timers `+0x170..+0x17c` are written empty: a load clears `+0x187` (`FUN_0048c977`), so the first
update makes them again. Beside NeoEE's save of neoee-30 (tick 40, played from the start in the
port) these lists and timers are the only fields of the computer players' records that differ.
There the original's timers stand at 10,250, 250, 250 and 5,250 ms for player 3 (500 more for
player 4), and the port's idle-return timer (`Gatherers::return_ms`, said to be `+0x17c`) at
15,050: the port's phase or cadence for it is not the original's, or it is another timer
**[open, for the computer players' lane]**.

**The census** (`players_written`, an app test) writes the 102 computer players of the user's
52 saves from the world each loads to, twice: over the file's record, and over a blank one.
Compared with the file as the original's load leaves it (an epoch timer past 4,000,000,000,
which an overdue timer also reads as, sets `+0x79` and ends `+0x78`, `RestoreAfterLoad_0046db0e`;
the research timer, the resource manager's lists, bytes and timers made again at the first
update), every field the writer makes matches in every player but these:

- **The favourites**, in 93 players: the load draws them again where a class passes
  (`RefreshForNewEpoch` 0043d330 under `CreatePlayers_0052f327`), so the world after the load
  holds the new draws, as the original's does.
- **The base** (the build manager's `+0x12c`; -10000 from the constructor): the original's load
  reads the point into a local variable and drops it (00467d18 at 00467e78), a bug the port
  keeps. The base after a load is the tile of the player's first unit in the file with hit
  points that is not a building, registered as the file makes it (0046e0b9) **[sure: the points
  NeoEE sorted the hunts by (0048d5cd) in 12 computer players of two loaded games, two of whose
  first units were dead]**. The writer gives the base in play.
- **One unit request** (save 4) the load drops.

**The parts made from the world alone** (`computer::saved_groups`, the inverse of
`computer::groups::load`, `World::load_aid` and `World::load_explore_requests`):

- **The personnel's requests** (`EECPPersonnel::Save` 00483ae4, the map `+0x10`), keyed by the
  id counter `+0x2c`: the port keeps a sequence number and the pool's counter
  (`Pool::request_counter`), so a request's key is the counter less its age. Each holds its
  slots (a filled one names its unit and its unit's class, an open one its class), the share
  filled, its key again, its area, its town and the tile of that town, and its made and expiry
  times (600,000 ms apart). The place is the port's since 2026-12-21 (`Head::home`, save
  version 288): an attack group's request made at a town (`CreateRequestAtLocation` 00483038)
  holds the town's id `+0x2c` and its centre `+0x18`, and its fill (`OrderRequestedUnits`
  0048260c) sets the town to our own nearest the centre (`RefreshHomeTown` 00481c6b); one made
  in an area (`CreateRequest` 00482f68) holds the area `+0x28` alone, as an explorer's does (the
  largest water for a ship). Play reads them in the lapse: `CloseUnfilledSlots` (0048199a)
  cancels with the town and the area, and `CancelUnitRequests` (0048eb80) takes only the unit
  manager's entries filed for both, and so does the port's lapse
  (`Computers::close_open_slots`).
  After a load the request's repair (`RepairPointers` 004820f0) looks each slot's unit up by id
  alone (0053b889): a body keeps its slot, a slot saved with none (-1) stays open, and one whose
  unit the save lacks is erased (00482166), not opened again. A dying unit leaves its request in
  play (00483ccb), so NeoEE's own saves should name neither. The repair then refreshes the town from the
  tile, after the player's `Update` has rebuilt its towns (0043d8ed calls 0055a091 first), so a
  request made at a town names the new id; the unit manager's entries keep the file's, so the
  first lapse after a load cancels none of them by town in the original.
- **The personnel's set `+0x1c`**: `FUN_00482425` inserts (`FUN_00505007`) each unit its tests
  turn away, the AI inactive, the computer players not started (the flag 0x918e97), a
  transport's kind, a land unit already guarding its area, and every unit when `DAT_00917cf8`
  is set; one handed to `FUN_00450e07` is not inserted whether a group takes it or not. A unit's
  death leaves its id there. Only the restart after a load empties it: `FUN_00482520` offers each
  listed unit still the player's, not held and in no group, and then clears the set
  (`TreeClear_0042e03e` at 004825b1) **[sure, by the code; and a save NeoEE made after a load
  no longer lists transports that ours still did, 2026-12-23]**, with the start flag 0x918e97 up,
  whether the AI is active or not. So the restart's second call finds nobody. Until 2026-12-23
  the port kept the set through a load, offered at most 64 of it, and offered them twice. The
  port keeps it (`Pool::pend`, `area_groups::place`), takes it from a file's record and from its
  own save (version 286), and writes it back: it matches the file in every player.
- **The attack groups** (`SaveAttackGroups`): each live group in slot order with its sub-groups
  in the order of their vector (`Head::ordinal`), their members, legs, task, request keys, land
  and transport parts, and the orders still posted (1 remove, 2 split, 7 reset). The group
  ids (the record's word) and their counter `combat.words[0]` are not kept by the port, so the writer
  numbers the groups 1 to n and the counter n + 1. The group's own task holds only its kind:
  a defence 1 (the saves hold 1 for most, 10 for an answer to an attack; every reader takes 1,
  10 and 11 alike), an attack with a sub-group of kind 12 kind 12 in mode 3, any other kind 0,
  mode 0 and its flag clear, as the files hold them.
  **A sub-group says its kind twice** **[sure]**: `EECPAttackGroup::Save` (00456d76) writes
  `+0x1d4` before the record, by which the load (00455a2f) makes the object, and the record holds
  `+0x1d4` again, which the load reads over it (0045cfea). The port wrote 0 the second time until
  2026-12-22. NeoEE opened such a file and played on, but its own next save then gave a transport
  the kind of a land group with a transport's shorter record, which neither NeoEE nor the port
  can read. A member does the same with `+0x54`, which the port had right.
  **Kinds 7 and 8** **[sure, by the code]**: a hurricane in an army has a sub-group of kind 7 and
  an Anti Matter Storm one of kind 8 (00455986). `Save` writes them as any other, and `Load`
  (00455a2f) makes a ships' sub-group of 7 and a helicopters' of 8, so 8 has the land part. The
  port's writer stopped at both until 2026-12-23 (save hunt, seed 1097).
  **A route still being planned** **[sure, by the code]**: the search itself is not saved, but a
  land sub-group's record has a byte (`LandPart::flag`) that `Save` (0044c324) writes 1 when the
  sub-group holds a query (`+0x194`) not yet done (`+0x4c`). `Load` (0044aa6b) then puts the
  sub-group in state 1004, whatever its state was, if its record has members, and it plans the
  route again. The port wrote 0 and passed the byte over until 2026-12-23: the sub-group stayed in
  state 2000 with no query, and its task went inactive.
- **The aid** (`Save` 00477656): a package is written whole when its town, found by its id
  (`FindTownById` 0055706e over `player+0x7d0`), still holds tiles; otherwise only its absence,
  and its sub-groups' ids go to the list `+0x14` (a side effect of the save that lasts). The
  port does the same (`aid::find_town`). A load reads each package's town id
  (`LoadMilitaryAidPackage_00480d08`, `+0x28`), but the towns a load makes take new ids from the
  world's counter, which `EEWorld::SetUpGame` (0052e7c8) has set to the file's before it calls
  `CreatePlayers_0052f327` (`crate::world_options`): every id is past the file's.
  The repair (004766d8) looks for the town nearest the package's tile again, but the players are
  repaired in slot order, each making its own towns and then repairing its packages (0043d8ed:
  0055a091, then 00471980): a package for an ally in a later slot finds no town, and is dropped
  with its sub-groups released, while one for itself or an earlier ally is kept. Two packages can
  come out on one town, where the file's towns were two and the load makes one, or where the
  nearest town is another's. The repair walks them from the last, so the later one keeps the town
  and takes the earlier one's sub-groups after its own, from the earlier one's last; the earlier
  one is then deleted, which leaves all it listed with task mode 0 and no task (00481248, from
  0047a632), though the later one now lists them. In one of the user's saves the package so
  joined sent the three sub-groups it had gained to its armies at tick 106.
- **The unit manager's records** `+0x124` (class to units requested) and `+0x138` (their sum)
  are kept only by `RequestUnits` 0048fb70 and `TrainRequest` 0049014f, cleared by 0048fe8d,
  and read by nothing else; **the list `+0xb70`** (the vector `+0xb6c`) is the favourites' log
  the pick functions push (`VectorPushBack_0043ff9d` from 00430367, 00430492 and 004305bd), read
  only by the save and the load. Both are written empty.
- **The explorers' requests** (`exploration_list`): their keys among the personnel's.

The load takes a sub-group's task location object (a town or an AI area) as the file names it,
for the restart's slot 65 to take again from its tile (`location_object::reread`), and the
group's finished mark `+0x6a`; those are the only changes to what a load plays.

The census checks these leaf by leaf, from a blank record, against the file with its keys
ranked: every leaf matches in every player but those it lists (`LEAF_GAPS`) **[gap]**: the
unit manager's records and the favourites' log (machine-only); the aid packages whose town id the
load's new towns no longer carry (269 of the files' present packages), and so the aid list;
the group ids and counter; the group's task location and target; the location objects of
the sub-groups' other bases and of kinds 2 and 7, which the port does not keep; a member's
personality floats `+0x68` and `+0x6c` and its `+0x54`; a leg's word; the requests' town
(refreshed to the new id of the town nearest its tile, where the file holds the old), a made
time 300,000 ms before the expiry, and a filled slot whose class a file holds as 0; and, in
3 of 92 players, a sub-group with no unit and no request and the removal posted for it, which
the port's load drops (so, as we read it, does the original's repair: 004563d1 removes such a
sub-group, and 00455c90 cancels the orders that name it), which shifts the rest. Counted
2026-12-23 over 71 saves (130 computer players, 1,722 sub-groups, 10,850 members): the load drops
those three sub-groups and their three orders and nothing else, and no bound of the port's is
reached. `cargo capture replay --save` prints the same comparison beside NeoEE's saves
(`capture_records::computers_alone`).

Which of these gaps play reads, as far as the computer player's code (the decompilation's parts
6 to 10, 0042e464 to 00477c93) shows, 2026-12-21:

- **A group's id** (`+0x60`) is taken from the combat manager's counter (`+0x58`, post-increment)
  by the constructor (00453c0d) and read back by `Load` (00455a2f); `Save` (00456d76) is its only
  reader found. Nothing looks a group up by id (the sub-groups are found by theirs, `+0x1a0`,
  `FindSubGroupById` 004512f3), so the port's numbering, 1 to n with the counter n + 1, plays
  the same **[likely: no reader in the parts searched]**.
- **A member's `+0x68` and `+0x6c`** are drawn by `RandomizePersonality` (00463340), which also
  reads `+0x6c` back to add the late epochs' bonus, and are kept by `Load` (00463d6d) and `Save`
  (00464088); no other float read at those offsets was found, so the port draws them (the
  generator's count) and drops them **[likely]**.
- **A request's town after a load** differs from the file's by design: the original's repair
  refreshes it from the tile too (above).

## 12. The whole file from the world alone **[likely; opened by NeoEE in the emulator only]**

`original_saves::Save` puts a saved game together: the players chunk from the world and the
computer players alone (`World::write_players`), the map (`original_map::saved_chunk`), the small
chunks and the header, each chunk then packed as the game packs its own. A random map has no file
behind it: its header's options come from its set-up (`save_options`) and its players' names and
colours from the lobby's (`saved_players::of_set_up`), and its computer players are written with
their managers, so that a resumed random map has them (before 2026-12-21 it was written over
blank human players and lost them).

What the assembly adds to the records of sections 4, 10 and 11:

- **The units' order.** `RTSPlayer::SaveUnits` (0055fe79) writes each of a player's 128 buckets
  with its first unit first and then the rest from the list's last back, and a load pushes them
  so that the list comes back as it was. The port writes from the same list
  (`World::owner_nodes_saved`), and every place that follows from it (the activation order, the
  neighbours in it, the sight's turn) comes back the same. A projectile stands on the list from
  its launch until it is deleted, and has one entry (until 2026-12-22 one in the air was written
  twice, and the original flew two of it, and one spent was written as a patrol point).
- **Patrol points** stand on the list too and are written as empty entries (class 223 and a 0),
  which count among the player's units. A town's patrol group is left out of the groups
  (`EEPlayer::Save` 0055aaa8 skips those whose `+0x1d` is set), while a goal on one still names
  it.
- **The goals' ids** (`+0x14`). No world holds the original's (section 6), so the port numbers a
  file's goals itself: unique, from 1, by the unit's place, with the counter (step 5) past them.
- **A transport and its party** name each other by id (`+0x1e8`, `+0x23c`), and the original
  clears both as either lets go (00447079, 00450c80). The port may keep the one side in play and
  passes over it, so the writer names a partner only where each names the other: until 2026-12-23
  it wrote the stale side, and NeoEE took the party up again (922002 hosted from 5,300, tick 29).
- **The requests' keys** start at 1 in the port's files and at 0 in the original's, where the
  first request a player made has the key 0 and a sub-group with none names -1 (0045ddb0; the
  repair 0045da13 looks up every other key, `FindRequestById` 004612ef). The port read 0 as none
  until 2026-12-23, and so lost the first request of each computer player in NeoEE's own files
  with its open slots: the next unit made went to a later request and was sent off (oracle game
  922002 from ticks 5,300 and 5,700). It writes -1 for none now.

**What a load itself changes [sure, by the code].** Loading a file and saving it again is not
the identity in the original either, so a file written after a load differs from the one loaded
in more than its writer's faults: the towns are found anew and take ids from the counter on, so
no aid package finds its town and each is written absent (section 11), and the requests' towns are
the new ids; every load carries the units' frames into their graphics again and plans the paths
again; and it draws from the generator
(`World::start_loaded_game`).

**The measure.** `app::tests::whole_saves` loads each of the user's saves and NeoEE's (56 files), writes
it from the world alone and compares the two files leaf by leaf, the worlds both load into
(`World::write_state`), and 400 ticks played on from both. By that strict comparison none of the
seven sampled is equal, and one of the seven plays on alike for the 400 ticks. In the loaded worlds
what still differs is the town counter (7 of 7), the aid packages (6), the sub-groups' mode and
active mark, the units' frames, path attempts and waypoints (5), the requests' towns (4) and an
elevation bonus (2): most follow from the load as above. So does one save's closed classes
(`shut`): the tree's nodes are saved with three bytes, researched, obsolete and disabled
(`SaveState` 005bc632, `LoadState` 005bc1f2), so the mark a load leaves on a dropped waiting class
(`+0x1d`) does not outlive the next save in the original either **[sure, by the code]**. The
elevation bonus and the sub-groups' mode are not yet explained **[gap]**. `EE_SAVES_EVERY=1`
measures every save and `EE_SAVES_OUT=FOLDER` keeps the files.

**NeoEE opening them, in the emulator.** `cargo oracle saved` loads a save in NeoEE's own program,
run by the emulator, and in the port, and compares the two after every tick. No NeoEE on a real
machine has opened one yet. Twenty port-written saves of a Huge map with several people loaded
there and played 1,000 ticks with no crash (2026-12-22; that run looked for crashes, not for
agreement). Ticks of agreement after the load, for both writers:

| Save | Written by | Ticks that agree | Of |
| --- | --- | --- | --- |
| Plains, eight players, tick 200 | the port | 1000 | 1000 |
| the same, tick 4000 | the port | 182 | 1000 |
| the same, tick 9000 | the port | 221 | 1000 |
| Large Islands, eight players, tick 200 | the port | 521 | 1000 |
| the same, tick 4000 | the port | 142 | 1000 |
| the same, tick 9000 | the port | 177 | 1000 |
| neoee-30 at tick 40 | NeoEE | 761 | 1000 |
| neoee-29 at its end | NeoEE | 1000 | 1000 |
| neoee-31, automatic save | NeoEE | 3000 | 3000 |

The table is of 2026-12-22 before the fixes to the path areas, the selection's dead, rebuilt walls
and the seats, and is to be measured again with them.

Random maps have no original to compare with, so `long_random_maps_save_whole` plays two of eight
players, seven of them the computer's, 9,000 ticks and saves three times each: every file passes the
original's check (section 9), loads with every computer player, and its world has the one saved's
tick, generator state and sum of the units' checksum terms (the towns' patrol points, whose entries
are empty in a file, are made anew by the towns a load rebuilds).
`random_maps_hold_the_original_s_constants` looks for a value the original never writes: against 14 of the 56 saves, every field outside the map chunk that holds fewer than six
different values there holds one of them in the port's files too, but for thirteen whose new
values are settings (the speed, the cheats, the teams, the wonders), nine players, ids, classes, and
lists that are empty.

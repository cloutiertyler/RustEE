# Empire Earth computer players: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) runs its computer players (the `EEComputerPlayer`
class and the `EECP*` managers under it), as input for porting the AI. Addresses are in the
base-game EXE; `FUN_x` names are unnamed functions in `named/src/empire-earth/`. Constants come
from `binaries/Empire Earth.exe` (`.rdata`) and, where Ghidra lost float operands, from the
disassembly (`objdump -D -j .text`). Attribute names come from `Language.dll` string
`28000 + N`; attribute values from `cargo db show dbcpbehavior`. Everything below describes
behavior in our own words; it is not code.

Confidence tags: **[sure]** read directly and consistent; **[likely]** one clear reading;
**[guess]** plausible, not confirmed; **[gap]** not read yet.

Helpers that recur (see also `notes/economy.md`, `notes/actions.md`):

| Function | What it is |
| --- | --- |
| `FUN_005531c2(lo, hi)` | uniform integer in `lo..=hi` from the synchronized `URandom` (x87 round to nearest, `hi + 1` folded back to `hi`) |
| `FUN_005531a8(lo, hi)` | uniform float `lo + (hi - lo) * u` from the same generator |
| `URandom::Generate` (on `DAT_00919774 + 0x18`) | `u` in [0, 1); also called directly by AI code |
| `DAT_00919774 + 0xd0` | game time in ms (`now` below) |
| `FUN_005f05bd(unit, goal, ...)` | push a goal into a unit's goal queue (`unit + 0x94`) |
| `FUN_005efcf0(action)` | set the unit's current action (priority) |
| `FUN_00431141()` | "deathmatch": `DAT_009187fc == 4 && DAT_00918819 == 0` **[sure]**. `DAT_009187fc` is the game options' `+0x3ec` (`DAT_00918410 + 0x3ec`), the starting-resources preset, and `DAT_00918819` their `+0x409`, a scenario's game (`notes/players.md` 9.2); `game::computer::is_deathmatch`, set by the app for a generated game and by `cargo lan won-join` |
| `FUN_00431156()` | `DAT_009187fc == 5` (starting-resources preset 5, NeoEE's Unlimited; the plan 0042f912 then runs every activity with no threshold and no draw) **[sure]**; ported 2026-12-12 (`Computers::set_resources`) |

---

## 1. Architecture

### 1.1 Creation **[sure]**

A computer player is an `EEComputerPlayer` (0xf08 bytes, derived from `EEPlayer` and
`RTSPlayer`), created next to `EEHumanPlayer` by the game-state setup
(`EEGameState_cpp_0052599b`, `FUN_0052e7c8`) when the player slot's kind is computer. The
player array entry keeps the pointer at `player + 0x9b4` (`+0x9b8` for humans).

Only the players in use have one: the game holds `DAT_009183cc` players (a scenario header's
second word, of the 17 slots a file has room for), and the set-up's and the start's per-player
restarts (`EEWorld::SetUpGame` 0052e7c8, `RestartLoadedGame_0065f4c6`, `notes/world.md` 7) walk
players 1 to that count and run an AI only where `+0x9b4` holds one. A file's record of the
human kind that no person plays stays an `EEHumanPlayer`, with no AI. The port keeps the file's
computer kinds (`World::computer_slots`, set by `game::original::load`, saved), and the app
makes computer players only there, past the people's seats (`sim::computers_for`), as `cargo
play` does (`scenario_computers`). A lobby that seats a computer in a file's human slot makes no
computer player there **[sure, read 2026-11-28]**: for a scenario (a saved game keeps its
file's players and seats people by name, `notes/neoee_host.md` 13),
`CreateGame_0052599b` takes the players the file makes (`EEPPlayerHelper`) and walks the
lobby's sixteen blocks only for the people (block kinds 1, a player, and 2, an observer; a
computer is kind 0, which the random-map branch alone turns into an `EEComputerPlayer`). Each
person takes the next slot whose block is free; when the file's player there is a computer
(slot 29 false) its AI is marked (`+0xf03 = 1`), and `CreatePlayers_0052f327`, after every
player's tree has started, replaces it with an `EEHumanPlayer` carrying its saved state
(`FUN_0052da13`: `EEPlayer::Save` into memory, `Load`, its units moved over; `notes/players.md` 17). So the lobby's
computer seats change nothing in a file's game, and a person on a file's computer slot still
drew that computer player's favorites at the set-up (`computer::new_epoch`). The port's rule
above is the same. So do `cargo capture replay` (`capture_replay::Computers::Seated`, the
default), `cargo lan won-serve` and `won-join`: the file's computers less the seated people.

`EEComputerPlayer::EEComputerPlayer` (0042f57a) calls `EEPlayer::EEPlayer`, then
`FUN_00431697`, which:

1. Sets the difficulty `+0xba4 = DAT_00918c14` (0 easy, 1 medium, 2 hard; a scenario or a saved
   game then loads each computer player's own over it, 004321de), favorite units
   `+0xba8 = 20` (land, Clubman), `+0xbac = 242` (sea, Stone Frigate), `+0xbb0 = 72` (air,
   Sopwith Camel), `+0xca0 = slot % 10` (chat seed), and the toggles of §6.2 (all on except
   `+0xf02`, `+0xf03..+0xf05`).
2. Copies about 150 values from the dbcpbehavior table into fields (§2).
3. Builds the five top-level managers:

| Field | Object | Size | Constructor |
| --- | --- | --- | --- |
| `+0xb90` | `EECPCivilizationManager` (economy) | 0x80 | 0046bffc |
| `+0xb8c` | `EECPCombatManager` (military) | 0x68 | `FUN_0046f0e7` |
| `+0xb98` | `EECPExplorationManager` | 0x30 | 0047abb5 |
| `+0xb9c` | `EECPPlayerInteractionManager` (AI chat) | 0x2c | 00484e25 |
| `+0xb94` | `EECPDiplomacyManager` (empty stub: its vtable holds only the destructor) | 8 | 0047ab80 |

### 1.2 Object tree **[sure unless tagged]**

```
EEComputerPlayer
 +0xb90 EECPCivilizationManager          (+0x4c -> player)
 |   +0x38 EECPResourceManager   0x18c   update FUN_0048d263
 |   +0x3c EECPBuildManager      0x14c   update FUN_00468540
 |   +0x40 EECPResearchManager   0x11c   update 00486a74
 |   +0x44 unit manager          0x144   update FUN_00490ad6  ("EECPUnitManager_Data", no RTTI)
 |   +0x48 EECPWallManager       0x88    update FUN_00499e20
 +0xb8c EECPCombatManager                (+0x44 -> player)
 |   +0x40 EECPUnitSelector              (unit type selection, §4.4)
 |   +0x48 EECPAttackCommander   0x3c    deque of EECPAttackGroup
 |   |      EECPAttackGroup 0x6c -> EECPAGTask, EECPAGOrder, EECPCombatStrategy,
 |   |        EECPAttackSubGroup (Land, Sea, Air, Helicopter, Submarine, AirTransport,
 |   |        SeaTransport) -> EECPAttackSubGroupUnit (one per unit; ASGU Priest, Prophet,
 |   |        Hero, MechPriest, MechProphet, AirBomber, AirFighter, AircraftCarrier,
 |   |        Helicopter, Sea, Transport); EECPAttackFormation (+Node, +UnitAnalysis)
 |   +0x4c EECPDefenseCommander          (+0x34 -> attack commander; EECPMilitaryAidPackage)
 |   +0x50 EECPIntelligence              (EECPIntelligencePlayerFile per enemy, EECPIArmy)
 |   +0x54 EECPPersonnel                 (EECPPersonnelRequest: unit pool and train orders)
 +0xb98 EECPExplorationManager
 +0xb9c EECPPlayerInteractionManager
 +0xb50 vector of resource centers ("EECPResourceCenter_Data", 0048730b): one per town site
```

Other classes: `EECPASGUProphetCalamityAnalyzer*` (one scorer per calamity, §5.6),
`EECPASGUPCTargetIsUnitSetScreen*` (target filters), `EECPUGather*` (unit counting screens),
`EEAIFOBestRegionToAttack` / `BestInfluenceRegionToAttack` / `...AirStrike` (region scorers),
`EEAIUnitTargetingTable` (dbaiunittargeting), `EECPUnitRequirement`, `EECPUnitSelectionGroup`,
`EEComputerPlayerBehaviorTable` (dbcpbehavior). The `EEAIAStar*`, `EEAIContinent`,
`EEAIChokePoint`, `EEAIHill`, `EEAIForest` and `EEAIGPGModifier*` classes are the shared AI
terrain analysis and path costing used by these managers (not described here).

### 1.3 The scheduler: one AI per call, each AI once per second **[sure]**

- `FUN_0042f30a` (called from game setup `FUN_0052e7c8` and the UI) collects every player's
  `+0x9b4` into a list and sets the interval `1000 / count` ms (integer division). The players
  are those in the game (`DAT_009183cc`): for a scenario, the file's players in use (the
  players chunk's second word, the world included), not its 17 slots, so a computer slot past
  them has no computer player (`notes/parity.md` 7.21).
- `FUN_0042f395` runs **inside every physics tick** (`EEPhysics::virtual_8`, after the world and
  unit updates, see `notes/world.md` §6.3). When `now >= next`, it thinks the AI at the cursor
  (only if that AI's "Active" toggle `+0xef9` is set), advances the cursor round robin and
  sets `next = now + interval`. So at most one AI thinks per physics tick, and each AI thinks
  about once per second of game time, staggered.
- Because it runs in the lockstep simulation on every peer and draws from the synchronized
  `URandom`, the AI is part of the deterministic state (§7).

### 1.4 The think: `FUN_0043f91a(this, now)` **[sure]**

First think (`+0xef5` clear): `FUN_005190ae`, compute the activity plan (`FUN_0042f912`),
`FUN_0043dcf4` (plan timer), `FUN_0043dd2f` (first attack time, §5.1), `FUN_0043de7c`
(expansion timer, attr 97 by difficulty × 1000 ms into `+0xee8`), `FUN_0043deb4` (island
expansion timer, attr 121 by difficulty in minutes into `+0xef0`), pick resource centers
(`FUN_004307a7`) if none, pick a display name (`FUN_0043d3ab`, one random draw over a list of
nation names suited to the epoch, when `DAT_00918bf4 == 0`), add `+0xe14` (attr 101 "Computer
Player Extra Resources") to the two counters `+0xb04`/`+0xb08`, set `+0xef5`; in deathmatch
also `FUN_0046cd18` (building counts) and three calls of `FUN_00474a6f`.

This block comes before the tests of `+0x467` and `+0x450` below **[sure]**, so a computer player
that starts with no unit, or out of the game, still makes its draws: the plan's shuffle and the
first attack time (the port asked for a unit first until 2026-12-20).

Read again 2026-11-26 **[sure]**: `+0xb04` and `+0xb08` are the gold and iron stockpiles
(`notes/economy.md` 1.1), so every computer player starts with 100 more gold and iron, added
directly, with no statistic. They come after the first plan, so that plan sees the stock without
them. `DAT_00918bf4` is the game's kind (0 a random map, 1 a scenario, 2 a saved game, set while
setting a game up, 0052599b and 004ceb70), so the name pick runs only in random-map games; it
builds the list of nations for the player's epoch (fewer when the map flag `+0x181730` bit 1,
value 2, is set), draws one with `FUN_005531c2(0, n - 1)` and applies that nation's civilization
file (`EEApplyCivilizationFile`) **[sure]**; 1.4.1 has the lists. The port has the extra
resources, after its first plan, the island timer (`Computers::extra_resources`,
`island_expansion_ms`) and the nation pick (`computer::nations`).

Then, if the player is not defeated (`+0x467 == 0`) and has units (`+0x450 != 0`):

1. `+0xf04` set: `FUN_0043fb96` (rebuild the resource-center list), clear it. Then, with
   `+0xef6` clear, `FUN_0043dcf4` alone times the plan again: a save clears the byte
   (`notes/saved-games-format.md` 6), in the game saved and in the one loaded.
2. Recompute the plan when `now >= +0xedc` (every attr 68 seconds = 30 s): `FUN_0042f912`
   and `FUN_0043dcf4` (`+0xedc = now + attr68 × 1000`). **[sure, disassembled]** The sum is
   formed on the x87 stack (`+0xc5c` × 1000.0f, `fiadd` now) and stored as `f32` before
   `fistp`, so past 2^24 ms (about 4.7 h) the plan falls on the float grid (even
   milliseconds, then coarser); past 2^31 ms `fistp` gives 0x80000000. Ported in
   `Computers::next_plan_ms`.
3. War state cool-down: if `+0xa28 == 2` (at war, §5.0), no own attack goals are alive
   (`+0xab4 == 0`) and the last hit (`+0xee0`, 4.2) is over 60 s ago (`now - +0xee0 > 60000`,
   unsigned), call vtable `+0xa8(1)` (back to state 1) and clear the hit flags `+0xef8`,
   `+0xef7`. It comes before the plan. A computer player overrides that slot (004413f3, vtable
   008264c0; Ghidra made no function of it): when the state changes it clears the plan's time
   `+0xedc`, so the same think plans again with the contact lists, its shuffle's draws with it
   **[sure]** (found 2026-12-22: NeoEE's lab game 929, player 6 at tick 3052). The other writers
   of `+0xa28` (00557175, 005560ba, 0060ae5d, 0060aea5, 0060b476) write it directly and hurry no
   plan. Ported (`Computers::war`), with "an attack goal alive"
   read as a unit of the player holding a player's goal on a unit **[likely]**.
4. Every 60 s: `FUN_0042f7a5`, the population target `+0xccc` (§3.1).
5. When `now >= +0xee8`: `FUN_00430b98` (expansion: enable the next resource center, 4.1.1) **[sure]**, re-arm.
6. `EECPCivilizationManager::Update(now)` (§3).
7. `FUN_006048ab(now)`: empty function.
8. `FUN_004720d8(now)`: combat manager (§5).
9. Exploration manager vtable `+0x14` = `0047b395(now)` (§5.5).

A defeated player with a combat manager only runs `FUN_0046fcf9` (attack commander clean-up).
Finally, defeated or not, the units in the vector at `+0xb7c` (begin `+0xb80`) are killed
**[sure, disassembled at 0043fb00..0043fb7f]**: with the combat manager's `+0x64` saved and
cleared, each unit from the last to the first takes its slot 24 `Kill(1, 0, 0)` (as by damage:
animated, and the Mech Fury's bomb with the two flags clear) and its counted reference is
released (`ReleaseUnitReference_004fcad3`); then the vector is emptied (`VectorClear_00526aff`)
and `+0x64` put back. The vector is filled only by slot 43 (0043f4ed), with the units the path
manager's thirty-second sweep gives up on (`notes/movement.md`), so a computer player's unit
that keeps asking for the same unreachable goal dies at its player's next think. `+0x64` is
set to 1 by the combat manager's constructor (0046f1f1) and read only by `RecordAttackOnUnit`
(0046fd28), which returns at once while it is clear: these deaths are not counted as attacks.
Ported (`computer::swept`, `Computers::kill_swept`, after the think under the Active toggle); a
unit dead since it was handed is passed over **[likely]**. The list is a vector with no limit;
the port keeps every computer player's as one list in the order handed (`swept::Listed`, room
for every unit a world holds; until 2026-12-14 each player held 32, which a stuck army of a
computer player could pass in one sweep), so the units one player was handed, last first, are
its own entries from the back.

`EEComputerPlayer::Update` (0043d8ed, vtable slot 8, named "Update" from a reading) is **not**
the per-tick think but the post-load pass (1.6) **[sure]**; the name in `names/` should be
revisited.

#### 1.4.1 The nation pick, read in the disassembly (2026-11-27)

Read at 0043d3ab..0043d723 in the user's `Empire Earth.exe` **[sure]**. The epoch is the tech
tree's `+0x4e4` (100000 without a tree, and then nothing is listed). Each nation is pushed in this
order when the epoch lies in its range, both ends included; those marked *sea* are skipped on a
waterless map (`+0x181730 & 2`):

| Epochs | Nations |
| --- | --- |
| 0 to 3 | Babylon |
| 0 to 4 | Classical Greece (sea), Carthage (sea), Kingdom of Israel, Assyrian Empire |
| 0 to 5 | Byzantine Rome |
| 4 to 8 | England (sea), Franks, Spain (sea), Kingdom of Italy, Austria, Ottoman Empire |
| 8 to 13 | United States (sea), Germany, Russia, Great Britain (sea), Italy, France |
| 11 to 13 | Rebel Forces, China |
| 12 to 13 | Novaya Russia |

With a non-empty list it draws `U(0, n − 1)` once, applies the drawn nation's file to the player
(`EEApplyCivilizationFile` 00668465, the player as its second argument) and copies the name into
the player's name (`+0x7ac`, through the string assignment at 0x823240). The file is looked up by
the nation's name, first in one folder then the other (`FUN_00667d5a` with 0 and 1); a file that
does not load applies nothing. Applying clears the civilization's bought list (`FUN_0042c5ca`),
resets `+0x49c` from `+0x4a0`, sets the points to 0 and the name, then for each power raises the
points by its price (`CanAfford` 005219f8) and buys it (`EECivilization::Buy` 00521c4b with the
check), so every power is bought and applied through `FUN_00669ade` on top of what the player
already has: nothing undoes a civilization applied before **[sure for the code; likely that a
computer player's lobby civilization was applied before]**.

Ported in `computer::nations` (`Computers::set_nations`, `pick_nation`): the lists, the draw and
the powers through `World::apply_civilization`. The app gives a generated game's computer players
the user's civilization files (`sim::NationFiles`); a scenario or a saved game sets none, as the
original's kind is then 1 or 2. Not kept: the player's new name **[gap: a label]**. `cargo
randommap` applies no civilization to any player, so it makes no pick either.

### 1.6 Saving and loading **[sure unless tagged]**

`EEComputerPlayer::Save` (0043ded9) writes, after `EEPlayer::Save`: the combat manager
(`FUN_00471cb4`: personnel, the attack commander's groups, sub-groups and their units, defense,
intelligence), the civilization manager (`FUN_0046dc72`), the exploration manager (version
`> 0x1f`), `+0xba0` and the land favorite `+0xba8`; then the plan time `+0xedc` (absolute), the
flag `+0xef6` (cleared just before), the hit flags `+0xef8` and `+0xef7`, the first-think flag
`+0xef5`, the attack time `+0xed8` as `+0xed8 - now`, the Active toggle `+0xef9`, the resource
centers (a count, then each `EECPResourceCenter::Save`), `+0xefa`, the copied attributes, the
expansion time `+0xee8` as `+0xee8 - now`, `+0xeec`, the list `+0xb70` (pairs), the toggles,
the sea and air favorites `+0xbac`, `+0xbb0`, and the island time `+0xef0` (absolute). The
civilization manager writes its managers, four flags, its epoch timer `+0x58` relative to now,
the rally buildings `+0x50`/`+0x54` by id (-1 for none) and two more timers relative to now.

Not written: the last hit's time `+0xee0`, the population timer `+0xee4` and the population
target `+0xccc`. A loaded game therefore starts them from the constructor's values, 0 each
(`Initialize` 00431697): the war cools down at once if 60 s have passed since time 0, and the
first think recomputes the population target. Nor are the build manager's `+0x140` (004650f8), the
research manager's `+0x118` (00485844), the personnel's next update `+0x30` (00482384), the attack
commander's next sweep `+0x24` (00450d0b), the exploration manager's next look `+0x28` (0047abb5)
and the bonzai timer `+0x44` (00474556): 0 each, so each is due at the first think. The unit
manager's count in training `+0x13c` starts at 0 too (0048e928), whatever was in the queues.
The defense commander's other times are written as they stand (`Save` 00477656) and its repair
leaves them **[sure]**.

After every player is loaded, slot 8 (0043d8ed) repairs each computer player: the combat
manager's pass (`FUN_00471980`: every group's and sub-group's own pass,
`EECPAttackCommander::RepairPointers`, the defense commander's, and for saves before `0xcb` a
sweep of units held in two groups), the exploration manager's, the civilization manager's
(`FUN_0046db0e`: its managers', a re-count of every unit the unit manager missed, the epoch
timer rebased to now unless it holds the "no epoch" sentinel above 4,000,000,000, the rally
buildings looked up by id with `LookUpObjectById_0053b889` and their references counted, two
timers rebased); then `+0xed8` and `+0xee8` rebased to now, every resource center restored,
the paired attribute copies put in order (min, max), `+0xe10` above 25 replaced by its rounded
square root, `+0xf04` set (rebuild the resource-center list at the next think), any favorite
whose class is unavailable re-picked (or reset to Clubman 20, Stone Frigate 242, Sopwith Camel
72), the chat seed `+0xca0` reset to the slot's `% 10`, and every stranded unit registered.

**The port** keeps a computer player's state in the world (`game::computer::State`:
everything `Computer` holds, the scheduler's cursor and next time), so `game::save` carries it
and `World::checksum` covers it once the computer players have stepped; `Computers` holds only
what it is given (attributes, roster, targeting rows, difficulty, deathmatch), which
`Computers::hash` covers. It saves times absolute, with the clock, which is what rebasing to
now gives, and ids where the original resolves pointers, so neither fix-up is needed. It saves
more than the original: the hit time, the population timer, the hit mailboxes and the cost
reduction it lends the world (which the units' update reads before the computer players next
step), so a save taken mid-game and loaded plays on exactly as the game never saved does
(`a_saved_game_s_computer_players_play_on_exactly`, and on the user's campaigns
`every_campaign_saved_mid_game_plays_on_exactly`), except where a path search waits at the
save, which is asked for afresh as the original does (`ReissuePendingPaths`). The resource
centers are saved rather than rebuilt at the next think. A file's favorites are read
(`scenario::players::Computer::{land,sea,air}_favorite`) and stand where the load's own picks
find nothing (`notes/world.md` 7). The re-pick of a favorite whose
class is missing can find and draw nothing (the tree's replay just failed to pick for the same
epoch), so the port takes the default class alone **[likely]**. The stranding of its
units on cliffs is ported for an original file's load (`notes/players.md` 9.5, 2026-12-14). The attribute
fix-ups need none (read in the disassembly 2026-11-27): the pairs put in order are attributes 6
(`+0xd00`, `+0xcfc`) and 19 (`+0xcf8`, `+0xcf4`), already in order in the shipped table, and
`+0xe10` (attribute 14) is rooted by the setup itself (`Initialize` 00431697 at 004320db:
`fsqrt` in double precision, `fstp` to `f32`, `fistp`, so 35 gives 6), and a load roots it
again only above 25, which a rooted value never is for a table value under 626. The port roots
attribute 14 the same way where it reads it (`Computers::drop_distance`; it took the whole
root before, 5 for 35). A world saved before
the computer players first step (a restart's) loads unstarted, and they start afresh.

**The set-up and the first think after a load** (read 2026-12-20) **[sure]**. `SetUpGame`
(0052e7c8) gives the scheduler a new player list with its cursor and next time 0 (0042f30a), cuts
the sub-sector graph and the areas whole (00427d42), resets the path manager (004a332b) and asks
the waiting paths again from the last (004a3136); then each computer player's slot 55 (0043d74b)
picks its resource centers when it has none, else rebuilds them, and refreshes its attack groups
(004716bc), its sites (0048b778) and its personnel's pool. The repair has set `+0xf04` (0043d8ed)
and cleared the resource manager's `+0x187` (0048c977), so the first think (0043f91a), which makes
no first-think set-up with `+0xef5` set, rebuilds the centers, times the plan, cools the war down,
plans when due, recomputes the population target, and lists the sites and forests afresh with the
resource manager's timers 5, 10, 15, 20 and 30 s ahead (0048d263). The port's think runs the same
steps in that order for an original's file; it picks the centers of a player saved with none at
that think rather than at the set-up, which runs at most a second before it **[port]**. The port's own save
restores the scheduler, the gatherers' timers and lists, the hit time and the population timer as
they stood, and rebuilds only the graph, the centers and the forests
(`game::save::rebuild_derived`): only the port loads it, so every peer does alike.

**Checked against the original** (2026-12-20): `cargo capture replay --save` sets each computer
player beside its record in a game the original saved while it was recorded
(`World::beside_saved_computer`): the flags, the activities, every time above, the held buildings,
the number of requests, the gatherers wanted and the demand. At physics ticks 196 (`neoee-30`) and
2037 (`neoee-29`) both computer players agree in every field. No recording continues a game
saved with computer players, so the first thinks after a load are read, not compared.

**An original saved game's computer players** (2026-12-14, `game::computer::loaded`) **[sure for
the fields, read in the loaders and in `Save` 0043ded9's order]**. `original::load` takes, from
each computer record of a player in the game, what the port's computer player keeps, with the
repair pass's fix-ups, and holds it until the computer players' first step, which puts it over
their fresh state (as the load leaves the record's fields over the constructor's); a port save
taken in between keeps it (version 248). Taken: the first-think flag `+0xef5`, the hit flags
`+0xef8` and `+0xef7`, the plan time `+0xedc`, the attack time `+0xed8` (rebased), the
later-attack flag `+0xf05`, the island time `+0xef0` (the 29th closing word), the AI toggles (the
tuning block's nine bytes are `+0xefc`, `+0xefb`, `+0xf00`, `+0xefe`, `+0xefd`, `+0xeff`,
`+0xf01`, `+0xef4`, `+0xf02`; Active is `+0xef9`), the fishing flag `+0xefa` and the expansion
time `+0xee8` (the tuning block's 16th closing word, rebased); the civilization manager's own
fields (`LoadCivilizationManager_0046d4a7`: `+0x75`, `+0x76`, `+0x78`, `+0x58`,
`+0x79`, `+0x5c`, `+0x74`, `+0x7a`, `+0x7b`, the hold `+0x50`, `+0x64`, `+0x6c`, the wall
manager's part, the hold `+0x54`, `+0x68`, `+0x7c`) and its repair (`RestoreAfterLoad_0046db0e`:
the epoch timer rebased unless above 4,000,000,000, where `+0x78` is cleared and `+0x79` set; the
holds looked up by id; `+0x64`, `+0x6c`, `+0x68` rebased); the resource manager's
demand (slots 2 to 6, the port's), targets and activity 1 (`CivManagerLoadPart_0048c5b2`), whose
repair (`FUN_0048c977`) clears `+0x187`, so its next update lists the sites and arms its timers
again (`Computers::gatherers_relisted`); its seven lists at `+0x04` are the drop-site classes by
resource type, which that update makes again (0048d2b9), and its gatherer deques (`+0xa4`) are
not saved, so the lists start empty; the unit manager's repair, which with Active on gives
every citizen and fishing boat with hit points to list 0 alone (`RegisterAllPlayerUnits` →
`OnUnitCreated_0048b344`), and the resource manager's, which files each of the unit manager's
citizens whose order is a gather in its site's resource list as well (`FUN_0048a4ec`;
`World::repair_loaded_gatherers`, at the first step, once the records are built); activities 2,
3, 7 and 8 (the research manager's `+0x11a`, the unit manager's `+0x140`, the exploration
manager's `+0x2d`, the combat manager's `+0x62`); and the explorers kept (`+4`) and asked for (`+0x18`: the personnel requests by id, which the exploration
manager's repair 0047b157 looks up, each its first slot's class and its expiry `+0x34`). `+0x77` has no reader the port knows **[gap]**. The defense commander's own
words come first and last in `LoadMilitaryAid_0047648f` **[sure]**: its next look `+0x38`, activity
6 `+0x48`, the packages, the next replenish `+0x3c`, the list `+0x14` and the ships' next top-up
`+0x40`, the times absolute. **Corrected 2026-12-20:** the port took none of them and held activity
6 not to be in the file, so a loaded computer player defended nothing until its next plan, then
drew a new replenish time. The list is the sub-groups of the packages `Save` left out, their town
having no building; the repair 004766d8 gives each task mode 1 and ends its task. The combat
manager's wonder marks (`+0x60`, `+0x61`, the check times `+0x34`) and the cells its citizens were
hit in (the map at `+0x04`) are taken too (`World::load_combat_marks`). The build manager's fourteen queues (`EECPBuildManager::Load_00467d18`: each
entry the type and then its tile, which `scenario::computer_fields` frames as a spot's tile and
word) with its timer `+0x144` (rebased by `FUN_00468438`), and the unit manager's fourteen request
lists (`EECPUnitManager::Load_0048f8d6`: the type, the count, the area and the town, kept for a
class with a tech and a count under 300) become the port's one request list, buildings then
units, epoch by epoch, which keeps each queue's order; nothing joins the demand, which the file
holds. The research manager's candidates in their shuffled order (the vector at `+0x04`, which the
rebuild `FUN_00485c17` fills and the save writes first), its fourteen queues as the port's one queue walked by epoch, and the epoch they
were built for (`+0x114`) go to `World::research`; its timer `+0x110` is armed again at the first
update after a load, as `+0x118` is not saved (`Update` 00486a74). The personnel's pool (the
multimap of class and unit, `EECPPersonnel::Load` 00482d0a) and the combat manager's sub-group
counter `+0x5c` go to the port's pool. The resource centers (`EECPResourceCenter::Load`
004887b3: the sites by id, the drop site, the enabled byte) go to `World::centers`, with the drop-off
distance set at the first step, and are rebuilt at the next think (`RebuildResourceCenters`
0043fb96, `Computers::rebuild_centers`, 4.1.2). The wall manager's pairs (`+0x04`), pieces (`+0x14`), gate
(`+0x44`), line (`+0x60`, `+0x68`; the destinations read in the disassembly at 00499250..00499272)
and timer `+0x78` (rebased) go to `World::walls` with its repair's lookups (`FUN_004998a7`).
The combat manager's personnel requests, attack groups and military aid (whose packages name the
sub-groups) are taken too, below. The re-count of the units the unit manager missed (`FUN_0046c777`) is `Computers::count_loaded`,
and the tasks a scenario listed (the combat manager's `+0x14`) come back through
`World::load_tasks` (6.3). What the load reads and nothing reads after it, so that the port drops
it **[sure, every access to each offset looked for in the managers' code]**: the unit manager's
class pairs `+0x124` and their sum `+0x138` (only updated, 0048fb70 and 0049014f); the resource
manager's bytes `+0x180..+0x186` (only cleared, 0048a014, 0048c962, 0048d3a0) and its lists
`+0x04`, only pushed to (0048d2c2); the exploration manager's `+0x2c` (the constructor 0047abe0,
the load 0047affc and the save 0047b28c alone); the combat manager's tasks at hostile targets
`+0x24`; the wall manager's `+0x70`, `+0x74` and `+0x7c` (its constructor, load and save alone)
and `+0x84`, which is set only while `BuildWallLine` 00497c3f runs (00497d5d to 00497dba) for
00499c34 to read, so it is 0 in every save. The branches the loads have for files older than
0.231 read layouts the port refuses (`Error::UnsupportedVersion`). Test: `every_saved_game_s_computer_players_go_on` (the user's saves,
a minute each) and `computer::loaded`'s own.
A loaded player's gatherer lists stand before its first update, so a citizen made, or gone idle,
before that joins the back of list 0 at once (0048b344), as in play.

**The attack groups in a saved game** (2026-12-14, `game::computer::groups::load`; the aid
packages in `computer::loaded`) **[sure for the
offsets, read in the loaders and the repair passes]**. `LoadAttackGroups_004513d3` makes each
group (0x6c bytes) and calls `EECPAttackGroup::Load` (00455a2f): the task (`EECPAGTask::Load`
0044203e: the base `FUN_0047c5f9`, a point then `+0xc`, `+0x10`, `+0x14`; the target unit's id
`+0x1c`, the player's number `+0x20`, `+0x24` (f32), the kind `+0x28`, the mode `+0x2c`, active
`+0x30`, `+0x31`), the sub-groups each by kind (0, 5, 8 land; 1, 7 and 2 the other movements; 3
and 4 the transports; 6 a sixth class), the orders (`FUN_00441d0b`), `+0x60`, the area `+0x68`
and `+0x6a`. A sub-group (`FUN_0045cfea`) reads its members (each a kind, `FUN_00455442`, and
`EECPAttackSubGroupUnit::Load` 00463d6d: the unit `+0x44`, the target `+0x48`, `+0x78`, `+0x7c`,
the bytes `+0x80..+0x82`, `+0x54`, the floats `+0x6c`, `+0x64` (boldness), `+0x60` (courage),
`+0x68`, `+0x50`, `+0x58` (the unit's state), `+0x5c` (its outcome)), a list of spots, a
rectangle, two bases, the task at `+0xfc` (so the kind, mode, active, target and location are
`+0x124`, `+0x128`, `+0x12c`, `+0x118`, `+0x104`), the request's id `+0x188`, `+0x198`, the
aggressiveness `+0x19c` (f32), its id `+0x1a0`, the timers `+0x1a4` (scan), `+0x1a8` (next),
`+0x1ac`, `+0x1b0`, `+0x1b4` (retarget), `+0x1b8`, `+0x1bc` (wait), the splits `+0x1c8`, the
state `+0x1d0`, its kind once more `+0x1d4`, the bytes `+0x1dc..+0x1df` (standby last), the post
`+0x1d8` and the formation `+0x1cc`; a land one (`EECPASGLand` 0044aa6b) two more bases, its transport's id
`+0x23c`, `+0x240`, a byte, two points and a list at `+0x1e8`; a transport (00450bf5) the carried
sub-group's id and `+0xc`. The repairs: the group's (`RepairPointers` 004563d1) drops every
sub-group when `+0x48` is null and otherwise those with no units and no request; a sub-group's
(0045da13) drops members whose unit is gone, gives each unit the state (`+0x324`), looks its
request up by id, calls slot 96 when members are left, and in state 1001 with no rally deadline
(`+0x1c4`, not saved) sets one 10 s on; no timer is rebased. The route query and the position cache are not saved:
a land sub-group with members whose query still waited (the byte) is put in state 1004 and plans the
route again (0044aa6b); any other in state 2000 finds no query and condition 1004 turns its task inactive
(`land_route::missing`), as after the port's own load, and the legs read before the save are
walked on. The port keeps what fits its places and bounds (5.2.34), which since 2026-12-20 are past the
longest lists of the user's 52 saves; before, it dropped about 570 sub-groups of 1,460.

What the port leaves out of these records, since nothing reads it **[sure: every access to each
offset in the classes' code, 2026-12-25]**: the group's word `+0x60`, the commander's `+0x28` and a
member's `+0x50` go from the file to memory and back to a file only; a member's byte `+0x81` is
written by the air's orders and never tested; a member's `+0x68` and `+0x6c` are read only by the
draw that sets them (00463340); a sub-group's `+0x1ac`, `+0x1b0`, `+0x1b8` and `+0x1dc..+0x1de` are set
and copied to a split, and read by nothing; the group's own task's kind and target are read only as the
group is made (00454c70, 00455251). A member's `+0x54` is the kind of its record, which the port
works out from the unit (`prophets::record_kind`, FUN_00455331), as a sub-group's `+0x1d4` is its
place's type. A saved location's object (`+0xc`, `+0x10`, `+0x14`, 0047c5f9) is kept for a sub-group's
task and for its point, which gives the task its own (5.2.32); the leg's (`+0xcc`) is only ever
assigned to. A request's share `+0x24` is worked out again by its repair (004820f0), and its
`+0x3c` is its key once more; when it was made, `+0x30`, only gives the expiry of a file older than
format 0.0xde, whose records do not hold one (004820f0: ten minutes after). The port reads the
current layout alone, so a computer player with requests in such an old file is not read **[gap]**.
The repair of a request keeps a slot of a class that fights and drops any other, held or open
(FUN_00472067, 00482166), and a member of a unit that does not fight goes too (0045da13). It asks
neither whether a unit lives nor whose it is: one that dies or changes hands leaves the pool, its
request and its sub-group in the same call (00471f8e runs 00483ccb and the commander's `RemoveUnit`).
The personnel's own repair (0048379f) then lets each unit stand once in the pool and once in all the
requests: it walks the pool from its first entry, and the requests in their order, each one's slots
from the back, and erases every one of a unit it has met (`Pool::loaded`, `load::met_before`; until
2026-12-25 the port kept both).

**A unit the load strands leaves at once** **[sure: read, and seen in NeoEE]**. The combat hook (00471f8e)
does nothing under the loading flag (`DAT_00918e98`) unless `DAT_00918ea3` is set. That is the world's own
`+0xba3` (the world is the object at 00918300), and `SetUpGame` (0052e7c8) sets it to 1 just before it kills
the stranded (00557585) and to 0 after. So a stranded soldier leaves the pool, or else its requests, and its
sub-group in its kill (00483ccb, 00451684), as one that dies in play does. In NeoEE's code, on a user's save
of tick 248,585, 050051a9 is let go so, and the rally 16 ticks later takes the ten others. A stranded citizen
is not counted in the hit buckets: 0046fd28 asks for the loading flag alone. For some hours of 2026-12-25 the
port kept the stranded in the lists, having missed the write to `+0xba3`, and two of the user's saves parted
from NeoEE.

`OnUnitKilled` (0043f736) runs the civilization manager's hook (0046e246) for an active player with no test of
either flag **[sure: read]**: a stranded builder's site not begun is handed on or filed again (0046569c), a
stranded building's queue is asked for again and its record left (00490866), a Citizen's cost joins the demand
unless it was going into a garrison (0048b2d5), and a wall piece is the wall manager's (00499c79). Then its goals are emptied, which
looks at a builder's site again (3.3.18). The port kills the stranded before the players have their seats, and
makes this up as the seats are taken, before the first command (`World::settle_stranded`). It does so
one unit after the other, as `KillStrandedUnits` (00557585) kills them **[sure: read]**: one whose turn comes later still
stands when an earlier one's site is handed on, and may be given it. Of these, one
LAN game's save shows the wall piece. The 52 saves at hand strand thirteen soldiers, in eight of them, and no
citizen, building or body, so nothing recorded shows the rest. The transports' slot 76 (00450401) boards nobody anew under the loading flag.

**A dead unit in the pool** **[sure: read]**. `RemoveUnit` (00483ccb) erases the first of the pool's entries
and looks at the requests only when the pool had none, so a unit pooled twice, or pooled and in a request,
leaves the other place behind when it dies, and nothing takes it out later:

- The pool's count (00495adb) has it at hand, and a fill (0048260c, 0048166a), which asks only for a
  unit of the class, puts it in a slot and orders none for that slot.
- The request counts it (`+0x38`), so the rally comes as if it lived (00459aad), and it joins the
  sub-group as a member (0045bd56). There it takes no order: an available member is a living one
  (`groups::ready`), and the walk of the members' updates passes over a unit with no hit points
  (`groups::update_members`). It counts wherever the members are counted without such a test.
- A unit that dies in play is gone at once, even one killed by the order its own sub-group is giving it in
  that sub-group's update (an airplane with nowhere to land crashes as it takes a move): the update goes
  on with the unit out of its list. The port's update works on a copy, which until 2026-12-25 put such a
  unit back, dead; the copy now follows the loss (`Groups::follow`).
- A disband gives the members back through 00483a4d, which asks whose the unit is and whether it is
  held, not whether it lives, so it is pooled again, and 00482425 and 00450e07 put it in the group of the
  area where it lies. A request that ends gives back the living alone (00481857: hit points above 0).
- The list holds the unit's object, counted, so it goes on naming the dead unit after its body is
  deleted, and never another. The port's lists hold ids, and no slot of its unit table is given to another
  unit, so an id finds the same dead unit. One case differs **[port]**: a unit made anew by an upgrade
  takes over its slot under a new id, and the lists follow it there; the second record of a unit pooled
  twice, which the original leaves naming the old object, then names nobody.

The port does the same since 2026-12-25; until then it neither counted such a unit nor took it, and
dropped it from its group at the group's next update. None of the 102 computer players in the user's saves
has a dead unit in its pool, its requests or its groups, or a unit pooled twice.

**A request that counts too many** **[sure: read]**. The load's repair counts a request's filled slots
(`+0x38`, 004820f0); the personnel's repair then erases every further slot of a unit it has met
(0048379f through 00484195), which touches the slots alone, and works the share out from the old count
(00484d5a at 004839ee). So a request that held a unit twice counts one too many from then on. It is full
(1.0, condition 1000) with a slot open, and takes no more offers then (00482aba); with no slot open it is
past full, which is not 1.0, and never rallies until its slots change or it lapses (0048199a sets 1.0).
The port keeps the difference (`groups::Head::surplus`, saved and hashed). None of the user's saves has
such a unit.

### 1.5 The activity plan: `FUN_0042f912` **[sure for mechanics, likely for meanings]**

Each plan pass first clears nine "activity enabled" flags, then builds an ordered list of
activities whose resource conditions hold, and enables only the first `attr66 + 1` (= 5)
entries. `FUN_00431156()` enables all ten.

| Activity | Flag it enables | Condition (`stock[resource] >= attr`, `FUN_0043f66f`) |
| --- | --- | --- |
| 0 | civ `+0x7a` (epoch advance allowed) | time to next attack > attr65 s **and** time to next epoch < attr64 s |
| 1 | resource manager `+0x188` | wood >= attr56 (1) |
| 2 | research manager `+0x11a` | gold >= attr57 (200) |
| 3 | unit manager `+0x140` (auto citizens) | food >= attr58 (1), and time to next attack > attr65 s |
| 4 | civ `+0x7b` (building counts) | wood >= attr59 (300) and stone >= attr59 (entry 4 of the table at 0043f6da compares with +0xe40, as entry 9 does; attr60 (120) is for activity 5, which no plan lists; the port asked 60 of stone until 2026-12-20) |
| 6 | defense commander `+0x48` | food >= attr61, gold >= attr61, iron >= attr61 (80), **or** a building or citizen was lost (`+0xef8`, `+0xef7`) |
| 7 | exploration manager `+0x2d` | food, gold, iron >= attr62 (1) |
| 8 | combat manager `+0x62` | gold >= attr63 (120) |
| 9 | civ `+0x7c` (houses) | wood >= attr59 |

(Activity 5 has a threshold, attr 60 / `+0xe44`, but no flag.) The order of the list depends
on the war state `player + 0xa28` (§5.0):

| State | Order |
| --- | --- |
| 0 (peace, no contact) | 3, 1, 0, 6, 4, 7, 9, 2, 8 |
| 1 (contact) | 0, 2, 1, 3, 4, 9, 6, 7, 8 |
| 2 (war) | 8, 6, 4, 3, 1, 9, 2, 0, 7 |

So at peace the AI favors citizens, gathering and epochs; at war, the combat and defense
managers come first. A second list is shuffled (`FUN_00440311`, `URandom`) and merged in some
cases; the exact merge is not clear **[gap]**. Read in the disassembly on 2026-11-27: see 1.5.1.

#### 1.5.1 The plan's two lists, read in the disassembly

Read at 0042f912..004301a4 in the user's `Empire Earth.exe` **[sure]**.

- **Two lists.** Each push goes to one of two vectors (`ebp-0x10` and `ebp-0x2c`), which Ghidra
  lost. By the war state, the first list takes, in order, 3, 1, 0, 6, 4, 7 at peace; 0, 2, 1, 3, 4,
  9 at contact; 8, 6, 4, 3, 1, 9 at war. The second takes 9, 2, 8 at peace; 6, 7, 8 at contact;
  2, 0, 7 at war. So the table above is the two lists end to end, but the second is never in that
  order.
- **The merge.** When both lists hold an activity, the second is shuffled in place
  (`random_shuffle` through 00440311: one draw per element after the first) and appended to the
  first (`vector::insert` at its end, 004605d9). With the first list empty nothing is merged and
  nothing runs. Then the first `attr66 + 1` entries of the first list are enabled.
- **The windows** are compared in milliseconds: activity 3 needs the time to the attack above
  attribute 65 × 1000, activity 0 that and the time to the epoch below attribute 64 × 1000, each
  time 0 once passed.
- **The first think** plans before it times anything (`Think` 0043f91a: the plan, then
  `SetNextPlanTime`, `SetNextAttackTime`, ...), so its plan sees the constructor's attack and
  epoch times, 0: activities 3 and 0 are off at the first plan. (The port's attack time was
  `u32::MAX` there until 2026-12-20, so its computer players queued a citizen at once.)
  `cargo battle`'s checksum moved with it, from `d3b71a3a43f87ae7` (computers
  `63d8e04341867e4d`) to `7029232e104443ab` (`6131cbabebee5ca1`): with that one line taken out
  it is the old one again; the alive counts are the same.

So with rich stock at peace the first list fills the five places and houses (9), research (2) and
combat (8) run only once the attack is due or past (3 and 0 drop out) or a threshold fails; then
one or two of them, by the shuffle. The port (`economy::plan`) does exactly this.

---

## 2. dbcpbehavior: attributes, difficulty and personality

### 2.1 Layout **[sure]**

`FUN_004d070e` loads `db/dbcpbehavior.dat` (124 records of 0x38 bytes; schema in
`schemas/dbcpbehavior.tsv`) to `DAT_008cfa80 + id × 0x38` for every record with `id > 0`
(record 117 has id -1 and is skipped). Each record has three values: `first` (+0x10, i32),
`second` (+0x1c, i32), `third` (+0x30, f32), with editor slider ranges.

### 2.2 How difficulty picks a value **[sure]**

There is no personality selection: every computer player reads the same table, and only the
difficulty `+0xba4` and the deathmatch flag vary the values. The three slots are used in
three ways depending on the attribute:

- **Per difficulty**: easy = first, medium = second, hard = third (e.g. attr 11, 98, 4, 88).
- **Two-slot modifier**: easy = first × 0.01, hard = second × 0.01, medium = 1.0 (attrs 2,
  7, 23, 29, 96, `FUN_00430feb`, `FUN_00431015`, `FUN_0043118f`, `FUN_004310f9`).
- **Range**: `lo = first`, `hi = second`, drawn uniformly (attrs 1, 6, 28, 89, 102).
- **Deathmatch** replaces several modifiers with attrs 122/123 (three slots, ×0.01) and attr
  107's third slot.

Scenario triggers can overwrite these fields at run time (§6). Attribute 2 in that trigger
effect sets the difficulty field itself (§6.1).

### 2.3 Attribute table

Values are first / second / third. Field offsets are on `EEComputerPlayer`.

| Id | Name (Language.dll) | Values | Fields | Use |
| --- | --- | --- | --- | --- |
| 1 | Initial Attack Delay | 20 / 40 / – | `+0xd2c` lo, `+0xd28` hi | first attack, minutes (§5.1) |
| 2 | Attack Delay Modifier | 290 / 30 | `+0xd08`, `+0xd0c` | ×2.9 easy, ×0.3 hard |
| 3 | Citizen Percentage | – / – / 0.45 | `+0xbdc` | citizens wanted = 0.45 × population limit |
| 4 | Troops to Assist Allies | 15 / 15 / 15 | `+0xcc0..+0xcc8` (× 60000) | aid re-send interval for a human ally, min |
| 5 | Ships to Maintain | 0 / 2 / 3 | `+0xcb0..+0xcb8` | ship top-up target |
| 6 | Attack Frequency | 14 / 17 | `+0xd00` lo, `+0xcfc` hi | later attacks, minutes |
| 7 | Attack Frequency Modifier | 140 / 90 | `+0xcec`, `+0xcf0` | ×1.4 easy, ×0.9 hard |
| 8, 9, 10 | Number of Land / Sea / Air Explorers | 1, 1, 1 | `+0xd90`, `+0xe18`, `+0xcd4` | §5.5 |
| 11 | Attack Group Modifier | 80 / 110 / 200 | `+0xd30..+0xd38` | group size ×0.8 / ×1.1 / ×2.0 |
| 12 | (unnamed) | 60 / 40 | `+0xc64`, `+0xc60` (×0.01) | group-size range and army threat weights |
| 13 | (unnamed) | 80 / 80 | `+0xce8`, `+0xce4` | attack group size percent range **[likely]** |
| 14 | Resource Drop-off Distance | 36 | `+0xe10` (square-rooted: 6) | site search radius |
| 15 | Research Frequency | 100 | `+0xe04` | research interval, seconds |
| 18 | (unnamed) | 0 | `+0xd04` | extra first-attack minutes per epoch span |
| 19 | Attack Frequency Boundaries | 0 / 299 | `+0xcf8`/`+0xd24` min, `+0xcf4`/`+0xd20` max | clamp of attack delays, minutes |
| 20 | Defensive Unit Cap | 0.45 | `+0xc38` | share of the army for defense |
| 22 | (unnamed) | 0 | `+0xbc4` | extra later-attack minutes per epoch span |
| 23 | (unnamed) | 200 / 100 | `+0xe08`, `+0xe0c` | research interval ×2.0 easy, ×1.0 hard |
| 24..27 | Attack Wonder / Enemy / Claim Resource / Revenge | 100, 71, 20, 10 | `+0xcd8..+0xce0` (25..27) | attack kind choice (§5.1) |
| 28 | Epoch Frequency | 50 / 70 | `+0xd5c` lo, `+0xd58` hi | epoch delay, minutes |
| 29 | Epoch Frequency Modifier | 150 / 75 | `+0xd60`, `+0xd64` | ×1.5 easy, ×0.75 hard |
| 30..42 | Desired Number of Barracks ... Cyber Laboratories | see db | `+0xe54..+0xe8c`, thirds `+0xd98..+0xdd4` | §3.3 |
| 43 | Number of Military Units to Train | 0.1 | `+0xc44` | not traced **[gap]** |
| 44 | Ships to Maintain (Deathmatch) | 6 / 8 / 10 | `+0xca4..+0xcac` | |
| 45 | Specialized Unit Percentage | 0.1 | `+0xbc8` | **[gap]** |
| 46, 47 | Unit / Unit Attributes Selected for Improvements | 2, 2 | `+0xd84`, `+0xd80` | **[gap]** |
| 48 | Maximum Attack Response Range | 8 (squared at load) | `+0xc40` | read by the unit auto-response (`EEUnitClass::virtual_39`), not the commanders |
| 49, 50, 51, 52 | Priest / Prophet / Hero / Carrier Usage | max, chance %, share of the population cap (5.6.0) | max / share / chance: `+0xdfc/+0xc4c/+0xc50`, `+0xe00/+0xc54/+0xc58`, `+0xd7c/+0xc34/+0xc30`, `+0xcd0/+0xbc0/+0xbbc` | §5.6 |
| 53, 110 | RPS Selection Non-Islands / Islands | 0.8, 0.4 | `+0xbcc`, `+0xbd0` | **[gap]** |
| 54 | Specialized Unit Selection Chance | 0.15 | `+0xbd4` | favorite list vs general list |
| 55..63 | (unnamed) | 200, 1, 200, 1, 300, 120, 80, 1, 120 | `+0xe34, +0xe30, +0xe48, +0xe2c, +0xe40, +0xe44, +0xe3c, +0xe38, +0xe4c` | activity thresholds (§1.5) |
| 64, 65, 66 | (unnamed) | 100, 30, 4 | `+0xe28`, `+0xe24`, `+0xe20` | plan: epoch window s, attack window s, activities - 1 |
| 67, 96 | Unit Cost Reduction Medium / Easy & Hard | 1.0; 1 / 1 | `+0xbb4`; `+0xd48`, `+0xd4c` | "Cheat" toggle cost scale, × 0.01: every price a hundredth (4.2.1) |
| 68 | (unnamed) | 30 | `+0xc5c` | plan interval, s |
| 69 | (unnamed) | 0.1 | `+0xc48` | threat threshold for aiding allies |
| 70..85 | Guard percentages | 0.68 chokepoint, 0.1 continent, 0.25 high ground, 0.45 air chokepoint, 0.65 town, 0.45 waterway | `+0xbf0..+0xc2c` | §5.4 |
| 86 | (unnamed) | 3 | `+0xd94` | chokepoint guard trim |
| 87 | Defense Group Size Modifier | 30 / 60 | `+0xd54`, `+0xd50` | defense group size percent range |
| 88, 116 | Defensive Unit Update (DM) | 35 / 35 / 20; 10 / 6 / 4 | `+0xeb0..`, `+0xebc..` (× 60000) | replenish interval, min |
| 89 | Initial Delay in Replenishment | 1 / 1 / 1 | `+0xd8c`, `+0xd88` | first replenish, min (random in range) |
| 90 | Town Guard Percentage | 0.45 | `+0xbd8` | town guard vs raid |
| 91 | Computer vs Computer Aggression | 10 | `+0xbb8` | chance (×0.01) to target computer enemies |
| 92, 93 | (unnamed) | 2.4, 0.6 | read in `FUN_0042f7a5` | population target weights |
| 95 | Desired Number of Towers | 2 / 16 / 0.99 | `+0xe88`, `+0xdd0`, `+0xc70` | towers; `+0xc70` also scales the site-search radius |
| 97 | Expansion Timer | 600 / 400 / 200 | `+0xd70..+0xd78` | s, by difficulty |
| 98 | Population Limit Adjustment | 70 / 90 / 140 | `+0xdf0..+0xdf8` | ×0.7 / ×0.9 / ×1.4 |
| 99, 100 | Town Center / Capitol Upgrade Timer | 5, 60 | `+0xe1c`, `+0xe90` | minutes |
| 101 | Computer Player Extra Resources | 100 | `+0xe14` | added once at start |
| 102 | (unnamed) | 1 / 12 | `+0xd68`, `+0xd6c` | catch-up epoch delay range, min |
| 103, 104, 106 | (Easy/Hard/Med.) Min Number Military Buildings | 2/2, 2/4, 1/3 | `+0xdd8/+0xddc`, `+0xde8/+0xdec`, `+0xde0/+0xde4` | second value in deathmatch |
| 105 | (unnamed) | 10 / 30 | `+0xbe0` (×0.01), `+0xeec` (min) | early deathmatch group scale and its duration |
| 107 | (unnamed) | 150 / 70 / 40 | `+0xbe4`, `+0xbe8`, `+0xbec` (×0.01) | epoch catch-up scale easy / hard / deathmatch |
| 111, 112 | Naval / Air Unit Weight | 0.6, 0.7 | `+0xc68`, `+0xc6c` | pull the air (111) and sea (112) shares toward the target's (4.4.1) |
| 113 | Desired Number of Flame Throwers | 3 | `+0xe94` | **[gap]** |
| 114, 115 | Town Guard Update (DM) | 55/55/25; 10/6/4 | `+0xe98..`, `+0xea4..` (× 60000) | aid re-send interval for computer allies, min |
| 118 | Minimum Ship Maintenance Timer | 4 | `+0xcbc` | min |
| 119 | Siege Weapon Percentage | 35 | `+0xc3c` (×0.01) | group size scale in the unit selector **[likely]** |
| 120 | Bonzai Attack Level | 9 | `+0xd3c` | citizen rush when the army is smaller |
| 121 | Island Expansion Timer | 8 / 6 / 4 | `+0xec8..+0xed0` | min |
| 122, 123 | DM Attack Frequency / Initial Attack Modifier | 25/17/8, 17/13/8 | `+0xc74..+0xc88` (×0.01) | deathmatch attack timers |

---

## 3. Economy

All of this runs from `EECPCivilizationManager::Update` (0046e2c7) once per think.

### 3.1 The civilization manager loop **[sure]**

1. First call (`+0x75`): request tech 0x36c4 and the starting citizen target
   (`FUN_0048b9e9`).
2. If `+0x79`: `SetNextEpochAdvanceTime(now, 0)`.
3. Sub-manager updates in this order: unit manager (`FUN_00490ad6`), resource manager
   (`FUN_0048d263`), build manager (`FUN_00468540`), research manager (00486a74), wall
   manager (`FUN_00499e20`).
4. Epoch check (§3.6) unless an advance is under way (`+0x78`).
5. Every 30 s (timer `+0x5c`, plus whenever `+0x74` asks): building counts `FUN_0046cd18`
   (only acts when activity 4 is on), logging "checking building counts".
6. With the Build/Repair toggle (`player + 0xefc`): repair every 31 s (`FUN_0046d77d`), town
   center upgrade every attr 99 minutes (`FUN_0046e51e`), capitol upgrade every attr 100
   minutes (`FUN_0046e817`); neither upgrade fires on its first expiry. The upgrades were not
   read **[gap]**.
7. Every 59 s with activity 9: houses (`FUN_0046d06b`).

The population target `+0xccc` (`FUN_0042f7a5`, every 60 s) **[likely]**: with `own` = own
population limit (`EEPlayer::virtual_31(0)`) and `other` = the largest current population
among the other players (each capped at `own`), the target is
`round((other × attr92 + own × attr93) / (attr92 + attr93))` × attr 98 by difficulty. It is
`own` in deathmatch, in some game options, or with the "Ignore" toggle (`+0xf02`).

#### 3.1.1 The population target, read in the disassembly

Read at 0042f7a5..0042f911 and 004311b9 in the user's `Empire Earth.exe`.

- **It is the computer player's population cap** **[sure]**. `EEComputerPlayer`'s vtable
  (008264c0) slot 31 is 004311b9, a function Ghidra did not make: with "Ignore" on it returns
  `EEPlayer::GetPopulationCap` (00556ebc, the player's own cap); otherwise it returns `+0xccc`,
  first computing it when it is 0 and the "Active" toggle `+0xef9` is off. Slot 31 is what
  `EEPlayer::CanBuildTech` (0055574d), the production update (00624df8),
  `EECPUnitManager::GetWantedCitizenCount` (0048eddb) and the caster joins (5.6) ask, so a
  computer player trains, and wants citizens, against its target rather than its cap.
- **Own** is `GetPopulationCap` called directly (not through the vtable) **[sure]**.
- **Other** is the largest `EEPlayer::CountPopulation(1, 1)` (00556e11) among players
  1..`DAT_009183cc - 1` whose slot 29 (vtable `+0x74`) is true, each held to `own`. Slot 29 is
  "is human": `EEHumanPlayer`'s (004b129c) returns 1, `EEComputerPlayer`'s (004b129f) 0
  **[sure]**. So only human players count; with none, `other` is 0 and the target is
  `round(own × 0.6 / 3) × 0.9` on medium, a fifth of the cap.
- **Weights** **[sure]**: `own` is weighted by attribute 93's third value (`DAT_008d0f08`,
  0.6) and `other` by attribute 92's (`DAT_008d0ed0`, 2.4); the mix is stored as `f32` and
  rounded to nearest (`fistp`), then multiplied by attribute 98 for the difficulty
  (`FUN_00431163`: the whole percentage times the float 0.01) and rounded again.
- **Own cap instead** **[sure for the branches]**: deathmatch (`FUN_00431141`), or an entry
  of the list at 0x918300 for which `FUN_0052c3a0` is true and `FUN_004413d0(player+0x45c)` is
  false (the teams, 5.4.8). With "Ignore" on the function returns at once and leaves
  `+0xccc` as it was.
- **When** **[sure]**: the think calls it when `now >= +0xee4` and sets `+0xee4 = now +
  60000`; the timer starts at 0, so the first think computes it. `FUN_00474a6f` (deathmatch
  start) also computes it when slot 31 answers 0.

The port (`game::computer::population`) sets the world's per-player target from these rules;
a game without a population limit has no cap and so no target. While "Ignore" is on the port's
cap is the player's own and the target stays as it was, as in 004311b9 and 0042f7a5; until
2026-12-20 both waited for the next 60 s pass, so a trigger's toggle took effect late.

**Before the first pass the cap is 0** **[sure]**: the constructor leaves `+0xccc` 0 and nothing
but 0042f7a5 writes it, so an active computer player asked before its first think has a cap of 0.
An ally's flare in the game's first tick asks: `PickDisplayName`'s slot (0043d724) has the combat
manager answer (`RespondToAttack` 0047111d) and make a group (00450f36), whose movement split
(00473ce2) then finds no place for ships or aircraft and asks land for the whole group; on an
island map the group comes out empty and is not made (mixed game 5003, probed at 00494f38 to
00494f48). The port answered the own cap there until 2026-12-22. A deathmatch's start forces
come before the pass too, so 00474af0 works the target out for them. An inactive player, whose
target slot 31 would work out when asked, still answers its own cap in the port **[port]**.

### 3.2 Citizens and gathering

**How many citizens** **[sure]**: wanted = `round(attr3 × population limit)` (0.45,
`FUN_0048eddb`). The unit manager trains citizens when there is population room, activity 3 is
on, and no Citizen (0x20) or Female Citizen (0x1e0) is already requested or queued:
`count = wanted - (citizens + female citizens + fishing boats)`, capped at 10 (5 under a game
option bit), requested with `FUN_0048fb70(0x20, count, 0, 0)`. Which of the two citizen kinds
is trained is decided at training time (`notes/economy.md`: a `URandom < 0.5` draw).

**Per-resource targets** (`FUN_0048d0a2`, every 5 s) **[sure]**: the resource manager keeps,
for resource types 2..6 (food, wood, stone, gold, iron):

- `D[t]` at `+0x134 + 4t`: demand. Every request for a unit, building or tech adds its cost ×
  count (`FUN_0048b9e9`); only placing a building and a cancel's leftover subtract
  (`FUN_0048d050`), so a unit trained or a research started leaves its cost in: the economy
  gathers by what it has asked for over the game (corrected 2026-12-03, 3.2.3).
- `T[t]` at `+0x150 + 4t`: target gatherer count.
- a gatherer list per type at `+0xa4 + 0x14t` (type 0 holds unassigned citizens).

Algorithm: if the smallest `D` is negative, add its magnitude to every non-zero entry;
`N` = all citizens in lists 0 and 2..6; `T[t] = round(D[t] / ΣD × N)`; for stone, gold and
iron cap `T[t]` at (resource centers with a site of that type) × 6 (dbworld row 22); if
`D[t] > 0` and `T[t] < 2` then `T[t] = 1`; if `D[t] < 0` then 0.

**Assignment** (`FUN_0048a554`, every 10 s, while the Gather toggle `+0xeff` is set)
**[sure for structure, likely for meanings]**:

1. Free citizens: from each list, those not busy, and those whose site is gone or depleted.
2. For each type with `T[t] > count[t]`, assign `min(deficit, free)`:
   - Food: forage/hunt sites (`FUN_0048bba8` with preference pairs (1,1), (0,1), (0,0)),
     same land region only, at most 6 per site; then farms. Without farming (`+0xefa == 0`)
     it builds farms with `EEUGBuildRepair` goals; with farming it sends citizens to farms
     next to granaries and, when food is short and fewer than 8 citizens are free, requests
     a fishing boat (`FUN_0048fb05`, at most every 30 s).
   - Wood: one site (`FUN_0048c060`) for all of them.
   - Stone, gold, iron: `FUN_0048c204` walks the resource centers newest first and takes the
     first site of the type that is enabled, has amount left, fewer than 6 gatherers, is not
     threatened (`FUN_004660b9`), is more than 100.0 from every non-allied player's nearest
     object, and is in the citizen's land region (3.2.1).
3. Leftovers go to idle handling (`FUN_0048a1ae`, `FUN_0048a2b9`) **[guess]**.
4. Every 15 s (with Explore toggle `+0xefd`): prune lists and send idle citizens (action
   5000) back to work (`FUN_0048b705`).

#### 3.2.3 The demand counter and island expansion, read in the decompilation (2026-12-03)

Read at 0048b9e9 (`AddDemand`), 0048d050 (`RemoveDemand`), 0048c595, 0048b6e8, 0048d0a2,
0048fb70, 0046802d, 00468189, 0046e2c7, 0048eddb, 00485f57, 0048b2d5, 0046e246, 0043f565,
00468540, 0048a382, 0048aa03 (the mineral pass), 00482f68, 0048260c, 00481caa, 004815d4,
00482a90, 00481c6b, 0048199a, 0048eb80, 0048f18f with the screen 00827a68 (slot 1, 0048159d,
disassembled), 005ef738, 004928b7, 0048e9d8, 0048ea2e, 00482028, 00482908, 0047bdab, 004707d8,
00483c59, 0048166a, 0048cc10, 00615a1f, 00615cbc, 00615cf5, 00615e6a and 0055c567.

- **The demand is a counter** **[sure]**. `AddDemand` adds a tech's five costs (node `+8`,
  `+0x24..+0x34`), each through the computer player's slot 27 (`AdjustCost`) and only when that
  is above 0, times the count, to `+0x134 + 4t` (t from 2); `RemoveDemand` takes them off. The
  adds: `RequestUnits` (merged, and filed: both), `QueueBuilding` (0046802d) and
  `QueueBuildingAt` (00468189) once, `QueueResearch` (00485f57) once for a tech that is not an
  epoch, the civilization manager's first update (0046e2c7: the Citizen's, class 0x20's, tech
  times `ROUND(+0xbdc × slot 31(0))`, `FUN_0048eddb`), a lost Citizen or Female Citizen
  (`CivManagerOnUnitAttacked` 0046e246 → `FUN_0048b2d5`: the Citizen's once, unless the
  citizen's goal `+0x1ec` is an `EEUGLoadGarrison`, RTTI 008a2050; the hook runs first in
  `EEComplexUnit::Kill`, before the goals are cleared) and `PayUpgrade` (0043f565, the upgrade's
  price). The takes: `Update` (00468540) once for a building placed, and `CancelUnitRequests`
  for what it could not take off the lists and queues. The player's income takes it off too
  (below), and nothing else writes the words but
  `ComputeGathererTargets` (0048d0a2), which, when the least of the five is below 0, takes it
  from every word that is not 0 and stores the result. So a unit trained, a research started or
  a request cancelled leaves its cost in, and the gatherers are split by what the player asked
  for over the game. Ported (`computer::demand`, saved, save version 196): the port's demand had
  been derived from the requests and research waiting **[port before]**; a citizen killed by its
  own player's think (the kill list, the naval top-up's deletions) adds to the world's copy of
  the state, which the think's held state takes before it is put back (`demand::settle`)
  **[port]**; an answer to an attack, a wonder's, an epoch's attack and a scenario's group hold
  the state apart the same way (`demand::held`, `demand::put_back`; before 2026-12-22 the levels
  their new groups bought were lost from the demand, found by probing NeoEE in a recorded game).
  `PayUpgrade`'s
  (0043f565, disassembled): for a class with a tech and an upgrade table, each cost times the
  class's price factor (`stats+0x90`) times `f32(level × the stat's share)`, stored as `f32`,
  rounded to nearest and passed through slot 27, added when not 0; ported for the levels
  `computer::improvements` buys, through the same world copy (`World::upgrade_demand`).
- **Income comes off the demand** **[sure, disassembled; corrected 2026-12-20]**. A player's
  resources are added by its slot 18; `EEComputerPlayer`'s (0042f783) adds to the stockpile and
  calls 0048b6e8, which takes the amount off `+0x134 + 4t` (nothing for 0), below 0 too. So what
  citizens deliver, a tribute received, a cheat and every refund that goes through the slot (a
  cancelled item, building or research) lower the demand. A trigger's resources (005ac7f5) and
  the first think's extra ones (0043f9af) are written to the stockpile directly and do not; nor
  does spending (slot 0043f526). So the gatherers are split by what the player asked for and has
  not yet earned. Ported as `World::income_demand`.
- **The island expansion** (0048a382) **[sure for the flow]**. From the mineral pass (0048aa03):
  with the deficit left or the timer due (`FUN_0043123a`), the map an island map, and
  `FindMineralSite(type, 0, 1)` a site, every free citizen is popped; those on the base's area
  (`GetTileAreaId_00412f4c` at the base, `+300`/`+0x130` of the build manager's `+0x3c`; every
  citizen when the base is unset or of area 0) are pushed to a vector, which with anyone in it
  goes to the expansion with the site. The expansion takes the preferred transport (0046d0ef)
  and makes a personnel request for one (`FUN_00482f68`: id from the personnel's counter
  `+0x2c`, group `+0x2c` 0, region `+0x28` 0, expiry now + 600 s, one class slot `{0, class, -1,
  0}`), whose fill (0048260c) finds the class in the pool (the multimap by object id `+4..+8`)
  and adds its first unit (`FUN_0048166a`: the slot's unit set, `+0x38` one more, `+0x24` the
  share, `u+0x324` 0x46cd3) or else orders it once (`FUN_00483a2b` → `RequestUnits(class, 1,
  group, region)`, the slot's `+0xc` set). Filled: `u+0x324` 0x46cd7, the request released
  (`FUN_00482028`), the player's slot 19 (`SetFlag341_005553de`: `u+0x341`, cleared by the
  player's slot 50 as the transport goes idle with at most one goal, 4.2.2, which pools it again;
  until then the pool's entry `FUN_004707d8` refuses it), and the load (0048cc10), which answers 1 on
  every path, so the timer is re-armed (0043deb4). Not filled: `CloseUnfilledSlots`. Then the
  request is deleted, and, unfilled, with the record of the class under four units and the
  class neither in the request lists (0048e9d8) nor in a producer's production or waiting items
  (0048ea2e), `RequestUnits(class, 1, 0, 0)`. So with no transport standing, each pass orders
  one, cancels it (the units in training one less, its cost staying in the demand) and orders
  one again: two costs in the demand the first time, one after (merged and shrunk back); with
  the transport's Dock unbuildable the order files nothing and the cancel's leftover takes one
  cost off the demand.
- **The load** (0048cc10) **[sure for the flow]**: `EEUGUnloadTransport(transport, x, y, 1)` at
  the site's position (+0x1c, +0x20), its point as given while nobody is aboard (00615a1f asks
  `ComputeApproachPoints` only with occupants, and leaves the water point and the shore tile 0, 0
  till then: a point the activation refuses is sailed to the map's corner); with somebody
  aboard already, from a load that ended early, the site is asked there and then, and the goal
  holds the point that gives, from which the activation asks again (`unload_for_site`; air game
  9220, tick 20,225: from (18, 29) the point (14, 30), and from that the ship's own tile as the
  water point); `CanUnloadAtPoint_00615cbc` (class slot 61)
  false deletes it and ends. Else the transport's goals are cleared and the unload goal pushed
  (back); `capacity (+0x54c) / population (+0x558 of the first citizen's class)` citizens (the
  vector cut there) go into an `EEUGLoadTransport` (0061487f) pushed in front, the transport
  set to 8000; an `EEUGGather(site, 0, 1)`; each citizen's goals cleared, the gather's clone
  pushed (back), the load's clone in front, 8000. When the unload goal comes up, its activation
  (00615e6a) asks the point again (00615cf5) for a transport with occupants of a player that is
  not human whose first occupant is of unit class 6 or 22. No zone is asked of the gather goal,
  which waits behind the load's clone (`computer::island`; until 2026-12-20 the port gave a walk
  to the site's tile in its place, as a player's order to another island does, so the citizens
  landed and gathered nothing).
  The orders plan their paths inside the call (state 8000), so round water or a wall the head of
  the queue is a waypoint when it returns; the unload and the gather goals still go behind the load
  (seed 40009 of the emulator: the port asked the head, and queued neither).
- **`CloseUnfilledSlots`** (0048199a) **[sure]**: for each slot from the back with no unit and a
  class: `CancelUnitRequests(class, 1, +0x2c, +0x28)`; when that leaves some, the screen
  (00827a68, its slot 1: an entry of the class adds its count to `+8` and leaves its group and
  region in `+0x14`, `+0x10`) walks the requests (`GatherUnits` with `+0xd` only) and the cancel
  is asked again with the last match's group and region (zeros with none); the slot is erased.
  The walk goes on after the lists through each building's item in production and its waiting
  ones (0048f296..0048f39c), shown to the screen as entries of one with group 0 and region 0. So
  while a unit of the class is under way anywhere, the last match is that one, the second cancel
  asks with zeros, and a request filed for a town or an area stays (LAN game 442, a ship at tick
  8,921: the original kept its request and trained it the next think).
  The share `+0x24` becomes 1.0.

Ported in `computer::{demand, cancel, island}`; the pool is the player's units of the class in
no group, not exploring and not held, in unit order **[port]**; the hold is kept by the
computer player for these transports (eight, saved) **[port]**; the load is the port's
(`World::order_load`, whose boarding drops a passenger's queued goals, so the gather goal is
queued but the citizens are idle on landing and the next assignment sends them) **[port]**, and
the unload goal queued behind the load asks its point again as it comes up
(`World::unload_reapproached`, from `goal_start`).

#### 3.2.1 The mineral search, read in the decompilation (2026-11-27)

Read at 0048c204 (`FindMineralSite(type, citizen, newest_first)`), 004886f2, 005563f1
(`GetNearestTown`) and the mineral pass of 0048a554 **[sure for the flow]**. The centers are
walked from the last to the first when the third argument is set (the assignment always sets
it), else from the first. Each enabled center answers only with its first site of the type with
something left (`FindResourceUnit`); that site must be on a tile the player has explored, have
fewer than `dbworld` row 22 (6) gatherers of any player (`GetResourceWorkerCount_0052e5f7`),
something left, an anchor tile that is not deep water (tile class 1), not be threatened
(`IsResourceSiteThreatened` 004660b9), and no other player, the world's slot 0 included
(`DAT_00918374` on), whose stance toward us is not
hostile (`other+0x9e4[us] == 0`) may have its nearest town on the site's area
(`GetNearestTown(site, 1)`, towns from the back by their closest point) with that town's point
(slot 6) within a squared 100.0 (`DAT_00825238`) of the site. With a citizen given, the site's
area body (`GetAreaBodyId_00425f9f(…, 2)`) must be the citizen's. The first site passing is
returned; a center whose first site fails is passed over whole. The assignment asks once with
the first free citizen, sends free citizens to the site while the deficit lasts and the site
has room, then asks again. Ported in `game::computer::minerals` and the economy's assignment;
the threat test is a gap (no influence grid), the towns are the port's with slot 5's closest
point standing for slot 6's, and the world's slot is passed over.

The gather order `FUN_0048c81c` is in 3.2.2.

**Which tile a search measures from** **[sure, read again 2026-12-20]**: an object's tile
(`+0x1c`, `+0x20`, `GetUnitTile` 00409823) is its footprint's low corner, not the tile under its
middle. The unit manager's record order (004905df), the Farm plot (00467b1e), the town density
(004882ec), the resource sites (0042c49a, 00430ed6), the yards (00469251), the abandoned sites
(00468218), the islands (0048cc10), the tower keep-out (00465508) and the producers' areas
(0049014f) all read it: `World::anchor`.

**What a computer player's price is** **[sure]**: every test of the managers goes through
`CanAfford` (00556faa) and so `GetCost` (005be8b4), with the class's cost cut, the wonder's and
the variant's factors and the player's cost hook: `World::affords`.

#### 3.2.2 The gatherer lists and the assignment, read in the decompilation (2026-11-27)

Read at 0048a554 (`AssignGatherers`, with the disassembly at 0048a74f for which deque a unit
goes to), 0048b344, 0048b662, 0048a4ec, 0048c81c, 0048b705, 0048b778, 0048d263, 0048fab5 and
0046e246 **[sure for the flow]**. Ported in `computer::gatherers`, `computer::assign` and
`computer::food`.

**The lists.** The resource manager keeps seven deques at `+0xa4` (20 bytes each): list 0 the
units nobody set to work, list `t` those gathering resource `t` (list 1 is never used). A unit
of unit class 6 (citizens) or 22 (fishing boats) the player gains is taken out of every list
(`FUN_0048b662`) and appended to list 0 with nothing in its build queue (`OnUnitCreated_0048b344`,
from `EEComputerPlayer::OnUnitCreated` 0043f7cd, each time the unit goes idle, 4.2.2;
`FUN_0048fab5` does the same for the units at hand, after a load and in a scenario, from
0048ffa8). In a new random map the player is built active and neither of those runs: list 0 comes
from slot 50 alone, in the order the units were made. Either way it stands before the
game's first tick, so a citizen that goes idle on that tick is already behind those that do not:
in The Peloponnesian War the men do and the women do not, and the women get the finished Farms at
the first assignment **[sure: the calls of 0048a4ec probed in NeoEE's own code, 2026-12-25;
ported]**.
`FUN_0048a4ec(unit, t)` appends only when list `t` does not hold the unit. The gather order
moves the unit to its site's list; a dying Citizen or Female Citizen (objects 32, 480) leaves
every list (`FUN_0048b2d5` from `CivManagerOnUnitAttacked_0046e246`, which also adds a
replacement's cost to the demand); a dying boat is left listed, and stays so for the rest of the
game: the six callers of `FUN_0048b662` are the assignment, that death, the idle listing, the idle
return, the unit swaps and the gather order. So a sunk boat goes on counting toward list 2's target
(2026-12-22, the emulator's game 40006: a boat sunk before tick 3376 is the one food gatherer wanted
there, and the free citizen goes to iron; the port had dropped it and sent the citizen to a bush).
The port keeps the boat's entry by its id; where the original's freed unit would be reused by a new
unit at the same address, whose listing takes the entry out, it does not follow **[port]**.

A citizen converted away as it gathers keeps its place too **[sure]**: the swaps' part
(`ReplaceGatherers_0048c760`) takes the old unit out and appends the new one to its site's list,
asking the old unit's player both times (0048c7a5, 0048c7ca), and every later idle, swap and death
of it is told to its new owner's lists. The free walk (0048a74f) and the order (0048c81c) don't ask
whose a unit is, so while it stands idle its old owner sends it to work (read, not seen in a
game). In the emulator's powers 908 player 8 loses a stone gatherer to player 6 at tick 31,320; at
37,136 NeoEE counts it, wants two more on stone and three on gold, and the port, which dropped the
entry, sent a third to stone. The
gatherer targets
(`ComputeGathererTargets_0048d0a2`) share the units of lists 0 and 2 to 6.

**The food lists** (`FUN_0048b778`, at the resource manager's first update, `+0x187`): the
world player's units with hit points, resource type 2 and food left whose class has no attack
(`stats+0xd8` = 0.0f, `DAT_00824e64`): family 17 (animals) to `+0x84` (the complex part
`+0x30` is pushed), family 18 (fish) to `+0x94`; the animals are then sorted by distance to the
base (`StdSort_0048d5cd`). Every 15 s with the Explore toggle `+0xefd` and without whole-map
sight `+0x465`, both lists drop the units out of the world (`+0x2b`) or emptied (never one for
being dead: a caught fish or a carcass is listed while its body has food, 0048d3f6; the boats'
search 0048be69 takes such a fish, the hunts' 0048bb3b wants hit points; NeoEE, seed 3, tick
3810: a new boat joins the one working a caught fish), and every
idle citizen (action 5000) not held goes back to list 0 alone (`ReturnIdleCitizensToWork`
0048b705). The first update arms a boat timer 30 s on (`+0x16c`) and that pass 15 s on
(`+0x17c`). The forests' list (`+0x74`, areas sorted by distance) is ported
(`computer::forests`, 2026-11-28), with the wood site below.

**The forests' list and the wood site** (read 2026-11-28, `port/sectors3`; ported on
  `port/computer11` in `computer::forests`) **[sure as read]**: `RefreshResourceSites_0048b778` empties the resource manager's
  list `+0x74` and pushes the forest id (`+0x82`) of every forest in the continent manager's
  table `+0x70`, index order, skipping freed ones; with a base point (not -10000) it sorts the
  list (`FUN_0048d4e9`, introsort, insertion sort under 17) by `FUN_00489dca`: the squared
  distance (`FUN_00409914`) from the base to each forest's `GetClosestHullPoint` (slot 6,
  `004113e2`: the base itself when the forest holds it, else the hull object at `+0x20`'s slot
  5, `U2DPolygon::NearestPointOnBoundary_0041553f`, float projections through
  `ProjectPointOntoEdge_00415461`). The hull (vtable 00825ddc, `U2DConvexHull`) is set from the
  point container's extreme edge points (`U2DSparseArrayPointContainer::GetOnlyExtremeEdgePoints`
  lle 10060260: for each column from the last, `(x, y_min)` and `(x, y_max)`) by `SetFromPolygon`
  (`0041636d`, rebuilt through its slot 16) whenever `AddPoint`/`RemovePoint` change it
  (`RebuildEdgePoints_0041166f`). `FindWoodGatherSite_0048c060` then walks the list in order:
  a forest still standing on the citizen's land (`+0x80` against `FUN_0041e111`, when one is
  given) asks its point container for the tile nearest the base (slot 5, `00411423` →
  `U2DSparseArrayPointContainer::GetClosestPoint` lle 100600ed: the point itself when held,
  else the least squared distance over `BuildPointList`'s order, columns from the last and
  rows rising within each, the earliest among equals), and takes the first object of resource
  type 3 in that tile's list; a one-tile forest only while fewer than 8 gatherers are asked
  (`param_2 < 8`). The first forest giving a tree wins. What a port needs: the hull and its
  float nearest-boundary point, the forests' point order, the tile object lists' order.
  The port: the forests keep the box their tiles were made in (`forest_areas::Forest::bounds`),
  so a forest's tiles are its labels within the box; the hull is built from each column's lowest
  and highest (`rts_engine::points::Hull`) and its nearest boundary point is
  `herds::closest_on_hull`, 0041553f and its projection 00415461 as the disassembly does them
(feet on the edges' lines, truncated) **[sure]**. The list is
  derived, as the forests are: made at the first update and again at the first think after a
  load (the original's `RestoreAfterLoad` 0048c977 clears `+0x187`, so its first update runs
  again), neither saved nor hashed. Calls: the wood pass asks `(deficit, first free citizen)`,
  the leftovers (`FUN_0048a1ae`) `(1, citizen)`. The search asks nothing about gatherers
  already there or wood left: the port's old nearest-tree search kept six to a tree.

**Fishing** (`+0xefa`): `PickResourceCenters` (004307a7) sets it on an island map
(`+0x181730` bit 0) when `CollectResourceCenterSites` (004312e3) counted ten Fish or more
(object 0x13b with food left, anywhere on the map).

**The assignment** (every 10 s with the Gather toggle):

1. List 0's units with a gather goal on a resource, or a goal (`0089fd98`) on an animal (family
   17), move to the list of their resource type (`+0x38`).
2. The free, from list 0 to 6 in order, each unit neither frozen (`+0x33b`) nor held by a manager
   (`+0x341`): a fishing boat (class 22) of list 0 goes to the boats' deque; any other unit not
   held (`+0x68`), with hit points and on the map, with no goal or a gather goal at its waiting
   spot (`+0x41`) while its physics action (`+0x264`) is not 0, goes to the citizens' deque.
   Being free does not take a unit out of its list.
3. With a free citizen, each resource from 2 to 6 whose list is shorter than its target: the
   deficit (for food with fishing, a boat asked for first while fewer than 8 boats are free and
   the boat timer passed, which then waits 30 s), held to free boats plus free citizens; nothing
   with none, unless the island expansion is due (`FUN_0043123a`: island map and `+0xef0`
   passed) and the resource is a mineral.
   - Food, while a deficit lasts: (a) `FindFoodGatherSite(1, 1, first)`; (b) `FUN_0048bfd0`:
     finished Farms (`+0x340`) with no worker, one free citizen each, from the unit manager's
     Farms; (c) `FUN_0048ba3b(n, 1)`: hunts; (d) `FindFoodGatherSite(0, 1, first)`; (e)
     `FindFoodGatherSite(0, 0, first)`; (f) `FUN_0048ba3b(n, 0)`; (g) without fishing and when
     `FUN_00555710(0x2a, 0x20, 0)` allows a Farm, `FUN_0048bf4f`: unfinished Farms, each given a
     build-repair goal and action 8017 by the next free citizen; (h) with fishing, another boat
     asked for while the free boats are fewer than the food deficit (as live) and 8, then the
     deficit dropped and each free boat in turn, front first, sent to `FUN_0048bd93(FUN_0048c424
     (boat))` until a boat finds no Dock or no fish.
   - A site pass (a, d, e and the minerals): the site found for the first free citizen takes
     free citizens, from the front, while `min(deficit, free)` lasts and the site has fewer than
     6 workers (`GetResourceWorkerCount`), then the search runs again with the new first. The
     citizen is taken and the deficit lowered whether the order succeeds or not.
   - A hunt pass (c, f): the hunts are listed first, then each is given to the front citizen
     only when both share an area body (`GetAreaBodyId_00425f9f`); a hunt in another area is
     passed over and the citizen kept.
   - Wood: one site, `FindWoodGatherSite(deficit, first)`, for up to `min(deficit, free)`.
   - Stone, gold, iron: the mineral site pass (3.2.1, newest center first); then, with the
     deficit left or the island expansion due, on an island map with a site of the type for no
     citizen, every free citizen is taken, those on the base's area handed to `FUN_0048a382`
     (island expansion by transport, `computer::island`). The vector they are pushed to
     (`ebp-0x94`) is made once, before the resources, and never emptied (0048aa96 asks only
     whether anyone is in it): with the timer due, those taken for stone are handed over again
     for gold and for iron, each time with that mineral's site, so a transport is asked for once
     more. **[sure]** (Hunt seed 10006 at tick 2,701.)
   - With free citizens left, `FUN_0048a1ae`: those not idle (action 5000) are dropped; each
     other takes gold (5), iron (6) or stone (4), oldest center first, else a tree.
4. With free boats left, `FUN_0048a2b9`: those not idle are dropped; each other fishes from its
   nearest Dock.

**The bush search** (`FindFoodGatherSite_0048bba8(drop, near, citizen)`): `r` is the drop-off
distance (`player+0xe10`), the limit `4r²` near and `36r²` far; near and with no base, none.
The centers oldest first: a center's first food site (`FindResourceUnit(2)`) that is a Forage
Bush (object 0x37) on the citizen's area (`GetAreaBodyId`), or with no citizen on the base's
(`GetTileAreaId`); the first such bush the player has not explored ends the search with none
(a `return`, not a `continue`); a bush is taken with fewer than 6 workers, food left, not on
deep water, its center holding a drop site when `drop`, not threatened, and its tile's squared
distance to the base below the limit.

**The hunts** (`FUN_0048ba3b(n, near)`): from the hunts' list in order until `n` are listed:
on the base's area (when the base stands), in the world, with food and hit points, not
threatened, with a town (`FUN_0048c4d0`: the player's Settlements, Town Centers and Capitols,
sorted by distance, the first) whose squared distance to the animal (`UnitSquaredDistance2D`)
is below `4r²` near, `36r²` far.

**The fish** (`FUN_0048bd93(dock)`): the fish list sorted in place by distance to the Dock
(`StdSort_0048d6b1`); the first fish with food and fewer than 6 workers that has no Dock of
the player's within a squared 64.0 (`FUN_0048d795` with the predicate 00469251, `<=`;
disassembled at 0048bed8: the find must return the end); else the first with food and room.
The Dock is the player's nearest to the boat (`FUN_0048c424`). The boat asked for
(`RequestFishingBoat_0048fb05`) is the epoch's (`FUN_0046d209`: 108 to epoch 2, 109 to 8, 211
to 13), once, unless a request or a production queue holds one (`GatherUnits` with the screen
00827aa8).

**The gather order** (`OrderGather_0048c81c`): nothing unless the citizen and the site share
an area (`GetUnitTileAreaId`); an idle citizen (action 5000) drops a load of another type (`+0x38`
against the site's), gets its goals cleared and a new gather goal made with 1; one with a gather
goal drops its load (behind auto waypoints only one of another type), gives up its worker's
place and has the same goal's resource and storage set (`SetResource` 0061133c, `SetStorage`
0061135d, the storage to none), so the goal's attempts, mode and the goals behind it stay; any
other is left alone. Then its resource type is the site's at once, its action 4023, and it moves
to the site's list alone. It never refuses a site that is empty, full or held.
A dead unit is ordered in vain: `Kill` (005ed43f) emptied its goal queues and cleared `+0x1ec` and
`+0x1f0`, so it is neither idle nor gathering. A sunk boat in list 0 is ordered again at every
assignment that sends the boats, and stays where it is listed; one rebuilt at its work is in list 0
and in its resource's, and counts twice toward the targets for good **[sure: seed 174, NeoEE's
citizens 32 at tick 23,197 with the boat's order probed]**.

Stand-ins **[port]**: the lists are pruned of dead and converted units when read; the threat test and the island expansion are gaps; the sorts by
distance are by squared tile distance **[likely]**. The Settlement a far miner plants is laid
as the citizen looks for a drop site (4.1.1).

### 3.3 Buildings

**Queue** **[sure]**: the build manager keeps 14 deques (one per epoch) of `(type, x, y)`.
`FUN_0046802d(type, ...)` enqueues a building in the deque of its epoch and adds its cost to
`D`. Requests that need a missing producer building enqueue that building too.

**Build tick** (`FUN_00468540`, every 3 s, Build/Repair toggle on) **[sure]**:

1. First tick: a one-time plan around the base (`FUN_00465e4f`) **[guess]**.
2. Recover failed builds (`FUN_00465c9f`): requeue, refund, send the builder home.
3. For epochs 0..current: take the front entry; if not affordable, rotate it and try the next
   epoch; if affordable, place it (`FUN_0046580a`); success removes its cost from `D`,
   failure rotates it. **At most one placement per 3 s.**
4. Every 120 s: `FUN_00465a8e` **[gap]**.

**Placement** (`FUN_0046580a`) **[sure]**: find a site if none was given (`FUN_00467b1e`), pick
the builder (`FUN_0048f41c`, nearest available citizen **[likely]**), create the foundation
with `FUN_0062ef8a(player, type, x, y)` (the same function `EEMBuildUnit::Execute` uses), give
the builder an `EEUGBuildRepair` goal (`FUN_0060bad0`) through `FUN_005f05bd`, action 0x1f51:
its goals cleared first, no build queue and no Idle, so no idle animation and none of its two
draws, unlike a person's order (`World::give_build_goal`; neoee-29, tick 644). The two-minute
pass (00465a8e), the farms' gatherers (0048a554, the goal a player's) and a lost builder's
site (0046569c) give it the same way.
Walls go to the wall manager's line builder (`FUN_00497c3f`). When no site is found, Temple,
University, Hospital, House, Farm, Granary (and a second Dock or Navy Yard) are dropped rather
than retried.

**Site search** (`FUN_00467b1e`, by type) **[sure for dispatch, likely for scoring]**:

| Types | Search |
| --- | --- |
| class kind 4 (tech `+0x48 == 4`) | `FUN_004679b2`: square rings around the base center, radius 1..199, test each tile with `FUN_004686e0(region, type, tile, footprint + spacing)`; spacing tried 10, 8, 6, 4, 2; result offset by spacing/2; nothing at all until the wall manager (civ `+0x48`) has laid a gate, its `+0x44` and `+0x48` (the last gate's tile, 0 from the constructor 00497804) both other than 0 (disassembled at 00467a30, 2026-12-03), so no wonder is sited before the first gate |
| Barracks, Archery Range, Stable, Siege Factory, Missile Base .. Cyber Factory, Cyber Lab | `FUN_00466c20`: round robin over resource centers, then `FUN_004874f6`: rings from radius 2 out to (site class `+0x9c` × attr95 third) around the center, skipping the first 3 tiles of each ring and keep-out tiles (`FUN_00465508`) |
| Dock, Navy Yard | `FUN_00466c95` (shore) |
| Airport | `FUN_00466235` (rings, limit 100) |
| AA Gun, AA Missile Tower | `FUN_004665a0` |
| Towers, Tank Obstacle | `FUN_00466ed4` |
| Granary | `FUN_00466abe` (needs farm room, 3× footprint) |
| Farm | an existing farm plot not under construction |
| Temple, University, Hospital | `FUN_004668cf` |

The placement test `FUN_004686e0` and the use of attr 14 (drop-off distance) inside
`FUN_004874f6` were not read in detail **[gap]**.

**Desired counts** (`FUN_0046cd18`, every 30 s with activity 4) **[sure arithmetic, likely
meanings]**: per building type, `want = ceil(demand[type] / desired[type])` (desired = attr
30..42, 95, 108, 109 first value; demand = units requested from that building), capped at the
third value when it is positive. Non-military types: queue one if `have < want` (farms: count
only finished ones; with none, queue a Granary). Military types (Barracks, Dock, Archery
Range, Siege Factory, Stable, Navy Yard, Airport, Tank Factory, Cyber Factory, Cyber Lab): with
none, queue the minimum from attrs 103/104/106 by difficulty (second value in deathmatch);
otherwise queue one (or `want - have` in deathmatch) if `have < want`. The attr 41 field
("Granaries") is keyed to the Farm type in this map.

**Houses** (`FUN_0046d06b`, every 59 s) **[likely]**: if no house is queued, for each resource
center whose density measure `FUN_004882ec() < 1.0`, find a spot with `FUN_004874f6` and queue
a House. Houses are not driven by population headroom.

**Repair** (`RepairBuildings` 0046d77d, every 31 s) **[sure unless tagged]**, read again
2026-11-26 and ported (`computer::economy`, `Computers::repair`). The timer (`civ+0x60`) starts
at 0, so the first update repairs. The player's unit list is walked for buildings (class slot
21) that are finished, or sites with no builder counted (`+0x274` zero), the head of their chain
(`+0x1cc`), not object 42 (Farm) or 366 (Volcano), not a wall (`class+0x612`) at 1 hit point, and whose `fild hp / fild max` is below the stored
0.8f (0x82792c); a building the civilization manager lists at `+0x28` is left out **[gap: what
fills that list; the port takes it as empty]**. Free citizens are the unit manager's Citizens
and Female Citizens (`FUN_0048f725`, **the Female Citizens first**: both kinds are inserted at
the list's begin, the Citizens before them in time, 0048f767 and 0048f7ae) that pass
`FUN_0048f7cb`: alive, on the map, not frozen (`+0x33b`), not held by a manager (`+0x341`),
nothing in the build queue (`+0x68`), no goal or a gather goal (type 6). For each building in list order, while
free citizens remain, the list itself is sorted by squared tile distance to it
(`StdSort_0046e9b8`, 0048e894: ints at `+0x1c` and `+0x20`), so a tie keeps the order the
building before left; the
first on the building's own AI area is taken, or for a Dock (36) or Navy Yard (65) simply the
first; a gate sends it to its nearer post (the last part when not farther than part 0). The citizen leaves the free list and gets an
`EEUGBuildRepair(player, building, 1)` goal, pushed with what it was doing kept behind it, and its
current action entered again (0046da62 to 0046da93), not a build action: a gathering citizen's
own action ends and finds the repair; an idle one's Idle advances the goal queue on entry, which
drops the repair at once, so it gets no work from the pass (`computer::repairs` `tend`). The area test (`FUN_0046ea9c`) compares the area
records of the citizen's tile and the building's (`GetAIAreaOfUnit_0042c49a`,
`GetAreaRecordAtPoint_0042c4c2`: the land and water areas, `notes/movement.md` 2.1.1); with no
citizen in the area the building is skipped until the next pass **[sure; ported,
`computer::repairs`, read again in the disassembly 2026-12-12]**.
A building replaced earlier in the tick is still on the list, killed, with no hit points, so a
citizen is sent to it, and the tick's end points the goal at the new building (NeoEE, fleet 403,
tick 8,406: a Settlement that became a Town Center) **[sure; ported]**.

**Walls** (`EECPWallManager`, `FUN_00499e20`) **[likely]**: plans wall lines with the
`EEAIGPGModifierComputerPlayerWallPlanner/Pather` path costs; its timer is 5 s after ordering a
segment, 10 s on retry, 30 s to replan (`FUN_004982ac`), 300 s when idle. Read in detail in
3.3.1.

#### 3.3.1 The wall manager, read in the decompilation

Read at 00499e20 (`Update`), 004982ac (`Replan`), 004983f5, 00497b0a, 004985c9, 004993da,
00499577, 004978ee, 00497dc7, 00497c3f (`BuildWallLine`), 00498017 (`AIOnBuildingSiteFinished`),
00498431, 0046d3c7 and 0046d23b; the row constants in the user's `Empire Earth.exe` `.rdata`.

- **Pairs** **[sure]**. The manager keeps a list `+0x08` of pairs (our building, a player).
  `FUN_00497b0a(building)` removes the building's pairs and adds one for each player from slot 1
  that is not us, whom we are at war with (`+0x9e4`), and who has a unit (`FUN_004983f5`: the
  player's first object of kind `+0x4b8 == 0x29`, the Capitol, else its first object, which may be
  a patrol's path point; both as the list `+0x450` stands, `World::listed_first`), then sets
  the timer to now + 30 s. It runs when one of our buildings of kind 0x23 or 0x29 (Town Center,
  Capitol) is finished (`AIOnBuildingSiteFinished`), on the base's Capitol from
  `PickResourceCenters` on the first think, and after each line is laid.
  With no base set (a player that starts with buildings alone) the call ends at 0043083e, before
  any center is picked and before this pairing; the drop-off distance `+0xe10` stands all the same,
  from the setup (004320db), so its hunts and centers measure with it once it has a citizen.
- **The update** **[sure]**. Nothing before epoch 2 (the tech tree `player+0x9d4`, `+0x4e4`).
  Not planning (`+0x85` clear): with the Build toggle, no pieces waiting (`+0x18` empty) and
  `now >= +0x78`: no pairs, the timer is now + 300 s; otherwise now + 30 s, and if the last gate
  tile `+0x44/+0x48` is set and a living gate (`+0x4b4 == 0x19`) or wall piece (`+0x612`) stands
  there on a subsector whose kind is not 13 or 14, the timer is now + 10 s and nothing else
  happens. `+0x44` is written only by the gate step and never cleared, so after its first gate
  a manager plans no further line while that gate or a wall at its tile stands **[sure as read]**.
  Otherwise `Replan` takes the first pair, finds the player's Capitol (else first unit) and queues
  a route query from it to our building with the wall planner's path costs; planning starts.
- **The plan's think** **[sure for the flow]**. It reads only the owner and the tile of the
  hostile unit it kept (`+0x5c`), so one planned against a patrol's path point goes on like any
  other (late deathmatch 1305, tick 18,406: point 05000100). A unit deleted between the two
  thinks is still held there; the port lets that plan go **[port]**. When the query is done (`FUN_0049916a`) and its
  route is usable (`FUN_004992da`, below), the nearest citizen to
  the building's area is looked for. None: the pair goes back to the end of the list and the
  timer is now + 5 s. Otherwise `FUN_004985c9` looks for a line by the attempt `+0x80`'s row. Found:
  the line is laid, the attempt is 0, and the building is re-paired (`FUN_00497b0a`). Not found:
  the attempt counts up and the pair goes back; at 9 the count goes to 0 and `FUN_00499577` tries
  lines around the player's existing walls, then around its base, and if that fails too the pair
  is dropped. Planning then ends (`FUN_00497fd2`). No random draws on this path.
- **The rows** **[sure]** (`DAT_008cf6d8`, nine rows of three words, filled on the first update).
  Each row gives the share of the route, counted from our building, where lines are tried, from
  and to, and the line's length. With the map flag `+0x181730` bit 2 clear and `FUN_0040dd91()`
  at most 2 **[gap: what it counts]**: rows 0..2 are 0.45 to 0.55, rows 3..5 0.3 to 0.4, rows 6..8
  0.15 to 0.25, each three with lengths 20, 30, 40. Otherwise the first and last thirds swap
  (0.15 to 0.25 first). Constants: 0.45 (`DAT_008254d8`), 0.55 (`DAT_00827918`), 0.3
  (`DAT_008254e8`), 0.4 (`DAT_00825998`), 0.15 (`DAT_00825504`), 0.25 (`DAT_00825450`).
- **A line** (`FUN_004985c9`, read again 2026-11-28 with the disassembly) **[sure for the
  flow, likely where marked]**. The route (`+0x34`) is the query's path reversed (0049ab7f),
  its first point our building's tile and its last the hostile unit's, each consecutive pair
  joined by a bounded tile path with the Pather modifier (`FindBoundedPath` 004a189c, cap 50).
  For each step `i` from `round(n × from)` while `i < round(n × to)`, each product stored to a
  float before it is rounded (fild, fmul, fstp, fld, fistp: 004988e2..004988f8 and
  00498921..00498937), so 0.45 of 30 points is 13.5 and the row starts at 14 (the live game
  Drop1, tick 4,347), the line square to the step from `route[i]` to
  `route[i + 1]`, half the row's length each side, is listed as a wall's
  (`ListTilesOnLine_0063580c`, off-map ends allowed). `FUN_004978ee` passes over it when a
  building (class slot 0x54) is listed on the line's tiles or within two square rings of them,
  unless it is our own wall piece (`+0x612`, not a gate) whose tile is on the line. The tiles
  are cut into runs: a tile is blocked off the map (`FUN_004039ac`), in a linked path area, a
  forest (`FindLinkedAreaContainingPoint` 00425cc3), or in an area record of kind 2 or 3
  (water, cliff; `+0xd8`); a run starts at the first open tile after a blocked one and ends at
  the open tile before the next, and one still open at the line's end is dropped, so an open
  line has none. Of the runs longer than four tiles and shorter than the best so far (from
  100000), the one kept keeps out of the centers and crosses the route (`FUN_00497dc7(s, e, 0,
  0)`: every tile of the line between the run's ends farther than `round((attr14 × 0.75)²)`
  from every center, squared whole tiles, strictly; then some tile in `+0x34`), has none of our
  gates within 10 tiles of either end (`HasOwnGateWithin` 00465468 with 10.0), and holds a
  window of five where a gate could stand (`FUN_006036c7`), tried from each tile `s + w` for `w`
  below `e − s − 4`, so a run of five never passes. A kept run is pushed on the candidate list
  and the fallback list `+0x24` is cleared (0049a471). With none kept, each run whose line
  crosses the route (`FUN_00497dc7(s, e, 1, 0)`), has nothing listed on its tiles
  (0063646b; that list is made once a search and never emptied, so after a run with anything
  on it no later run of the search passes, hunt seed 30005), is not already in `+0x24` and
  has none of our walls (004655a4, 100.0 unsquared) or gates within 10 tiles of a tile is
  pushed on `+0x24`. Then, with candidates, `FUN_004993da` sorts them (0049abf9,
  comparator 004974c6: our building's tile to each middle, the line's
  tile at half its count, squared; when the two differ by at least the row's length squared,
  both as floats, the nearer first, else the line with fewer tiles) and takes the first the
  player can pay for (`CanBuildTech(tech, 0x20, tiles)`), its ends into `+0x60`, `+0x68`.
- **The last resort** (`FUN_00499577`) **[sure]**. A copy of `+0x24` is sorted by each line's
  middle's squared distance to each of our gates of the epoch's class in turn (0049acc2,
  comparator 004976b8), the first affordable taken after each sort; with none, a fresh copy
  sorted by the distance to the build manager's base point (`+0x12c`, unless −10000). Laid,
  `+0x24` is cleared and the building re-paired, as after `FindLine`. When the route is not
  usable (`FUN_004992da`), the pair is dropped.
- **Laying** (`BuildWallLine` 00497c3f) **[sure, read 2026-11-28]**. The length is
  `GE2DPoint::DistanceTo` between the ends as floats, times 0.1 (`DAT_00827810`), rounded and
  raised while below it; under 2 it is 1. That many times the builder search runs from the
  line's start with the wall class (`FUN_0048f463`, 3.3.9); each citizen found joins the
  player's selection (`EEPlayer::AddUnitToSelection`), has goal queue 0 emptied
  (`ClearGoalQueue_005e9664(0)`), enters Idle (`SetAction(5000)` and its class's entry, slot
  29) and is held (`u+0x341` = 1, which the search's filter `FUN_0048f7cb` refuses, so the next
  search finds another); a search finding nobody is passed over. Then each selected unit's
  `+0x341` is cleared and, with the selection not empty, `+0x84` is set to the last argument
  (1 from `Update`; while it is set, `FUN_00499c34` counts each new wall piece to the manager's
  list `+0x18`), an `EEMBuildWall(start, end, the class's tech +0x4e0 or 100000, player)` is
  made and executed at once (`notes/citizens.md` 7.6: the selection's workers, the wall builder
  00629ddb laying foundations, the acknowledgement's synchronized draw, the share among the
  builders), the selection emptied (`EEPlayer::UnselectAll`), the player's slot 1 called with
  (0, 1) **[likely: presentation]**, the world's queued placements flushed
  (`RTSWorld::FlushQueuedPlacements`), and `+0x84` cleared. The wall class by epoch
  (`FUN_0046d3c7`): 2 Copper (467), 3..4 Bronze (468), 5..6 Middle (469), 7..8 Imperial (470),
  9..11 WW1 (471), 12..13 Digital (472); none before 2.
- **The pieces and the gate** (`AIOnBuildingSiteFinished` 00498017, `FUN_00499c34`,
  `FUN_00499c79`, `FUN_00498431`) **[sure, read 2026-11-28]**. While `BuildWallLine` runs
  (`+0x84`), each wall foundation gained (`ChooseRally` 0046e0b9 → `FUN_00499c34`: class
  `+0x612`, the unit's slot 0x58) is listed to `+0x18`. `BuildingRepaired` (0060bd19) calls
  `AIOnBuildingSiteFinished` on the builder's owner's manager (`[player+0x9b4]+0xb90]+0x48`, read
  from the disassembly at 0060bdbd) when a computer plays it, right after
  `SetConstructionFinished`. For a Town Center or Capitol (`+0x4b8` 0x23, 0x29) that is not a
  wall, the building is paired (`FUN_00497b0a`). For a wall piece that is not a guard tower
  (`+0x61e`) and is listed, it is taken off; when that empties the list, the line's tiles
  (`FUN_0063580c` from `+0x60` to `+0x68`) are sorted by squared distance to the tile at half the
  count (`FUN_0049aa99`: the library `std::sort` with 00608d31 and 00409914), and
  `FUN_00498431` takes the first tile on the map with a living wall piece of anyone's (the first
  on the tile's list) over which a gate fits in orientation 1, 2, 3 or 4 (`FUN_006028df`). That
  tile gets an `EEMBuildGate(tile as floats, the gate class's tech or 100000, orientation,
  player)` executed at once and is kept at `+0x44`; with none, the middle is kept. The line is
  set to (0, 0), (0, 0) either way, which is also how the constructor (00497804) leaves it: there
  is no other "no line". A listed piece finished after that runs the step on that one tile, off
  the map, finds no gate and keeps (0, 0) as the gate's tile **[sure]**. In a game it should not
  arise: only the manager's own lines list their pieces, the build manager's call of
  `BuildWallLine` passing 0 for `+0x84` (0046580a, at 004658e1). Whether the gate message builds anything does not matter to the manager.
  The gate class by epoch (`FUN_0046d23b`): 46 before epoch 2, then 473, 454, 444, 443, 442,
  294 as for walls.
- **Losses** (`FUN_00499c79`, from `CivManagerOnUnitAttacked` 0046e246 while the AI is active,
  `+0xef9`, for a building or a wall piece that is not a guard tower) **[sure]**. Only when the
  kill's flag is clear: `EEUnit::Kill` (00616c31) passes its second and third arguments or'd,
  and `ReplaceUnitWithClass_0062f192` kills with (0, 1, 0), so a piece a gate replaces is not
  heard of. A unit that is no wall piece, a guard tower or a gate (unit class 0x19) is removed
  from every pair as their building. A wall piece whose tile lies on the line (both ends
  non-zero) empties the list, so the line is never gated; the line itself is kept until a
  later line's gate step. Any other wall piece, off the line or with no line, is asked for
  again on its tile (`QueueBuildingAt` 00468189 with the piece's object and `u+0x1c`,
  `u+0x20`) **[sure]**; `PlaceBuilding` lays it there alone, a line from the tile to itself
  (`BuildWallLine(&tile, &tile, type, 0)`). Ported 2026-11-28 (`port/computer11`).
- **Pair order** (`FUN_00497b0a`) **[sure]**. The hostile players are gathered in slot order and
  sorted with the library sort (0049a9d3) by the comparator 00497456: each one's Capitol or first
  unit, the squared distance from our building (`UnitSquaredDistance2D_00406d5e`, stored as
  `f32`), the greater first, so the farthest enemy is planned against first. The timer is set
  to now + 30 s every time.

- **The route query** (`Replan` 004982ac → `QueueRouteQuery_004a15e7` →
  `SubsectorGraphRouteQuery_004a1681`, read 2026-11-28 with the disassembly) **[sure]**. From the
  hostile unit's tile (-10000 on both axes for one inside another, which the query and the joining
  search bring to the map's nearest tile, 004a668a; NeoEE, deathmatch 1145, tick 11541)
  to our building's, no unit, kind 2, cap argument −1, the planner's modifier
  (`EEAIGPGModifierComputerPlayerWallPlanner` 00414764, vtable 00825ce0: slot 1 the plain step
  costs 0041e584, 1/10/14; slot 2 the acceptance 00414870; slot 3 the influence cost, unused by
  slot 1; slot 4 `IsSegmentPassable` 00414780) and the last argument 1. The allowance is the
  Citizen class's (`DAT_00941920` = `DAT_009418a0[32]`, its slot 0x28 = `BuildTileAllowanceTable`
  0061e60c, copied through the request's `+0x18` record, `Copy21ByteRecord_004a6426`). The
  acceptance takes a kind the table allows, or a gate (14) that `IsSegmentPassable` passes: on
  the gate's tile the first gate part listed, none or one at no hit points passing, else ours or
  of a player whose stance to us (`owner+0x9e4[us]`) is 0, no post (`IsSidePart` 00414bea) and
  not locked (`+0x33c`); open or closed does not matter. Then the corner records as for a unit
  (`HasPassableLink` 0041e5fa). The cap is `FUN_004a0ce8`'s: its disassembly passes the goal
  as the third argument, so the 40 a tile applies when the **goal's** sub-sector is of a kind
  not allowed (checked against the decompilation 2026-11-28, `port/sectors4`: its caller
  004a1681 passes the clamped goal there, and the history test compares the same point; the
  unit and group queries in `game::routes` now test the goal's too). With the last argument set the slice cap is not set to 15 and keeps the reset
  `0xffffffff` (`ResetFields_0041e791`, from the machine's `Reset` 004a441d and the goal's
  0041e6b0), so the query runs to its end inside `Replan` and is never queued. Done, the
  request (`EEAutoPathRequest` 004a08da) holds the route's sub-sector centres from the start
  (the hostile end), the Manhattan sum `+0x48`, and `+0x4c` set (`CreateAutoWaypointGoals_004a26e3`
  with no unit). `FUN_00497fd2` lets it go when planning ends, and clears `+0x34`.
- **The water test** (`FUN_004992da`, disassembled) **[sure]**. The sub-sector `A` at the
  request's last point (our end) and `B` at our building's tile: when they differ `A` must list
  `B` (`PointerListContains_0041e7c3`); then no link from `A` to `B` (`GetLinks` 0042e988, the
  corner records keyed by `B`) may have a gate sub-sector (kind 14) on either side. So it is a
  gate test at our end, not a water test. An empty route would read before the list **[port:
  refused]**.
- **The joined route** (`FindLine`'s head, 004985c9..004988bc) **[sure]**. The request's points
  copied and reversed (`ReverseEntry_Stride8_0049ab7f`), the first set to our building's tile
  (`+0x1c`, `+0x20`) and the last to the hostile unit's; for each consecutive `p`, `q` the rect
  `[p.y, p.x, p.x, p.y]` (max-y, min-x, max-x, min-y) grown by `q` (`ExtendRectToPoint_004164ef`),
  then `FindBoundedPath_004a189c(building, map, q, p, rect, out, 1, 50, Pather, 0)` and the path
  inserted at the end of `+0x34`, its last tile popped (`PointVectorPopBack_0044ca3a`).
- **The bounded path** (`FindBoundedPath_004a189c` on the manager's bounded machine `+0xbc`,
  `EEAIAStarMachine` vtable 00827d10, made by `PrepareBoundedMachine` 004a0ebc with the corner
  rule `+0x1c` = 1) **[sure]**. The goal's unit is our building (`SetUnit_0041d67e`), the Pather
  (`EEAIGPGModifierComputerPlayerWallPather`, vtable 00827aec) its modifier, the tile cap 50
  (`slot 0x24`). The box is the rect, or when it is a single row or column the square
  `cap + 1` round the start, low sides at 0 when below 1, high sides at most `N − 1`. A tile is
  open (`FUN_00412eb3`) when its record exists, it lies in the box, and the Pather's slot 2
  (004148e1) lets it: not on the diamond's edge lines (`x + y = +0x1816ec`, `y − x = +0x1816f4`,
  `x + y = +0x1816f0`, `x − y = +0x1816f4`), tile class 10 or one the building's class passes
  (`class+0x5d6`), and every object listed a tree (`class+0x619`) or one whose slot 18 lets the
  building by (a mine, a simple object, at no hit points does not, 006167c7: it bent player 7's
  wall in game 50006, where the port took the complex units' rule for every object). Steps cost
  10/14 (slot 1, 004148b9); slot 3 (00414b9b) does nothing. The loop
  (`FUN_004a59c4`): pop, the goal test (`FUN_0041230d`: none; the goal; beside an impassable
  goal, a diagonal one only when the tiles `node + d` and `node − d`, `d` the node's offset from
  the goal, are open), expand N, W, E, S and the diagonals by the corner rule (skipping the
  parent's tile, `(0, 0)` for the start), close, and stop once `cap ≤ pops`. Done
  (`SearchDone` 00412274): with no node and the open list empty, or the node's tile not open,
  or `cap ≤ pops` (so a goal found on the 50th pop fails too), the goal allows partial paths
  (`+0x2a`, set by `FUN_00412948`), so `FUN_004a60ca` takes `FUN_004a63c7`: the open node
  nearest the goal (Manhattan, the sorted part, then the buckets from 52 down, the first
  strictly nearer kept; `FUN_0041fe7e`) and the closed one (`FUN_0041fd53`), the closed only
  when its total is strictly lower, the other put back; with none a fresh node at the start.
  The path is that node and its parents (`FUN_00412407`), the end first. The storage is the
  tile storage of `notes/movement.md` 2.3 (53 buckets, the sorted part of 15); a closed node
  reached more cheaply is freed and the free list gives it straight back, so its children keep
  following it. Ported in `game::computer::wall_route`.

The port (`game::computer::walls`) keeps the manager in the world, saved and checksummed, and
runs it after research. The route is `game::computer::wall_route` (the query at `Replan`, its
points kept with the manager, 256 at most **[port]**; the water test and the joined route at the
next think), and the line search `game::computer::wall_plans`, the fallback list keeping 32
lines at most **[port]**.
The line is laid through the player's wall order as the original lays it
(`Computers::lay_line` → `World::order_build_wall`), its pieces listed from the order's made
pieces; the finish and loss hooks are `World::wall_site_finished` (from
`World::finish_construction`) and `World::wall_unit_lost` (from the kill, not a replacement,
`units::Killed::Replaced`). A builder walking diagonally to a line's end piece works it from the
corner tile: its path's end snaps to the standing point (`SnapLastWaypoint` 005ee3d2, ported on
main 2026-11-28), whose offset for a corner tile (`FUN_0062a886`, the row `(1 − r/2, 1 − r/2)`)
lies within the site reach (`FUN_00631537`); before that the port stopped at the corner tile's
centre, √2 from the piece, beyond the reach, and CheckRepairSiteAccessibility dropped it
(traced 2026-11-28: the builder at (33.85, 41.85) works the piece at (34, 42)). The builder search's filter also refuses a citizen with sites in its
build queue (`FUN_0048f7cb` reads the deque's size `u+0x68`), so a wall builder going Idle
between its pieces is not taken for another building.

#### 3.3.2 The build manager and the epoch, read again in the decompilation

Read 2026-11-27 at 0046802d (`QueueBuilding`), 00468189, 00467ff5, 00468540 (`Update`),
0046580a (`PlaceBuilding`), 00467b1e, 004679b2, 00466c20, 004668cf, 00466abe, 0046cd18,
0046d06b, 004882ec, 0046c966, 0046d485, 0046e2c7, 0046bffc (the constructor), 00431697 (the
setup), 0048fb70 (`RequestUnits`), 004860d6, 0048c060 and 0048bba8. Ported in
`game::computer::build`. Corrections to 3.2, 3.3 and 3.6 first:

- **The first update asks for the Time Machine** **[sure]**. Tech 0x36c4 (14020, epoch 13) makes
  object 270, "w Time Machine", a building, so it is queued with `QueueBuilding` into the last
  epoch's queue (14020 / 1000 − 1 = 13). There it waits until epoch 13, which keeps
  `HasBuildingQueuedForLaterEpoch` true all game: this is what makes a computer player try each
  next epoch even when no rival is ahead. Its cost (2000 wood, 1000 stone, 2000 iron) is in the
  outstanding demand from the first think, so the split of 3.2 leans to those three.
- **The epoch is gated** **[sure]**. `Update` attempts an advance only while no advance is under
  way (`+0x78`) and one of building, research or unit requests waits in a later queue, or
  another living player is ahead (`IsBehindInEpoch`, against `HighestEpochOfLivingPlayers`
  0046d436, which leaves the player out). `AttemptEpochAdvance`: below the last epoch and with
  the timer `+0x58` passed, `need` = the next epoch's requirement (`+0x40`) less its counter.
  With `need` < 1 the waiting flag clears; unless Ignore is off and the highest human epoch is
  below ours (then `SetNextEpochAdvanceTime(now + 60000, 1)`; corrected 2026-11-27, see 3.3.3),
  the epoch's tech is queued with
  `QueueResearch` (at the front of the queue `id − 1`) and `+0x78` set. With `need` ≥ 1 and
  activity 0 (`+0x7a`), `FUN_004860d6(need)` queues buildings that count toward the next epoch
  (not 0x23, 0x29..0x2b, 0x34, wonders or kind 6) and `+0x76` is set, once.
  **[gap]**: `FUN_004860d6` ranks them with `FUN_00485c8f`, not read; the port takes the first
  in tree order, newest epoch first. The advance ends, and the next epoch's time is set
  (`+0x79`), when the epoch is researched (00486977), when the research start finds the
  producers' record empty (004865d3), or when the building producing it is lost (00490866), and
  at nothing else **[sure]**; the port's extra end, for a tech that left the queue without
  starting, was taken out on 2026-12-12.
- **Queues** **[sure]**. `QueueBuilding(type, force, front)`: the queue is the tech id when 0..13,
  else `id / 1000 − 1`. Unforced, a type already in that queue, or one of the type standing
  unfinished (`FUN_0048eb1f`, Farms excepted), is not queued; the entry goes to the front when
  asked, else the back; the cost joins the demand. `QueueBuildingAt` (00468189) **[sure]**
  appends `(type, x, y)` to the back with no test at all and adds the cost; the entries are
  three words, and the update's rotation (`FUN_00468c37` of the popped entry) keeps the tile.
  `PlaceBuilding(type, x, y)` takes the tile when both words are non-zero. It first asks the
  unit manager's free citizens (`FUN_0048f3a6`): with none the entry fails (back of the queue,
  whatever its class, no site searched). A wall piece (`class+0x612`, not `+0x61e`) with a tile
  is laid alone through `BuildWallLine`; without one it is done with. Anything else takes the
  tile, or else `FindBuildingSite`, then the builder search. Ported 2026-11-28: the port's
  requests keep the tile (`Request::spot`, saved), `QueueHouses` files its House with the spot it
  found, and the House has no site case of its own.
- **The update** **[sure]**. Every 3 s (`+0x144 < now`, strictly) with the Build toggle: for each
  epoch from 0 to the current one, the front entry is taken; when `CanBuildTech(type, 0x20, …)`
  passes (the whole test of 0055574d, the price being the one the player pays, as slot 32's),
  it is placed, a failure goes to the
  back, and the walk stops whatever the outcome; otherwise it goes to the back and the walk goes
  on. The two-minute pass (00465a8e) is 3.3.4, the first-tick plan (00465e4f)
  `game::computer::shore`, and `RecoverFailedBuilds` (00465c9f) in `game::computer::build`.
- **Placement** **[sure]**. A site by type, then the free citizen nearest it standing on its area
  (`FUN_0048f463`: sorted by distance, the first in the site's AI area). With neither, a Temple,
  University, Hospital, House, Farm or Granary, or a Dock or Navy Yard when one stands, is
  dropped (returns done); anything else returns failure and goes to the back. A Farm is not laid:
  its site is an unfinished Farm plot at 1 hit point, and the builder is sent to it.
- **Sites** **[sure for dispatch]**. Wonders (tech kind 4): around the base at spacings 10, 8, 6,
  4, 2, rings 1..199 in the order of `ListSquareRingTiles`, the footprint widened by the spacing,
  the site half the spacing in. Barracks, Archery Range, Siege Factory, Stable, 0x43..0x45 and
  the Cyber Lab: the resource centers round robin from `+0x13c`, enabled ones only, the cursor
  moved past the one that answers. Dock and Navy Yard: the shore search; Airport, the AA guns and
  the towers (0x2f, 0x148, 0x1cd..0x1d2): their own searches; Granary: from the drop-off
  distance + 1 for 29 rings around each center, a square three granaries wide for the farms with
  the granary a granary's width in; Temple, University, Hospital: centers with a drop site,
  sorted. The House has no case: only the spot `QueueHouses` gave places one.
- **Counts** **[sure for the arithmetic]**. The map at `+8` holds sixteen types, walked in key
  order: Barracks, Dock, Temple, Farm, Tower, Archery Range, University, Hospital, Siege
  Factory, Stable, Navy Yard, Airport, Tank Factory, Cyber Factory, AA Gun, Cyber Lab. Desired
  numbers are attributes 30 (Barracks), 33 (Dock), 39, 41 (Farm), 95, 31, 38, 40, 34, 32, 35,
  36, 108 (Tank Factory), 37, 109 (AA) and 42, the first values; the caps are their thirds
  truncated, the tower's attribute 95's second. The tower and the AA gun are of the epoch
  (`FUN_0046d2b1`, `FUN_0046d1dd`; no AA before epoch 9). The minimum for a military type with
  none standing is attribute 103 on easy, 106 on medium, 104 on hard, first value (second in a
  deathmatch). The numerator is the player's units of the types that want it (corrected in
  3.3.5; this read took it for the outstanding requests). Read again 2026-12-03
  (`port/computer19`) **[sure]**: a type counts when its tech node is not obsolete (slot 2) and
  its epoch (`+0x14`) is the player's or before; what stands is the unit manager's record
  (`FUN_0048f885`); Farms, without fishing (`+0xefa`) and with a record of Farms, are the
  finished plots of the record (a record emptied by loss wants a Granary), with fishing they
  stand at what is wanted, so none are queued, and with no record at all the test reads the
  count left by the type before them in the walk, so a Granary is queued when that is below what
  is wanted (disassembled at 0046ce68..0046cee6, corrected 2026-12-12); a map whose characteristics have bit 2
  wants no Dock or Navy Yard; the Airport waits on `+0xf05` (the first attack). All ported. Correction: the port kept a Barracks minimum of attribute 106's second (3); it is the
  first (1) on medium.
- **Houses and density** **[likely]**. `GetDensity` reads the drop site's morale-from-buildings
  area (`EEAEMoraleFromBuildings`, kind 5: for the Capitol "Capitol Morale Bonus Rng 10"): the
  player's buildings in the square of its radius around the site's middle, plus the area's own
  count (slot 19, **[gap]**, taken as 0), over the most it counts (template `+0x3c`, from
  `building_morale_max`, plus the variant's bonus). A House is queued at the first town under 1.
  **[gap]**: the port's `effects::Area` keeps `healing_rate` as the amount, so the most is that
  plus the bonus (2 for the Capitol) rather than `building_morale_max` (4) plus it; the morale
  effect itself reads it the same way.
- **Unit requests** **[sure]**. `RequestUnits` adds to an outstanding request of the same type in
  its epoch's list. Otherwise, with none of the tech's producers held by the unit manager, each
  producer that is not 0x23 or 0x29 and has a tech is queued (`QueueBuilding(p, 0, preferred)`);
  with none queued the request is dropped.
- **Wood and food** **[sure]**. `FindWoodGatherSite` asks nothing about exploration: it takes,
  from the forest areas the manager lists (`+0x74`), the tree on the area's point nearest the
  base (the area's slot 5), in the citizen's land. `FindFoodGatherSite` walks the centers' food
  sites (kind 0x37) and stops at the first unexplored one. The citizens are Citizens and Female
  Citizens both. The port takes the tree nearest the base, unexplored too, in the citizen's own
  area (the forest's `+0x80` against `GetUnitTileAreaId`) **[simplified: no forest areas]**;
  before this a computer player whose trees lay beyond its sight never gathered. Corrected
  2026-11-27: the port had left out the area test, so on Large Islands (seed 7) eight of player
  2's citizens were sent to a tree on player 3's island and stood on their shore all game.

What a skirmish shows after it (`cargo randommap Continental 1 3 7 … 36000`, three computer
players, 30 minutes): wood, stone and iron gathered for the Time Machine's demand, a Barracks
from the first soldier request, Settlements at the mineral centers, no House (two buildings fill
the Capitol's density of 2), epoch 0 still (the timer is 50 to 70 minutes), no attack yet. Food
is not gathered: the computer players' prices are a hundredth (the Cheat toggle, 4.2.1), so
nothing they ask for adds food to the demand.

#### 3.3.3 Why no epoch, no house and no attack: read again 2026-11-27

Read at 0042f912 (disassembled, 1.5.1), 0046d436, 0046d485, 0046c966, 0046de8c, 0046bffc,
0046e2c7, 00486977, 00431533, 0055a569, 004860d6, 00485c8f, 00486e74 (disassembled), 0046d06b,
004882ec (disassembled), 00488eb3, 00489051, 0066453f, the morale effect's vtable (00835ca8,
slot 19 00664202, disassembled), 0046f4ff, 0043121e, 004720d8, 00456077, 0043dd2f, the setup's
attribute copies (00431697) and 0060bd19.

- **Only humans lead the epochs** **[sure]**. `HighestEpochOfLivingPlayers` keeps the players
  whose slot 29 (`IsHuman`) answers true; it was read as "the other living players". So
  `IsBehindInEpoch`, the minute's put-off of `AttemptEpochAdvance` and the factor of
  `SetNextEpochAdvanceTime` all compare with the best human, and the catch-up (00431533) is called
  only by a human's `OnTechResearched` (0055a569 tests slot 29 first). A computer player is never
  pulled by another computer, never leads the best human by more than one epoch, and with no
  human goes no further than epoch 1.
- **The first epoch's time** **[sure]**. The civilization manager's constructor sets `+0x79`;
  its first update times the epoch (`SetNextEpochAdvanceTime(now, 0)`): attribute 28's 50 to 70
  minutes on medium (×1.5 easy, ×0.75 hard), doubled or halved by the best human's epoch. The
  research manager's hook (00486977) sets `+0x79` again after each epoch. So on medium no
  computer player tries its first epoch before 50 minutes unless a human advances first (the
  catch-up: attribute 102's 1 to 12 minutes). The epoch's research then takes half a human's time
  (4.2.1).
- **What the epoch lacks** (`FUN_004860d6`) **[sure]**: the candidates are the counting
  object-making techs of the player's epochs (newest first; not 0x23, 0x29..0x2b, 0x34, kinds 4 or
  6), each priced by `FUN_00485c8f` (its raw costs of resources 2 to 6, and whether the player
  could build it with that price lent to its stock) and kept when buildable; with none, all of
  them unpriced; with none at all, the epoch is just counted toward. They are sorted by price
  (an insertion sort comparing the price alone, `jl` at 00486e9f, for sixteen or fewer). The
  cheapest not yet researched are taken, `need` of them; short, the list is taken again from its
  cheapest and everything is queued forced. Before, the port queued the first counting building,
  the Barracks already standing, which counts nothing, so `+0x76` held the advance for ever.
- **A built building counts toward the epoch only through its tech** **[sure]**. When a site
  reaches full health and is not yet finished (`+0x340`), `BuildingRepaired` (0060bd19) has the owner's
  tree research the class's tech (slot 4, `ResearchTech`, which counts a counting tech toward the
  next epoch) before `SetConstructionFinished`, then tells a computer owner
  (`AIOnBuildingSiteFinished`). The port's site completion (`World::finish_site` and the build
  step in `units.rs`) does not, so a Barracks a citizen builds never counts, and no player, human
  or computer, reaches the two buildings epoch 1 needs **[gap: outside game::computer; the
  measurements below apply it in a scratch copy only]**.
- **Houses** **[sure]**. `GetDensity` (disassembled) is (the player's unfinished Houses in the
  square of the area's rounded radius around the drop site's middle, `FUN_00488eb3` with
  `FUN_00489051`, + the area's slot 19, 00664202: `min(+0x24, +0x20)`, the finished Houses its
  recount found, `FUN_0066453f`, held to the template's most plus the variant's bonus) `fidiv`
  the template's `building_morale_max` (`+0x3c`), stored as `f32`; 1 with no such area or a most
  of 0. The port counted every building of the player over the healing rate plus the bonus, so
  the Capitol and a Barracks filled it. A Capitol ("Capitol Morale Bonus Rng 10", most 4) now
  wants four Houses, a Town Center (most 2) two. The tools (`cargo randommap`, `cargo play`)
  build their worlds with `Catalog::empty()`, no area templates, so there every town reads full
  and no House is built **[gap: tools]**; the app loads them.
- **Attacks** **[sure]**. Activity 8 (`+0x62`) is read only by `GatherUnits` (00456077, a game
  option's extra step); the combat manager (004720d8) runs its personnel and the launcher every
  think, and the launcher runs whenever `FUN_0043121e` says the attack is due (the Attack toggle
  and the time), then calls `SetNextAttackTime` whether or not it made a group. The port gated
  both on activity 8, which at peace sits in the plan's second list, and re-timed only after a
  group went. `SetNextAttackTime` picks the first-attack branch while `+0xef5` (the first think)
  is clear, adds attribute 18's first (first attack) or `round(attribute 22's third × span)`
  (later) per epoch of the game's span, and holds the minutes to attribute 19's first and second
  (0 and 299); the later branch sets `+0xf05`, which the building counts read before an Airport.
  The launcher splits its enemies into humans and computers (slot 29) and, with both, draws once
  against attribute 91's third × 0.01 (0.1): below, the computers.

What a skirmish shows after it (`cargo randommap Continental 1 3 7 … 72000`, three computer
players on medium, no human). The first attacks go when the
timer says, at 30, 31 and 38 minutes with 16 units each at a computer rival (before, two players
attacked first at 37 minutes and the third never); the players hold 53 soldiers at 30 minutes and
31 to 86 at 60 (before, 53 and 52 to 109). Houses are built where the area templates
are loaded (four a player at 30 minutes, none before), and with the building-completion research applied the first epoch comes at 55 to 57
minutes; without it, never.

#### 3.3.4 The third player's stall, the epoch's timing and the build manager's leftovers

Read 2026-11-27 at 004865d3 (`StartQueuedResearch`), 005e8908 (`StartTrainingOrResearch`),
0049014f (`TrainRequest`), 0046c966, 0046e2c7, 0046de8c, 0046d436, 0046d485, 00468540, and in
the disassembly 00465a8e, 00465c9f (with 0048f09f, 0060cdcf), 00465e4f, 00466c95, 00466235,
004665a0, 0046e51e and 0046e817.

- **Why the third player never advanced** **[sure]**. Traced tick by tick in the skirmish: its
  epoch timer came at 54:06, its buildings were counted long before (three toward epoch 1), and
  the epoch went to the research queue at 54:07, but it never left: its one Capitol's production
  queue was always full of citizens. The port bounded every queue at five items and asked for
  room before starting anything on a lone producer. The original's queue is a vector with no
  bound: `StartTrainingOrResearch` pushes without a length test (an epoch at the front of the
  waiting items, the item in production held apart), `TrainRequest` trains a whole request at
  once, round robin, with no test either, and `StartQueuedResearch` starts on a lone producer
  whenever it is finished (`+0x340`). So an epoch is never refused for room. The port now keeps
  five places for ordinary items (`units::QUEUE_ROOM`) and one more that only an epoch takes
  (`QUEUE_MAX`); only the next epoch can wait at a time, so the place always suffices **[port
  for the bound]**. The other two players advanced only because their queues happened to have
  room at the moment.
- **A computer player pays nothing for an epoch** **[sure, disassembled and seen]**.
  `StartTrainingOrResearch` pays through slot 45, which `EEComputerPlayer` has of its own
  (0043f53d): it passes on to `PayCost` (0055be2c) only techs whose id lies outside 0 to 13. In an
  emulated game (two people and a computer player, tick 6,077) NeoEE queued Epoch Copper and took
  nothing. An epoch cancelled or lost still pays its price back (005546f5 through slot 18, which
  asks nothing about epochs) **[read, not seen]**. Ported in `World::pay_tech`.
- **Epoch 1 at about 55 minutes is faithful** **[sure]**. With no human, nothing pulls a computer
  player forward: `IsBehindInEpoch` and the catch-up compare only with humans (3.3.3), so the
  first epoch waits for the civilization manager's first-update timer, `SetNextEpochAdvanceTime(now,
  0)`: `U(attribute 28)` minutes, 50 to 70 on medium, times attribute 29's modifier (1 on medium),
  with no factor while the best human (none, 0) is level. The skirmish drew 54:17, 55:47 and
  54:06; each player's two buildings stood within two minutes of the start, so each attempt
  queued the epoch at once, and a computer player's epoch takes half its time (4.2.1), about a
  minute. After epoch 1 the minute's put-off holds each at epoch 1 for good (no human is ahead).
- **The two-minute pass** (`EveryTwoMinutes` 00465a8e, disassembled) **[sure; ported]**. Every
  120 s with the Build toggle (`+0x140`, the first expiry only arming it), the player's buildings
  that are foundations not begun (unit slot 22) are tended in list order against the unit manager's Citizens and Female
  Citizens: a site some citizen's build goal is on is left; else the first citizen holding it in
  its build queue is cleared of goals and set Idle (5000), unless its goal is a build goal; else
  the free citizen nearest the site on its land (`FUN_0048f43f` → `FUN_0048f463`) gets
  `EEUGBuildRepair(player, site, 0)`. The walk also asks an unfinished building whether it is hurt,
  which `IsHurt` (005edc82, 0x5edc97) answers only for a finished one, so that arm never passes: a
  site begun and then left is the repair pass's (0046d77d) alone. Until 2026-12-21 the port tended
  every unfinished building here. Ported as `Computers::tend_sites`, in the lists' own orders.
- **Failed builds** (`RecoverFailedBuilds` 00465c9f with 0048f09f and 0060cdcf) **[sure as
  read; gap]**. The first citizen whose build goal waits for its site to clear (action 4012, or
  `+0x33b`) on an unfinished site with another object on its footprint has the site requeued at
  the front of its queue with its tile (`FUN_00468ba7`), removed (slot 24) and refunded through
  the cost hook (resources 2 to 6), and goes home (a location goal at the base, action 8000) or
  Idle; again until none. `FUN_0060cdcf` tests each footprint tile's staying units
  (`GetTileBlockers` 00629759 with the goal's player and class: two or more, or one not the
  site) with no early exit, so the last tile answers, as BuildSiteClear's loop does. Ported
  2026-11-28 (`Computers::recover_failed_builds`, `World::build_site_blocked`), now that
  BuildSiteClear holds a builder in 4012; the unit manager's order is the unit table's
  **[simplified]**. The location goal is at the base's tile as floats (no half), height 0. The
  kill (0, 0, 0) runs the loss hook too, so a wall piece off the last line is filed a second time,
  at the back (`QueueRebuildOfLostBuilding_00499c79`) **[sure: probed, mixed game 5020, tick
  4,126]**. The player is thinking then, so the port files it through the thinking state's
  mailbox (`computer::site_handoff`).
- **The epoch's clean-ups** (`AttemptEpochAdvance` 0046c966 with the requirement met)
  **[sure]**: before the minute's wait or the epoch's queueing, `FUN_0048feb9(next)` and
  `FUN_00468386(next)` erase, from the unit manager's and the build manager's queues of the
  epochs before `next`, every request and entry whose class's tech ends before `next` (node
  `+0x18`, the last epoch it is offered in); the unit side also takes the count off the personnel
  requests (`FUN_004825c6`) **[gap]**. Ported 2026-11-28 (`Computers::drop_obsolete_requests`).
- **The first-tick plan** (00465e4f, disassembled) **[sure for the flow, likely for the area
  call]** is the shore list for the Dock search, not a land plan: when the largest water area
  (`FindLargestAreaOfKind(2)`) touches the base's area, it lists its tiles against that area
  (its vtable `+0x2c` into `+0x11c`), each tile's ring of radius 1 is added, the list is sorted
  and made unique, tiles of map kinds other than 1 and 10 are dropped, and the rest are sorted by
  distance to the base; `+0x148` is set once the base's area is known. **The shore search**
  (00466c95) walks that list: the first tile more than 75.0 from every Dock and Navy Yard of the
  player that passes the placement test on the base's water body and has a citizen
  (`FindNearestCitizen` 0048f41c). Ported, with corrections (the tiles kept are water, the
  spacing a squared 75): 3.3.5. It asks **every** Dock and Navy Yard **[sure]**: both
  vectors of 006363cd are whole and 0048d795 walks them to their ends. A computer player files
  Docks nobody builds and passes 32 in a long game (34 in one, 29 of them never started); the
  port kept only 32 until 2026-12-24 and laid one more, too near a standing one.
- **The airport, anti-aircraft and tower searches** **[gap]**. The Airport (00466235): rings 5 to
  99 around the base on its AI area, the footprint turned by the tile's runway direction
  (`FUN_00600e64`, four cases) tested with `CanPlaceBuildingOnRect` (0062e940) for object 0x42,
  rejected when `IsResourceSiteThreatened` (004660b9); tried with the rectangle shrinking from 4
  to 3. The AA gun (004665a0): first around each Capitol not already covered (`FUN_00465185`,
  `FUN_0046643b`), then around the player's wonders (tech kind 4). The towers (00466ed4) score
  sites against the gate of the epoch and the enemies' approach; not read in full.
- **The town center and Capitol upgrades** (0046e51e, 0046e817) **[likely; gap]**. On attribute
  99's and 100's minute timers (the first expiry arming them; Build toggle): with no town held and
  no citizens asked for (`FUN_0048e9d8` for 0x20 and 0x1e0, unread), the centers' Settlements
  (0x2b) on the base's AI area (or, with map flag bit 1, those whose area's free citizens fill
  their room), or for the Capitol the centers' Town Centers (0x23), are listed; one is drawn
  (`RandomIndex` 004605b6, a draw), and when the citizens reach `round(room × DAT_00827940)` or
  the player may build the next town for that room, it is held and `GarrisonIdleCitizens`
  (0046ca7e) fills it, so the garrison upgrade (`notes/garrisons.md`) turns it into the next
  town. Ported, with the helpers read: 3.3.6.

#### 3.3.5 The shore, the towers and the counts, read again 2026-11-27

Corrected 2026-12-21: the footprint of a Dock or Navy Yard is asked of the same test as every
building's (`PlacementTest_004686e0` calls `CanPlaceBuildingOnRect_0062e940` before it looks at the
type), so the tiles must be explored and what is never in the way (most ambients) or moves aside does
not refuse them (`FUN_0062e5d2`) **[sure: NeoEE's dump of a recorded game, `notes/private/playtest.md` 7]**.
The port's own tile test, in which any standing unit blocked, is gone.

Read at 00465e4f (`FirstTickPlan`), 00466c95 (`FindShoreSite`), 004686e0 (`PlacementTest`),
004218cb (`GetTilesNextToArea`), 004264bc (`IsNextToArea`), 00425db0, 00425f9f, 004282b8,
0048d795, 00469251, 00469afc, 004686ad, 00466ed4 (`FindTowerSite`), 00466235, 004665a0,
0046c777, 0046efcf, 0042e31f, 0046db0e, 0046e0b9 and 0046e246. Ported in
`game::computer::shore` and `computer::build`.

- **The shore list** **[sure for the flow; the list itself equals NeoEE's in the emulator, tile
  for tile and in order, for seven computer players of four games, 2026-12-22]**: the tiles of
  the largest water area's shore list (`+0x68`, `BuildShoreLists_004235f0`: a neighbour neither
  water nor cliff, so not deep water behind shallows; the port took any tile of the area until
  then, and the longer list left tied tiles in another order) next to the base's area (`GetTilesNextToArea` keeps a tile in that area, or whose area touches it and one
  of whose ring of radius 1 lies in it **[likely: the ring test inside `FUN_004262ff`]**), each
  with its ring of radius 1, sorted and made unique; the tile class filter keeps **water**,
  classes 1 (deep) and 10 (shallow) (`MapGetTileAtPoint +4`, as `FUN_004282b8` reads it): the
  list is the sea along the base's coast, two tiles deep. Correction: 3.3.4 read the kinds as
  map kinds. The distance sort is the library's unstable sort (0046935a) over the first
  sort's order, y ascending then x descending (00417aa4), and the port runs both the same way
  since 2026-12-12 **[sure]** (it had broken ties by the packed tile). The port derives the list afresh from the map and the base rather than
  keeping it from the first tick **[port]**.
- **The shore search** **[sure]**: a Dock or Navy Yard of the player within a **squared**
  distance of 75 (`FUN_00469251`: `IntPointSquaredDistance <= 75.0f`, about 8.7 tiles) rules a
  tile out; correction: 3.3.4 read 75 tiles. A tile that passes the test ends the search
  whether or not a citizen is found (`local_5` stays set without a site), so no further tile is
  tried that tick. The builder is the nearest free citizen with no area asked of it, as repair
  takes one for a Dock **[likely]**.
- **The placement test** (`PlacementTest`, its arguments the body, the type, the tile, the
  size, a spacing flag and a strict flag) **[sure for the flow, likely for the body]**: with the
  spacing flag the square grows by a tile on each side; `CanPlaceBuildingOnRect` on every tile;
  a building that is not a Dock, Navy Yard or AA gun must stand on the asked body
  (`GetAreaBodyId(tile, 2)`); a Dock or Navy Yard needs a tile of the ring around it, or else of
  its corners, on that body. The shore search asks the base's body: the port reads it as the
  base's land. Then, strict: not threatened, no zone, no hill record (`FUN_00425d38`), a Farm
  not on food, not within 2.0 of an Airport (with one), not within 3.0 of a planned Settlement
  (but a shore building), not within 4.0 of a gate (map flag bit 0 clear); and for anything but
  a Granary, Farm or AA gun, the ring around the footprint (walked from the corner's diagonal
  down, along, up and back) holds **one unbroken run** of tiles closed to a citizen (to the
  fishing boat 0x6c for a shore building), the rest open: for a shore building that run is at
  least three tiles. The port applies the shore half (every tile placeable, the land contact,
  the one run of three) **[gap: the threat, zone, hill, airport, settlement and gate tests;
  every other building keeps the port's stand-in]**.
- **The foundation** **[port]**: the world's build order asks `Map::fits` (dry, flat land), which
  a Dock's footprint never passes, so the port's computer lays a shore building's foundation
  itself (paid, one hit point, its builder sent), as the original's `FUN_0062ef8a` does without
  the command's test. A person's Build command cannot place a Dock on water either **[gap,
  outside `game::computer`]**.
- **The towers** (`FindTowerSite`) **[sure for the order]**: first, with map flag bit 0, around
  the centers' sites; then each resource center's `FindBuildingSpot` in turn (the tower's own
  case there scores the sites of kinds 5 and 6); then the epoch's gates' squares less the gates
  and walls; then the towns' approaches. The port takes the second pass, every center's spot as
  the civic search walks them **[gap: the first, third and fourth passes, and the spot's tower
  case]**.
- **The counts' numerator** **[sure]**. The map at `+8` is the civilization manager's count of
  the player's units by type (`FUN_0046c777`, one more from the load's walk and the creation
  hook `ChooseRally`, one less from the loss hook 0046e246; objects 0x104 and 0xdf never; neither
  hook is told of anything while the player's Active toggle is off, 0043f702 and 0043f736, so the
  count then stands): every
  unit that is not a building counts for the Farm, University, Temple, Hospital and Tower; one
  that is neither a building nor a Citizen or Female Citizen also for each counted type among
  its tech's producers (`FUN_0042e31f`); a building other than a Farm or an AA gun counts for the
  AA gun. Correction: 3.3.2 took it for the outstanding requests. So a player of 80 units wants
  `ceil(80 / 2)` Towers held to 16 (attribute 95), four Temples, Universities and Hospitals
  (attributes 39, 38, 40 at 25, held to 6, 6, 5), and Farms by attribute 41. The port counts the
  living units afresh at each pass and keeps beside them what a load or a time with Active off
  left different (`computer::records`, `twice`). The number wanted is the signed quotient, one more
  for any rest (0046ce46), so a count a little below 0 still wants one.
- **What a load counts** **[sure]** (2026-12-25): every unit the save holds, living or a body, one
  about to be deleted too, is counted twice, by the hook as `RTSPlayer::Load` (0055fc01) adds its
  units and by the walk 0046db0e. The hook asks the Active toggle, but the computer player's own
  fields come after its units (004321de), so the toggle is still the constructor's, on. A unit the
  load then strands (00557585), each part of its chain, takes one off for an active player.
- **The Airport and AA searches** (00466235, 004665a0 with `FUN_00465185`, `FUN_0046643b`,
  `FUN_0046646b`), ported since (3.3.13). The Airport: rings 5 to 99 around the base on its area, the rectangle
  of the Airport and its runway (class 0xf0) turned by `FUN_00600e64`'s four cases, tried with
  the runway's length shrinking from 4 to 3, not threatened. The AA gun: rings out to its
  range around each Capitol not already covered, then each wonder, with the placement test
  (size + 1, strict).

#### 3.3.6 The town center and capitol upgrades, read again 2026-11-27

Read at 0046e2c7, 0046e51e (`UpgradeTownCenter`), 0046e817 (`UpgradeCapitol`), 0046ca7e
(`GarrisonIdleCitizens`), 0046df6b, 0046e012, 0048e9d8, 0048f819, 005ec271, 005e88c6
(`AddGarrisonCount`), 004605b6 and the constant 2.5 at `DAT_00827940` (from the user's
`Empire Earth.exe`). Ported in `game::computer::upgrades`.

When a held building is let go (0046df6b, 0046e012), the citizens whose order (`+0x1ec`) is to
garrison it (its `+0x50`; the building's own set is not asked) are cleared and set Idle in
`CollectCitizens`' order (0048f725: the Female Citizens' record, then the Citizens') **[sure]**. Each draws twice for its idle animation, so the order decides when each one
next draws.

- **The timers** **[sure]**: after the repair pass, with the Build toggle, `+0x64` every
  attribute 99 minutes (5) and `+0x68` every attribute 100 minutes (60), the first expiry only
  arming each.
- **The hold** **[sure]**: a held building (`+0x50` Settlement, `+0x54` Town Center) whose hit
  points are below 1 is let go, its bound citizens cleared and set Idle. Nothing else lets it go:
  the garrison upgrade replaces the building with a new unit and kills the old one
  (`notes/garrisons.md` 3), which is what ends a hold. The port's upgrade changes the class in
  place, so it lets go of a held unit no longer of its kind **[port]**.
- **The choice** **[sure]**: with nothing held and no Citizen (0x20) or Female Citizen (0x1e0)
  in any request list (`FUN_0048e9d8`), the resource centers' drop sites that are Settlements on
  the base's AI area without an economy area effect (`FUN_005ec271(7)`), or for the capitol
  any Town Center, are listed and one drawn (`RandomIndex`: `RandomIntInRange(0, n − 1)`, one
  synchronized draw, made even when there is one). It is held when the Citizens, Female
  Citizens and fishing boats (`FUN_0048f819`) reach `round(room × 2.5)` or the player can pay
  for `room` citizens (slot 32). The port lists the player's finished Settlements on the base's
  area, or Town Centers; since 2026-12-03 the centers' drop sites in the centers' order. On an
  island map (bit 0) a Settlement may stand on any land whose free citizens (`FUN_0048f7cb`) at
  least fill its room **[sure]**, ported 2026-12-12.
- **The filling** (`GarrisonIdleCitizens`) **[sure for the flow, likely for the test]**: the unit
  manager's Citizens and Female Citizens in order, while room is left, those whose goal's
  `+0x24` is 5000 or 4026 (taken as Idle and WaitForOpenPosition **[likely]**), on the
  building's tile area and in nothing, are given the building's `EEUGLoadGarrison` goal (action
  8000) and take a place each. The room left is added to the count with `AddGarrisonCount(count
  + left)`, which adds only what fits in the room, so the count becomes `2 × count + left`
  **[sure as read]**. A building given a load goal waits for its count (12008), so a count made
  full upgrades it, at the building's own next updates. With map flag bit 0 a held Town
  Center trains its citizens instead on its area when they can be paid for (`TrainRequest`), else
  asks the unit manager for them there, and a held Settlement takes free citizens, gatherers
  too; ported 2026-12-12 (`computer::upgrades`);
  the rally that sends each new citizen to the held building (`ChooseRally` 0046e0b9, a draw
  against 0.5) is ported since (3.3.8).

#### 3.3.7 The idle island, the ships and the Settlement hold, read again 2026-11-27

Read at 0043f91a (`Think`), 005190ae (`MarkAllTilesExplored`), 0048c204 (`FindMineralSite`),
0048a554 (`AssignGatherers`), 0047b395 and 0047ac74 (5.5.1), 00476428 (the defense update),
004779fa (`ReplenishShips`), 00474556 (its constructor), 0047049e, 0046e51e and 0046ca7e.

- **Why player 3 idled on Large Islands** **[sure]**. `FindMineralSite` takes a center's stone,
  gold or iron only on ground the player has explored (`TileIsExploredByPlayer` 00404a8a), and
  the food search stops at its first unexplored site. The port's computer players explored only
  what their units saw, so player 3, whose island's trees ran out, never saw its stone and its
  thirty citizens stood idle from the first half hour. The original never asks: the first think
  marks every tile of the map explored for the computer player before anything else (5.5.1), a
  step the port had left out. Ported (`computer::mark_all_explored`). Every computer player
  now finds its sites from the start, on every map, which is why its town grows much sooner.
- **Ships** **[sure for the sources]**. Nothing asked for one: the sea explorer (attribute 9,
  with the Dock's tech researched) and the defense commander's naval top-up were not ported;
  why the selector's sea share asked for none in these games was not traced **[gap]**
  (traced in 3.3.8: the epoch, the build walk, the population room and the tool's world).
  `ReplenishShips` runs at every
  defense look with activity 6 (`Update` 00476428, after the bonzai rush) once its timer `+0x40`
  has strictly passed; the constructor leaves it at 0, so the first look tops up. On a map of
  more than 50 water tiles (`DAT_00917ce4`) it counts the player's ships (a gather screen,
  008279b0, not read: taken as its fighting ships **[likely]**) against attribute 5 by difficulty
  (0, 2, 3; attribute 44 in a deathmatch), and below it lets units go when the military room
  (`FUN_0047049e`: `ceil((1 − attribute 3 − military / cap) × cap)`) is short of the shortfall
  (`EEAIFOUnitsToKillForNavalMaintenance` **[gap]**), draws a hostile player and builds a group
  of the shortfall from a strategy (mission 5, 100.0; `CreateGroupFromStrategy` 0045106c). The
  timer is then attribute 118's minutes (4) on. Ported; the group itself since 2026-12-12 (5.4.8).
  Fishing boats still wait on `+0xefa` (the
  farming flag, taken as clear) **[gap]**, and the transport for islands on island expansion
  (attribute 121, `SetNextIslandExpansionTime` 0043deb4 is timed but nothing reads it) **[gap]**.
- **The Settlement hold** **[sure as read]**. `UpgradeTownCenter` holds a Settlement only while
  no Citizen or Female Citizen is asked for (`FUN_0048e9d8`), as the port has it. It was always
  asked for in the port for a reason of the port's own: the land explorer was asked for afresh
  every 30 s while no fighter stood idle, each request adding one to the same soldier request,
  which grew past 100 and, ahead of the citizens in its list, took every place the population
  room opened; the citizens never reached attribute 3's share and their request never cleared.
  The original counts an outstanding explorer request (`+0x18`) and asks no second (5.5.1).
  With that ported, every player of the Continental and Mediterranean skirmishes holds a
  Settlement by 60 minutes. On Large Islands the population sits at 74 of the port's stand-in
  of 75 with no fighting to free room: a request of more than one unit then trains nothing
  (only a unit whose population is strictly below the room is trained alone; 3.4.1), so the
  Citizen request of four waits, as the original's rule would with any cap so filled.
- **The held Settlement does not become a Town Center** **[sure as read]**. With no citizen idle
  on its area (the citizens' goal's `+0x24` at 5000 or 4026, `+0x1d8` clear),
  `GarrisonIdleCitizens` sends nobody and only adds the room to the count
  (`AddGarrisonCount(count + left)`); no load-garrison goal is given to the building, so its
  count stands full and nothing upgrades it (`notes/garrisons.md` 3). The skirmishes show this:
  held Settlements at 5 of 5, no Town Center. Whether `AddGarrisonCount` (005e88c6) at capacity
  starts the upgrade is not read again **[gap]** (3.3.8: it does not; `ChooseRally` finishes it).

What the skirmishes show after it (`cargo randommap TYPE 1 3 7 … 108000`, three computer
players on medium, 90 minutes). On Large Islands the third player, which had stood at 6 buildings
with all 30 citizens idle because it had seen none of its stone, grows like the others (33
buildings at 30 minutes, 36 at 90). On Continental idle citizens at 30 minutes fall from 2, 22 and
22 to 1, 2 and 2, and on Mediterranean from 22, 12 and 22 to 5, 4 and 3. Ships appear for the
first time: 3, 2 and 8 at 90 minutes on Continental, 6, none and 7 on Mediterranean, still none on
Large Islands. Every player of Continental and Mediterranean holds a Settlement by 60 minutes,
where none did, and the first epoch comes when it did, at about 55 to 57 minutes.

#### 3.3.8 Ships, crossings, island expansion and the Town Center, read again 2026-11-27

Read at 004779fa (`ReplenishShips`, disassembled at 00477a90..00477bdd), 00477bdd and the
vtable 008279c4 (slots 4 and 5 at 00477c0c and 00477c5b, disassembled), 00430d40
(disassembled), 0043f91a (the kill list at the end of the think), 0047049e, 0042d0de, 0042d017,
0042ce80, 0042d4a1, 00441337, 004305bd, 00492faa, 0045656e, 00468540, 0046ca7e, 005e88c6,
0046e51e, 0046e0b9, 0043123a, 0048a382 and 0048cc10.

- **Why Large Islands had no ships** **[sure for the causes]**. Docks and every ship are of
  epoch 1 (the Dock's tech 2023), which a computer player with no human reaches at 55 minutes
  (3.3.3). After it: the Dock waits in the epoch-1 queue, which the build walk reaches only when
  epoch 0's front cannot be paid for, because a placement that fails still ends the walk
  (`Update` 00468540: `PlaceBuilding` false re-queues and breaks) **[sure]**; where a Dock
  stood, the top-up's two ships waited for population room that never came: at 74 of the 75
  places a request of two trains nothing (3.4.1), and the request grows by two every four
  minutes. And `cargo randommap` built its world without the effects techs and events run and
  without the unit AI scripts, so no garrison ever upgraded, research changed nothing and
  unscripted builders could not reach a Dock's site on the water **[port: fixed in the tool,
  which now loads both as the app does]**.
- **The favorite screen** (`EEAIFOFavoriteUnitScreener::IsAcceptable` 0042d4a1, the constructor
  00441337 storing air, sea and land flags at `+0x10`, `+0x11`, `+0x12` and the epoch at `+8`)
  **[sure]**: the class's epoch (`+0x508`) equals the epoch, it moves (`+0x430`, the speed: no price is
  asked) and attacks (`+0x510`: nor hit points), not
  unit class 6 or 0x16, the type's flag; then the tech node's slot 2 (**obsolete**, not
  "available": correction to 4.4) and `+0x1e` (disabled) both clear; when the first producer's
  tech is obsolete, the unit manager must still hold that producer (`FindClassEntry_0048f8af`,
  `+0x10`) **[likely]**; then the type screens. So a favorite needs no Dock or Archery Range
  standing. The group fill (`SelectFavoriteUnits` 00492faa) does test availability (slot 1).
  An editor-only tech is closed by its disabled bit alone, so a file whose disabled list leaves
  it out makes its hero a favorite, two draws an epoch **[sure: NeoEE's lists at those draws,
  2026-12-22]** (`military::favorite_open`).
- **Room for ships** **[sure as read]**. `ReplenishShips`, short of ships, compares the shortfall
  with the military room (`FUN_0047049e`: `ceil((1 − attribute 3 − military / cap) × cap)`,
  every step on the x87 and stored as `f32` once (004704d5..004704fa; read 2026-12-14), the
  share 0.95 (`DAT_00827944`) instead of `1 − attribute 3` while an enemy team holds the wonders
  to win (`+0x61`), as in the defence room's share (`FUN_0047051f`); `cap` the population cap, the military `CountMilitaryUnits(1, 1)`), and when the room is
  smaller builds `EEAIFOUnitsToKillForNavalMaintenance` with the difference: its `+8` is the
  citizens above their share (`FUN_0042d017`: `ceil(cap × citizens / cap) − ceil(cap ×
  attribute 3)`, the share and both products stored as `f32`), its accept (slot 4, 00477c0c) a living citizen (`u+0x347`) of a class that is
  not naval, of some population, with `u+0x2d8` set (it collides: not aboard another), while that surplus is
  positive; its score (slot 5 → the base's slot 1, 0042ce80) 10070 for an idle citizen, 10060
  for one waiting in 4026 with a gather goal (plus 10 to 40 by the resource), 9950 for a goal of
  kind 4, else 10000. `FUN_00430d40` (flag 0) walks the scored units highest first **[sure]** (its
  multimap's insert 00440075 sends a greater key left, `setg` at 00440098, and an equal one after
  its equals; the walk is from the leftmost node; units are scored in the player's list's order,
  `+0x450`), so the idle go first and builders last, and of the others the weakest class first,
  each lowering the surplus and adding its population until the difference is reached, and
  pushes them on the computer player's list `+0xb7c`, which the think kills at its end (unit slot
  0x60 with 1, 0, 0). So surplus citizens die to make room for ships; with the citizens at or
  under their share nobody does. Ported (`defense::military_room`, `make_way_for_ships`, `kill_score`). The
  personnel's update (00482e8a) and a group's size (00495569) pass flag 0 too, so their units also
  live until the think's end: since 2026-12-20 the port lists them all for `kill_swept`, where it
  deleted them at once, before the size's draw.
- **The citizens counted** (`FUN_0042d017` → `EECPUnitManager::GatherUnits` 0048f18f with the
  screen at 008263c8, disassembled, ported 2026-12-02 `port/computer20`) **[sure]**. The screen
  sets the walk's flags `+0xc` and `+0xd` and clears `+0xe`; each of its three methods counts
  only a class of unit class 6 or 22 (`+0x4b4`: citizens and fishing boats). With `+0xc`, each
  record of the unit manager's map adds its whole size (0042d126, into `+4`); with `+0xd`, each
  request of the request lists from the tree's `+0x4e8` to `+0x4ec` adds its count, and each of
  the player's buildings (`+0x450`) adds one for its item in production (`+0x25c`, not 100000)
  and one for each waiting item, the class being the tech's object (`+8 → +0x6c`) (0042cfee,
  into `+8`). The walk (0048f2ad to 0048f39c) never asks whether the building stands, and a kill
  leaves `+0x25c` as it was, so a destroyed building's unit in production counts until its body
  is deleted, though it is asked for again (`RequeueDeadUnit` 00490866): in sea game 836 at tick
  6,849 three such ruins took computer 6's military room from 12 to 6 **[sure]**
  (`World::items_coming`). A producer given to another player counts for its old
  owner until that tick's end, by the item it had in production: the old building, killed, is on
  that player's list till then (`UnitSwaps::making`). The citizens are the two sums added: living citizens and fishing boats of every
  epoch, those asked for and those in training (`computer::defense` `gathered_citizens`).
  The request lists walked are only those from the tree's starting epoch (`+0x4e8`) to its
  highest (`+0x4ec`) (0048f213 to 0048f294), and a request is filed under its class's tech epoch
  (0048fb70), so in a game that starts late a request for a class of an earlier epoch is in no
  count `GatherUnits` makes: the military room, the citizens, the ships, the carriers, the
  fishing boat (`computer::defense` `walked`) **[sure]**.
- **Crossing water** **[sure for the flow]**. `FUN_0045656e` (slot 146) asks the unit selector
  for transports of kind 0x12 in mode 3 sized `ceil(passengers / capacity)` of the epoch's sea
  transport (`FUN_0046d327(1, 0)`); a non-empty selection, classes to train among it, becomes an
  `EECPASGSeaTransport` whose personnel request trains them, and the land sub-group waits on it
  (4005, 8000, 4008); short of room, more are asked (`LoadUnitIdList`). The unit manager trains
  the epoch's transport first, whatever the population room (`TryPreferredTypeRequests`
  0046d0ef). Ported as such since 2026-12-12 (5.2.26).
- **Island expansion** **[sure for the trigger, gap for the port]**. Nothing reads the island
  timer `+0xef0` (0043deb4) but `FUN_0043123a`, true only on a map whose characteristics
  (`+0x181730`, the script's `MapCharacteristics`; Large Islands says `IslandMap`) have bit 0,
  and only once the timer is due. It is asked in `AssignGatherers`' mineral pass (0048aa03):
  when citizens are left unassigned, or the island timer is due, and `FindMineralSite(…, 0, 1)`
  finds a site on any land, the unassigned citizens of the area go to `FUN_0048a382`, which takes
  the preferred transport (0046d0ef) through a personnel request, loads as many citizens as it
  carries (`FUN_0048cc10`: an `EEUGUnloadTransport` at the site, `EEUGLoadTransport` for each)
  and, when that works, re-arms the timer; else it asks for one transport. Ported 2026-12-03
  (3.2.3, `computer::island`).
- **The Town Center** **[sure]**. `UpgradeTownCenter` calls `GarrisonIdleCitizens` once, when it
  takes the hold; with no idle citizen on the area it only fills the count
  (`AddGarrisonCount(count + left)`, which adds when `2 × count + left` fits: from an empty
  count, to full) and gives the building no goal. What finishes it is `ChooseRally` (0046e0b9),
  the creation hook: a new citizen (unit class 6) of a player holding a Settlement (`+0x50`) or
  a Town Center (`+0x54`; both, one fraction above 0.5 picks the Town Center) gives the held
  building an `EEUGLoadGarrison` goal and action 12008 unless it has one, and the citizen that
  goal's passenger goal (action 8000). A count already full meets `GarrisonCostMet` (12009) at
  once and the building upgrades (12007); otherwise the citizens fill it. So the original's held
  Settlement becomes a Town Center with the first citizen born after the hold. Ported
  (`World::rally_to_held`, where slot 48, 0043f702, calls it:
  with the Active toggle on, at the tick's end for a citizen made in a tick, so its draw falls
  there and it clears the goals the citizen's birth gave it, and for a citizen converted too):
  the upgrade at once rather than at the building's next update, and the citizen walking to it,
  where the original's finds its garrison killed **[simplified]**; a hold already upgraded sends nobody in **[port: the port's
  upgrade keeps the unit]**.
- **A held building that has died** **[sure, NeoEE game 1116]**. The hold ends only at the next
  look (`UpgradeTownCenter` 0046e51e, hit points below 1), up to attribute 99's minutes later,
  and `ChooseRally` (0046e0b9) asks nothing of the building. So a citizen born meanwhile is sent
  to the body, and the body takes the `EEUGLoadGarrison` goal and action 12008: `SetAction`
  (005efcf0) keeps a unit in the death family only when its class is no building (class slot 21).
  Its death cleared its count (005eb0c4), and a building without hit points takes nobody in, so
  it never leaves 12008: it keeps the Dying entry's physics action 2, sinks with two draws a
  tick (0054bf34) for the rest of the game and is never deleted. The shaking
  writes its transformation alone, so it counts for the tile it was placed by however far it
  drifts (`Unit::kept_corner`). Ported as
  `World::rally_to_fallen`.
- **One whose next tier is not to be had** **[sure as read; no recorded game has it]**. When the
  next tier's tech is unavailable (both are of epoch 0 to 14 with no prerequisite, so only when a
  scenario's tech tree or a trigger closes it, which a LAN game of that scenario does too), the
  goal's count (`+0x6c`) stays 0, and so is the body's garrison: `GarrisonCostMet` holds at its next
  turn and it enters GarrisonUpgrade (12007). `UpgradeContainer_006147b0` asks for no hit points:
  `ReplaceUnitWithClass_0062f192` makes the next tier's building on its tile (the factory's draw,
  the ground levelled), `CopyFrom` (005e979b) gives it the ruin's transformation, sunk and tilted,
  and its hit points are 0 of the old maximum, held to 1. `Kill` on the ruin does nothing, its hit
  points being 0 already, so the ruin stays: it sinks that turn once more, enters Idle the next
  (physics action 3) and lies there for good. The pair is queued (`QueueUnitSwap` 0054770c), so the
  hold ends with the tick. The new building copies physics action 2 too (`+0x264`), but its first
  turn enters Idle (physics action 3) before its update, and so does a trigger's freeze
  (005af0bb) or a Time Warp (005f0c73) that comes first. The goal it copies goes on naming the
  ruin (`notes/garrisons.md` 3.2), so one whose garrison a trigger fills before that turn (unit
  attribute 9, 005b8823) finds the ruin's count met and raises the ruin again: a second building
  beside the first, which sinks that turn once more and then stands too. Ported as
  `World::fallen_garrison_turn`.
- **A collision assertion** (outside `game::computer`, found by the first crossings): a large
  mobile contact answered head-on at the first node ended the walk before it counted a visit,
  tripping "every contact resolved or ended"; the visit now counts first (`collision.rs`).

The skirmishes (`cargo randommap TYPE 1 3 7 … 108000`, three computer players on medium, the
tool loading the effects and the unit scripts both before and after). On Large Islands the third
player's attacks now cross the water: at 90 minutes it has five Docks (one before), a warship, four
transports, a Town Center and 35 units on another island (one before); the other two still build no
Dock. On Mediterranean two players have ships at 90 minutes, 8 and 2, where they had 8 and 10. The
epochs come when they did.

#### 3.3.9 The builder search and the Docks of Large Islands, read again 2026-11-27

Read at 00468540 (`Update`), 0046580a (`PlaceBuilding`), 00466c95 (`FindShoreSite`), 00465a8e
(`EveryTwoMinutes`), 0048f41c, 0048f43f, 0048f463, 0048f3a6, 00425f16, 0041c537, 0046d2b1,
00421549 and 00419ae0 (the continent record), 004218cb, 004235f0 and 00422fa3, with
`FUN_00555710` and `CanBuildTech` (0055574d) for the walk's test. Ported in
`computer::build` (`nearest_builder`, `builds_from`) and `computer::shore`.

- **Why players 1 and 2 had no Dock** **[sure for the port's faults]**. Traced on Large
  Islands (seed 7): player 1's build manager laid a Dock foundation at sea whose builder gave
  up on its first walk, and the two-minute pass never found it another, as the port asked for
  a citizen in the site's area, water; the Dock stood at one hit point for the rest of the game,
  and being unfinished it was never queued again. Player 2's Dock waited in epoch 1's queue
  behind a Tower it could pay for and never place, which ended every walk (`Update` 00468540,
  as read: a payable front that fails to place is filed again and ends the walk) **[sure]**.
  Both came from the port's builder searches, which the original does not have: the shore
  search took the nearest free citizen anywhere, the two-minute pass one in the site's area.
- **The builder search** (`FUN_0048f463`, reached from `FindNearestCitizen` 0048f41c with a
  site point and from `FUN_0048f43f` with a standing building, both with the class)
  **[sure for the flow]**: the unit manager's free citizens (`FUN_0048f3a6`) sorted by distance
  from the point; on a diamond edge line (`IsOnMapDiamondEdge_00492878`) the nearest; else the
  nearest whose AI area (`GetAIAreaAtObjectTile_00492948`) is the point's (`FUN_00425f16`), a
  Farm not given to a citizen whose gather goal works a Farm; or, for a Dock (0x24), a Navy Yard
  (0x41) or the epoch's tower (`FUN_0046d2b1`: 0x2f to epoch 1, then 0x1cd to 0x1d2), the
  nearest whose continent (`GetAreaRecordAtTile_0041c537` at its tile) holds a tile of the
  footprint `x..x + size`, `y..y + size` (`class+0x58c`) in its tile list. That list is the
  vector at the continent's `+0x68` (first `+0x6c`, last `+0x70`, made empty by the constructor
  00421549 and filled by `BuildShoreLists_004235f0` with its shore tiles, not the flood's:
  `notes/movement.md` 5.4.1; `GetTilesNextToArea` 004218cb walks it) **[sure, corrected from
  the disassembly: the earlier reading had the flood's tiles]**; so a Dock's builder must stand
  on a continent whose shore list holds a footprint tile; `FindPair_005b41d8` searches it. The AI
  area is a path area within a continent, so for a site at sea the first test never holds
  **[sure]**. The list is not all land:
  `FUN_00422fa3` files a land tile beside water and the water tile beside it, both under the land
  (00422fa3 to 0042301a, disassembled) **[sure]**, so **a Dock all on deep water next to dry land
  has its builders ashore, and needs no shallows** **[sure, 2026-12-12]**.
  Ported so since 2026-12-20: the path areas are compared (`World::path_area_at`), so a citizen
  across a forest is passed over, and equal distances fall as the library's sort leaves them.
  The placement test (004686e0), the center and food searches and the gatherers' ask the land
  body of the path area instead (`GetAreaBodyId_00425f9f` with kind 2, its `+0x86`;
  `computer::build::land_body`) **[sure]**.
- **The shore search with no builder** **[sure]**: `FindShoreSite` ends at the first shore tile
  that passes the placement test, and writes it only when a builder is found; `PlaceBuilding`
  then finds none, and the first Dock is filed again (a second is dropped). The shore list is
  fixed, so the same tile is tried every 3 s. (Until 2026-12-12 the port asked for
  a footprint tile the citizen's own area holds, a shallow one, so on steep coasts it found a
  site every 3 s and never a builder, and no island map's players crossed.)
- **What stopped the Docks of Small Islands** **[sure, traced 2026-12-12]**. The first
  Dock of epoch 1's queue failed at the builder's test above for as long as the game ran; with
  the test right each player's first Dock is laid at the first try or soon after. `cargo randommap "Small Islands" SIZE PLAYERS SEED
  x.bmp 108000`, Docks, transports and units on other islands a player at 90 minutes:

  | Size, players, seed | Before | After |
  | --- | --- | --- |
  | 1, 3, 7 | Docks 0, 0, 0; transports 0; away 0 | 0, 0, 5; 0, 0, 1; 0, 0, 5 |
  | 2, 3, 7 | 0, 2, 1; 0, 1, 1; 0, 2, 1 | 6, 2, 7; 1, 1, 1; 6, 2, 7 |
  | 3, 4, 11 | 2, 1, 1, 4; 1, 0, 1, 1; 0, 0, 1, 0 | 7, 1, 1, 6; 1, 0, 1, 1; 5, 0, 1, 2 |

  Two things still hold a Dock back, both the original's: with no person in the game epoch 1,
  which the Dock needs, comes after some 55 minutes; and on the smallest islands a Barracks or a
  Tower at the front of epoch 0's queue, paid for and without a site, ends every walk before
  epoch 1's queue is read (players 1 and 2 of the first row).
- **The epoch's tower** is the same: a tower site's builder may stand on another continent when
  the footprint lies on its own **[sure as read]**.

#### 3.3.10 Why Large Islands built no Dock: the towers, read again 2026-11-27

Read at 00468540 (`Update`), 0046580a (`PlaceBuilding`), 00466c95, 004686e0 (`PlacementTest`)
with 004686ad, 00469afc, 00425f9f, 00630c3b and 00631196, 0062e940 and 00638d96, 00466c20,
004874f6 (`FindBuildingSpot`), 00466ed4 (`FindTowerSite`, its island pass disassembled at
00467021..0046706f), 00465508 (`IsKeepOutTile`) and `Default.dll`'s 1000d40c. Ported in
`computer::tower_sites` and `computer::build` (`tower_site`).

- **The Dock's own chain held** **[sure]**. Traced each minute on Large Islands (seed 7, three
  computers on medium): the Dock is asked for when epoch 1 comes (55:20, 56:50, 70:51); the
  shore list holds 32 to 39 tiles; the nearest few fail `CanPlaceBuildingOnRect` (land in the
  footprint), the first that passes has a land run of 3 to 5 tiles and touches the base's
  land (`GetAreaBodyId(tile, 2)` is the land group `+0x86`, shallows included), and a builder
  is found for it every time. The Dock was simply never tried.
- **What held it** **[sure]**: the build walk. A payable Barracks waited at the front of epoch
  0's queue with no site; `Update` files a payable front that fails to place again and ends
  the walk, so epoch 1's queue was never reached (test
  `shore::tests::a_barracks_with_no_room_holds_the_dock`). On Small Islands it was a Barracks
  whose site lay on a neutral island, with no builder there.
- **Why no Barracks site** **[sure for the port, likely for the original]**: from the 13th
  minute no tile of any center passes even a generous form of the original's military search
  (`FindBuildingSpot`'s last case: rings from the drop-off distance + 5 down to 2 around the
  center, the square grown by a tile placeable for stayers only, on the center's land group,
  the ring around the footprint one run closed to a citizen; the strict tests left out). The
  island (about 330 tiles) was full of the sixteen Towers attribute 95 asks for, which the
  port had packed around the centers. With those Towers taken away, 38 to 65 sites remained.
- **The towers' island pass** **[sure for the flow]**. On a map whose characteristics
  (`+0x181730`) have bit 0 (`IslandMap` is 1, `WaterlessMap` 2: `Default.dll` predefines them
  as the strings "1" and "2", 1000d40c; Large, Small and Tournament Islands say `IslandMap`),
  `FindTowerSite` first walks the player's towns (`player+0x7cc`) with a continent, each
  paired with its continent's record, the pairs sorted by the squared distance from the base to
  the continent's hull centroid (`StdSort_Stride8_004696b2` with `FUN_00465008`, disassembled:
  the pair's first word `+0x44`, `EEAIArea`'s polygon centroid from `ComputeCentroid` 004161b8)
  **[sure, read 2026-11-28]**, so the towns of one continent tie and keep the list's order;
  for each, its continent's tile list (`+0x68`: the shore tiles of `BuildShoreLists_004235f0`,
  not the flood's tiles) sorted nearest the town's own centroid (`town+0x44`;
  `StdSort_Stride8_0046935a` with `FUN_00608d31`) **[sure]**: a tile with no tower of the epoch within `(1.5 × range)²` (`DAT_00827584` = 1.5,
  read from the user's `Empire Earth.exe`; `IsKeepOutTile` with `IntPointSquaredDistance <=`)
  gives the rings of radius 1 and 2 around it, and the first ring tile the tower may stand on
  whose footprint passes `CanPlaceBuildingOnRect` is the site. The squared keep-out is `(1.5 × range) × (1.5 × range)` on the x87
  stack, stored once (00467001..00467018). So an island's Towers stand six
  tiles apart (range 4). `FindBuildingSpot`'s tower case, the second pass, keeps them
  `attribute 95's third × range` apart (0.99 × 4). The port had neither pass's keep-out.
  **[gap]**: that tower case's rings around the centers' gold and iron sites (kinds 5, 6, with
  a drop site) stand in as the centers' spots; the gates' and the towns' approach passes.
- **Where the flag comes from** **[port]**: `Computers::set_map_characteristics`, which
  `cargo randommap` and the app's skirmish take from the script's `MapCharacteristics`; scenarios
  have none.
- **The original's own games** **[sure for the numbers]**: in the user's 52 saves the computer
  players hold 16 Towers and 7 Barracks in most, and on the two Huge island maps (islands of
  about 1,700 tiles) 7 or 8 Docks each; no save is of Large Islands. Islands of 330 tiles hold
  at most 24 Towers six tiles apart, so the island pass leaves Barracks room the port's packing
  did not.

After it, at 90 minutes: every Large Islands player has Docks (3, 2 and 1, where none had any),
four, four and two transports, and two of the three a ship; units stand on another island for two
of the three, as before. On Small Islands the first player alone has a Dock, with six ships and four
transports, and 32, 6 and 3 units are on another island (13, 4 and 27 before). There Small Islands players 2 and 3 now wait on a Tower (14 of 16
placed, the island pass finding no more room and the centers' pass a site on another island
with no builder) and a Barracks sited on a neutral island **[gap: the centers' continents]**.

#### 3.3.11 The military search, the towers' other passes and the centers' land, read again 2026-11-27

Read in full at 00466c20 (`FindMilitaryBuildingSite`), 00466ed4 (`FindTowerSite`), 004874f6
(`FindBuildingSpot`, its tower and military cases), 004686e0 (`PlacementTest`) with 004686ad,
00465468, 004655a4 and 00465508, 004307a7 (`PickResourceCenters`), 004312e3
(`CollectResourceCenterSites`), 0048746d (`TryAttachDropSite`), 004306ed (`OnUnitGained`),
00404aee (`IsDropSiteClass`), 0046d23b, 006355cc (`ListTilesInSquare`), 00425834 and
0042f21c. Ported in `computer::spots` and `computer::expansion`.

- **Why the Barracks went to a neutral island** **[sure]**: the port's centers took every
  mineral site on the map. `CollectResourceCenterSites` keeps a site only when its region
  (`+0x7a` of its AI area) is the base's, and on an island map when its continent is the base's
  too, so a computer player's centers all lie on its own land. Ported so since
  `port/computer42`: a site's region is `GetObjectRegion`'s (00430ed6, `World::object_region`:
  the path area most of the ring round it lies in). The centers are then sorted nearest the base
  (`StdSort_00440338` with the base, **[likely: by the centre's squared distance]**). The
  Capitol is offered to the first center (`TryAttachDropSite`) and, near none of its sites, gets
  a center of its own with no sites, put first.
- **A center's drop site** **[sure for the test]**: `+0x14`, set once while empty, when the
  player gains a building that `IsDropSiteClass` accepts (class 0xc2, or a building other than a
  Farm, Dock or Navy Yard taking a resource of 1 to 6), not a Granary, within the drop-off
  distance squared of one of the center's sites. The port derives it at each search: the
  player's first-made such building near a site **[simplified: one that dies is replaced]**;
  and the Capitol's own center whenever the Capitol lies near none of the first center's sites.
- **The military search** **[sure]**: from the cursor (`+0x13c`) round every center, enabled
  ones (`+0x18`) asked for `FindBuildingSpot`; the cursor moves past the one that answers. The
  military case (Barracks, Archery Range, 0x3f, 0x40, 0x43..0x45, Cyber Lab) answers only for a
  center with a drop site: around its centre (the base when it has no sites), rings from the
  drop-off distance + 5 down to 2, each in `ListSquareRingTiles` order, the first tile passing
  `PlacementTest` on the centre's land with the spacing and strict flags. The port had the base
  and the enabled centers, rings 2 to 23 and a stand-in test; a site was never held to the
  center's land.
- **The placement test, ashore** **[sure for the flow]**: with the spacing flag
  `CanPlaceBuildingOnRect` takes the footprint grown by a tile on each side (a Barracks, two
  tiles, needs four by four placeable, flat and clear); the tile must lie on the asked land;
  then (not threatened **[gap]**) strict: no zone off island maps **[gap]**, no hill record
  **[gap]**, no Airport keep-out **[gap]**, no planned Settlement within 3.0 **[gap]**, no gate of
  the epoch within 4.0 off island maps (`FUN_00465468` squares its distance), and, but for a
  Granary, Farm or AA gun, the ring around the footprint holding at most one run of tiles a
  Citizen (0x20) cannot enter (`FUN_004686ad` reads only the tile's class; off the map is
  closed). Ported as `spots::placement_test`.
- **`FindTowerSite`, whole** **[sure for the flow]**: with the base known: (1) the island pass
  (3.3.10); (2) every center, enabled or not, asked for `FindBuildingSpot`, whose tower case
  answers only for the epoch's tower and a center with a drop site: around each gold or iron
  site (`+0x38` 5, 6), rings from 2 while below the tower's range rounded (rings 2 and 3 for
  range 4), each sorted by distance to the drop site's middle (`StdSort_Stride8_00488a8d`, ties
  in ring order **[likely]**) with its first three passed over when it has more, the first tile
  not kept out (attribute 95's third × range) passing `PlacementTest` (spacing, strict) on the
  drop site's land; (3) the player's gates of the epoch (the player's unit list's, `FUN_006363cd`, each gate's
  head part alone: its `+0x30` record has `+0x1cc` clear and `+0x1d0` set, one part of the five
  per gate, `game::chains` **[sure]**), nearest the base first, each not kept
  out at the island pass's 1.5 × range, give the tiles of the square of 5 around them
  (`ListTilesInSquare`, columns then rows, those off the grid too: it cuts nothing, so a gate
  near the map's edge draws for them) less those with a gate within 2.0 (`DAT_00825784`,
  squared), a wall within 2.0 taken as already squared (`FUN_004655a4`) or kept out, shuffled
  (`RandomShuffle_0042f21c`: a draw `RandomIntInRange(0, k)` for each from the second), the first
  where `CanPlaceBuildingOnRect` passes; (4) the AI areas of the base's group (the continent's
  `+0xda`, listed by `FUN_00425834` from `+0x7c`), nearest the base first, whose point lies within
  squared 50 of one of the player's towns and whose rectangle grown by round(2 × range) holds no
  living tower of the type: their points nearest the base first, the first that
  `CanPlaceBuildingOnRect` passes. All four passes are ported (the fourth, over choke points, 3.3.12). So a Tower stands on another island only
  where the player has a town there (pass 1) or a center with a drop site (none: centers are on
  the base's land).
- **Small Islands with the searches faithful** **[sure as read; the island map is the port's
  generator's]**: no player reached its Dock (2026-12-10; since the builder's shore list, 3.3.9,
  most do, and this still holds on the smallest maps). The Barracks waits at the front of epoch 0's queue
  with no site from about the 10th to 20th minute on every island map, and the build walk ends
  there every 3 s (`Update` 00468540). Traced at 10 minutes on Small Islands (seed 7), player 1:
  of the 520 ring tiles around its base, the four-by-four square fails at a tile the Barracks
  cannot enter in 237, under a unit that stays in 134, off the map or at its edge in 92, out of
  flat in 57; none passes (66 would pass unspaced). Test
  `spots::tests::a_narrow_island_has_no_barracks_site`; the walk's hold is
  `shore::tests::a_barracks_with_no_room_holds_the_dock`. Whether the original's islands, from
  its own generator, leave more flat room than the port's is not checked against a saved game of
  these map types (the user's 52 saves hold none) **[gap]**.

#### 3.3.12 Ambients in the way and the towers' choke-point pass, read again 2026-11-27

Read in full at `FUN_0062e5d2` (the classifier), `GetTileBlockers_00629759`,
`CanPlaceBuildingOnRect_0062e940` and `FUN_00638d96`, `EEUnitClass::EEUnitClass` (0061c35b),
`UnitSetContains_004a7618` and `FamilySetContains_0052bfa4`; then the fourth pass of
`FindTowerSite` (00466ed4), `FUN_00425834`, `EEAIContinentManager::AddChokePoint` (00422d7b),
`FUN_0042340f`, `FUN_00420711`, `FUN_00420844`, `FUN_00420a98`, `EEAIChokeSmooth` (00420554),
`FUN_00420946` and `FUN_00414f0c`. Ported in `crate::sites` (`World::never_in_the_way`).

- **What never stands in a building's way** **[sure]**: before the player is asked, the
  classifier returns 0 for a unit whose class has byte `+0x5fb` set (`dbobjects` 0x249, copied by
  the class constructor), for objects 0x104 and 0xdf, for a unit that is held or dead and not a
  resource (`+0x3c`, or unit class 1), for a flier in the air, and for a unit whose object is in
  the **placed** class's unit set `+0x59c` (`dbobjects` 0x348; `GetTileBlockers` passes the class
  `FUN_00638d96` was asked about). In the user's data byte 0x249 is set on 77 ambients (logs,
  rocks, stumps, seaweed, lilypads, coral, debris, skulls, ferns, grass), the two cactus trees,
  the vermin and flies, the camera object and the flares; the unit set is 109 (Fish) on 56 ships,
  transports, fishing boats, submarines, carriers and the Torpedo, and 69 (object 224) on Steel
  Mill 4. So a computer player's site (`CanPlaceBuildingOnRect`, `rect_placeable`), a player's
  Build command and ghost, and a trigger's placement all pass over these ambients. Set 0 is taken
  as holding nothing **[likely: `FamilySetContains_0052bfa4` gives an empty set every class, so
  the manager's slot 0 must be empty, or no building would ever be refused]**. Left **[gap]**: the
  pass through class slot 0x54 (a building), body slot 0x58 and player slot 0x74 for another
  player's units, and the flier's height. Test
  `sites::tests::ambients_and_overlapped_objects_are_never_in_the_way`.
- **Who moves aside** **[sure, read 2026-11-28]**: the classifier answers 1 (moves) when (the
  call is ordered, or the unit is another player's with a stance other than 0 toward it) and its
  body's physics action `+0x264` is 0 (following waypoints); or when (ordered, its own, or stance
  0) and the body's physics speed `+0x34 → +0xac` is above 0; or when its class `+0x4c4` is 0x11
  and the physics `+0xd8` is 0. Otherwise 2 (stays). The port had taken "under way" as a speed
  above 0; it is the physics action (`Physics::Walk`), test
  `sites::tests::an_enemy_is_under_way_while_its_physics_walks`.
- **The fourth tower pass walks choke points, not AI areas** **[sure for the flow]**:
  `FUN_00425834(list, id, clear)` takes the continent record of the base (`GetAreaRecordById`
  0042c48a on the manager's `+0x40`) and lists, last first, the manager's `+0xa0` entries its
  `+0x7c` vector names; `+0xa0` is filled only by `AddChokePoint`, by the choke point's id
  (`+0x78`), which also adds the id to its continent's `+0x7c`. So the pass takes the base
  continent's `EEAIChokePoint`s nearest the base, those whose point (`+0x44`) lies within squared
  50 of one of the player's towns, skips one whose bounds (`+0x34..+0x40`) grown by
  `round(2 × range)` hold a living tower of the type, and tries its tiles nearest the base with
  `CanPlaceBuildingOnRect`.
- **Why the port cannot derive them** **[sure]**: choke points come from their own analysis at
  map setup (`FUN_0042340f`, after the areas): a per-tile label grid (`FUN_00420844` through
  `FUN_00420a98`: −1 off the map, the area's serial for water and edge areas, and on land or
  cliffs the serial of the tile's path area (`FUN_00425cc3`, `+0x82`, through `DAT_00917c38`),
  0 for one under 7 tiles), smoothed 4 to 7 times by map size (`EEAIChokeSmooth`: a 3 × 3 mean,
  a tile marked where labels meet), then the marked tiles flooded (`EEAIAStarChokePointGoal`) into
  choke points with sorted points and serials (`FUN_00420946`, `FUN_00414f0c`). It reads path
  areas (`FUN_00426abd`), which the port keeps no records of (`crate::subsectors`), so the pass
  stays unported **[gap]** until the path areas and the choke analysis are. The analysis is
  ported since (3.3.16), and the pass too (2026-12-03, `computer::choke_towers`, disassembled
  at 004675fb..00467964): the live choke points of the base's continent, highest id first,
  sorted by the library's sort on the squared distance from the base to each one's hull
  centroid (`FUN_00465082`); one is tried when a town's centroid lies under squared 50 of its
  centroid and no unit with hit points of the type, whoever owns it, has its tile in the
  choke point's box grown by `round(2 × range)` (`FUN_0041da0d` with 1, `FUN_0046996e`); its
  points (`BuildPointList`: x down, y up) sorted by squared distance from the base, the first
  whose square `CanPlaceBuildingOnRect` passes is the site. ORIGINAL BUG (2026-12-22, kept):
  the list of units (`ebp−0xbc`) is emptied only after the loop (00467993), so once one choke
  point is guarded its guard is found for every later one near a town, and the pass answers
  nothing. In mixed game 1106 at tick 3341 NeoEE lists 23 units about the choke point at
  (99..103, 94..98), the Guard Tower 08000014 at (101, 94) among them, and finds it again about
  the free one at (69..88, 110..130); the port laid a second tower there. The gates of the
  third pass are
  sorted by the library's sort too (`FUN_0042f51a`), and the builder search sorts its free
  citizens so, by whole-tile distance (`FUN_00491382` with `FUN_0048e894`).
- **The other islands**, measured at larger sizes on 2026-11-27 (three seeds, computers on
  medium, 90 minutes; 120 on Huge). From Medium up every player builds a Barracks, so the build
  walk reaches the Dock; at Small the home island is too tight for the 4 by 4 footprint grown by a
  tile (seed 7), and no player had a Dock in 90 minutes. Against the user's two saves of Huge
  island games, whose computers hold 16 Towers, 7 Barracks and 7 or 8 Docks each in most, the
  port's Huge games had 15.9 Towers and 4.7 Barracks a player, but only 0.5 (Small Islands) or 1.2
  (Large Islands) Docks, and no Navy Yard. The two are not alike, though: with no person to lead the
  epochs, no computer passes epoch 1, which is the original's rule (3.6.1), and the saves' games
  had people who advanced.

#### 3.3.13 The anti-aircraft search, read in the decompilation (2026-11-27)

Read at 004665a0 (`FindAntiAircraftSite`), 00465185, 0046643b, 0046646b and 0046d1dd
**[sure for the first two passes]**.

- **The class** (`FUN_0046d1dd`): the player's epoch 9 to 11 gives the AA gun (0x91), 12 and 13
  the AA missile tower (0x93), any other none; the search sizes, ranges and counts by it.
- **Covered** (`FUN_00465185`): the player's objects of that class (`CountPlayerObjectsOfClass`),
  the first whose tile is within the class's range squared of the point (`FUN_0048d795`).
- **The ring search** (`FUN_0046643b` from a building's tile and footprint, `FUN_0046646b`): the
  point's area body (`GetAreaBodyId(…, 2)`), then `round(range)` rings: the block's ring with
  its corners (`EEGetSquareBlockRing(1, …)`), the block grown by one each side for the next;
  in each, in ring order, the first tile where `PlacementTest_004686e0(body, class, tile,
  size + 1, 0, 1)` passes is the site.
- **The passes**: the player's Capitols, each not covered tried in turn until one answers; then
  the player's units in list order whose tech node's kind is 4 (wonders), the same; then the
  player's buildings (class slot 0x54) other than the AA classes and walls (`+0x612`), grouped
  into squares **[sure, disassembled 2026-12-12]**: with h = `round(range × DAT_00824ad0)` (half
  the range), a building joins the first square holding its tile, edges included
  (`FUN_004694f3`), or founds one from h below to h above its own tile, the low sides held at 0
  (`FUN_0041da0d`, `FUN_00469c2b`, `FUN_00468cca`). The squares are sorted by count, most first
  (`FUN_00469531`, the library sort, unsigned); each one's low corner plus h, when not covered,
  is the block of one the rings grow from, and the first answer is the site.

Ported in `game::computer::air_sites`, all three passes.

**The Airport's search** (`FindAirportSite` 00466235), read in the decompilation **[sure]**.
From the base point (the manager's `+0x134 → +0x3c`, `+300`, `+0x130`; nothing when either is
-10000), with A the Airport's footprint (`DAT_009419a8 + 0x58c`) and R the runway piece's
(object 0xf0, `DAT_00941c60 + 0x58c`): the runway's length L = A + 2 + n·R for n = 4, then 3;
for each, rings 5 to 99 from `FUN_00633338` (the top row `y + r` left to right, the side
columns from `y + r − 1` down, left then right, the bottom row `y − r` left to right). A ring
tile answers when it is on the map (`MapGetTileAtPoint` 0040dd00), its area record is the
base's (0041c537 against 0042c4c2, pointers compared, so two nones match), and the rectangle
for its layout (`FacingTowardMapCentre_00600e64`) passes `CanPlaceBuildingOnRect` (0062e940,
the manager's `+0x138`, object 0x42): toward +y (A + 2) by L from (x − 1, y − 1), toward −y
the same moved back L − A − 2, toward +x and −x the same turned; then
`IsResourceSiteThreatened` (004660b9) must say no, the port taking never **[gap]**. Ported:
`Computers::airport_site`, which replaces the ring round the base.

#### 3.3.14 The civic spots, the House and the Granary, read in the decompilation and disassembly (2026-11-28)

Read at 004874f6 (`FindBuildingSpot`, its civic case disassembled at 00487f1d..0048824b and
the House case at 004878b6..00487e01), 004668cf (`FindCivicBuildingSite`), 004695ec and
0046aa9f, 00488ded and 004896af, 0048872f, 00488279, 00488b73 with 00488d11 and 0040ddc6,
00488d59 with 00488d8c (disassembled), 00630b90, 00489d4c with 0053ba92 (disassembled),
00663ca0, 00663c7b, 00663bc8, 00466abe (`FindGranarySite`) and 0046d06b (`QueueHouses`), and the
constants `DAT_00824e64` (0.0), `DAT_008254dc` (1.0) and `DAT_00824ad0` (0.5) from the user's
`Empire Earth.exe`. Ported in `game::computer::civic_spots`; the type ids in the decompilation
are integers read as floats (8.40779e-44 is 60, the University).

- **Area tests** **[sure for the flow]**. `FUN_0048872f(x, y, type, kind)` asks
  `TileInAreaEffect_00663ca0(kind, tile, player)` for each tile of a `type` footprint at
  `(x, y)`, kind 0 asking nothing; that is `AnyAreaEffectCoversPoint_00663bc8` in its plain form:
  an area of the kind whose players rule (`FUN_00664a89`) takes the player and whose shape holds
  the tile's corner. The kinds: 1 healing, 3 calamity immunity, 4 conversion immunity, 5 morale
  from buildings. The port tests living, placed, finished sources **[likely: `+0x340` enables a
  building's areas]**.
- **Temple, University, Hospital** **[sure]**. The kinds kept out are (3, 4) for a Temple, (4, 3)
  for a University, (1, none) for a Hospital, and the other type listed (`FUN_006363cd`, the
  player's units of an object) is the University, the Temple, or object 0. The two lists are
  joined, the simple units (`+8` null) and the finished ones (`+0x30 → +0x340`) erased; with any
  left whose tile is in `ListTilesInSquare(centre, r)`, r the type's smallest area reach in the
  player's own record of it (`player+0x878[class]`, whose first area an improvement replaces,
  effect attribute 40) rounded (`FUN_00488279`, three times it for a Hospital), there is no spot. Then the center's **own
  sites vector is sorted in place** (`StdSort_00488ded` with `FUN_004896af`: under the first
  kind or not, those outside first), and for each site, for k from 0 below r, the edge just
  outside the rectangle at (site − k − size) of side site size + size + 2k (`FUN_00630b90`:
  each row's left and right tiles, then each column's top and bottom, off-map tiles kept) is
  shuffled (`RandomShuffle_0042f21c`, a draw a tile past the first) and walked: a footprint
  under either kind ends that site's search (both flags break both loops), the first passing
  the placement test (spacing, strict) on the centre's body is the spot.
- **Settlement** **[sure]**: rings 2 to below the drop-off distance around `GetCentre`, the
  placement test with spacing and strict.
- **House** **[sure for the flow]**: the body is the first site's tile's, or the drop site's
  with no sites; the middle is the drop site's tile plus half its size; r is the drop site's
  first `EEAEMoraleFromBuildings` reach, rounded (`fistp`). With the density above 0.0, the
  player's Houses with hit points above 0 whose tile lies in `[middle − r, middle + r − 1]`
  (`FUN_00488b73`, the region table's walk: cells x outer, y inner, each from its last entry to
  its first; sorted by unit id, `FUN_00411bd1`, only when one is wider than a tile, 00488ca1,
  which the game's House, `tile_size` 1, is not) each give their four neighbours a House's width away that a kind-5
  area reaches (`FUN_0048872f`), shuffled. Then rings from r − 2 down to above the drop site's
  size around the middle. A tile passes with the placement test (strict, unspaced) and, for every
  site, `round(site + size × 0.5)` at least its size + 2 from `round(tile + House × 0.5)`
  (`FUN_00489d4c`: the root in double, truncated by `FUN_0053ba92`). **Corrected 2026-12-22**
  from the Houses by unit id: the emulator's seed 62002 filed a House on another tile at 2109.
- **`FindCivicBuildingSite`** **[sure]**: a Settlement asks the centers with no drop site, in
  order; the others ask the centers with one, every center (enabled or not), sorted by
  `StdSort_004695ec` with `FUN_0046aa9f`: fewer sites under the type's first kind first.
- **`FindGranarySite`** **[sure]**: every center, rings from the drop-off distance + 1 to + 29
  around `GetCentre`, a Farm of three Granaries' side passing the placement test (strict,
  unspaced) on the centre's body, then the Granary at the tile plus a Granary's side.
- **The placement test's town and food halves** (`PlacementTest` 004686e0, strict) **[sure]**:
  but for a Dock or Navy Yard, no Settlement, Town Center or Capitol of the player, built or not,
  within a squared 9.0 of the tile (`FUN_0046528a`, `DAT_00825ac4` = 3.0, `FUN_0048d795`); a
  Farm not on a tile whose occupants hold a living object 0x37 (`FUN_0063634a`). Still left: the
  threat test (`IsResourceSiteThreatened` 004660b9: the influence in a box of a cell round the
  tile, then the enemy units there with `stats+0xd8` non-zero and `+0x2ac` at most 60000, whose
  meanings are unread), the zone (004257c2), the hill record (00425d38) and the Airport's
  keep-out (00467e9f, through the runway pieces' `+0x1d0` chain and `+0x26c` direction); all
  but the zone since ported (3.3.15).
- **`QueueHouses`** **[sure]**: with no House waiting (`FUN_00465640`), the centers with a drop
  site in order, the first whose density is below 1.0 and that has a House spot files it with
  `QueueBuildingAt`. Before, the port walked the player's towns and took a ring stand-in.

#### 3.3.15 The threat test, the hill and the Airport keep-out, read in the decompilation and disassembly (2026-11-28)

Read at 004686e0 (`PlacementTest`, disassembled at 00468791..00468990), 004660b9
(`IsResourceSiteThreatened`), 004a0651, 00411b87, 00469440 with 00469d54 and 0046a644,
004257c2, 00425d38, 00467e9f (disassembled at 00467e9f..00467ff2) and 0048f885, for the manager's
vectors the choke points at `+0xa0` and the hills at `+0x90`. Ported in
`game::computer::keep_outs`.

- **The order of the test** **[sure]**: the rectangle placeable, the land (or the shore half),
  then the threat test **whatever the strict flag**; only then, strict: the zone off an island
  map, the hill, a Farm on food, the Airport keep-out while the unit manager holds an Airport
  (`FUN_0048f885(0x42)` on `+0x134 → +0x44`), the towns but for a shore building, the gates off
  an island map, the edge's run. The island test is `+0x181730` bit 0 (`and eax, 1`).
- **The threat test** (004660b9) **[sure]**: the box is 9 tiles round the tile (the influence
  grid's cell, `DAT_00918e20 + 8`), or 1 tile on an island map of height `+0x1816f4` at most 42
  (the height alone, not the grid's side `width + height`: a Tiny map, 42 by 42, looks a tile round).
  The box over 9 (`idiv`, toward zero) gives the cells `FUN_004a0651(player, cells, 1)` sums:
  the third argument 1 starts the slots at 0, so the world's slot counts when the player's
  stance word toward it is not zero. With a sum above 0, `FUN_00469440` lists every unit of the
  region cells (3 tiles) that hold the box, the low corner held at 0, with no tile test, then
  sorts and makes the list unique; units of the player (`+0x18`) are erased, then those whose
  attack (`stats+0xd8`) is 0.0 or whose target-scan countdown (`+0x2ac`) is above 60000. Any
  left threaten. The list asks no stance: an ally's or the world's armed unit threatens while
  an enemy's influence is near. The callers: the placement test, `FindAirportSite`
  (00466235), the hunts (0048ba3b), the bushes (0048bba8) and the minerals (0048c204), each at
  the site's anchor tile (`+0x1c`, `+0x20`).
  A unit replaced in the tick (an upgrade, a change of owner) is dead but in its cells and in
  the influence grid until the tick's deletions, and its new unit is in neither before the
  tick's end, so the old one threatens for the players that think after it
  (`World::replaced_still_filed`; NeoEE's game 142, tick 20,449).
- **The influence's cell** **[sure]**: `SetTile` files a unit's threat under its anchor tile,
  the footprint's low corner; `computer::influence` now counts each unit there (it took the
  tile under the unit's position, the same for one-tile units).
- **The zone** (`GetChokePointAt_004257c2`) **[sure for the lookup]**: the continent at the
  tile, when a land continent (`+0xd8` 1), lists choke point ids (`+0x7c`) into the manager's
  `+0xa0`; one holding the tile refuses it. Ported with the choke points (3.3.16), for the
  land half and the shore half alike (both reach it after the threat test, 004688b1).
- **The hill** (`GetHillAt_00425d38`) **[sure]**: the continent at the tile (`0041c537`) lists
  hill ids (`+0xac`, words) into `+0x90`; the hill's area test (`FUN_0040dd2e`: the hull and
  the point set) holds exactly its tiles, so the port asks the tile's hill label
  (`game::continents`). A strict test never sites a building on a hill.
- **The Airport keep-out** (00467e9f) **[sure]**: the footprint's middle `(x + size / 2,
  y + size / 2)`; `h = round(n × 0.5)` for the runway piece's footprint `n`; for each of the
  player's Airports (`FUN_006363cd(0x42)`: the player's unit list `+0x450` from its head, dead
  ones still listed until deleted), the chain (`+0x1d0`) followed to its last piece,
  whose tile with the Airport's layout (`+0x26c`) gives the runway's end: toward +y `(px + h,
  py + n)`, −y `(px + h, py)`, +x `(px + n, py + h)`, −x `(px, py + h)`. Within `(h + 2.0)²`
  (an `f32`; the distance an integer, `fild`) the tile is kept out.

#### 3.3.16 The choke points, read in the decompilation and disassembly (2026-12-03)

Read at `FUN_0042340f`, `FUN_00420711`, `FUN_00420844`, `FUN_00420a98`, `FUN_0042ca21`,
`FUN_00425cc3`, `EEAIChokeSmooth` (00420554), `FUN_00420946` (disassembled), the search machine
(00420b76, `FUN_004214fe`, `FUN_00420c5f`, `FUN_00420f32`, `FUN_00420fa9`, `FUN_004213e9`,
`FUN_0042b907`, `FUN_0042047c`, `FUN_004204cd`, `FUN_0041a092`, the storage's resize
`FUN_0041fbef` with slot 4 00419888, disassembled), the goal (00414dfd, its slot 4 00414e57,
`FUN_0041506c`, `FUN_00414e7b`, `FUN_00414f0c` disassembled, `FUN_004151cc`), the label
vector's helpers (`FUN_0040fecc`, `FUN_00416995`, `FUN_00415102`, `FUN_0041515c`),
`AddChokePoint` (00422d7b), the pruning `FUN_00427dff` (disassembled 00427ece..00428093) with
`FUN_0041143b` (an area's slot 7), `FUN_004111f6`, `FUN_0042823e`, `FUN_00409914`, the engine's
`BuildPointList` (1005f9be), and the serial counter's writers (`FUN_00423452`, `FUN_00423c9d`,
`FUN_004240d3`). Ported in `game::choke_points`; the zone in `computer::keep_outs`.

- **When** **[sure]**: `FUN_00427d42` runs it after the path areas and forests and before the
  sectors; `FUN_0042340f` picks `n` from the map's height (`+0x1816f4`): 4 under 43, 5 under 59,
  6 under 106, else 7 (`iVar1 < 0x4c || iVar1 < 0x6a` is one test), and calls `FUN_00420711`
  with it, then the pruning.
- **The grids** **[sure]**: on an `N × N` grid indexed `x·N + y`, a value (`DAT_008cf568`,
  built once and copied for each pass) and a label (`DAT_008cf56c`). A null tile (off the
  diamond) is an obstacle (54) labelled −1. A tile whose area is not land or cliffs is an
  obstacle labelled with its area's serial (the area's id). A land or cliff tile is open (0,
  label 0) unless an object of resource kind wood stands in its list (`FUN_0042ca21`, which
  does not ask its wood); then it is an obstacle labelled with the serial of the forest holding
  it (`FUN_00425cc3`, its `+0x82` into the forest table `DAT_00917c38`), 0 for a forest under 7
  tiles (`+0x1c`), and its area's serial when no forest holds it. The serials (`+0x104`,
  `DAT_00917ccc`) run areas, hills, each player's towns
  and herds (6.3), path areas, then forests, each in id order.
- **The smoothing** **[sure]**: `n − 1` passes; each starts its output as a copy of the base
  values and, for each cell with `1 ≤ x ≤ N − 2` (outer) and `1 ≤ y ≤ N − 2`, not an obstacle,
  walks the 3 × 3 block (`x` outer): a neighbour's previous value counts unless it is 54 and
  this is not the first pass; a counted value not 0 makes its label the kept one, and when the
  kept label and the cell's are both not 0 and the neighbour was marked by an earlier pass
  (`DAT_008cf570`, read before this pass's copy is written back) or the labels differ, the cell
  is marked. A cell with a sum not 0 and no label takes the kept label at once. Its value
  becomes the sum over the count, truncated, or 0. So labels spread one cell a pass from the
  obstacles, and the marks fall where two spreads of different labels meet.
- **The floods** **[sure]**: the scan, `x` then `y` from `N − 1` down, seeds a flood at a marked
  non-obstacle cell the visited grid (the storage's `+0x60`, kept across floods: same-size
  resizes clear only the node grid's box) has not numbered. The machine is a stack (push and
  pop at `+0x20`), its corner flag clear; a popped cell tests N, W, E, S, pushing each accepted
  cell neither open nor closed in that order, then NW, NE, SE, SW, and joins the closed list's
  front. The goal accepts a marked non-obstacle cell on the grid and pushes its label
  (`+0x54`). `FUN_00414e7b` numbers the closed cells with the goal's count (`+0x68`, from 1)
  and lists them, front first, into the point set, so the first point is the last cell
  expanded; `FUN_00414f0c` makes the choke point (kind 2 at `+0x64`, id `+0x78`), its points,
  the labels sorted and made unique (`+0x6c`), and its area from the first point (`+0x7c`).
  Then the table `+0xa0` is sized to the count and each, in id order, takes the next serial and
  is filed by `AddChokePoint`.
- **The pruning** **[sure]**: the edge areas (`+0xd8` 4) are listed; for each choke point from
  the last, the first edge area whose slot 7 against it gives a squared distance of 1 or less
  (the edge area's every point, `BuildPointList` step 1, against the choke point's hull's
  nearest point, slot 5 of the hull; two records of which one has no points give 0) starts a
  count: for each label, its record (`FUN_004111f6`, the serial map; none for −1), each edge
  area other than the record within 1 of the record's hull adds one. With a count above 0 and
  at least the label count less one (unsigned), the choke point leaves the serial map and the
  table and is deleted; its id stays on its continent's list. Which edge area starts the count
  does not change it.
- **Consequences**: a diamond map's off-map cells (−1) and its edge line (the edge area's
  serial) both spread into the land, so marks can fall along the map's edges where the two
  meet; a choke point there whose labels are only −1 and the edge counts 0 and stays. A gap
  between a forest that touches the edge and the edge is pruned.
- **As ported**: the words live in the path storage's `cost` grid (label, two value fields,
  the marks, the obstacle and tree bits), the stack and the edge tiles in its `parent` grid,
  after the sub-sectors are cut (the original runs before the sectors; neither reads the
  other). The tree test asks the units standing as the path kinds do. The serials are
  computed for the forests only to keep them apart from the areas' (only their equality and
  their order in the label vector are read). The per-tile id (`Tile::choke`) stands for the
  point set test, as choke points never share a cell. A tile of no area (the port's area
  overflow) is a nameless obstacle **[port]**; the original would read a null continent.

#### 3.3.17 A lost builder's site, read in the decompilation and disassembly (2026-12-03)

`FUN_0046569c` (disassembled 0046569c..00465807, `this` the build manager in ECX), called by
`RequeueDeadUnit` (00490866) for a unit of class 6 or 0x16 once it has left its record, from
the player's `OnUnitKilled` (slot 49), which `EEComplexUnit::Kill` (005ed43f) calls first,
before the goal queues are cleared **[sure]**:

- Unless `UShutdownInProgress`, the unit's current goal (`+0x1ec`) cast to `EEUGBuildRepair`,
  its target (`+0x3c`) cast to a unit, and the target's slot 22 (a foundation not yet begun)
  true; otherwise nothing.
- `FindNearestCitizen` (0048f41c) from the target's tile (`+0x1c`, `+0x20`, as floats) for the
  target's class (`+0x4b8`), through the unit manager (`+0x134 → +0x44`).
- Found: `EEUGBuildRepair(builder+0x18, target, 0)`; when the builder has a goal of kind 6
  (gather, `+5`) and the target is not a Farm (0x2a), `PushUnitGoal_005f05bd(goal, 1, 0)`;
  otherwise `ClearGoalQueue_005e9664(0)` and `PushUnitGoal_005f05bd(goal, 0, 0)`. Then
  `SetAction(0x1f51)` (MoveToRepairSite) and class slot 29 (`+0x74`).
- Not found: `{goal+0x4c (its class), x, y}` pushed at the front (`FUN_00468ba7`, a deque's
  `push_front` of 12-byte records) of the queue at `this + 4 + 20 × e`, `e` from the class's
  tech id (`DAT_009418a0[class] + 0x4e0`, 100000 for none) as `QueueBuilding` files it (an id
  under 0 or from 14 becomes `id / 1000 − 1`). No demand is added and the site is not removed
  here (but see 3.3.18).

Ported in `computer::site_handoff` (`World::hand_over_site`, from `World::computer_lost`). The
builder search goes through the computer players' kit (`computer::kill_answer`). A builder the
port does not script takes the plain construct order **[port]**; the queue is the port's request
list, the front being its first entry, as `RecoverFailedBuilds` files it.

A builder can die while its own player thinks: the think's last step kills the units the path
manager's sweep handed the player (0043fb00, `computer::swept`), a stuck builder among them, and
each `Kill` reaches this hook with the build manager the think is using, so the class is at the
queue's front before the next kill **[sure]**. The port holds a thinking player's state apart
from the world, so the search and the build goal run as usual (they touch only the world) and
the class to file waits in a mailbox (`State::refiled`) that the held state empties after each of
the sweep's kills and once more before it goes back (`site_handoff::take_refiled`). Nothing in a
kill reads the queue, so the order is the original's.

The hook does not ask whether the site still stands, only whether it was begun. A calamity that
kills two builders of one site with nobody free brings 3.3.18 at the first death, which removes the
site; the site is deleted only at the tick's end, so the second death files its tile again
**[sure: NeoEE, oracle seed 40006, tick 6484]**.

#### 3.3.18 A site left before any work, read in the decompilation and disassembly (2026-12-12)

A build goal's slot 19 (0060cace, no Ghidra function) is called for every goal of queue 0 by
`ClearGoalQueue` (005e9664) before it destroys any, and for the head by `AdvanceGoalQueue`
(005eae25) before each pop. For a computer player's unit (`owner+0x9b4`) whose goal's site
(`+0x3c → +0x30`) is unfinished (`+0x340` clear) it calls `AIHandleUnfinishedSiteRemoved`
(00468218) of the build manager **[sure]**:

- Nothing when the site has no hit points (`+0x3c`) or a builder is counted on it (`+0x274`). The
  goal's own count comes off only as it is destroyed (0060bc04), so a builder that has worked once
  leaves the site to `tend_sites`.
- `FindNearestCitizen` (0048f41c) from the site's point for its class. Found: the site first in
  its build queue (`PutSiteFirstInBuildQueue` 005e8a3b).
- None, and the class not 0x2b, 0x23 or 0x29: the site's slot 24 with 0, 0, 0; for resources 2 to
  6 the tech's price (slot 3 with the resource, 0x20 and 1.0) given back; then
  `QueueBuilding(class, 1, 0)` (0046802d): at the back, whatever waits, with its demand and no
  tile.

So a builder killed on its way brings both answers: the loss hook (3.3.17) and then, as `Kill`
clears the goals, this one, when the citizen just sent has not counted itself: a second citizen
takes the site too, or, with nobody else free, the site is removed under the first **[sure: read,
not seen running]**.

Ported in `computer::abandoned`, called where the port empties or advances queue 0 and from a
kill. The class to file shares 3.3.17's mailbox during its player's think, so it joins the queue
when the mailbox is next emptied, at the latest at the think's end **[port]**.

**A builder that changes hands** (converted, or given by a trigger) answers for its *new* owner
first. `EEComplexUnit::CopyFrom` (005e979b) clones its goals into the new unit and
`ChangeUnitOwner_00638670` empties that queue, so slot 19 of the cloned build goal asks the new
owner's manager about a site that is still the old owner's: it sends one of its own citizens there,
or removes the site and takes its price **[sure: NeoEE, oracle seed 40005, tick 8820]**. The clone
of an attack goal (0060b017) likewise raises the old owner's war count and lowers the new one's
(0060ae77) **[sure: seed 50006, tick 4567]**. Ported as `World::cloned_goals_end`
(`crate::crowding`).

### 3.4 Training **[sure unless tagged]**

The unit manager keeps 14 per-epoch request lists of `(type, count, group, region)`.
`FUN_0048fb70(type, n, group, region)` adds a request (queueing a missing producer building,
adding cost to `D` and `n` to the building demand of §3.3). Each think it tries requests of
the current-preferred type first (`FUN_0046d0ef`), then each epoch list while population room
remains: check the player can train it (vtable `+0x80`), then `FUN_0049014f`: collect finished
producer buildings in the request's group or region (else the region with most buildings),
sort them, and call `FUN_005e8908(building, type, 0)` round robin, count times. That is the
function `EEMResearchTechnology::Execute` and the human train button reach. Requests larger
than the room are trained one at a time. Dead units are requeued in their group
(`FUN_00490866`) **[likely]**.

#### 3.4.1 The unit manager's update, read in the decompilation and disassembly

Read 2026-11-27 at 00490ad6 (`Update`), 0049014f (`TrainRequest`), 0046d0ef and 0046d327 (the
preferred type), 0048e9d8, 0048ea2e, 0048f819, 0046d209, 004905df, 00490866 and slot 32
(00431502) **[sure unless tagged]**. Ported in `game::computer::training`.

- **Room**: slot 31's cap (the population target) less `+0x13c`, the units in training, less
  `CountPopulation(1, 0)` (the population `+0xb10`, plus a list at player `+0x18` not read
  **[gap]**). `TrainRequest` adds what it trains to `+0x13c`; each unit the player gains that
  is not a building, a projectile (unit class 9, 11, 12) or a path point (class 223) takes one
  off while it is above 0 (004905df, from the creation hook); a finished producer lost
  re-requests each unit in its queue, one at a time, and takes each off with no floor (00490866).
  Each goes back on the list with the dead producer's town and its area, as the request it was
  made for had (`game::computer::training`, `port/computer42`).
  The port, with no population limit, trains against the economy's stand-in of 75 **[port]**.
- **Citizens**: with room, activity 3, and no Citizen or Female Citizen asked for (any of the 14
  lists, `FUN_0048e9d8`) or in production (`FUN_0048ea2e`), it asks for the wanted count less
  Citizens, Female Citizens and the epoch's fishing boat (0x6c, 0x6d, 0xd3: `FUN_0048f819`,
  `FUN_0046d209`), at most 10 (5 on an island map: the map's characteristics, bit 0, `+0x181730`).
  `FUN_0048ea2e` walks the records of the tech's producers and asks for no life (disassembled,
  2026-12-24): citizens waiting at a Town Center's body that a load registered are in production
  for good, and no more are asked for.
- **The transport first**: the preferred type (`FUN_0046d0ef`) is the epoch's sea transport
  (0x139, 0x6e, 0x6f, 0x70, 0x71, 0x72) with a Dock or with neither a Dock nor an Airport, and
  from epoch 11 with an Airport the Chinook (0x178); with neither, an Airport site found (every
  120 s from the Airport's epoch, `+0x70`) asks for the Chinook too. Read again at 0046d0ef
  (2026-12-02, `port/computer19`) **[sure]**: the Dock and the Airport are the unit manager's
  records (`FUN_0048f885`, a record whose units are all lost counting as none); the search runs
  only with neither, once the Airport's tech node epoch (`+0x14`) is the player's or below, when
  `+0x70` is 0 or strictly below the game time; it is `FindBuildingSite(0x42)` (the Airport's
  case, `FindAirportSite` 00466235), and `+0x70` becomes `now + slot × 17000 + 120000` the first
  time (the slot `player+0x45c`) and `now + 120000` after, found or not. `RequestUnits`
  (0048fb70) also calls it, on an island map, for each producer it queues, to put the producer
  at the front when it is the preferred type, which a building never is: only the search and
  its timer come of it. Ported (`Computers::preferred_transport`). The first request of that type in list order whose one unit can be paid for
  trains one, whatever the room. No random draw is made anywhere in the update.
- **The lists**: with room left, lists 0 to the player's epoch, each in order, while room > 0.
  A request whose tech is obsolete (node slot 2) or whose count is 0 is erased. One whose units
  all fit (`room >= count × population`) and can all be paid for (slot 32: an epoch always,
  else each price, `GetCost` at the request's own class with the civilization's cut and the
  wonder's and variant's factors, through the cost hook, times the count, within the
  stockpile; the port took the record's costs until 2026-12-20) is trained whole
  and erased. One that does not fit trains one unit when a unit's population is strictly below
  the room; one that fits but cannot be paid whole trains one unit, unless it is a soldier,
  citizens are asked for and the citizens are fewer than the rest of the population (an
  unsigned compare with `CountPopulation(0, 0)`). Room falls by what is trained. A request
  trained to 0 one at a time stays until the next pass erases it.
- **`TrainRequest`**: the finished producers of the tech's producer classes that are
  buildings or carriers (class slot 0x48: 1 in the vtables of `EEUCBuilding`, `EEUCGate`,
  `EEUCMiningBuilding` and `EEUCNavalBuilding`, 0 in every other, the fortress's too), those of the request's town or area, else of the area holding most (the
  first by area id on a tie); sorted by their waiting items (0049290c, the size of the queue
  `+0x48`, which an item leaves as it starts, 005efc72, so one asked for this think waits; the port
  took one off every queue until 2026-12-22) (insertion sort up to 16, stable);
  `StartTrainingOrResearch` called `count` times round robin, its answer not asked. The port's
  requests carry their area since 2026-12-12 (`Request::spot`), not yet a town.

So a computer player's queues are bounded by its room: requests wait in the lists, not in the
buildings. The research manager starts one queued tech a think (3.5.1) and the build manager
places at most one building every 3 s, so neither fills a queue.

Military requests come from the combat side: `EECPPersonnel` (every 30 s, §5.4) turns group
demand into `EECPPersonnelRequest`s (`FUN_0048260c` → `FUN_00483a2b` → `FUN_0048fb70`)
**[likely]**. Unit types are chosen by `EECPUnitSelector` (§4.4).

#### 3.4.2 The unit manager's records, read in the decompilation and disassembly (2026-11-28)

Read at 004905df (`RegisterUnit`, its sort disassembled at 004906f0..0049083f), 00490866,
0048fab5 (`RegisterAllPlayerUnits`), 0043f3e7 (`SetActive`), 0048ffa8, 0046e0b9, 0046e246,
004306ed (`OnUnitGained`), 0048f8af, 0048f885, 0048f819, 0048ee84 (disassembled at
0048ef42..0048f09c), 0048eb80 and 0049291f. Ported in `game::computer::records` (on
`port/computer17`) but for `CancelUnitRequests`:

- **The map** **[sure]**: the unit manager (`+0x134 → +0x44` from the build manager) keeps a
  map from object id (`class+0x4b8`) to a record of 0x14 bytes, an MSVC deque of unit pointers
  (`+0x4` map, `+0x8` map size, `+0xc` offset, `+0x10` size). `FUN_0048f8af(object)` is the
  record or 0; `FUN_0048f885(object)` its size (0 with none); `FUN_0048f819` the sizes of
  0x20, 0x1e0 and the epoch's fishing boat. A record is never erased: one whose units are all
  lost stays with size 0 (the research start's "a record but no units" branch).
- **Registering** (004905df) **[sure]**: for a unit with a game object (`+0x30`) whose unit
  class (`+0x4b4`) is not 9, 11 or 12 and whose object is not 0xdf. With no record, one is made
  holding the unit; and when the base (`+0x130 → +0x3c`, `+300`, `+0x130`) is unset
  (-10000, -10000) and the unit is not a building (class slot 0x54), the base becomes the
  unit's tile. With a record not yet holding the unit: a non-building, or any unit while the
  base is unset, is pushed at the back; a building goes before the first unit whose squared
  tile distance to the base (integers, `FUN_00409914`) is greater than its own (`jl`), so a
  record of buildings stays sorted nearest the base first, ties in registration order. Last,
  a non-building takes one off the units in training (`+0x13c`) while above 0 (ported).
  Callers: `ChooseRally` (0046e0b9, every unit gained with hit points above 0, foundations
  included), and `RegisterAllPlayerUnits` (0048fab5, the player's unit list from its head)
  when the player is set active (`SetActive` 0043f3e7) and after a load (0048ffa8).
  Of the projectiles only unit classes 9, 11 and 12 are left out: a torpedo (class 20, object 288)
  is registered at the end of the tick it is fired in, like a trained unit, and takes one off the
  units in training (00490849), so the manager trains one more (seed 20001 of the emulator).
  `World::computer_gained_shot`.
  A foundation the player lays in the middle of its think (0046580a -> 0062ef8a -> its slot 1
  00554584) registers every unit it has waiting there and then, so a unit trained in that tick
  comes off the units in training before the same think's unit manager reads them. The port took
  it off the world's copy, which the think then overwrote, and trained one unit fewer at once from
  then on (seed 30002, tick 5,629; `computer::demand::settle`) **[sure]**.
- **Unregistering** (00490866, from the lost hook 0046e246) **[sure]**: the same tests, the
  record found (assumed present) and the unit erased from it; unit class 6 or 0x16 then calls
  `FUN_0046569c`. The queue's re-requests follow (ported, `World::note_lost_producer`).
- **A rebuilt unit changes records** **[sure]** (2026-12-20). A tech's conversion, a full
  garrison's upgrade (Settlement, Town Center, Capitol) and a gate's parts make a new unit and
  kill the old one with its hit points still on it (`ReplaceUnitWithClass_0062f192`: `Kill(0, 1,
  0)`), so the old one reaches slot 49 (0043f736 -> 0046e246 -> 00490866) and leaves its class's
  record at once, and the new one is registered under its own class by its `AddUnit` (slot 48,
  0043f702 -> 0046e0b9 -> 004905df) at the tick's end. The port kept the old id in the old
  class's record and registered nothing, so a computer player whose first Town Center fell had
  no record of the ones it had made from Settlements: `TrainRequest` (0048fb70), which asks the
  records of 0x23 and 0x29, trained no citizen again. Now `World::rebuilt_old_leaves_records`
  and `World::rebuilt_added`; a unit changing owner is registered at the tick's end too.
  No swap touches a group's task: what it aims at (`SetTargetUnit` 00442246) stays the old, dead
  unit, on the tile it was killed on, and `ArmRetargetWait` (0045ec4e) still sends the group there
  (NeoEE's game 162, tick 17,515; `World::rebuilt_target_gone`). One upgraded inside another unit
  was killed off the map: `Kill` (005ed43f) has its holder let it go (`DropOccupant` 005ee9e3), so
  the pursuit's location is (-10000, -10000), no tile of the map, and nobody is sent.
  Its groups keep it **[sure, 004514de, 004570a3, 0045edac and 0046136f read in the
  disassembly]**: the kill of one half of a swap of one owner takes it out of neither the
  personnel nor the attack groups (00471f8e, 00546478 = 1), and the swaps put the new unit in the
  member's, the request's and the pool's place (`RemapUnitPointers_004514de`,
  `ReplaceUnits_00483114`). The port dropped it from all three, so each tech that made soldiers
  anew emptied a computer player's attack groups; now `World::followed_by_rebuilt`, at once: one
  record a group, the last (0045ede3), and the new unit joins nothing besides, the swap keeping
  whose the old unit was for 00483114's third step (`UnitSwaps::owner_of`). The pool's order is
  still the swaps': 00483114 walks the pairs from the back, so of two made anew into one class the
  later stands first and is taken first (mixed game 5027; `World::replace_in_personnel`). Until
  those swaps the pool lists the old units under their old class, so a request made while the
  units are being made anew (the epoch's attack, 00470e16) finds none of the new class and trains
  them; the port moved each to its new class at once and gave the attack one (sea game 838, tick
  10,657; `Pool::rename`). A
  resource center lets the old drop site go (00488a74) before it is offered the new one, which
  the port had skipped, so a Settlement filled into a Town Center was no center's
  (`World::centers_forget`). **[gap]** The old building's queue is not asked for again
  (`RequeueDeadUnit`'s re-requests), and units walking to board a holder that is made anew in
  the same moment stop (`EEUGLoadContainer` 00613d0b repoints theirs).
- **`DistributeTrainingToNewBuilding`** (0048ee84, from `OnUnitGained` 004306ed for a
  building, after the resource centers are offered it) **[sure for the flow]**: when the
  building's record holds more than one unit and one of the class's buildable techs (`+0x2c`,
  count `+0x544`) makes an object (`+0x7c`): the record's units in the building's continent
  (`FUN_0041e111`, the building itself among them) are listed; each one's queue (`+0x48`) is
  drained from the front (`FUN_00492969(0)` then `FUN_0049291f`, a plain erase: no refund) into
  one vector of tech ids; then each listed building in turn is given `n / size` of them
  (`n` the drained count, `size` the record's whole size, every continent), each through
  `StartTrainingOrResearch` (005e8908, which pays again), and the rest go to the new building.
  Every item given is the vector's last (0048f02a, 0048f064: `FUN_0055ce7d` is the end less one,
  `FUN_00457537` erases it), so the last item waiting is the first handed out. **Corrected
  2026-12-22** from "the front": the emulator's seed 62002, where a second Barracks began a unit
  of 100 s in the original at tick 517 and one of 25 s in the port, the draws parting
  at 767. So a second Barracks finished while the first trains re-buys the first's waiting units. **Corrected 2026-11-28:** the vector at `+0x48` (begin `+0x4c`, end `+0x50`,
  `FUN_004a670a`, `FUN_0049290c`) holds the waiting items only; the item in production is held
  apart at `+0x25c` (`notes/economy.md` 4.1, and `RequeueDeadUnit` 00490866 takes it
  separately), so it stays and keeps its progress. A building made anew
  in play (a Town Center filled into its next class, `ReplaceUnitForNewOwner_0062f2e5`) is gained
  as it is made, in the middle of the tick, and so takes its siblings' waiting items then, before
  a sibling whose turn is still to come starts one; it is not in the record until the tick's end,
  so two others of its class are needed. A body the record holds (one a load or a switch-on
  registered, above) is one of its units: it counts in `size`, is given its share in its place,
  which 005e8908 pays for without asking whether its unit lives, and keeps it waiting for the next
  share to drain, since a body never produces. The port refused it that share until 2026-12-24
  (the party's 01:06 save, a Barracks dead in the file: at 118,738 NeoEE gave it 11 of 58, and at
  119,526 shared 45 where the port shared 34; the first unit made differently parted the game at
  120,127). The port shared none with it until 2026-12-22 (LAN hunt
  games 460 at 28,302 and 489 at 38,457: a citizen started at a sibling where NeoEE has it
  waiting at the new Town Center). The old one's kill refunds only what the old one had. A research or an epoch drained keeps its
  node's "may be queued" flag (`+0x1d`) clear, since a plain erase does not set it as a
  cancel (`FUN_005ef738`) does, so its re-start is refused and it is lost for good, paid for and
  never bought again, unless a refund had opened the node elsewhere **[sure: party game 7094]**.
  There computer 6's hunting tech (5020), ordered at tick 15,161 behind a citizen, went at 15,190
  as another Town Center was finished. The port closed the node only while a queue held the tech,
  so its computer bought it again at 28,291, hunted faster from 28,542 and parted from NeoEE at
  28,680 (`World::research_stays_shut`, 2026-12-23).
- **`CancelUnitRequests`** (0048eb80, from `EECPPersonnelRequest::CloseUnfilledSlots`
  0048199a) **[sure for the flow]**: takes `count` units of an object for a group and region off
  the fourteen request lists (shrinking a request, or erasing it and taking its count off
  `+0x13c`), then off the producers' queues (each producer class's record, each unit's queue
  while it holds the class's tech: `FUN_005ef738(tech, 0)`, one less in training), and asks
  `FUN_0048d050` with what is left; `+0x13c` is held at 0 or more.
  Disassembled at 0048eb80..0048edd8 (2026-12-02) **[sure]**: the arguments are the object
  (`ebp+8`), the count (`+0xc`), the group (`+0x10`, an int, the request entry's `+8`) and the
  region (`+0x14`, a short, the entry's `+0xc`); a request entry is 16 bytes (`+0` object, `+4`
  count, `+8` group, `+0xc` region). Two quirks. A matching request shrinks when its count is
  above the **argument** count, not the count left (`cmp [eax+4], ecx` with `ecx = [ebp+0xc]`),
  and then the argument count comes off it, off the count left (unsigned, so a count left below
  it wraps and the walk goes on through every later match and the producers' queues) and off
  `+0x13c`. And the walk's iterator is an index into the deque: an erase (`FUN_004911dc`) moves
  the shorter side, so an
  entry in the front half is erased by moving the front up (the next entry keeps its index and
  is looked at), one in the back half by moving the back down (the next entry takes the erased
  one's index and the walk's increment passes over it). The producers' pass reads the object's
  class tech node (`class+0x4e0`, `FUN_004019a1`) and its producer classes (node `+8 → +0xc`);
  `FUN_004928b7(tech)` asks whether a unit's queue holds the tech. `RemoveDemand` (0048d050) is
  asked only when the lists left some, with the node and the count left after the producers.
  Its callers are the personnel request's slot closing (0048199a, twice: with the request's
  group and region, then, when that fails, after `GatherUnits` 0048f18f, with zeros) and so the
  island expansion's transport request (0048a382). Ported 2026-12-03 (`computer::cancel`,
  3.2.3), for the island expansion's request: the port's requests carry no group or region, as
  the original's group 0 and region 0 **[port]**.

**The port** (`computer::records`): one list of every computer player's registered units by
owner and object, a bit per record made, built when the computer players start
(`Computers::start`, `RegisterAllPlayerUnits` in each player's list order, `game::owner_lists`)
and kept by `World::spawn_as` (every unit made,
`ChooseRally`), `World::kill` and `World::set_owner`. The original rebuilds them after a load (0048ffa8), in list order
and counting the units in training down again, so its loaded game plays on differently; the
port saves them (save version 191) so that a save resumes exactly **[port]**. The base is the original's: the first
unit that is not a building registered, at the game's start the first such unit of the
player's list, where the port used to take the first Town Center **[sure]**. Readers moved onto
the records: `TrainRequest`'s producers (in the record's order, so the nearest of equally busy
buildings trains first), the research start (`StartQueuedResearch` 004865d3: a record of one
unit gives it when finished; a longer one the first finished unit whose action is Idle 5000
or 12008, the queue no longer asked), `has_producer` (`FUN_0048f885`) and `QueueResearch`'s
record test (`FUN_0048f8af`, an empty record counting). `DistributeTrainingToNewBuilding` runs
from `World::centers_gained` (004306ed) for a finished building. On `port/computer19`: the
research start's empty record branch (a research tech's producer asked for again, an epoch's
advance ended and timed again, `+0x79`, `Computer::retime`), and the Dock and Airport tests
(0046d0ef) and `RequestUnits`' producer test (0048fb70) moved onto the records (save version
193). Left: `CancelUnitRequests` (its callers, the personnel's slot closing, are not ported).
`CollectCitizens` (0048f725,
the two citizen records in turn) now feeds the builder searches, and `FUN_0048f819` counts the
records' sizes.

### 3.5 Research **[sure]**

- When the epoch changes, `FUN_00485c17` rebuilds the candidate list from the tech tree for
  epochs up to the current one, dropping researched or blocked techs.
- Queued research (per-epoch lists, `FUN_004865d3`) is started on an idle producer with
  `FUN_005e8908(building, tech, is_epoch)`, or the producer is requested first.
- "Random" research when `now > +0x110` (`FUN_004858d9`), logging "attempting random research":
  first the first affordable gather-rate upgrade for citizens (tech effects of type 2 on
  objects 0x20/0x1e0, attributes 0x1a..0x21 but 0x1e, which its compares skip); otherwise the first candidate after a
  deterministic sort (`FUN_00486c58`) whose producer exists; only if every cost is below the
  stock.
- `SetNextRandomResearchTime` (00486924): `next = now + 1000 × round(attr15 × attr23
  modifier)` (100 s; 200 s on easy). Despite the name it draws **no** random number.
- Activity 2 (gold >= 200) gates this manager. Unit improvements (attrs 46/47) were not traced
  **[gap]**.

#### 3.5.1 The research order, read in the decompilation

Read at 00486a74 (`Update`), 00485844 (the constructor), 00485c17, 005bd94c, 004869b1,
004858d9, 00485f57, 004865d3 and 00486c58; the queue index in the disassembly at
0048604f..004860ac. Corrections to 3.5 first: `FUN_00486c58` is not a sort. It forwards to the
`random_shuffle` at 00478f04 (4.4, step 5), so the "random" research is random after all
**[sure]**.

- **Fields** **[sure]**. `+0x04` the candidate vector (tech ids); `+0x14 + 0x10 e` fourteen
  queues, one per epoch `e`; `+0x110` the next random research time (0 when built); `+0x114` the
  epoch the candidates were built for (−1 when built, so the first update builds them); `+0x118`
  a first-update flag; `+0x11a` activity 2; `+0x119` whether the first human player (the first
  with `+0x9b4`) is on the team, set at the first update; `+0xf8` a list of the last five random
  researches with a global count (`DAT_008cf670`), appended by `FUN_00486b90` after each one
  queued when `+0x119` is set, and read by nothing in the simulation (2026-12-03) **[sure for
  the research manager's code; the list's reader, a view's, not found]**.
- **The update, every think** **[sure]**. The first update arms the timer
  (`SetNextRandomResearchTime`), so the first random research comes one interval after the first
  think. When the player's epoch (`+0x4e4`) differs from `+0x114`, the candidates are rebuilt.
  Then the queues of epochs 0 up to the current one are walked, each front to back; the first
  entry `StartQueuedResearch` accepts is erased and the walk stops, so at most one queued research
  starts per think. Last, when `+0x110 < now` (strictly), the random research runs and the timer
  is re-armed, whether activity 2 is on or not.
- **The candidates** (`FUN_00485c17`) **[sure; the order within an epoch likely]**. The vector is
  cleared, then for each epoch from the current one down to 0 the epoch's techs with an id above
  14 are appended in the epoch's node order (`FUN_005bd94c`; the tree's order as loaded
  **[likely]**). Techs already researched are dropped, and those failing `FUN_004869b1`: the id
  must be positive and not 2027, the tech must make no object (`+0x7c`), and one of its producer
  classes must not be a citizen (0x20, 0x1e0) and must itself be made by a tech whose id is not an
  epoch's (0..13).
- **The random research** (`FUN_004858d9`) **[sure]**. With activity 2 off it returns at once,
  drawing nothing. A first pass walks the candidates in order and takes the first the player can
  build (player slot 21, `+0x54`, the `CanBuildTech` test, asked with the tech's first producer,
  a count of 1, the price and mode 3: so an upgrade dearer than the stock is passed over here and
  one at exactly the stock is taken and then held back by the strict price test) that raises a citizen's gather rate
  (3.5). Only when none does, the candidate vector is shuffled **in place** by `random_shuffle`
  (for `i = 1..n−1`, swap `i` with `U(0, i)`: `n − 1` draws), so the order persists and the next
  shuffle starts from it; a second pass takes the first candidate the player can build of whose
  producer classes the unit manager holds at least one unit (`FUN_0048f885`). The chosen tech is
  then priced: each of its five costs must be **strictly below** the stock (`FUN_0046d68f`,
  `setl` at 0046d6a5), so a resource at 0 holds back even a free tech. If not, nothing happens: an unaffordable gather-rate upgrade blocks the second pass. If so, it is
  queued (`QueueResearch`) and erased from the candidates, which take it back only when an epoch
  change rebuilds them.
- **Queueing** (`QueueResearch` 00485f57) **[sure]**. The candidate test is made again. When no
  producer class has a unit-manager record, the first producer that is not class 0x23 or 0x29 is
  asked for (a building queued, or a unit requested) and the tech still queued. The queue is
  `id / 1000 − 1` (an epoch tech's is `id − 1`, put at the front); a research tech is appended
  and its cost added to the outstanding demand (`FUN_0048b9e9`).
- **Starting** (`StartQueuedResearch` 004865d3) **[sure for the flow, likely for meanings]**. The
  node's slot 1 must allow it (available). For each producer class in order: a class the unit
  manager has no record of is passed over; with a record but no units the producer is asked
  for; with one unit, it starts there when the unit's `+0x340` is set (finished **[likely]**);
  with more, at the first whose action is 5000 (idle) or 12008 and whose `+0x340` is set. The
  start is `FUN_005e8908`, and the entry is erased once it is called, even if the start then
  fails for want of resources.
- **The queue by id** (2026-11-28, `port/computer11`) **[sure, from the disassembly read
  above]**: the port had filed a research tech by its node's epoch; it now files it by
  `id / 1000 − 1` as the original, so a tech whose thousands name a later epoch waits for that
  epoch and pulls the advance (`FUN_00485ef7`). An id below 1000 keeps its node's epoch
  **[port]**: the original's index would fall outside its fourteen queues.

The port (`game::computer::research`) keeps the candidates and the queue in the world, saved and
checksummed, and runs all of the above with the original's draws. Its stand-ins: the queue
holds sixteen techs, kept in one list and walked by epoch; "can build" is available and not yet
researched; a producer is a finished building of the player's; "idle" is an empty production
queue; the demand a queued tech adds is its
cost while it waits.

#### 3.5.2 An epoch's filing tests, read in the decompilation (2026-11-28)

Read at 00485f57 (`QueueResearch`), 004869b1 (the candidate test), 0046c966
(`AttemptEpochAdvance`, its call at the end), with `schemas/dbtechtree.tech.tsv` and
`dbtechtree.epoch.tsv` and the user's `dbobjects` (`cargo db show`) **[sure]**.

- **`+0x7c`** is the tech's `creates_object` byte (record `0xb4`, copied by both loaders to the
  sub-object's `+0x7c`): set for units and buildings, clear for research and for every epoch.
  The port's `Tech::object` is the record's object only when the byte is set, else -1, so
  `object >= 0` is the byte.
- **004869b1 does not turn epochs away**: an epoch from 1 has an id above 0, makes no object,
  and its producers (the epoch list) are the Town Center (0x23, made by tech 1025) and the
  Capitol (0x29, tech 1053), neither a citizen nor made by an epoch's tech. Epoch 0's id fails
  (`0 < id`). The candidate list never holds epochs, as it takes ids above 14.
- **`QueueResearch` for an epoch**: after the candidate test, a unit-manager record of the Town
  Center or the Capitol files it; with neither, the producer loop skips both classes (0x23 and
  0x29 are never asked for), so nothing is filed and nothing is asked. `AttemptEpochAdvance` sets
  its advancing byte (`+0x78`) whatever came of it, so a player caught with neither never
  tries again. Ported in `Computers::attempt_epoch_advance` with `research::candidate` and
  `Computers::producer_asked`, the flag included (2026-12-12).

### 3.6 Epoch advancement **[sure for flow]**

**Trigger**: any of: a building queued for a later epoch (`FUN_00467ff5`), research queued
for a later epoch (`FUN_00485ef7`), a unit requested from a later epoch (`FUN_0048fa7d`), or
another living player is in a later epoch (`FUN_0046d485`). Wanting anything newer pulls the
AI forward.

**`AttemptEpochAdvance`** (0046c966): requires `epoch < DAT_009187f4` (the game's last epoch)
and `now >= +0x58`. `need` = the next epoch's required building count (epoch record `+0x40`)
minus the qualifying buildings owned (`FUN_005bd681`); the log calls this "SOL requirements".
While `need >= 1` it queues those buildings or units. Once met, and if activity 0 is on, it
queues the epoch tech (epoch record `+8 → +0x4c`) with `FUN_00485f57` and sets `+0x78`
(advancing); if it is not behind the others it reschedules 60 s later instead **[likely]**.

**`SetNextEpochAdvanceTime`** (0046de8c): `t = FUN_005531a8(attr28 lo, hi)` minutes × the
attr 29 modifier (or `+0xbec` in deathmatch). Unless "Ignore" (`+0xf02`) is on, `t` is
multiplied by `DAT_008d0f40` (attr 94 third, 2.0) when the leading player is behind us and
divided by it when ahead. `+0x58 = now + round(t × 60000)`. Medium default: 50..70 minutes.

**Catch-up** (`FUN_00431533`, when another player advances): delay `U(60000, 120000)` ms when
they reached epoch 9 (a dbgamevariant special case), else `U(attr102 lo, attr102 hi × attr107
scale) × 60000`; if they are ahead and the new time is sooner, it replaces the timer.

Read again 2026-11-26 **[sure]**: the scale is `+0xbe4` on easy and `+0xbe8` on hard (attribute
107's first and second times 0.01, stored as `f32` by the constructor), none on medium, and
`+0xbec` (its third times 0.01) in a deathmatch whatever the difficulty; the top is
`ROUND(f32(hi × 60000) × scale)`. The timer is replaced when the advancing player's epoch is
above ours and either the old time has already passed (`old < now`: the civilization manager is
waiting on buildings) or the new one is sooner, through `SetNextEpochAdvanceTime(t, 1)`, which
stores `t` as given. `GetEpochFrequencyModifier` (004310f9) likewise returns `+0xbec` in a
deathmatch. Ported (`computer::new_epoch`, `Computers::catch_up_bounds`,
`epoch_frequency_modifier`); the deathmatch flag comes from the caller
(`Computers::set_deathmatch`), since the port's games have no game type yet. The catch-up runs
inside the human's research, 3.6.2.

#### 3.6.2 What an epoch researched sets off, read in the decompilation and disassembly (2026-11-27)

Both hooks run inside the research (`EETechTree::ResearchTech` calls the player's
`OnTechResearched`), so their draws fall where the epoch completes, in the world's update, not at
the next think **[sure for the hooks; likely that they follow the tech's event]**.

- **A human's epoch** (`EEPlayer::OnTechResearched` 0055a569): when the player is human (slot 29)
  and the tech id is 0 to 13, it walks the player slots from 1 to the count and calls
  `ScheduleEpochCatchUp` (00431533) on each computer player (an RTTI cast), the human as its
  argument. The 9 that gives 60 to 120 s is **that human's** epoch, and "ahead" compares the
  computer player's epoch with that human's. Disassembled at 00431533: the top is `fild` of
  `+0xd6c × 60000`, `fmul` the scale, `fstp` to `f32`, `fistp`; the draw is `FUN_005531c2(low,
  top)`, and every computer player draws whether or not its time is replaced.
- **A computer player's own epoch** (`EEComputerPlayer` slot 29, 0043dcbf): the research
  manager's marks (`FUN_00486977`: `+0x78` cleared, `+0x79` set, the epoch's entry reset; no
  draw), then for tech ids 0 to 13 `RefreshForNewEpoch` (0043d330): `ResearchTechsOfKind(7)`,
  the land, sea and air favorites (00430492, 004305bd, 00430367: two draws each when a class
  qualifies), and, unless the game is loading (`DAT_00918e98`), the personnel refresh
  (`FUN_00482b10`) and `FUN_00470e16`, which on epoch 9 with a game option set
  (`DAT_00918e94` byte 3) launches an attack with a `U(1, 4)` draw. Then the base hook, which does
  nothing for a computer.

Ported in `computer::new_epoch` (`World::epoch_researched`, called by
`World::complete_research_counted` for an epoch that counts, so not for the start's replayed
epochs): the catch-up for every computer player in slot order, between bounds the computer
players lend the world each tick (`State::catch_up`, saved, version 88), and the computer
player's upgrade lines, favorites and personnel refresh. The think still draws the first
favorites and any epoch that came without research (a trigger's). The epoch-9
attack is made here too, inside the research, since 2026-12-12 (`World::attack_for_epoch`).
A start's replayed epochs do the same in `World::loaded_epoch_researched`: the epoch's upgrade
lines, then the picks **[sure, `cargo oracle`, game 5036, 2026-12-22]**. Until that day the port
picked first, so a class a line retires (the Heinkel in epoch 10) could be a favorite, which shows
only when a group asks for it, thousands of ticks on.

- **An epoch given rather than researched tells them too** **[sure, read 2026-12-12]**.
  `AdvanceOneEpoch` (005bc15d, the `IncrementEpic` message) and the epoch cheat go through
  `AdvanceToEpoch` (005bc893) and `ResearchStartingEpochs` (005bc54d) to
  `EETechTreeEpoch::Research` (005bde0f), which calls `OnResearched` (005bc3b1), and so slot
  41, whether or not the epoch counts; an epoch already researched returns before it. The port
  ran the hooks only for a counted epoch in play, so a person advanced that way never hurried a
  computer player. Since 2026-12-12 `World::research_epoch` calls `World::epoch_researched`
  after the current epoch is set. A person's ordinary research always reached it.

- **The personnel refresh** (`FUN_00482b10`, on the combat manager's `+0x54`, the personnel;
  read in the decompilation 2026-11-27) **[sure]**: it lists the human players (slot 29) from
  the last slot down to 1; with none it does nothing. Otherwise, for each of the computer
  player's units (its list `+0x450`) with a tech node (`GetUnitTypeTechNode_0040dce7`) whose
  slot 2 says obsolete, while its own epoch (tree `+0x4e4`) is above 8, and whose object id
  (`class+0x4b8`) is one of 11, 14, 16, 17, 25, 54, 64, 96, 105, 107, 139, 142, 144, 309, 311,
  312, 368 (in the user's `dbobjects`: Cavalry Archer, Stone Thrower, Cross Bow, Long Bow,
  Phalanx, Archery Range, Stable, Pilum, Trebuchet, Serpentine Cannon, Knight, Bronze Cannon,
  Ballista, Royal Galleon, Carabineer, Imperial Cuirassier, Halberdier), it is listed when it
  has hit points (`+0x3c` at least 1) and some human does not see it
  (`IsUnitVisibleToPlayer_00631b64` with 1, so whole-map sight `+0x465` counts). Then, last
  listed first, each is killed (slot 24 `Kill(1, 0, 0)`). No draw. So from epoch 9 a computer
  player quietly retires its old archers, cavalry, siege, ships and their buildings wherever no
  human is looking. Ported (`World::retire_unseen`), in the order of the player's list
  (`+0x450`), the last listed killed first. Until 2026-12-13 the port also retired a class in its end
  epoch and one whose tech was disabled; slot 2 (005bf028) does neither.
- **The epoch-9 attack** (`FUN_00470e16`, the combat manager with the new epoch; read in the
  disassembly 2026-11-27) **[sure for the tests; the groups not ported]**: only for epoch 9,
  outside a load (`DAT_00918e98`), with `DAT_00918e97` set, and when the tree's starting epoch
  (`+0x4e8`) is below 9. `DAT_00918e97` is set as the user interface starts a game
  (`RestartLoadedGame_0065f4c6`, `LoadDefaultScenarioIntoWorld_0065f6cd`, the start message in
  `HandleUserInterfaceThreadMessage_00660c45`, each between the world's lock and unlock) and
  cleared on leaving the map, entering the scenario editor and `EEClearGame` **[likely: "a game
  is in play"]**. It draws a hostile player (`PickRandomHostilePlayer_0047d99a`, one draw when
  any) and, with one, builds a strategy (`EECPCombatStrategy`, mission `+0x3c` 1, favorites
  `+0x40` 1) of two unit requirements, kinds (`req+0x24`) 2 then 0, aimed at that player
  (task `+0x20`), through `CreateGroupFromStrategy` (0045106c). Then, on a map of at least 250
  water tiles (`DAT_00917ce4`) with the class at `DAT_00941b2c` whose tech (`+0x4e0`) is
  available (node slot 1), a second strategy, favorites off, of `U(1, 4)` units (one draw,
  `+0x28` and `+0x2c`) and one requirement of kind 3, count 1 to 4, object 0xa3 (163, the
  Cruiser) **[likely: req+0x18]**.

  Read again 2026-11-27 **[sure unless tagged]**: `DAT_00941b2c` is `DAT_009418a0[163]`, the
  class of object 0xa3, and the requirement asks for the same object. The task (`local_b4`,
  `FUN_0045182d`) carries only the player (`+0x20`, the player array's entry). The strategy's
  mission 1 makes `FUN_00495569` size with attribute 87's range (`+0xd50`, `+0xd54`, as a
  defence) and skip attribute 11 (only missions 0 and 4 take it); the second strategy's preset
  size (`+0x28` = `+0x2c` = the draw) still makes the size draw, and its mission 1 with one
  criterion of kind 3 keeps the preset. `PickRandomHostilePlayer` (0047d99a) lists the players
  from slot 1 whose stance toward them (`+0x9e4`) is set, without a defeat test, and with none
  returns the world's player (`DAT_00918374`), which is not null: both groups are then made
  against the world **[sure as read]**.

  Ported in `computer::epoch_attack`: the research posts the attack (`World::post_epoch_attack`,
  a mailbox in `State`, emptied in the same tick) and the computer players make it at the start
  of their step, after the tick's other units **[port: draw order within the tick]**. The groups
  are formed as the launcher's (5.1, `Computers::launch`): casters, then idle fighters, the
  task naming the hostile player and no place (`epoch_attack::constructed`, as the raids' and the
  naval top-up's); the Cruisers are the idle ones at hand and the rest
  asked of training. Not ported **[gap]**: the selector's shares, counter picks and favorites, as
  for the launcher; the groups against the world's player. The port's hostile pick
  (`defense::random_hostile`) keeps defeated players in the draw, as the original's does, and
  lists the slots below the player count (ported 2026-11-27; it serves the raids, the naval
  top-up, the aid and this attack).

#### 3.6.1 Why no computer passes epoch 1 without a human, read again 2026-11-27

Asked because every all-computer skirmish stops at epoch 1 (55 to 71 minutes) while the user's
games show computers in epochs 4 to 11. Read again at 0046e2c7 (`Update`), 0046c966, 0046d436,
0046d485, 0046de8c, 00486977, 00485f32, every caller of `QueueResearch` (00485f57), the writers
of `+0xf02`, and the player vtables in the user's `Empire Earth.exe`.

- **Slot 29 is `IsHuman`** **[sure]**. The vtables' `+0x74` entries are 004b129c in
  `EEHumanPlayer` (00827b44), whose bytes are `mov al, 1; ret`, and 004b129f in `EEPlayer`
  (0082d13c) and `EEComputerPlayer` (008264c0), `xor al, al; ret`. So
  `HighestEpochOfLivingPlayers` (0046d436), which keeps only players whose slot 29 is true, is the
  best human's epoch, 0 with no human; the computer asking is never counted.
- **The only way a computer queues an epoch is `AttemptEpochAdvance`** **[sure]**. The other
  callers of `QueueResearch` are the random research (ids above 14 only, so never an epoch) and
  00485f32 with 0x36c4 (the Time Machine request). Once a computer's next epoch has its
  buildings, the attempt puts it off a minute (`SetNextEpochAdvanceTime(now + 60000, 1)`)
  whenever Ignore (`+0xf02`) is clear and the best human's epoch is below its own. Ignore is 0 from
  the constructor (0042f57a) and set only by a trigger's AI toggle (kind 4, sub 6) or the
  scenario editor's player panel (`PlayerPanelReadIntoPlayer` 0056ab3f). So in a game with no
  human and no such trigger, every computer reaches its starting epoch plus one (the first try
  sees 0 < 0 false) and is then put off every minute for good. The port does the same
  (`Computers::attempt_epoch_advance`); in the skirmishes below the put-off is what holds each
  player, not a missing building, a refused producer or a queue.
- **The later epochs' timer** **[sure]**. After each epoch the research manager's hook (00486977)
  sets `+0x79` (outside a load, `DAT_00918e98`) and the next update draws attribute 28 (50 to 70
  minutes on medium) times attribute 29's modifier (1 on medium, 1.5 on easy, 0.75 on hard; in a
  deathmatch attribute 107's third), doubled by attribute 94's third while the best human is
  behind and halved while ahead. A human's advance (the catch-up, 00431533) can bring it to 1 to
  12 minutes away. The port matches each term (`epoch_delay`, `catch_up`). With no human the
  doubled timer never matters: the put-off comes first.
- **The user's saves agree** **[sure]**. In all 52 of the user's saves (`game/saves/original`,
  read by `crates/game/tests/users_epoch_lead.rs`), each with at least one human, no computer
  player stands above the best human's epoch; all 102 computers stand exactly at it. The
  epochs 4 to 11 that the user's saved island games show are of games started at epochs 2 to
  8 whose humans advanced (a save started at 8 holds its humans and computers at 11; one
  started at 2, at 5). So an all-computer skirmish from epoch 0 stopping at epoch 1 is the
  original's behaviour, and the island games' later epochs, Navy Yards and Docks cannot be
  compared with it.
- **What then held the epoch under a leading human** **[sure for the port]**. With the Ignore
  toggle on in a scratch copy, standing in for a human ahead, Continental still gave no epoch 2:
  after epoch 1 every citizen of two players was repairing a building that never gained a hit
  point, so no free citizen was left to build the Dock and Archery Range epoch 2 asked for. The
  repair amount read the building's rate (0) instead of the builder's (`notes/economy.md` 3.3);
  fixed. Left **[gap]**: a player whose nearest passing shore tile has no builder never lays a
  Dock (`FindShoreSite` ends at the first passing tile, 3.3.9), and activity 0 is off while the
  attack is near or due, which at war is most of the time; whether the original's players fare
  better there is not settled.

---

#### 3.6.3 Why computer players fell far behind a person (2026-12-12)

Traced in `cargo randommap Continental 1 3 7 ... 144000 --person 10`, where a stand-in person
gains an epoch every ten minutes: it reached epoch 12, both computer players epoch 1. Two causes
were the port's, one the tool's, and two are the original's own.

- **The catch-up (3.6.2) never ran** (the port's): the epoch time counted its whole hour down.
- **A counting building counted once per class** (the port's) **[sure]**: `ResearchTech`
  (005bc4b6) counts toward the next epoch when the node answers 2, researched before, as when it
  answers 0 (005bc4f4), so every Barracks, Dock or Tower finished counts (`notes/economy.md`
  4.5). With one count a class, four computer players started at epoch 2 all stopped at epoch 3
  with one of the two counts, at least three of them waiting for a building that found no site.
  The rule is the same for people.
- **No Farms** (the tool's): a Granary lays its Farms through a message every peer sends as its
  own input (`notes/economy.md` 3.2.1), which `cargo randommap` never took from the world. It
  sends them now, as the app does. The app's own games always had them.
- **The population target follows the largest human population** (3.1.1) **[sure]**: the
  stand-in keeps its five citizens all game, so on medium every computer player trains against
  a cap of about 33, with 10 to 15 citizens.
- **A building with no site holds every later epoch's queue** (3.3.10) **[sure]**: the walk of
  `Update` (00468540) ends at the first payable front, placed or not, and the next epoch's
  buildings are asked for once (`+0x76`, 0046c966). On a small map the Tower of the age finds
  no site long before the sixteen attribute 95 allows (`FindBuildingSpot`'s tower case looks
  only around the gold and iron of centers with a drop site), and while it waits in epoch 0's
  queue a Dock and an Archery Range in epoch 1's are never tried. The user's saves show the
  same queues in the original on maps of side 75: 6 to 11 Towers, with one Tower of the age
  left waiting at 12 and 25 minutes (saves 46, 47, 50), and Archery Ranges, Temples and
  Hospitals left beside the Towers of three ages after three hours (save 8). On sides of 105
  and 160 they hold all sixteen.
- **Wood piles up in the original too** **[sure for the saves]**: a computer player pays a
  hundredth of each price (4.2.1), and of the 90 computer players in the saves with more than
  5,000 in stock wood is the largest pile of 58 and gold of 31, the most wood 408,868.

Epochs of the computer players at 30, 60, 90 and 120 minutes. The person gains one free every ten
minutes (3/6/9/12). **Before** is 3d707924, **after** 7c7619c3, with the three fixes and the other
work of 2026-12-12; the middle figures, with the catch-up and the Farms only, show that those two
did not close the gap. **Growing** is the after game in a trial where the computer players' target
(3.1.1) read a human population growing by 4 a minute to 150; the person itself kept five citizens.

| Game | Before | Catch-up and Farms | After | Growing |
| --- | --- | --- | --- | --- |
| Continental 1 3 7 | 0/0/1/1, 0/0/1/1 | 1/1/1/1, 1/2/3/3 | 1/3/5/7, 1/3/5/6 | 2/4/6/8, 1/3/5/7 |
| Mediterranean 2 3 11 | 0/0/1/2, 0/1/2/3 | 1/1/1/1, 1/1/3/3 | 1/4/6/6, 2/5/6/8 | panicked (below) |
| Plains 2 4 5 | 0/0/1/1 for all three | 1/1/1/1 for all three | 2/4/6/6, 1/4/5/7, 1/3/4/4 | 1/4/6/7, 2/4/6/7, 2/5/7/9 |
| Continental 2 4 21 | not run | not run | 1/2/3/5, 1/4/5/7, 1/3/4/4 | 2/4/5/6, 1/3/5/7, 1/3/6/8 |
| Mediterranean 1 3 33 | not run | not run | 1/3/5/7, 2/3/5/5 | 2/4/6/9, 2/5/5/6 |
| Plains 1 3 44 | not run | not run | 1/3/5/6, 1/3/4/6 | 1/2/2/2 (destroyed), 2/4/6/6, over at 102 minutes |

- **No person** (927009ef): Continental 1 3 7, Mediterranean 2 3 11 and Plains 2 4 5 are as before,
  no computer player past epoch 1, the original's rule.
- **From epoch 2 on side 75** (`--epoch 2`, five players, the human population read as growing by
  5 a minute), at 30 and 60 minutes: Continental 2 5 7 4/6, 3/5, 3/6, 4/6 and Mediterranean 2 5 11
  4/6, 3/4, 4/6, 4/6, where with the catch-up and the Farms only every one was held at epoch 3. The
  first to epoch 5 came at 33:47; in save 8 the original's three went from epoch 2 to 5 by about
  minute 32, so the pace is now near it. That is one save and another map, not a proof.
- **The growing Mediterranean 2 3 11 panicked** on 7c7619c3: an assertion wrongly held that a
  tech's end epoch is past the epoch it starts in, which 187 of the user's 786 techs break, among
  them three classes a computer player past epoch 8 retires (`World::class_obsolete`; fixed on
  2026-12-13, where it now asks as the original does, 005bf028). The same trial on an earlier tree, 289eb4b2, gave 2/5/7/7 and 2/4/7/8.
- **Not run**: the before and the catch-up and Farms figures of the last three games; the last
  three without a person; the games without a person on 7c7619c3; and any game against a person
  who plays, so whether a real game still has the problem is **[open]**.

### 3.7 How large an economy grows: the user's saves against the port (2026-12-20)

The question: in two-hour random-map games the port's computer players mostly held 10 to 17
citizens. Is that small? Measured on the user's 52 original saves (NeoEE games, hard, unit limits
of 1,500 to 4,000) with `crates/world_builder/tests/users_economies.rs`, which builds each save's
world as the app does and asks `game::computer::outlook` what the player's economy plans against.

**It is the rule, not a fault** **[sure]**. A computer player wants `round(0.45 x target)` citizens
and boats (0048eddb) and its target is `round(0.2 x own cap + 0.8 x the largest human population)`
times the difficulty (0.7, 0.9, 1.4; 3.1.1). Without a growing person `other` stays near 0, so a
small cap gives a target of about 33 and 10 to 17 citizens. Where a person's population grows, so do
the computers', in the original as in the port. Citizens held against citizens wanted, as the port
computes it for the original's own saves:

| Save | Minute | Citizens | Wanted |
| --- | --- | --- | --- |
| 9 | 165 | 185, 184 | 189 |
| 10 | 178 | 201, 202 | 198 |
| 26 | 322 | 350, 335 | 346 |
| 27 | 335 | 334, 332 | 329 |
| 28 | 348 | 256, 246 | 255 |
| 47 | 25 | 88 | 97 |
| 48 | 38 | 89 | 89 |
| 46, 49 | 12 | 25, 30 | 82 |

The early saves are still growing toward the number; later ones lie below it where fighting killed
citizens (save 5) and above it where the person's population has fallen since.

**The port played on from a save** to the minute of the next, the person idle
(`a_saved_games_economies_grow_to_the_next_save`, run by name):

| From, to | The original's next save | The port |
| --- | --- | --- |
| 9 to 10 (165 to 178) | 202, 202 citizens; 189, 181 buildings | 198, 198; 189, 183 |
| 26 to 27 (322 to 335) | 334, 334 citizens | 337, 329 |
| 47 to 48 (25 to 38) | 90 citizens, 98 buildings, 6 Town Centers | 88, 92, 6 |
| 49 to 50 (12 to 25) | 96 citizens, 104 buildings | 81, 81 |
| 46 to 47 (12 to 25) | 93 citizens, 84 buildings | 61, 74 |

The stockpiles of the first two lie within a few percent. **The 46 to 47 gap is the person's play**
**[sure for the gold]**: the port's miners go to gold site 31 at (72, 27), the newest enabled center's,
which the person's wall and gate shut off, so each path ends short and they go idle. Save 46 shows the
original sending five citizens to that same site; in save 47 the site is refused as threatened
(004660b9), because the person has moved an army beside it, and the miners work the next centers. With
no person to move one, the port's miners stay shut out. Both programs decide alike on both saves. The
49 to 50 gap has not been traced **[open]**.

**What the comparison did find wrong in the port**, each a bound of the port's where the original's
container grows, or a slip:

- **Unit limits above 1,200**. A file's limit (world chunk, copied to `+0x3f8` by 0053fe1f and passed on
  unchecked by 0053ba3c) was held to 1,200, and a lobby's above 1,200 fell to 50, the base game's
  `dbworld` row 26. NeoEE's row is 200 to 4,000 (`notes/neoee.md` 5), and every save of the user's is past
  1,200, so their computer players' caps, and so their economies, came out smaller.
- **Gatherer lists of 256 entries**, with an entry in list 0 and one in a resource's list after a load
  (3.2.2): a player with 350 citizens had some on no list, never sent to work. Now 2,048.
- **32 resource centers**: the original lists up to 57. The farthest were dropped, so never mined or
  expanded to, and left out of the gatherer targets (0048d0a2). Now 96.
- **32 requests of at most 255 units**: three of the saves' 102 computer players ask for more (one
  451, 435 of them Settlements; two counts are 290 and 368, though a load drops one of 300 or more,
  0048f8d6). A full list took no new request. Now 512 of 32,767.
- **A gather goal's short path outlived it**. The answer is a byte of the goal, set to 1 when one is made
  (`EEUnitGoal`'s constructor 006283ab, `+4`), cleared by a path that falls short (00611065). The port
  kept it by the ids of the mine and drop site, so a citizen once turned back from a shut-off mine
  refused it ever after, a person's citizens too, though the gate had since opened. Idle now forgets it.
- **Computer players that died out.** A Settlement filled into a Town Center left every record of its
  player's unit manager (3.4.2), so once the first Town Center fell the player trained no citizen
  again and stood still until it was killed. This is the one that shows in a short game; the three
  two-hour games of `cargo randommap` below, before and after it, at two hours.
- **A crash**: a dead animal's aim point can lie past the map's edge, and a gatherer with no room round
  the carcass keeps it (0060f76d). The port asserted it was on the map; the path request holds its tile
  to the map (`FUN_004a668a`).

**The three games at two hours**, citizens (epoch) of each computer player, before and after the
records' fix of 2026-12-20, on the same seeds (the person's seat left out):

| Game | Before | After |
| --- | --- | --- |
| Continental 2 4 21 | 12 (1), 10 (1), 10 (1), 1 (1) | 12 (1), 10 (1), 10 (1), 10 (1) |
| Small Islands 2 3 11, `--epoch 9` | 14, 14, 14 (9) | 14, 14, 14 (9) |
| Plains 2 3 5, `--person 10` | 15 (7), 0 (3) | 15 (9), 15 (7) |

In the Plains game one player was traced decision by decision: it wanted 15 citizens, held 15 and had
room, food and a Town Center to spare, so it asked for none. That is where growth stops: the number
wanted is reached. The other fell from 10 citizens to none after an hour and never asked again with
750 food, two Town Centers standing and both missing from its records; that was the fault above.

## 4. Shared pieces

### 4.1 Resource centers **[likely]**

`player + 0xb50` is a vector of resource-center records, one per town site, each with a
building (`+0x14`), a position, an enabled flag and resource sites (`+0x38` type, `+0x40`
amount). They anchor gathering, building placement and expansion (`FUN_00430b98`,
`FUN_004307a7`, `FUN_0043fb96`).

#### 4.1.1 Centers and expansion, read in the decompilation

Read at 004307a7 (`PickResourceCenters`), 004312e3, 0048737e, 0048746d, 0048844c, 00488949,
00488a50, 00430b98 (`PlanExpansionTownSite`), 0043de7c (`SetNextExpansionTime`) and 0048b367
(`PlantSettlementForCitizen`).

- **A center** **[sure for the fields]** (0x1c bytes): `+0x00` the player, `+0x08` its vector of
  sites, `+0x14` a drop-site building, `+0x18` enabled. Its centre (`FUN_0048844c`) is, with two
  sites or more, the middle of their bounding box, then a free tile found near it; with one, a
  free tile next to the site.
- **Picking** **[sure]**, on the first think when the list is empty and the base (build manager
  `+0x12c/+0x130`) is known. That base is (-10000, -10000) from the build manager's
  constructor (004650xx) and reset (0046831b) until `RegisterUnit` (004905df, 00490835) sets it
  to the tile of the first unit that is not a building to make a record; every reader tests it
  (the launcher 0046f5d8, which then skips its re-timing too; 0043fb96, 004307a7, 004312e3,
  00465c9f, 00465e4f, 00466235, 00466ed4, 0046e51e, 0046e817, 004679b2, 0048a554, 0048b778,
  0048ba3b, 0048bba8, 0048c060, 00499577). Ported 2026-12-14 (`World::base_set`): a player that
  starts with buildings alone has no base until such a unit. `FUN_004312e3` walks the world player's objects and keeps those with
  something left (`+0x40 > 0`) of resource type 4, 5 or 6 (stone, gold, iron) or kind 0x37, on the
  base's continent (and, on island maps, in its area); it also counts kind 0x13b objects. Each
  kept site joins the first center whose centre is within the drop-off distance of it
  (`FUN_00488949`: squared distance below attr 14 root squared, so 6 tiles), else founds a new
  center. The Capitol (`FUN_0048f8af(0x29)`) is attached to the first center when it is a drop
  site near one of its sites (`FUN_0048746d`), else gets a center of its own; then
  `AIOnBuildingSiteFinished(capitol)` pairs it for walls (3.3.1). Every center whose centre is
  closer than 6 drop-off distances (36 tiles) to the base is enabled, the others disabled (on
  island maps, only in the base's area). The farming flag `+0xefa` is set when the kind 0x13b
  count is at least 10 on an island map.
- **Expansion** **[sure]**. `SetNextExpansionTime` sets `+0xee8 = now + attr 97 × 1000` by
  difficulty (600, 400, 200 s), on the first think and after each expansion; the think calls
  `PlanExpansionTownSite` when `now >= +0xee8`, before the civilization manager. It walks the
  centers in order and enables the first that is not; on island maps it skips one sharing its
  area with a Capitol of a player we are at war with. One per call, no draws.
- **What an enabled center does** **[sure for the calls, likely for the effect]**. Mineral sites
  are looked for only at enabled centers (`FUN_0048c204`, 3.2), and a computer player's citizen
  looking for a drop site (`EnterFindStorage` 0060fdca) first tries `PlantSettlementForCitizen`:
  with the Build toggle, activity 1 (`resource manager +0x188`) and the Settlement (43) buildable,
  when its storage and the nearest drop site are farther than the drop-off distance from its
  resource (a citizen also plants when that drop site stands on other land), no unfinished
  Settlement, anyone's, stands within twice its sight (`FUN_00610d72`) and none waits in the
  build queues, it finds a spot (wood, resource type 3, in a forest of five tiles or more: rings
  2 to 9 around the citizen, `FUN_005fed5a`; anything else: the resource center's Settlement spot,
  `FindBuildingSpot` 004874f6; food, in no center: none; herd animals never) within that distance
  of the resource and with no Settlement, Town Center or Capitol of its own within three quarters
  of it (`FUN_0046528a`), lays the foundation and pushes a build goal in front of the gathering. So expansion is the Settlement
  that grows where an enabled center is mined: no town center is requested.

The port (`game::computer::expansion`, `game::computer::centers`) keeps the centers and the
timer in the world, saved and checksummed. Its stand-ins: the land area stands for the region
and the island area. The plant is ported whole (`game::computer::planting`, 2026-12-12).

#### 4.1.2 The centers' own lists and their centre, read in the decompilation (2026-11-27)

Read at 0048737e (the constructor), 004873f0 (add a site), 00487407 (`Contains`), 0048746d
(`TryAttachDropSite`), 0048844c (`GetCentre`), 004886f2 (`FindResourceUnit`), 00488949,
00488a50 (`SetEnabled`), 00488a74 (`ForgetBuilding`), 004887b3/0048884a/00488993 (load,
restore, save), 004306ed (`EEComputerPlayer::OnUnitGained`), the computer player's
`OnUnitKilled`, 0043fb96 (`RebuildResourceCenters`), 0045f734, 004164ef, 006355cc, 00630c57 and
0043143d.

- **The lists** **[sure]**. A center holds counted references to its sites in joining order and
  never drops one: a site that runs out or dies stays listed. `FindResourceUnit(type)` takes the
  first listed site of the type with `+0x40 > 0`. The save writes only the sites still in the
  world (`+0x2b`) by id, the drop site's id or -1, and the flag (versions above 0x8c); the
  restore looks each id up and lists it unless already listed. The gatherer targets
  (0048d0a2) count every listed site of the type, whatever is left of it.
- **The centre** **[sure for the steps, likely for the sort's comparator]**. `GetCentre` works it
  out each time: with two sites or more, the middle of their tiles' box (`(max - min) / 2 +
  min` each way), then every tile of the square of half side `max(5, (max x - min x) / 2)`
  around it, upper ends included, x outer and y inner, sorted with the library sort
  (`StdSort_Stride8_00488a8d`, a functor holding the middle: by squared distance to it); with
  one site, or none and a drop site, its footprint's ring with the corners (`EEGetBlockRing`
  with its first flag set: the side columns row by row, the rows column by column, the four
  corners), unsorted. The first of the tiles on the map whose object list (`+0x08`) is empty is
  the centre, else the first; a center with neither keeps (0, 0). `SetEnabled` works it out and
  throws it away. The library sort is MSVC 6's (`game::stl_sort`): sixteen or fewer by
  insertion, more partitioned around the median of three, so tied tiles end where its swaps
  put them.
- **Drop sites** **[sure]**. `TryAttachDropSite` takes a building of the center's player that is
  a drop-site class (`IsDropSiteClass` 00404aee) and not the Granary (0x34) into a center with
  none, when its position's squared distance to one of the sites' (`DistanceToUnit_00489d06`,
  the body's position or the tile) is below the drop-off distance squared. Every unit the
  computer player gains is offered to each center (`OnUnitGained` 004306ed, after the base
  player's), and so is each drop-site unit of `ReplaceUnitsInGroups`; a killed drop site is let
  go (`ForgetBuilding`, from `OnUnitKilled`). The pick offers the Capitol to the first center
  only; another building already standing at the pick is attached only when it is gained again.
- **The rebuild** **[sure, disassembled 0043fb96..0043fee0, 2026-12-14]**
  (`RebuildResourceCenters` 0043fb96): run by `RefreshResourceCenters` (0043d74b, slot 55, from
  `SetUpGame` and `RestartLoadedGame`) when the list is not empty, and by the think after a load
  (`+0xf04`, set by the post-load pass 0043d8ed, cleared after). With the base (the build
  manager's `+0x12c`) on the map, the sites are collected again (`CollectResourceCenterSites`
  004312e3). (1) A site some center lists (`Contains` 00487407) is erased. (2) Each other site,
  in order, joins the first center within the drop-off distance (00488949, against the owner's
  `+0xe10` as it is then) and is erased; the centre is worked out afresh for each test, so a
  site joined counts for the next. (3) While sites are left, the last is popped and founds a
  center (`EECPResourceCenter_0048737e`); each remaining site from the first joins it when
  within the distance of it, the test asked once for each center the list holds (0043fd8e: the
  same answer each time, so none when the list is empty); the center is disabled
  (`FUN_00488a50(0)`) and pushed at the back (`FUN_0043ffc9`). Only when a center was founded
  (0043fe09, `edi` is 0 there only when the loop never ran): the list is sorted nearest the base
  first as the pick sorts it (`StdSort_00440338`); every center before the first enabled one is
  enabled; then from the second to the one before the last, each disabled one whose neighbours
  are both enabled is enabled, front to back, so one enabled counts for the next. With a list of
  one (an empty list and one site) that last walk would run past the end; no caller reaches it
  with the port's picks. **The port**: `Computers::rebuild_centers`, at the first think after a
  load of its own save (`State::rebuild`, set by `game::save` for every computer player it
  brings back, never saved), and after a load of an original file, whose centers the load
  gives (`computer::loaded`), at its next think too; the set-up's and restart's calls (slot 55)
  are not made for them, the think's doing it once **[port]**.
- **Ported** in `game::computer::centers` (the lists, ids with the resource type in the top
  byte, the drop site, the flag; `centre`, `within`, `attach`, the world's gained and killed
  hooks) and `expansion::pick_centers`; the building searches (`computer::spots`, the build
  manager's centres), the targets and the mineral search read them. Bounds: 32 sites a center,
  255 centers (LAN game 491 reached 79; the user's saves hold 21 to 57, two sites a center at
  most but for one old save's four; sites and centers left out are counted), a square of half
  side 32 **[port]**.

### 4.2 Event hooks **[sure]**

- `EEComputerPlayer::virtual_33` (0043163c), **a unit hit**, not lost (corrected 2026-11-26):
  the damage path (006173xx) calls the owner's slot 33 with the attacker's player, the damage
  and the unit on every hit. The base (00557147) adds the damage to a per-attacker tally
  (`+0xa70`) and sets the war state 2 for an enemy attacker; the override stamps `+0xee0` with
  the time of the hit and sets `+0xef8` when the unit is a building and `+0xef7` when its unit
  class is 0x16 or 6 (citizens). So activity 6 and the war cool-down follow damage taken, not
  losses **[sure]**. The hook runs on the lethal hit too, before the hit points fall, and the
  base's war test is: attacking player not the world, not the owner, and the owner's stance
  toward it (`+0x9e4 + index × 4`) nonzero, at war **[sure]**. Ported: `World::harm` notes each
  hit in a per-player mailbox (`World::note_hit`), which the computer players empty at the top
  of their step each tick (`Computers::take_hits`), so a hit lands on the computer player in the
  same tick, a little later than the original's; the attacker's player is its unit's owner, or
  its id's first owner once dead **[likely]**. The base's damage tally `+0xa70` has no reader
  in the port and is not kept **[gap]**.

#### 4.2.1 The cost hook (`AdjustCost`, slot 27) **[sure for the settings; likely for the outcome]**

**Checked in real games (2026-11-27).** The user's 52 saved games from the original (base 1.13,
`notes/saved-games-format.md` 8) hold 102 computer players in 51 of them, 97 on hard and 5 on
medium. `EEComputerPlayer::Load` restores the fields the hook reads (read from the disassembly
of its 0.0xe5 branch, 0043b8ec: the 150-scalar tuning block starts with `+0xefa` and holds
`+0xbb4` at byte 1, `+0xefb` at 438, `+0xba4` at 446, `+0xd48` at 474 and `+0xd4c` at 478;
`scenario::players::Computer`). In every one of the 102 the Cheat toggle `+0xefb` is 1 and the
reductions are 1.0 (`+0xbb4`) and 1 and 1 (`+0xd48`, `+0xd4c`), so whichever the difficulty
the hook multiplies every price by 0.01: real games confirm that a computer player is set to pay
a hundredth of each price. Their stockpiles agree: the median total over the seven slots is
about 348,000 for a computer player against about 45,000 for the other players in the same
files, nearly eight times as much. What remains likely rather than sure is only the hook's
arithmetic, which the parity run (`notes/parity.md` 7) would show on the original's own counts.

The code reading below is checked step by step (the flag set to 1 by the constructor at
part-006 3566, copied per player from a setup panel by `PlayerPanelReadIntoPlayer` 0056ab3f and
by `TriggerEffectSetAIToggle` 005b16ef; the loader copying records byte for byte; attribute 67's
third default the float 1.0 and attribute 96's defaults the integers 1 and 1). But its outcome,
computer players paying a hundredth of every price in a random-map game, is large and not how the
game is remembered to play, so it waits on the live parity run (`notes/parity.md` 7) or the
original's own resource counts before it is called sure.

Corroboration (2026-11-26): the user remembers the original's computer players cheating heavily
and seeming to have no build timers, which fits this reading. The instant-build flag `+0xb41`
is written only by the player constructor (`EEPlayer::InitializeState` 00557182, to 0) and by a
typed cheat code (`CheatToggleInstantBuild` 00520f75), so computer players do not get it.

**Times** (read 2026-11-26). Every timer was read for a computer player's hand:
- **Epochs: half the time [sure].** `EETechTreeEpoch::GetBuildTime` (005bd685, disassembled)
  asks the tree's player slot 29 (`+0x74`, `IsHuman`) and halves the record's time (`cdq; sub;
  sar`) unless it answers 1. Slot 29 is 004b129c (returns 1) only in `EEHumanPlayer`'s vtable
  (00827b44); `EEComputerPlayer`'s (008264c0) and `EEPlayer`'s (0082d13c) hold 004b129f
  (returns 0), all read from the binary. It is not tied to the Cheat toggle or the difficulty.
  Ported in `World::produce` (`epoch_milliseconds`, `World::is_human`: no computer
  plays it, the world's own player among them); the timer is the building's saved and checksummed `production_milliseconds`.
- **Units and techs: the same as a human's [sure].** `StartNextProduction` (005ef9ff) sets the
  timer to `round(node time × stats+0x94)` (1 under `+0xb41`); the node's time (slot 4) is
  overridden only by the epoch node, and `stats+0x94` is written by tech effects, not by any
  computer code. It calls player slots 21 and 17 only, neither a time.
- **Construction: the same [sure].** `ComputeBuildProgress` (0060bf56) uses the building's node
  time, `stats+0x94`, the builder's work period `stats+0x134` and `+0xb41`; no player slot.
  No computer code writes `stats+0x94` or `stats+0x134`.
- **Upgrades: the same [sure].** `EEPlayer::StartNextUpgrade` (0055a5cc, slot 54, not
  overridden) times from `player+0x878` and the upgrade's record; the countdown in
  `UpdateProduction` (00624df8) takes the tick's milliseconds alike for everyone.
- No read of `+0xefb` or of a difficulty attribute lies in any of these paths.

So the impression of no build timers comes from the price, with the epoch halving on top
**[likely]**: paying a hundredth (`AdjustCost` above), a computer player is almost never stopped
by its stockpile, so every building it owns trains and researches back to back, and its
citizens start every foundation it plans at once (each paid at a hundredth by `PayCost`
0055be2c at placement), where a human waits on resources between items. Its epochs then come in
half the time, so it reaches later, stronger units well ahead of a human on the same schedule.

`EEPlayer` slot 27 is the identity, but `EEComputerPlayer`'s (00430fbd; the vtable at 008264c0
holds it at `+0x6c`, read from the binary) scales every amount it is given when the Cheat toggle
`+0xefb` is on, which the constructor sets and only the editor or a trigger clears: the unit
cost reduction (`GetUnitCostReduction` 0043106b: attribute 96's first on easy, second on hard,
attribute 67's third on medium, each `fmul` 0.01f) `fimul` the amount, `fstps`, `fistp`; the
result, Cheat or not, is held at 0. With the shipped tables (1, 1, 1.0) the reduction is a
hundredth, so a computer player pays a hundredth of each price, rounded ties to even through
the float store (50 costs 0, 150 and 250 cost 2). Every price passes it: `PayCost` (0055be2c),
`CanAfford` (00556faa, the amount then times the count), the pay test `FUN_00556ed1`,
`RefundCost` (005546f5), `RefundUpgrade` (0055473f), the upgrade payment, the resource manager's
demand (`AddDemand` 0048b9e9, `RemoveDemand` 0048d050) and the research manager's tests
(004858d9, `FUN_00485c8f`). The computer's `PayUpgrade` (0043f565) also adds the adjusted amounts
to the resource manager's demand (`AddGroupTally`, `+0x134`) before the base payment.

Ported in `World::adjust_cost` and `World::adjusted`, applied in `World::pay`, the queue and
upgrade refunds, and the computer player's demand, training, research and wall tests. The
reduction is lent to the world by `Computers::step` each tick (`lend_cost_reduction`), so a
player no computer plays is never touched. `PayUpgrade`'s extra demand is kept since
2026-12-03 (`World::upgrade_demand`, 3.2.3).
- `EEComputerPlayer::virtual_49` (0043f736), a unit attacked: civ hook (`FUN_0046e246`),
  combat hook `FUN_00471f8e` (attack pressure, §5.3), exploration hook `FUN_0047b2f9`, and
  for buildings the resource centers (`FUN_00488a74`).
  With slot 33 now read as the hit, this slot is more likely the loss: its civilization hook
  starts by re-requesting the dead unit (`RequeueDeadUnit` 00490866) **[likely]**.
  `EEPlayer::OnUnitKilled` (0055c397) runs before them all (0043f745), so a building has left
  its towns (`RemoveBuildingFromTowns_00559eca`) when the units it was making are asked for
  again: their town (`FindUnitTown` 005ecb95) is the nearest one left, not the one its loss
  emptied **[sure]**. In seed 20011 a Dock on another shore was its town's only building. The
  two ships it was making were asked for at the main town, where each of the three Docks
  could make them; at the lost town, an id no Dock has, only those of one water area were
  looked at, and the second ship came out of another Dock.
- `EEComputerPlayer::virtual_50` (0043f7cd), **a unit going idle** (4.2.2): resource manager
  (`FUN_0048ce8f`), rally (`FUN_0043db7d`), personnel (`FUN_00471f29`), gatherer lists
  (`FUN_0048b344`). A unit made is slot 48 (0043f702), which asks the Active toggle first.
- `EEComputerPlayer::ReplaceUnitsInGroups` (0043d7cc, slot 39), the tick's unit swaps **[sure]**:
  personnel (`FUN_004716d1`); the civilization manager's slot 1 (0046d6ad, missing from the
  export: the first pair naming the held Settlement or Town Center ends that hold, and on an
  island map the Settlement's end asks for `class+0x550` Citizens in its area; then
  `ReplaceGatherers_0048c760` and the wall manager's line pieces, `FUN_004997ee`); each new
  drop site offered to every resource center, since the one it replaced left them as it died;
  the explorers (`FUN_0047b072`); then the base player's. Ported in `World::apply_unit_swaps`,
  the island map's Citizens through the kit the computer players lend the world
  (`World::ask_for_islanders`).
- `EEComputerPlayer::SetActive` (0043f3e7) **[sure]**: switched off, the unit manager's records
  are emptied (`FUN_0048ee0d`); on again, `RegisterAllPlayerUnits` (0048fab5). Ported
  (`World::set_computer_active`).
- `EEComputerPlayer::GetLimitedUnitCount` (0043074c, slot 20) **[sure]**: over the unit
  manager's `GatherUnits` (0048f18f) with the screen 008265a4 (slots 1 to 3 at 0042dfcd,
  0042dff2 and 0042e013, disassembled): the registered units of kind 0x1b, and the counts of
  every request in the epoch lists and of every item in production. `StartTrainingOrResearch`
  (005e8908) asks it with both flags while the request it serves is still in its list with a
  count of one at least, so a computer player's hero is always refused, though `TrainRequest`
  (0049014f) counts it trained. Ported in `computer::training`.
- `EEComputerPlayer::virtual_41` (0043dcbf), a tech researched: research manager, and for
  epochs 0..13 `FUN_0043d330` (re-pick favorite units with random draws in `FUN_00430367`,
  `FUN_00430492`, `FUN_004305bd`; personnel and civ refresh). Before the re-picks, `RefreshForNewEpoch`
  (0043d330) runs `ResearchTechsOfKind(7)` (005bddbd) on the new epoch's node: every kind-7
  tech of that epoch (the upgrade lines) is marked researched for nothing, as the starting
  epochs are for every player **[sure]**. The research manager's hook (`FUN_00486977`) ends the
  advance (`+0x78`), asks for the next to be timed (`+0x79`) and clears the epoch queue's
  waiting word. Ported inside the research (`computer::new_epoch`).
- `EEComputerPlayer::CanBuildTech` (004302e9, slot 21): an epoch id 0..13 passes outright;
  any other tech must pass `EEPlayer::CanBuildTech` and must not be of kind 5 (node `+8`,
  record `+0x48`: a power), so a computer player never researches a power itself **[sure]**.
  Ported as `computer::research::can_build_tech`, the research manager's test.

#### 4.2.2 A unit going idle (slot 50), read in the disassembly (2026-12-12)

Idle's entry (0061ad41) calls the owner's slot 50 at 0061b14f, after `StopMoving` and before it
advances goal queue 0, so the goal that just ended still heads the queue. The base
(0055c567) clears `u+0x341` and lets a unit with at most one goal and no build queue leave its
group. `EEComputerPlayer`'s (0043f7cd..0043f8e4) **[sure]**:

1. For a transport kind (`FUN_00404b37`: unit classes 16 to 18 and 29), with `n` goals queued:
   the resource manager's hook (below); then, if `n` was 1 and the transport is hurt
   (`IsHurt_005edc82`) and empty, `RallyNewUnit_0043db7d`; then, if the head goal (`+0x1f0`) is
   a load (type 7) and it is empty, its goals are cleared.
2. With at most one goal now, a held unit (`+0x341`) is let go and handed to `FUN_00471f29`.
3. A citizen or a fishing boat joins gatherer list 0 alone (`OnUnitCreated_0048b344`). So
   it is listed in the tick it is made, in making order and before the tick's end adds it to the
   player: `InitializeUnit` (0062113b) sets Idle, whose entry (0061ad41) calls slot 50. A unit
   made anew for a new owner (0062f2e5) goes the same way. The port listed one made in a tick
   only at a later idle until 2026-12-21 (`lan14`, `notes/private/playtest.md` item 7).
4. With at most one goal, it leaves its group (slot 10 of `+0x1c8`).

**The resource manager's hook** (`OnUnitCreated_0048ce8f`; it is `+0x38` of the civilization
manager, not the unit manager as an earlier pass had it) **[sure]** casts the order (`+0x1ec`).
A load goal with its set not empty: every Female Citizen, then Citizen, of the unit manager's
records (`CollectCitizens` 0048f725) found in the set drops its goals and goes idle (5000, entered at once); if any did, a
transport with somebody aboard at its rendezvous (12011) unloads at the goal's point, and its
goals are cleared. Neither the records nor the set are asked for life: a body that a load put back
in both counts as one found, and as `SetAction` (005efcf0) keeps it in its death action, only that
action's entry runs again (the rot timer starts anew) **[sure as read; not seen in a game]**.
An unload goal, the transport held and somebody aboard: a new unload goal for
the same point goes last in the queue when `CanUnloadAtPoint` holds.

**The way home** (`RallyNewUnit_0043db7d`) **[sure]**: the player's Docks (object 0x24) for a
ship, or Airports (0x42) for a helicopter (0x11), in the unit list's order, sorted by the squared
distance of their tiles (the library sort); for the nearest, `FindExitPointAroundFootprint`
(0062d91e) with no rally, from the building's kept angle `+0x224`; a point found becomes a
location goal (not the player's, no engaging, no facing) last in the queue, and slot 19 holds the
transport. The exit search refuses a building in no water body (`(short)body != 0`), so an
Airport never sends its helicopter anywhere; only its kept angle moves, which nothing else reads.

**What the hold does** (`EEComputerPlayer`'s slot 19 is its own function, 004301cd, vtable
0x8264c0) **[sure, disassembled 2026-12-22 and seen in the emulator]**: it sets `u+0x341`, runs the
combat hook of a loss on the unit (`CombatHookOnUnitAttacked_00471f8e`) and tags it 0x46cd8
(`u+0x324`). A citizen or a fishing boat (`u+0x347`), which the triggers' orders of an object hold
(005b3580, 005b1f5b), is no fighter, so the hook counts one more hit at its nine-tile cell
(00471ffa..0047202c → 0046fd28 with 0), as if it had died, and past 20 answers at once (5.3.1)
**[sure: the disassembly, 2026-12-25]**. A ship or helicopter transport is a fighting class to `IsCombatUnitClass_00470823`, so
it leaves the pool or the request that has it (`RemoveUnit_00483ccb`) and the attack commander's
sub-groups (`RemoveUnit` 00451684) at once. So a hurt ship that has just landed its passengers
leaves the landing as it turns for the Dock, and its emptied transport sub-group (8003 or 8001 →
8002) draws no station and orders nobody. The port only set the flag, and a ship kept its place in
the sub-group, which sent it elsewhere (game 50003, tick 8,021). The hurt transport that this note
and `notes/original_bugs.md` 39 once had pooled twice is not: it left the pool as it was held.

Ported in `computer::idle_hook`, with the hold a flag of the unit (`Unit::computer_hold`, save
version 223). Before, a transport taken for an island stayed held until it died, so each
expansion needed a new one, and a citizen gone idle waited for the 15 s idle return.

### 4.3 War state `player + 0xa28` **[sure]**

An `EEPlayer` field shared with humans: 0 = no contact; 1 = contact (`FUN_0055609b`, when a
unit of another player is first met); 2 = war: set when the player takes damage from an
enemy (`EEPlayer::virtual_33` 00557147) or when its own first `EEUGAttackUnit` against a
non-wall target is created; `+0xab4` counts those goals and dropping to 0 sets it back to 1.
The AI reads it for the activity order (§1.5) and cools down from 2 after 60 s quiet.

A projectile's goals count too (2026-12-03, `game::war`, `game::shots`): its launch at a unit
makes an `EEUGAttackUnit` with the projectile as attacker (`LaunchProjectile_0062028b`), and a
unit it crosses gets another (14000, 00607f80 and 0060619b). Every push on a projectile replaces the goal
it has (`PushUnitGoal_005f05bd` with `keep` 0, 2026-12-22), so the launch's goal ends, and the
count falls, as the crossing's is made or as a ground goal is (00607b11 for a target that died
in flight; 006078f9, 00607a5c, 00605e0c, 00608c1a for the ground or the water met), not when the
remains rot away; the last ends as the projectile is deleted, at the end of the tick it strikes in (`EEPlayer::DeleteQueuedUnits` 0055f947), so a plan made in that tick still counts it **[sure: NeoEE, LAN game 422, tick 40,608]**. A game loaded from the original's file starts every count
at 0 (it is not saved), keeps the file's `+0xa28`, and raises the count for each attack goal
whose target and attacker are found (`EEUGAttackUnit::RepairPointers` 0060b3ee, a herd animal's
target too), lowering it again for those of a queue that failed and is cleared
(`EEComplexUnit::ResolveReferences` 005e6024).

Contact is set only by `EEPlayer::MarkContact` (0055609b), which a unit's own target scan
(`ScanForEnemy_0061ac11`, the owner's player in ECX) and the explorer's pick (0060eda9) call
after finding a target: from 0 to 1 when the target is not the world's. The constructor's raise
and the destructor's lowering skip targets of family 0x11 (`class+0x4c4`, the herd animals), and
count every player's goals, a human's too; the count is not held at 0 (0060ad45, 0060ae77).
A goal holds its target by reference, so one whose target was replaced meanwhile (an upgrade, a
new owner: the old unit is killed and a new one made with a new id) is still taken off the count
when it ends (`World::war_goal_on_replaced`; sea game 831, tick 27,203).

The port keeps it for every player as the original does (`game::war`): raised and lowered with
the attack goals' lives (`game::crowding` hooks), contact from the target scan, war at once on an
enemy's hit (`World::note_hit`), and the think's cool-down (1.4, step 3). The explorer does not
search for targets in the port, so it marks no contact **[gap]**.

### 4.4 Unit type selection (`EECPUnitSelector`) **[sure for flow and draws unless tagged]**

Read from the decompilation and, for the float constants and the order of calls, from the
disassembly of the user's `Empire Earth.exe`. Every draw below is on the synchronized
`URandom` (`DAT_00919774`). The selector (`+0x40` of the computer player, `+4` = the player)
fills an `EECPUnitSelectionGroup` (0xb0 bytes, built on the stack by `FUN_00456077`):
`+0x04` vector of **class ids to obtain** (the output), `+0x14` vector of existing units taken,
`+0x24` map unit kind → buildable classes, `+0x64` pool class → count of units already at hand,
`+0x74` existing candidate units, `+0x88` place, `+0x9c` our player, `+0xa0` the target player,
`+0xa4`/`+0xa8` the target's and our intelligence files (§5.4.1), `+0xac` a copy of the
`EECPCombatStrategy` (0x44 bytes: `+0x08` criteria of 0x28 bytes with the kind at `+0x24`,
`+0x14/+0x18/+0x1c` air/sea/land shares, `+0x28` group size, `+0x30/+0x34/+0x38` air/sea/land
counts still to fill, `+0x3c` mission kind, `+0x40` fill from favorites, default 1).

**Movement type** of a class: flags `class+0x5d4` bit 0 = air, bit 2 = sea, bit 1 = land; an
air class whose class slot 23 (`+0x5c`, a helicopter) answers true counts as land (5.2.25).
Unit kind is `class+0x4cc` (dbobjects `unit_kind`, 0x224); its next three words
(`class+0x4d0/+0x4d4/+0x4d8`, dbobjects 0x228/0x22c/0x230, so far undescribed in the schema) are
the unit kinds that **counter** this one, best first **[likely from data: archers list the
swordsman kind, fighters list fighters and anti-air]**.

**Pipeline** (`FUN_00494f0d`, in call order):
1. `FUN_00495adb`: the buildable map `+0x24` (`FUN_00430205` with
   `EEAIFOCurrentlyBuildableUnitScreener::IsAcceptable` 0042d99d over the 768 class slots with
   `+0x5f9` set, grouped by unit kind, kind 0 dropped); for mission kinds 0 and 4, existing units
   of defending groups (`EECPUSGatherUnitsFromDefendingGroups`, `FUN_00495935`) into `+0x74`;
   then `FUN_00495dbc` keeps, per kind, only the classes of the newest epoch (`+0x508`), except
   priest/prophet/hero kinds (`+0x4b4` 0x10..0x12, 0x1d) and members of unit set 128 (the
   good-counter set). Citizens and other excluded classes are dropped later (step 6).
2. `FUN_00495c89`: refresh the two intelligence files. 3. `FUN_00495569`: size `+0x28` (§5.2).
4. `FUN_00495033`, **shares** (skipped when the preset shares sum to 100; the split runs anyway):
   - Air, only from epoch 9 (`epoch >= 9`): `a = 0`; if the target's last town (`player+0x7cc`)
     is on another continent (`+0x70`) than ours, `a = U(0.1, 0.3)`; if the target has no more
     towns than we do and its last town's `+0x78` exceeds 1.5 × ours, `a += U(0.2, 0.4)`; if the
     target's intelligence count 13 (`FUN_0047d0e6(13)`) exceeds ours, `a += U(0.15, 0.2)`
     **[guess for what these measure]**; if `a <= 0`, `a = U(0.2, 0.35)`; then `a ×= U(0.9,
     1.35)`, above 1 becomes 0.95, below 0.001 becomes 0. With `f` the target's air fraction
     (intel `+0x58 / (+0x50 + +0x54 + +0x58)`), if `f > 0` and `a > 0`: `a += (f - a) ×
     attr111` (`+0xc68`), clamped to [0, 1]. `rest = 1 - a`.
   - Sea, when `FUN_0042c48a(FUN_00425db0(2))` and the tile counts `DAT_00917ce4` (water
     **[likely]**) + `DAT_00917ce8` are positive: `w` = water fraction; `c` = the target's sea
     fraction (`+0x50`); `r` = 2 + our intel `+0x74` if the target has no ships, else 1 - `c` if
     we have none, else ours / theirs. If `w > 0.01`: `s = U(0.85, 1.15) × w` (above 1: `w`);
     then if `s > 0.01`: `s /= r` when `r > 1`, `s ×= 1 - r` when `r > 0.01`, else `s ×= URandom`.
     If `c > 0` and `s > 0`: `s += (c - s) × attr112` (`+0xc6c`), clamped. Sea = `min(s, rest)`,
     land = the rest (below 0.0001: 0). So attr 111 (named naval) weights air and attr 112
     (named air) weights sea, as read **[sure as read]**.
   - Split (`FUN_00473ce2`): a type counts when its share is positive and `trunc(P × share) >= 1`
     (`P` = our intel's slot 31 count **[likely: army size]**); counts = `trunc(size × share /
     sum of counted shares)`; the remainder goes to land. No draws.
5. `FUN_00494b46`: a positive count whose candidate list (step 6) is empty moves to one other
   type: eligible are air (list non-empty, share > 0), sea (list, share, water tiles > 100), land
   (list, share); the eligible list (in that order) is **shuffled** (`FUN_00486c58`, a
   `random_shuffle`: for `i = 1..n-1`, swap `i` with `U(0, i)`) and the first gets it; none:
   land.
6. `FUN_00493494`: each criterion in order, then favorites when `+0x40` (below). Candidate
   lists (`FUN_00494d39`): buildable classes split by movement type, excluding class 1 and 216
   (priest, prophet), limited units (kind 27), class slot 21 true, and priest/prophet/hero kinds.

**Kind 0, counter picks** (`FUN_0049352a`). Scores: for each class in the target's intelligence
list (intel `+0x18`, records of 12 bytes, class at `+4`; once per class, not per unit), add 3, 2
and 1 to its three counter kinds when that kind is buildable (`FUN_00495b40`). No scores: the
criterion does nothing. Then, for air (if `+0x30 > 0`), sea (`+0x34`), land (`+0x38`) in turn:
`n = U(3, 5)` (land: first `cap = ceil(+0x38 × attr119)`, then `n = U(2, 6)`); shuffle that
type's candidates; walk them from the back: kind 3 classes (submarines, flame throwers and the
like) go to a **specialized** list; others, while fewer than `n` were taken and their kind has a
score, are inserted `score` times at the end of a **general** list (`FUN_0041e290` gives the
vector's end, its `+8`), so the first class met stands first **[sure: the emulated NeoEE's vector
in the live game 921, tick 449; the port put them at the front until 2026-12-22]**. Land exceptions: a class
with `+0x624` (unit set 129, the medics) set and `+0x622` (set 56, the cybers) and `+0x60f`
(`dbobjects` 0x37e, 125 objects of the editor's, none of them a medic) clear is appended once
and not counted against `n`; each siege or artillery class (kinds 20, 16) counts toward `cap`, and at
`cap` that kind's score is erased. Then, if the general list is not empty, make
`k = ceil(count × attr53)` (0.8; attr 110, 0.4, when the map's island flag `DAT_009183bc +
0x181730` bit 0 is set) picks: if the specialized list is not empty, draw `URandom`; at most
attr 54 (0.15) take `specialized[U(0, len - 1)]`; otherwise take the general list's first class
from the at-hand pool `+0x64` if present, else `general[U(0, len - 1)]`. Each pick appends to
the output and lowers the count; `count - k` is left for the favorites.

**Kind 1** (`FUN_00492bae`): the reuse of existing units, 4.4.2. No draws. **Kind 2**
(`FUN_0049400d`): priests, prophets, heroes (§5.6) and carriers (attr 52, kind 15, sea count).
**Kind 3** (`FUN_004929ab`, `AllocateAlreadyDefinedUnits`): a named class, unit kind or `+0x4b4`
kind, size times, from the pool or the buildable map; classes that do not fight are sent to the
civilization manager as buildings (`FUN_0046802d`/`FUN_00468189`) or dropped. No draws.

**Favorites** (`FUN_00492faa`): per type with a count left, the player's favorite (air `+0xbb0`,
sea `+0xbac`, land `+0xba8`) if it exists, has that movement flag and its tech is available;
otherwise `U(0, len - 1)` over the candidates that pass the type screen below (no draw when none
pass). That class is appended `count` times. Air, then sea, then land: an air or sea count
moves to land afterwards, zeroed first only on the random path, so a usable air or sea
favorite also adds its count to land (disassembly 0049317b) **[sure as read; looks like an
original bug]**; with nothing to pick, the count moves to land.
Favorites are drawn by `FUN_00430367` (air), `FUN_004305bd` (sea), `FUN_00430492` (land), at
start (`FUN_0043d8ed`, only when missing; fallbacks 72, 242, 20) and on each research of epochs
0..13 (`FUN_0043d330`, land, sea, air): classes of exactly the current epoch accepted by
`EEAIFOFavoriteUnitScreener::IsAcceptable` (0042d4a1: positive cost and hit points, not kinds
6 or 22 by `+0x4b4`, tech not obsolete nor disabled (corrected in 3.3.8: not availability),
then the type screens `FUN_0042d629` air, `FUN_0042d732`
sea, `FUN_0042d833` land, which drop limited, transport, priest-like and other special kinds and
the AI-undesirable unit sets 117, 116, 115), grouped by unit kind; `U(0, kinds - 1)` picks a
kind in ascending order, `U(0, len - 1)` a class in it.

#### 4.4.1 Shares, split and moves, read again in the decompilation and disassembly

Read at 00495033, 00473ce2 (disassembled: Ghidra lost its float operands), 00494b46,
0049352a and the AI map's area pass (`part-005.c` near the `+0x11c` sums).
Corrections and additions to the pipeline above **[sure unless tagged]**:

- **Whose file.** `+0xa4` is the target's file and `+0xa8` ours (`FUN_00495c89` fills them
  from `+0xa0` and `+0x9c`). Both refreshes are unforced and do not cluster.
- **Count 13.** `FUN_0047d0e6(13)` reads the file's per-unit-kind counts (`+0x28`, pairs of
  count and kind, filled by `FUN_0047d675` for every scanned unit). Unit kind 13 is the
  anti-aircraft kind (`dbobjects`: Stinger Soldier, 88mm gun, AA tank, AA missile tower). The
  disassembly at 0049521a calls it on `+0xa4` first and `+0xa8` second and adds
  `U(0.15, 0.2)` when the first is larger. So the air share grows when **the target** fields
  more anti-aircraft units than we do. That reads oddly, but it is what the code does.
- **The town terms.** `FUN_0040dcce` is a player's town count. The continent term needs the
  target to have a town. The size term needs our town count at least the target's, and the
  target's last town `+0x78` above 1.5 × our last town's (00495197..004951b6, `jae` skips when
  ours × 1.5 is at least theirs).
- **The sea ratio.** `r` is `our +0x74 + 2.0` when the target's sea threat `+0x50` is 0;
  `+0x74` is our **sea unit count**. Otherwise it is `1 − c` when our sea threat is 0, else
  ours over theirs (threat sums). The water fraction is `1 − ce8 / (ce4 + ce8)`. The AI map
  sums the sizes of its kind-2 areas into `+0x11c` (`DAT_00917ce4`) and the others into
  `+0x120` (`DAT_00917ce8`), so `ce4` is water. `FUN_00425db0(2)` returns the largest kind-2
  area's id, so the sea share also needs one water area to exist.
- **The split** (`FUN_00473ce2`). `P` is the observed player's vtable slot 31 on our file's
  player (`file+0x44`), the population cap, which for a computer player is its population
  target (3.1.1). It is not an army size. For each of air (`+0x14`), sea (`+0x18`) and land
  (`+0x1c`) with a positive share, `n = trunc(P × share)`. When `n ≥ 1`, the code computes
  `m = n − ours` (our count of that type: `+0x78` air, `+0x74` sea, `+0x7c` land) when ours is
  below `n`, else `m = n`. The factor is then 1 when `m == n`, else `1 − m / n` as an
  **integer** division, which is 0, so the factor is 1 either way. The type's weight is
  `factor × share`, so units already at hand never change the split, apparently an original
  slip. The counts are `trunc(weight / Σ weights × size)` for air, sea and land. Land takes
  the remainder `size − Σ`, or the whole size when no weight is positive.
- **The moves** (`FUN_00494b46`). Land, then sea, then air: a positive count with an empty
  candidate list is added to `moved` and zeroed. When `moved > 0`, the eligible list holds air
  (when `FUN_004a670a` holds and the air share is positive; that function is **[gap]**, read
  here as "air has candidates"), sea (candidates, share, `ce4 > 100`) and land (candidates,
  share), in that order. It is shuffled, and the first, if air or sea, gets
  `moved + its original count`. Otherwise land gets `moved + land's original count`. So a
  land count with no land class and no other eligible type comes back doubled.
- **Counter picks per type** (`FUN_0049352a`). The scores are made once, from the target's
  classes against the whole buildable map. Then air and sea each run their own block
  (`n = U(3, 5)`, `random_shuffle` of that type's candidates, the walk, then
  `ceil(count × attr53 or attr110)` picks) with their own general and specialized lists,
  cleared after each type. Land follows. Each pick lowers that type's count.

The port (`game::computer::selector`) does all of this for the groups' requests. Until
2026-12-12 the port's personnel also asked for a batch of five soldiers through it at each 30 s
update with none on order, a stand-in from before the groups asked for their own; the original's
personnel (0048294d, called by the combat manager 004720d8) asks for nobody **[sure]**, and the
batches filled the cap with soldiers until some players had no citizen left. Its
stand-in: until 2026-12-21 the at-hand pool `+0x64` was left out as empty. It is not: 00495adb
opens every selection by counting the personnel's pool into it by class (00496748), so a pick
takes the general list's first class with no draw while a pooled unit of it is left (0049392e,
00493bf8, 00493f61; `computer::at_hand`). The
continent term compares the last towns' areas, the water fraction is the sum of the AI map's
areas, an island map picks by attribute 110, and the casters and carriers are asked for through
the same buildable map (2026-12-12). The scores are taken once for each class the target's living
units are of, which is what its intelligence list holds after the refresh that opens the
pipeline. The air and sea favorites are drawn with the land one on a new epoch, land then sea then
air.

#### 4.4.2 The units at hand and the room, read in the decompilation and the disassembly (2026-12-12)

Read at 00495569, 00495826..00495915, 00495935 (its screen 00495a59), 00492bae, 0042cf33 and
00494f0d; ported in `game::computer::reuse` **[sure]**.

- **The units at hand** (`+0x74`, `FUN_00495935`), only for mission kinds 0 and 4. The player's
  groups are walked in order, and those that defend an area rather than go at a region give
  their available members of a class with `ai_attack_use`, unless the sub-group is in state 2006
  (meeting a march) or 8001 (crossing). Available (004447a1) means that the member does not
  stand by and has hit points: one riding a transport counts (computer game 40006, tick 7,831).
  The screen does not look at the sub-group the walk came from but finds the unit's own
  (`FUN_0045125d`: the last group first, and in it `FUN_00455834` the last sub-group first) and
  asks that one's state, post and group, whose area must be none (00495ac9): a unit that an
  area's group behind has taken in too is not at hand.
- **The size** (`FUN_00495569`). After the strength draw and attribute 11 (5.2), an attack in a
  deathmatch is held, until attribute 105's second value in minutes has passed, to its first
  value in hundredths, rounded up.
- **The room.** First the citizens over their share are let go (`FUN_0042cf33`), or all but five
  when the target is a wonder of a team that holds the wonders to win, and each adds one to the
  military room (`FUN_0047049e`). A preset size of mission kinds 4 and 5, or under a criterion of
  kind 3, then stands. Any other is held to the room with `n` units at hand: a size that fits
  stands; one over the room takes what is missing from the units at hand, and is cut by what they
  lack; with no room, only the units at hand go, as many as asked.
- **The personnel's own clearance** (`FUN_00482e8a`, first in its 30 s update 0048294d). The same
  screen (008263ac) lets the citizens over their share go. When the population is at its cap, at
  most five transports are held and more are to come than citizens are over, five more citizens
  go if the citizens' part of the cap is above six; else other units go, `population + 5 − cap`
  of population, in the order of 0042cd06's score (`computer::defense` `let_units_go`). As
  everywhere, `FUN_00430d40` lists the units and the think's end kills them; the port deletes them
  at once, which a later look in the same think cannot tell apart, since a listed unit is passed
  over.
- **The request takes them** (`CreateRequest` 00482f68, its fill `FUN_0048260c`, read again
  2026-12-14) **[sure]**. Each unit at hand first leaves the group that held it
  (`FUN_00472037(unit, 0)`, not given back), the selection's first before its last; the fill then
  walks the slots, which stand in the selection's order, from the back, so it comes to the last
  first (NeoEE, computer game 20005, tick 3221: which of two ships of equal range and hit points
  the area group's circle places first follows from it). A unit
  the personnel's pool holds has its entry erased and nothing more (`FUN_00441869`: it is not
  `RemoveUnit` 00483ccb, so an area group that still lists it keeps it until the rally at 1001
  takes it in). One not in the pool is released from the other requests (`FUN_0048375a`), taken
  into its slot (`FUN_0048166a`) and then offered to the area groups (`FUN_00482425`), so a
  defender that left its own group is guarding its area again until the rally, with the draws of
  a new area sub-group when it founds one. A slot whose unit no longer exists is erased
  (`FUN_00484195`). Ported in `computer::attack_group` `take_at_hand`; the request's group slot
  is held while the units are taken, so an area group made then takes another **[port]**.
- **The reuse** (`FUN_00492bae`). The units at hand are counted by class. Up to nine times the
  class with the most left (the lower id on a tie) is named for what its movement type still has
  room for, until the number wanted is named. Then the units are walked from the last, each
  taken while its class has a place; it leaves the list and its group
  (`groups::drop_member`) and takes the place its movement type counted. What could not be named
  is taken off the strategy's count left.
- **The casters** (5.6.0) take their units at hand from the same list, after the reuse.

**Callers**: attack groups (`FUN_00450f36`: criteria kind 2 then kind 0, favorites on),
defense, town and aid groups (`FUN_0045106c` with their own criteria), and `FUN_0045656e`
(one kind 3 criterion sized by a class's `+0x54c` capacity **[guess: transports]**), which
calls `FUN_00494f0d` directly. The output class list goes to the attack group
(`FUN_00455251` → `FUN_00454c70`), whose open slots become `EECPPersonnelRequest`s that
`FUN_0048260c` turns into `FUN_0048fb70(class, 1, ...)` one unit at a time **[likely]**.

---

## 5. Military

### 5.0 Combat manager loop **[sure]**

`FUN_004720d8(now)`, every think:

1. `FUN_004516c6`: attack commander, updating each `EECPAttackGroup` (`FUN_0045717d`), a few
   per think; finished groups are deleted every 45 s (`FUN_0045113f`).
2. When due: defense commander `FUN_00476428` (§5.4).
3. When due (30 s): personnel `FUN_0048294d`.
4. `FUN_0046f4ff`: attack launcher (§5.1).
5. If `+0x61`: `FUN_00472120`, re-check enemy wonders every 150 s.

### 5.1 When and whom to attack

**Attack timer** (`FUN_0043dd2f`) **[sure]**: let `S = DAT_009187f4 - DAT_009187f0 + 1`
(the span of epochs in the game **[sure]**: `DAT_009187f0` and `DAT_009187f4` are the world's copy
of the game options at `0x918410`, its `+0x3e0` starting and `+0x3e4` ending epoch, the lobby's
for a generated game and the file header's option words 4 and 5 for a scenario or saved game).
The port keeps them in the world (`World::set_game_epochs`, saved since version 250; the app
sets them from the lobby or the header) and spans the player's tree only for a world given
none, as the parity harness's and `cargo lan`'s still are **[port]**.

- First attack: `m = U(attr1 lo, hi) + attr18 × S`; × attr 2 modifier (deathmatch: attr 123);
  rounded, clamped to attr 19 `[min, max]`; `+0xed8 = now + m × 60000`. Defaults: easy
  58..116 min, medium 20..40, hard 6..12.
- Later attacks: `m = U(attr6 lo, hi) + round(attr22 × S)`; × attr 7 modifier (deathmatch:
  attr 122); same clamp; sets `+0xf05` (first attack done). Medium: 14..17 min.

**Launch** (`FUN_0046f4ff`) **[sure for structure, likely for meanings]**: when the Attack
toggle `+0xef4` is set and `now >= +0xed8` (`FUN_0043121e`; or a wonder target is pending),
whatever the plan: activity 8 is not read here (corrected 2026-11-27, 3.3.3), and the attack
is re-timed afterwards whether or not a group was made:

1. Enemies: live players we are hostile to. With both human and computer enemies, one
   `URandom` draw against attr 91 × 0.01 (0.1) decides whether computer enemies count.
2. Candidates: **enemy** (the region where both sides are present, largest; else the nearest
   enemy presence), **claim resource** (for resources we need and lack, the enemy region with
   the smallest positive supply), **revenge** (the enemy with the largest damage dealt to us,
   `player + 0xa70[slot]`).
3. One `URandom` draw `u` picks among them by comparing with attr 25 and attr 25 + attr 26.
   These are the raw integers (71, 91), and `u` is in [0, 1), so as read, "enemy" always wins
   when it exists and revenge only happens when it is the only candidate. The disassembly
   (0046fbf7) confirms no scaling; this looks like an original bug **[sure as read]**.
4. The result becomes an `EECPAGTask`, a group is made by `FUN_00450f36(task, 0)`, and the
   timer is re-armed.

**The candidates, read in the disassembly 2026-12-02** (0046f94f..0046fc96) **[sure]**. The
chosen enemies' files are refreshed (forced, no clustering) and pushed in slot order, then our
own file is refreshed. A file's box (`+0x34` top, `+0x38` left, `+0x3c` right, `+0x40` bottom)
is set by every refresh (`FUN_0047cbcc`): the list head's tile, widened (`FUN_004164ef`) by each
unit of the list with hit points (`+0x3c`) and a complex part (`+0x30`), at its holder's tile
(`+0x1d8`) when held, the floored float position when the tile is -10000. Path points (object
223, one hit point) and projectiles are such units: a patrol point past the last building makes
its owner's box reach it, which can make two boxes meet. The head's own tile is
taken raw, so with the head aboard a transport the box reaches from (-10000, -10000), and a list
with no units leaves it all 0 (`ResetCounts` 0047d06b). **Enemy**: each file whose box meets ours (`FUN_00473774`,
which also gives the overlap: the lesser top and right, the greater left and bottom) lists the
units of the region cells holding the overlap (`FUN_00469440`: every unit of every cell, asking
nothing of its own tile, so a building counts in each cell its footprint touches, 006368f4, and a
dead unit until it is deleted, 00559db2) and counts those of the file's
player and ours; with both above 0 its box's area `(top − bottom) × (right − left)` is kept when
it is the first or strictly larger. With none kept, the file whose box centre (`FUN_0045f734`:
`(right − left) / 2 + left`, `(top − bottom) / 2 + bottom`, `idiv`) is nearest our box's centre
(`FUN_00409914`, integer squares), the first of the nearest. So the enemy candidate exists
whenever a file does. **Claim resource**: for each resource slot of the civilization manager's
needs (`+0xb90 → +0x38`, offsets 0x13c..0x14c) above 0 that our file's site count
(`+0x94..+0xa4`) lacks, the file with a positive count kept when the first or with a smaller
count and a larger need. **Revenge**: the file whose player dealt us the most damage
(`+0xa70[slot]`, strictly). Then one `URandom` fraction `u` against `a = +0xcd8` (attribute 25)
and `b = a + +0xcdc` (26), as integers: with an enemy candidate, it wins unless `a < u` (then the
claim, or the revenge when `b < u` too, or the claim's absence lets the enemy stand). The task's
player (`+0x20`) is the winner's file's player (`+0x44`). Ported (`computer::attack_choice`): the
enemy candidate, which wins at every attribute 25 of 1 or more. The task names that player and
no place (kind 0, inactive, its location empty: `FUN_00455251` re-empties an empty one at
004552c4..004552e2, and `FUN_00454c70` makes a kind 2 only of a location with a tile or an area,
00454cda..00454ced), so each sub-group takes one of the player's regions on entering state 0;
until 2026-12-14 the port marched it on the player's building nearest the base.

**The claim and the revenge, read again in the disassembly 2026-12-03** (0046fae0..0046fc96,
0047cbcc at 0047cd3c..0047cfc6) **[sure]**. The site counts a file holds (`+0x8c + 4 type`) are
the resources its player's citizens gather: every unit of the list with hit points, a complex
part and unit class 6 (`+0x4b4`) whose current goal (`+0x1f0`) is an `EEUGGather` (RTTI cast)
pushes the goal's resource (`+0x38`) on a vector, which is sorted (`FUN_0047e4d1`), its repeats
dropped (`FUN_00415102`, `FUN_004d043b`), and each resource left counts under its type (the
resource's `+0x38`). The demand is the resource manager's (`+0xb90 → +0x38`, `+0x134 + 4 type`,
an integer). For types 2 to 6, a type with demand above 0 and none of our own sites counted
lets each enemy file with a positive count compete: kept when first, or when its count is lower
and the demand higher than the kept file's (the demand kept carries over across types). The
revenge reads `+0xa70[slot]` unsigned (`jbe`). The draw's bounds are attribute 25's and 26's
**first** values (`Initialize` 00431697 copies `0x8d0008` and `0x8d0040` to `+0xcd8` and
`+0xcdc`: `0x8cfa80 + id × 0x38 + 0x10`), which Set AI Variable writes as cases 25 and 26 (6.1).
Before the candidates the launcher refreshes our own file unforced (`FUN_0047d90b`), in the
wonder branch too. Every refresh sets the file's box from a list with units, so the boxes are
kept with the files (version 197 of the port's save). Ported in `computer::attack_choice`
(`claim_candidate`, `revenge_candidate`, `choose`) and `computer::intelligence` (`File::sites`,
`File::bounds`).

Wonder mode: an enemy wonder (`FUN_00472427`) sends a random fraction of eligible units
(easy `U(0.05, 0.10)`, medium `U(0.10, 0.25)`, hard `U(0.25, 0.40)`; 5 groups for a large
army, else 1); defending our own or an ally's wonder (`FUN_0047283e`) sends easy
`U(0.30, 0.40)`, medium `U(0.20, 0.30)`, hard `U(0.10, 0.15)` **[likely]**.

#### 5.1.1 The wonder response, read in the decompilation and disassembly (2026-11-28)

Read at 00555ce7 (`OnUnitGained`), 0043ff5f (slot 53), 00472bc1, 0047283e, 00472427, 00472120,
004738d6, 00473ad9, 00473b26, 0052c3a0 and the launcher's wonder branch in 0046f4ff
**[sure for the flow unless tagged]**. This corrects the paragraph above: the fractions are
of **sub-groups**, not units, and "5 groups for a large army" is five groups when the enemy
team already holds the wonders to win.

- **The notice.** A gained unit whose tech is of kind 4 is registered (0055542d) and, when the
  game's byte `+0xb96` (`DAT_00918e94` byte 2, "victory allowed", set from the game settings at
  part-033 1242) is up, every player other than the owner, the world's slot included, gets slot
  0xd4; a computer player's (slot 53, 0043ff5f) is `RespondToWonder_00472bc1` on its combat
  manager.
- **`RespondToWonder`.** Nothing when the player or the owner is out (`+0x467`). The owner
  itself, or an owner whose stance word (`+0x9e4`) is zero, is defended (`DefendWonder`; the
  call before it, 006048ab, is empty). Otherwise `+0x60` is set (a wonder target pending, which
  makes the launcher run whatever its timer and the Attack toggle), `AttackEnemyWonder` runs,
  and when `+0x61` is set and the time list `+0x34` empty, now + 150000 is pushed.
- **The eligible sub-groups** (`FUN_004738d6` on the attack commander `+0x48`): its groups'
  deque `+0x14` from the back, each group's sub-groups (`+0x08`) from the back, keeping those
  `FUN_00473b26` passes: not one whose task is active, mode 3, at a unit whose tech is of kind 4;
  and by the sub-group's kind `+0x1d4`: kind 1 only when the wonder's town (`FindUnitTown`
  005ecb95) has its "by water" byte `+0x98`, kinds 3 and 4 never, the rest always.
- **`AttackEnemyWonder` (00472427).** The task: player the owner, kind 12, mode 3, active, its
  target the wonder and its location the wonder's position. The wonders the owner's team holds
  (`FUN_00473bb4` on the teams at 0x918cb0, the members' `+0x8f8` vectors summed) against the
  wonders needed (`DAT_00918e88`, compared `needed <= held`, so 0 needed always holds): holding,
  or the unit not a wonder, `+0x61` is set and every eligible sub-group is taken
  (`FUN_00453a9b` copies the list); otherwise, with a town and at least four eligible, one draw
  `RandomFloatInRange_005531a8` in the difficulty's range (0.05..0.1, 0.1..0.25, 0.25..0.4,
  read in the binary at 0x825508, 0x8254f0, 0x825450, 0x825998) times their number, stored,
  rounded up (`ROUND` then +1 when below), at most all, of the first in the list. Each taken
  sub-group, from the back, gets the task (slot 5). Then `CreateAttackGroup_00450f36(task, 0)`
  five times when holding and a wonder, else once. The chat (12000, for 15 s) goes to the
  local human when it is the owner, or the owner's ally and a team is marked winning (the stance
  tested is toward the wonder's owner, `[unit+0x18]`, not toward the attacker).
- **`DefendWonder` (0047283e).** The task: a hostile player drawn (`PickRandomHostilePlayer`),
  kind 11, mode 2, active, at the wonder. Holding fewer than needed: the share as above with
  0.3..0.4, 0.2..0.3, 0.1..0.15 (0x8254e8, 0x825998, 0x8254ec, 0x8254f0, 0x825504); holding
  (or not a wonder): every eligible sub-group. Then `CreateAttackGroup(task, 1)` once, and the
  chat 0x2f44 for the local owner.
- **`CheckEnemyWonders` (00472120)**, each combat update while `+0x61`: the hostile, live
  players' team indexes, each once, in slot order; `+0x61` cleared, then the teams walked from
  the last for one with members (`+0x14`) and `HasEnoughWonders` (0052c3a0: needed not 0 and the
  members' wonders at least needed), which sets `+0x61` again and stops. With none the time
  list is cleared. With one, when the list is not empty, its front has come and the team was
  found: the members' wonders (members from the last, each one's unit list `+0x450` in order,
  complex buildings, slot 0x54, whose tech is of kind 4) are listed, shuffled (004738af,
  `random_shuffle`), the first attacked (`AttackEnemyWonder`), the front popped and now +
  150000 pushed.
- **The launcher's wonder branch** (0046f4ff with `+0x60`): the same enemies and files as
  usual, but instead of the candidates the enemy file with the most of `+0x80` (the first of the
  most), when positive, gives its team; that team's live members' kind-4 units, the nearest to
  the launcher's point, are the target of a task kind 7, mode 3, active; one group is made; then
  `+0x60` is cleared (only when there were enemies) and the attack re-timed. The task names that
  file's player (`+0x44`, 0046f813), not the wonder's owner: allies share one countdown, so it is
  the first of them, and the group is sized by its strength (`military::wonder_task`; deathmatch
  1107, tick 10,053). The nearest, read
  in the disassembly 2026-12-14 (0046f84a..0046f8d7) **[sure]**: the players from slot 1 not
  out (`+0x467`) and of the team (`GetTeamIndex` 0055701a), each one's list from its head
  (`+0x450`), units of a type-4 class (`+0x4e0`); `FUN_004446ae` measures from the base's
  integer tile, the candidate's distance stored as an `f32` (`fstp dword`) and the kept one's
  recomputed unrounded, and `jbe` keeps the kept one unless the candidate is strictly nearer
  (`military::nearest_team_wonder`). `+0x80` **[sure]** is not a wonder count: the
  file's refresh (`FUN_0047cbcc`, disassembled at 0047ce33..0047cee1) zeroes it, then for each
  of the world's teams (`+0x9b4`) holding the player whose `GetWonderVictoryLeader_0052c3f9`
  names a leader, raises it to `round(left / total × 100.0)` (`fild`, `fidiv` by `dbworld` row
  34's seconds `+0x3c8`, `fmul` by the `100.0` at 00825238, `FUN_0053ba92`), `left` being that
  row's seconds less those since the countdown began: the share of the team's wonder countdown
  left, 0 with none running. So the branch goes for the enemy whose countdown has the most
  left. Ported as `World::wonder_share_left` into the file's `wonder_share` (save 213).

- **The attack-player key** (`EEMAttackPlayers`, 0x70, `Execute` 004b3851 → `FUN_005346e4`,
  read in the disassembly at 005346e4..00534800): the live computer players (`+0x9b4` set, not
  out) go, in slot order, to the friends (the sender itself, or a stance word of the sender's
  toward them of zero) or the enemies. Each enemy, from the last, runs `FUN_0046ffb7(sender)`:
  with neither out, the sender another player it is hostile to, and `FUN_00470ff5(sender)`
  finding a unit whose owner is in, `AttackEnemyWonder` on that unit, the alert 0x30d4 (15 s),
  a sound whose three draws use the global generator 0x8d2638 (not the simulation's), then
  each defence group's `+0x34` and the defence commander's `+0x3c` (its re-supply time) shifted
  right by one. With the flag, each friend, from the last, runs `FUN_004700e9(sender)`: the
  sender in and a unit found, `DefendWonder` on it and the same halving.
- **`FUN_00470ff5(player)`**: the player's complex units (`+0x450`) whose tech is not of kind 4,
  scored by the class's threat value `+0x540`, plus 5000 for a class answering slot 0x54 that is
  no wall piece (`+0x612`) and has no speed (`+0x430` 0.0), else 10, plus the influence grid's
  value at the unit's cell (`FUN_004446ef`, `InfluenceGridValueAt_00414bcb`), into a multimap
  ordered by `greater` (00440075); the first, the highest and the first inserted of equals.
  So the key aims at the sender's most valued building, not at a wonder.

Ported in `computer::wonder_response` (the notice from the world's wonder stamp, the response,
the defence, the attack, the share and its draw, the check and its shuffle) and
`computer::military` (the launcher's branch). The wonder's town is its owner's that
`FindUnitTown` (005ecb95) finds: the first, from the front, whose area holds the wonder's tile,
else the nearest by its closest point, the first of equals; its near-water byte `+0x98` is the
port's rebuilt town's (`computer::towns::{find_unit_town, unit_town_near_water}`), clear with no
town. Stand-ins: the notice is answered at the
computer players' next step; the port's sub-groups are taken in slot then type order;
kind 11 holds like a defence and kinds 7 and 12 march on the wonder (state 6006 is not ported);
the groups are made as the launcher makes them, at most three a player; the chat is not shown;
the key's message (`command::Action::AttackPlayers`) is run at the computer players' next step.
Since 2026-12-12 `FUN_00470ff5` walks the player's list and adds the influence at each unit's
cell (so of like buildings the one among the most of its owner's units is taken), and the
150 s check lists each member's wonders in its list's order, foundations among them, and empties
the check times when it finds none (00472404).

### 5.2 Attack groups **[likely]**

`FUN_00450f36(task, kind)` builds an `EECPAttackGroup` with one or two `EECPCombatStrategy`
entries and gathers units (`FUN_00456077`, through the unit selector `FUN_00494f0d`); an
empty group is dropped. Both launcher calls pass kind 0.

**Size** (`FUN_00495569`, read with an agent and checked in the disassembly of the user's
`Empire Earth.exe`) **[sure]**: the **target player's** strength (its intelligence file's
`+0x4c`, attribute 12's weights over its citizens and armed units), times one draw
`U(lo, hi)` (`FUN_005531a8`), where an attack takes attribute 13 (`+0xce8`, `+0xce4` × 0.01,
0.8 and 0.8) and a defense attribute 87 (`+0xd54`, `+0xd50`, 0.3 to 0.6); truncated. Zero
becomes 1 and skips attribute 11; otherwise, for kinds 0 and 4, times attribute 11 by
difficulty (0.8, 1.1, 2.0), truncated. `FUN_0043103f` reads the three integer slots `+0xd30`,
`+0xd34`, `+0xd38`; the setup fills the hard one with `_ftol` of the table's float third, so a
fraction there is dropped before the 0.01f (ported, `Computers::attack_size_share`). In deathmatch before attribute 105's time, kinds 0 and
4 are further scaled by `+0xbe0` and rounded up. The draw is made even when the request has a
preset size, and its result then discarded. The size is then held to the room the
population limit leaves, the shortfall asked of existing units **[likely]**. Attribute 12 is
the threat weights only. The port sizes attacks so; the deathmatch factor, the room and the
unit selector's class choices (and their draws) are not ported. Priests, prophets and heroes join by
chance (§5.6). Units are split into sub-groups by movement type (Land, Sea, Air, Helicopter,
Submarine, and transports) and arranged by `EECPAttackFormation` (four presets, ranks and
columns for up to four unit buckets, mirrored or shifted by coin flips).

**Sub-group state machine** (`+0x74`; `SetState` 0045e6d1, Land 00448f51; per-type
`UpdateState`): update every 2 s (Land 2.5 s, Air 3 s, Sea every tick); units first, each on
its own 1 s deadline. States, as far as read:

| State | Meaning |
| --- | --- |
| 0 | idle; units returned to the group |
| 1000, 1001, 1002 | gather; move to rally (30 s timeout, merge reinforcements); attack (posts an order) |
| 1004, 1005 | wait |
| 1006 | report back to the group |
| 1007 | land's split of those the ships have no room for (5.2.6) |
| 2000..2007 | land legs with transports (2006 = aboard) |
| 3000..3004 | retreat, then disband (release units and targets) |
| 4000..4010, 5000..5007 | transport and path conditions |
| 6000..6008 | attack, one state per mission kind; 6008 picks a new point |
| 8000, 8001..8003 | transport carrier |
| 9001..9003 | unload |
| 10000..10003 | mission 2 **[gap]** |

No group-level hit-point retreat was found **[gap]**. Several states re-target after random
waits (6..35 s, 10..120 s, 15..70 s, 30..90 s; Air 15..180 s, Sea 5..35 s).

#### 5.2.1 Sub-group updates, read in the decompilation

Read at 0045717d (`EECPAttackGroup::Update`), 0045e6d1 (`EECPAttackSubGroup::SetState`),
004491dd / 00448f51 (Land), 00442dba / 00442cf5 (Air) and 0044ed11 / 0044ec06 (Sea).

- **Who updates when** **[sure]**. A group walks its sub-group vector (`+0x08`) from the back
  and calls slot 90 (`UpdateState`, `+0x168`) on each whose next time `+0x1a8` (`this[0x6a]`) has
  come; then it runs its pending orders (`+0x24`). Each `UpdateState` ends by re-arming
  `+0x1a8`: Land to now + 2500 (`local_8 = 0x9c4`), Air to now + 3000, Sea to now, so a sea
  sub-group updates at every think that reaches it.
- **Gather and rally** **[sure for the transitions, likely for the meanings]**. In state 0 a
  sub-group with no units (condition 1015, `0x3f7`, is "has units") goes to 1000. In 1000, when
  condition 1021 (`0x3fd`: `this[0x62]` set and `FUN_00444767` false) holds it goes to 1002 at
  once; otherwise Land and Sea test condition 1000 and go to 1001, while Air with condition
  1000 false falls back to 0. Air has no 1001 at all: its `SetState` only adds 0, 1002, 4001,
  6002 and 10000 to the base's. `SetState(1001)` runs slot 85 (`0045bd56`: it walks the group's
  intelligence armies, then the move) and sets the deadline `+0x1c4` to now + 30000; in 1001,
  Land without units returns to 6007, and with condition 1020 (`0x3fc`) true goes back to 0,
  else stays. `SetState(1002)` runs slot 88 (`0045cc81`), which posts an `EECPAGOrder` with kind
  1 to the group; 1002 itself is left only by other states' tests.
- **Gaps.** What conditions 1000, 1001 and 1021 measure, where the rally point is, the 2000..
  (transport), 3000.. (retreat), 6000.. (mission) states and how the posted order picks targets.

Section 5.2.2 corrects this reading: 1000 and 1001 are the reinforcement path, not the start
of an attack, and 1002 ends a sub-group.

#### 5.2.2 The mission states, read in the decompilation and the disassembly

Read at 00459b93 (`virtual_5`), 004491dd / 00448f51 / 0044c6db (Land), 00442dba (Air), 0044ed11
/ 0044ec06 (Sea), 0045e6d1 / 0045e888 (base `SetState`, `CheckCondition`), the base slots 6, 11,
14, 36, 48, 51, 55, 71, 73, 77, 87, 106, 110, 111, 112, 115, the unit's 00463688 / 004637de /
0046428a, the commander's 004516c6 and the group's order handler 004562c0 / 00455790. Slots 3, 4
and 25 are not functions in the export; they were read in the disassembly of the user's
`Empire Earth.exe` (vtable 00827620: 00459add, 00459aad, 0045b1c9). Land's vtable is 00826ca8.

- **The task** **[sure]**. A sub-group holds a copy of its group's `EECPAGTask` at `+0xfc`:
  location `+0x100`, target unit `+0x118`, player `+0x11c`, a float `+0x120`, kind `+0x124`,
  mode `+0x128`, active byte `+0x12c`. `virtual_5` takes the task; when it arrives inactive it
  becomes kind 8, active, with **its location copied from the sub-group's point** (the
  `EECPILocation` at `+0xe4`, x and y at `+0xe8`, `+0xec`): `EECPILocation::Assign` (0047c8b7)
  at 00459bf5 copies its argument, `+0xe4`, into ECX, the task's `+0x100` (disassembly; this
  section first read it the other way round) **[sure]**. But a launched attack never gets
  there: `AttackGroupCreatePersonnelRequests` (00454c70) calls slot 5 only when slot 60
  (0045eb9b, the task's active byte) holds (004551dc, 004551f2), and the launcher's ordinary
  task is inactive, so its sub-groups keep the default task, kind 0, inactive, at (0, 0)
  **[sure]**; an earlier reading here had "every launched attack is kind 8", which is wrong.
  The wonder attack is kind 7, mode 3, active. A town defence (`004753a9`) is kind 1, mode 2,
  active. Then, with units, `SetState(0)`. **Entering state 0** with units and an inactive task
  (Land 00448fb7..00448ff5, base 0045e74d..0045e77a) calls the group's `FUN_004564fb`, which
  for land (`FUN_00454485`, when `+0x1d8` is 0 or 2) asks `BestInfluenceRegionToAttack`
  (00455ecf: the target player's intelligence regions, every one scoring the constant
  `FUN_0042dd02` returns, so the last that passes the reach test, slot 50, 004482be; no draw)
  and makes the task kind 2, active, at that region (slot 5, then slot 77's re-test; failing
  it, a guard post `ChooseGuardPost_004769f7`, the area record as kind 1, or kind 8 at `+0xe4`)
  **[sure for the flow]**. Air takes `ChooseSubGroupPost_004543bc` (an air strike, kind 2), sea
  `ChooseSeaGuardPost` (5.2.14). Slot 82 (0045af8c) is `RandomizeAggressiveness`.
- **Kind 2** **[sure as read]**: Land's dispatch (slot 110, 0044c6b7, then the base 0045edf6)
  tests slot 105 (0044c4e9: the units' centre within eight tiles of the task's point, squared
  below 0x41, and in its area; or 2004 with `+0x22c`, `+0x230` clear) and enters 10000, whose
  entry (slot 32 with 0, 0045bbb7) moves the units to `+0x100` unless within ten tiles; Land's
  update holds 10000 until condition 3011 (slot 113 false, the region done) returns it to 0 (an
  earlier reading here had "no case"; 5.2.6). Condition 1018 sends an active task to 1004 and
  2000 (5.2.6), whose entry (slot 80, 00446ca1) plans legs to `+0x100`.
- **The scan** **[sure for the flow, likely for the lists]**. `UpdateState` begins with slot 36
  (0045be53) once `now` passes `+0x1a4` (and the state is not 2006 or 3004), else slot 112. Slot
  36 empties both enemy lists (slot 14), takes the units' bounding box, and asks the land search
  (slot 86, 00448011) for enemies within `+0x198` tiles of it (13 from the constructor, at most
  20). Fighting units go to the first list `+0x34`, buildings and the rest to `+0x44`, some to
  both. The next scan is `now + players × 1500` (× 500 in 3000; `now` itself in 2002), plus 5,
  8 or 19 s past 30, 40 or 80 listed enemies. Slot 112 drops entries that died, left the map,
  stopped being hostile or are unseen; on hard (`+0xba4` = 2, the difficulty) the sight test is
  skipped for most.
- **The units** **[sure for the mechanics]**. Slot 111 runs each living, not-held unit's own
  `UpdateState` (slot 27, 004637de) once its `+0x70` has passed, and that update re-arms it to
  `now + 1000`. A unit off the map is forced to 0. In 0, with the first list non-empty
  (condition 3, slot 25 of the sub-group), it goes to 800, which looks at its target and moves
  on to 300 (attack) or 105 (none); with the list empty it returns to 0. Entering 300 runs
  `UpdateTarget` (5.3) and draws the retarget time: `now + U(4000, 8000) + (orders + 5 ×
  players) × 100`, where `orders` is the commander's `+0x2c`, counted by every `OrderUnit` and
  every search asked for a route (slot 94's queries, and slot 33's breach searches of state 2002,
  0045bc05 at 0045bc49), **reset at each commander update** (004516c6), so it spreads the think's
  orders out; a unit class of kind 10 draws `U(2000, 4000)` instead. The order that sends a unit
  just added to its sub-group (`AddUnit` 0045973a) counts too, which the port left out until
  2026-12-22 (seed 30002). In 300 the unit re-enters 300 when the time
  passes, and goes back to 800 when its target falls.
- **The unit's machine**, read again (004637de, `SetState` 00463688, `CheckCondition`
  0046428a) **[sure]**. 0: condition 3 → 800. 800's entry: `ClearTarget` (00406d8f: the target
  and `+0x78`) first, then, when the last `FindBestTarget` found nothing (`+0x74` = -1) and the
  target is gone (always, having just been let go), `+0x74` = 0 and `+0x5c` = 1, else `+0x5c` = 2. 800: no condition 3 → 0; `+0x5c` 1 → 105, 2 → 300, 5 → 700,
  else condition 904 → 905. 300: no condition 3 → 0; then 901 with 301 → 301, 902 → 901, 904 →
  905; condition 1 (the target has hit points) and 5 (the retarget time passed) → 300 again;
  1 alone stays; without 1 → 800. 105's entry is slot 7 (`PullBack`, 00462981): 20 tiles or
  more (`IntPointSquaredDistance` ≥ 401) from the sub-group's point (slot 10), a step of two
  tiles towards it through a flee search (`FUN_005ec141`); else, when idle (action 5000), away
  from the nearest listed fighter. 105: no condition 3 → 0; condition 6 (slot 12, 00463b77:
  below a quarter of its hit points with a last attacker `u+0x1dc`, or a listed fighter's
  attack on it) → 105 again; else condition 900 (fewer than three waypoints, `u+0x8c`) → 0. A
  unit whose x is -10000 (off the map) is put in 700 directly, and 700 → 0 once back. 0's entry
  drops the target. Conditions 901 (`u+0x250`, calamity flags), 902 (slot 28) and 301 (slot 3)
  are the calamity escapes; 904 is slot 29, false in the base class. So a unit first seeing
  fighters waits a second in 800, attacks, and when its search comes up empty looks once more
  and then pulls back. The port runs them all, 301 and 901 since 2026-12-12 (5.2.31);
  105's entry, with its flee search, is read in 5.2.4.
- **Conditions** **[sure as read]**. 1003: no units, or the units stand in the point's
  sub-sector or within eight tiles (slot 51). 1006 (Land): every unit has settled (slot 48).
  1008: the first list is non-empty (slot 25, 0045b1c9, the raw list, buildings included and
  nothing filtered; the sea's, 0044e80b, counts both lists; "enemy fighters" below means this). 1015: has units. 1018: the target lies in another
  sub-sector or cannot be reached (slot 72). 1020: has units and slot 91 did not just switch
  formation (its draws: 0.1 or 0.35 by difficulty, 0.35 or 0.65). 1023 (slot 73): before the
  player's first attack (`+0xf05` clear), not on hard, not in deathmatch, and no own or allied
  town within six tiles. 3009: no units, or active and kind 8. 3010 (slot 55): active, and the
  target unit has drifted ten tiles, or, with none, mode 2 and the wait `+0x1bc` passed. 1002
  (slot 77): an active task re-tests itself by kind; kind 1's test (slot 115), once at its
  location and past its wait, draws one fraction: at most 0.5, or a mode other than 0 and 1,
  keeps it active and draws a new wait `U(10, 120) s`.
- **Land** (004491dd, every 2.5 s) **[sure as read]**. 0: no units → 1000; enemy fighters →
  3000; 1018 → 1004; 3009 → 6007; active → the dispatch (slot 110: kind 1 within eight tiles →
  6002, kind 8 → 6007, kind 7 with a done route held and its target eight tiles off → 6006, 5.2.12);
  else 0 again.
  3000: fighters and 1023 → 3004; fighters → stay; none → 0. 3004 → 0 once settled. 6002:
  fighters → 3000; inactive → 0; 3010 → 6008. 6007: 1003 → 1002; fighters → 3000. 6008: active
  → 6002, else 0. 1002 has no exit: its entry posts the group order of kind 1, which removes
  the sub-group and releases its units (`FUN_00455790`), so **an attack ends where it arrives**,
  unless enemy fighters meet it first.
- **Entries** **[sure]**. 3000 (Land): 1023 → straight to 3004. 3004: slot 6 sends the units to
  the player's nearest town unless they stand in one (allies' towns are never taken, 5.2.7;
  with none, the task turns inactive and they go to a random point of their area), then slot 14 clears the lists. 6002 (slot 87): not
  beside the location → move there and wait `U(10, 120) s`. 6007 (slot 71): the point, else the
  first town of the player's list (its centre; none without members or towns), every available
  unit sent there from the last member to the first (as slot 81's rally also walks them), and
  then the point assigned to the task's location (`Assign` of `+0xe4` into `+0x100`, read in
  the disassembly; 2026-12-14: the port had taken the town nearest (0, 0), the members from
  the first, and no assignment). 6008 (slot 11 then slot 63): an active task
  re-reads its location from its object and waits `U(6, 35) s`, then moves. Every handled state
  also tags the units with it (slot 58, `+0x324`); others tag 300000.
- **Air and sea** **[sure as read]**. Air (00442dba, every 3 s) dispatches first in state 0, so
  kind 8 marches (6007) and, as read, never leaves 6007 or 3000 by itself. Sea (0044ed11, at every
  think) dispatches first too; a kind 1 task holds (6002) at once; in 3000 it re-dispatches while
  fighters stand.
- **Gaps.** Sub-sectors and the transport states (1004, 2000.., 4000.., 5000.., 8000.., 9000..);
  formations (slot 91, the sea's own slot 91); the unit state 905; kinds 2, 3, 4, 5,
  7, 10, 11 and 12; the commander's per-think budget `+0x30`. 1000 and 1001 and 105's flee
  search are read in 5.2.3 and 5.2.4.

The port (`game::computer::groups`) keeps up to three groups a player in the world, saved and
checksummed, each with a sea, a land and an air sub-group of up to 16 units, each unit with its
state, deadline, retarget time and target, and up to 16 listed enemies. It runs the scan (one
list, nearest first; a listed enemy fights when it moves and attacks), the prune, the units'
updates and the land, air and sea machines over 0, 1002, 3000, 3004, 6002, 6007 and 6008 with
their entries and draws as above, counting the think's orders for the retarget time, and the
legs of 5.2.6. Its stand-ins: units score their targets (5.3) with the gaps
listed there and run states 0, 105, 300, 301, 700, 800 and 901; the
1006 is "every unit has stopped"; a defence far from its town is
sent there when formed (nothing read moves it); a finished group is freed at once, not by the
45 s sweep (`FUN_0045113f`). Attacks take idle fighters of every movement type.

**Aggressiveness and the route measures**, read in the decompilation and the disassembly
(00459b93, 0045af8c, 0045b045, 0045b064, 0045a2da, 00447342, 0044bc57, 00454485, 0045462a):

- **Its number** **[sure]**. `+0x1a0`, the personnel's count `+0x5c`, taken in the constructor
  (00459478): before slot 2 gives it its request, whose units at hand may found area groups. So a
  new group's sub-group has a lower number than the guards made while it was
  (`FUN_00454c70` makes one of each type in turn).
- **Aggressiveness** **[sure]**. `+0x19c`, 0.5 from the constructor (00459478). Slot 5
  (`TakeTask`) copies the task's `+0x24` when it is not zero, else calls slot 82
  (`RandomizeAggressiveness`): one fraction, then `U(8, 11)` at or under 0.42, `U(1, 10)` under
  0.75, else `U(1, 3)`, times 0.1f, clamped to 0.01..1.0. Every task read is built by the
  `EECPAGTask` constructor with `+0x24` zero and never given one (the town defence 004753a9, the
  land region `FUN_00454485`, the sea post), so slot 5 always draws twice. Land's region calls
  slot 5 with the region and again with the final task, so a found region draws four times and
  none twice; the sea post calls it once at its end. Its only reader found is the base route
  weights (slot 21, 0045b045: fifteen zeros, entry 4 the aggressiveness), which land overrides.
- **Land's route weights** (slot 21, 00447342, called by every route query, slot 94 0044bc57)
  **[sure for entries 2, 3 and 6 and their draws; likely for the rest]**. Fifteen 1.0s, entry 6
  zero, entry 3 slot 22 and entry 2 slot 15, in that order. Slot 22 (0045b064): the share of
  members neither flying (`class+0x5d4` bit 0) nor in `dbunitset` 96 (WallCrushers); an active
  task in mode 3 or of kind 10 takes it; otherwise with none special one fraction keeps it under
  0.5, else `U(0.15, 1.0)`; with some, less 0.15 each, at least 0.01. Slot 15 (0045a2da, from the
  disassembly; the decompilation's loop is garbled): flying, set 97 (GateCrushers, consulted
  when not empty) or set 96 counts one; set 98 (GateOpeners) makes every member special and stops
  the count; the same rule with the bound 0.65, and an active task with a share of zero takes it
  undrawn. Then, when entry 3 is 1.0, the start's sub-sector records of kind 13 and of kind 2 or
  7..11 draw `U(0.02, 0.15)` into entries 3 and 2; entries 1 and 5 come from the members' fits
  (`+0x601`, `+0x603`), their `+0x64` times 1.23 and up to two fractions against 0.15 and 0.8;
  entry 0 is zero when every member has `class+0x617` **[gap: sub-sector records, member
  `+0x64`, the player's `+0x9d4`]**.
- **The port** (`computer::groups`): `Aggressiveness` in tenths, saved and checksummed with the
  sub-group (save version 67), drawn wherever slot 5 runs; `route_weights` in `plan_route`
  makes the two measures and their draws and keeps the other entries at 1.0 **[gap]**. The
  port's route is a flood that takes no costs, so only the draws count. `cargo battle`'s
  checksum moved (the new field in the groups' words, and the draws where groups take tasks),
  with every unit's fate the same.

#### 5.2.3 Reinforcements: the gather and the rally, read in the decompilation and disassembly

Read at 004491dd (Land), 0044ed11 (Sea), 00442dba (Air), 0045e6d1 / 0045e888 (base), 0045bd56
(`EnterState1001`), 0045ad9b (slot 81), 00459980 (slot 2), 00454c70 (the group's sub-groups),
00482f68 / 00483038 / 00481caa / 0048206e / 00482028 (the personnel request) and, disassembled
because the export lacks them, slots 3 (00459add) and 4 (00459aad) of vtable 00827620.

- **The request** **[sure]**. `AttackGroupCreatePersonnelRequests` (00454c70) makes each
  sub-group empty and gives it, through slot 2 (00459980), an `EECPPersonnelRequest` at
  `+0x188`: 16-byte slots, one per class to train (`{0, class, -1, 0}`) and one per unit at hand
  (`{0, 0, id, 0}`, the unit reserved by `FUN_00472037`), a filled count `+0x38`, a filled share
  `+0x24` (count over slots), an expiry `+0x34` (now + 600 s; 300 s when the player's `+0x61`
  flag is set) and an id `+0x3c`. A unit that dies leaves it, its slot erased and the share
  recomputed (`FUN_0048206e`), so a full request stays full **[sure]**.
  With no slot left the stored share says how the last one went, and nothing works it out when
  it is read: 1.0 after a release (004820e3), a lapse's close (00481b09) or a load's repair
  (004821e0), 0 after an erase by class (00481b26, through 00484d5a, for every request the walk
  comes to). So a transport whose requested helicopter has just gone is still ready (condition
  4008) until its own update disbands it, and a land party boarding it goes on to 2005 for a
  while instead of back to 0 **[sure: the code; no game compared has shown it]**.
  A transport that disbands (1002) lets its party go at once by sea (0044f9ec), but by air only
  when the posted order deletes it (`ShutDown` 00444e8f; the entry at 0044553b runs slots 71 and 88
  alone), after the rest of the group has updated. So a party updated after its airlift lapsed
  still has it, and goes from 8000 to 2005 **[sure: NeoEE, fleet game 482, tick 29,660]**.
- **The conditions** **[sure]**. 1000 (slot 4): units, or no request, or the request's share
  equal to 1.0 (`DAT_008254dc`). 1021: a request whose slot list is empty (`FUN_00444767`, read
  in the disassembly at 0045e9a1: true when empty; 5.2.1 had it reversed). 1001 (slot 3): every
  unit counted as arrived, or `now` past the deadline `+0x1c4`; a unit has arrived when it
  stands in the sub-sector of the point `+0xe8` (`FUN_004612ce` against `FUN_00425fd4`), when
  its action is 5000 (idle), or when its path has fewer than 11 waypoints (`u+0x8c`).
- **The states** **[sure]**. Land and sea: 0 without units → 1000; 1000: 1021 → 1002, else 1000
  → 1001, else stay. Land 1001: no units → 6007; 1020 (units, and slot 91 switched formation) →
  0; else the formation mode `+0x1cc` becomes 10 (so slot 91 is tried once) and 1001 → 0, else
  stay. Sea 1001: no units → 6007; 1001 → 0. Air has no 1001: in 1000, 1021 → 1002 and 1000 → 0,
  which with no units goes back to 1000, so an air request is never taken in by the air's own
  machine **[sure as read; how its units join is a gap]**.
- **The entry** **[sure]**. `SetState(1001)` runs slot 85 (`EnterState1001`) and sets `+0x1c4` =
  now + 30000. Slot 85 pops the request's slots from the back, each with a unit becoming a
  member (`FUN_00455331`, its slot 18 run, pushed to `+0x50`); it also keeps the largest sight
  converted by `FUN_0047d0d9`, starting from the scan radius, and never uses it. Then slot 83
  (formation flags: the first `ceil(n × 0.25)` units marked at `+0x80`), slot 81, the request
  released and `+0x188` cleared, then slot 96. Slot 81 takes slot 16's rectangle centre in
  whole tiles (with the map's corner or off the map, the first unit's tile, or its container's)
  and writes it to `+0xe8`, then sends every available unit there (+0.5) with action 8000.
- **Slot 81 and the march, read again** **[sure as read]**. Slot 81 writes the rally centre
  to `+0xe8`, `+0xec`, the sub-group's own point, and that point is the march point: no
  misreading. The only writes of `[reg+0xe8]` in 00440000..00498000 are slot 81 (0045aebf) and
  slot 71 (0045e00d); `+0xe4` is otherwise copied only by `CopySettingsTo` (004477aa, 0045b296),
  `Load` (0045d146) and the transports' slot 34. The rally's centre is not the march point of
  an attack, though: the attack's task is inactive (5.2.2), so 1001 → 0 enters state 0, whose
  entry gives the sub-group an enemy region as a kind 2 task, and the march goes to the task's
  point `+0x100`, not `+0xe8` **[sure for the flow]**. Kind 8 (marching on `+0xe8`, 6007, and
  disbanding at 1002) is only `FUN_00454485`'s last fallback. The group orders posted are kinds
  1, 2 and 7 (0044e5dc); kind 1 (`FUN_00455790`) only removes a sub-group; the response to attack
  (0047111d) re-tasks with kind 10 at the attacked point (→ 6002).
- **What the port does.** An attack's land and sea sub-groups hold the units at hand in a
  request (`groups::form_group`), so their requests are full at once; 0 → 1000 → 1001 → 0 → the
  mission takes three updates or more (7.5 s for land). They start with no task
  (`groups::take_task`). The rally (`groups::rally`) takes the units in, in the order given,
  makes the centre the sub-group's point and sends them there with the 30 s deadline; arrival
  (00459b1b) is the unit's sector the point's, both being none included, action 5000, or fewer
  than 11 waypoints left. Entering 0 (`groups::region`), they take the attack's point as a kind 2 region
  **[gap: stand-in for 00455ecf's intelligence regions; the sea's guard post is unread and takes
  the same]**, replaced for land by the original's choice (5.3) and its legs (5.2.6); within
  eight tiles the dispatch holds them there (10000, `groups::ARRIVE`). The air sub-group
  takes its request in at state 0 by slot 124 (5.2.29). Also **[gap]**: classes
  trained into the request and the expiries; defences take their units directly. Condition 1001's "sub-sector" is a sector,
  a grid cell (5.2.6), and the port compares sectors.

#### 5.2.5 Condition 1020: the formation switch, read in the decompilation and disassembly

Read at 0045e888 (base `CheckCondition`, 0045e96f..0045eacc), 004491dd (Land 1001 at 00449312),
0045ccc3 (slot 91, base and Land), 0044f0c2 (Sea's slot 91), 004562c0 / 00456e92 (the group's
orders), 00447c73 / 0045bfc9 (slot 37), 00447724 (`CopySettingsTo`), 0045d7bb (slot 96) and
0045aa2f (slot 83).

- **1020** **[sure]**: units, and slot 91 true. Land 1001: no units → 6007; 1020 → 0 at once
  (the rally ends without waiting for arrival); else the formation mode `+0x1cc` = 10, then
  condition 1001 → 0, else stay. Sea's 1001 never tests 1020; its slot 91 draws nothing.
- **Slot 91** **[sure]**: false without a draw unless no split has been made (`+0x1c8`), there
  are more than two units, the mode is not 10 and the group word `+0x68` is 0 (meaning
  **[gap]**). The units, last to first, are clustered (`FUN_005f70a3`: by tile area for still
  units and flagged classes, by a movement key for the rest) **[likely]**; with any unit there
  is a cluster, so one fraction `d` is drawn (`URandom::Generate`): `d ≤ 0.35`, or `≤ 0.65`
  when the difficulty `+0xba4` is non-zero, switches: the mode becomes 9 and two group orders
  are posted, kind 2 (the mode) then kind 7 (`SetState(0)`). The empty-cluster path (draws
  against 0.1/0.35, 0.25 and 0.15, modes 2, 3, 4, 7) is unreachable as read.
- **The orders**, run after all the group's sub-groups have updated **[sure]**: kind 2 with
  fewer than two units turns the task inactive; otherwise Land's slot 37 (no transport, mode not
  11) calls the base, which draws `U(0, 2)` first (a coin) and, in mode 9, clusters again and,
  with `k ≥ 2` clusters, draws `U(0, k − 1)` and moves that cluster to a new sub-group pushed
  to the back of the group's vector (`CopySettingsTo`: the task, the target and the points
  copied, `+0x1c8` raised on both, slots 83 and 96 run). Kind 7 sets state 0. No unit is
  ordered on this path unless a split sub-group's point is off the map (slot 96 then runs
  slot 81).
- **The clusters** **[sure, 0045ccc3 and 0045bfc9 call `FUN_005f70a3(units, out, 0, 0)`]**:
  with the fourth argument clear the box test is skipped (005f7385), so a member joins the last
  type-1 cluster of its class's allowance wherever it stands; buildings and fliers go by their
  tile's area as in `notes/movement.md` 4.1.7. The units are pushed from the last, and the walk
  runs from the last again, so the clusters come in the members' order. A land sub-group of one
  allowance makes one cluster; infantry with cavalry or siege (forest, cliff and shallow
  passage differ) makes two or more.
- **The split** **[sure as read, 00456e92, 00447c73, 0045bfc9, 004605b6, 004605d9, 00455986,
  00447724, 0045d927]**: `U(0, k − 1)` picks the cluster; its units, in walk order, are the
  list. The order makes a sub-group of the first unit's type (`FUN_00455986`: class flag bit 1,
  or unit class 27, gives 0, land, `FUN_00446ad5`); slot 23 (`CopySettingsTo`) copies `+0x74`
  to `+0x80`, the points at `+0xcc` and `+0xe4` (the leg's and the march point), the task
  `+0xfc` (kind, mode, active, location, target), `+0x1f4`, `+0x20c`, `+0x224..+0x230`, the
  group `+0x18c`, `+0x190`, `+0x198`, `+0x19c` (aggressiveness), `+0x1b0`, `+0x1c4` (rally
  deadline), `+0x1d4`, `+0x1d8` (post), `+0x1dc..+0x1df`, `+0x1e0`, `+0x178`, `+0x17c`, and
  zeroes `+0x188` (request), `+0x1a4`, `+0x1a8` (so it updates at the next update), `+0x1ac`,
  `+0x1b4`, `+0x1b8`, `+0x1bc`, `+0x1c0`, `+0x1d0`; the formation mode `+0x1cc` stays 0. With
  a list: `+0x1c8` raised and copied, the new task inactive when ships are attached (`+0x23c`),
  each unit from the list's last a new record (`FUN_00455331`, its slot 18, `+0x82` from
  `+0x1df`), slot 83, then `RemoveUnits` (slot 67) on the old: each listed unit, from the last,
  erased from the vector (its `+0x324` set to 300000, `+0x328` and `+0x32c` cleared, the
  record's slot 8), its first record alone, so a unit pooled twice and so twice a member keeps
  the other (the port took both until 2026-12-20, and stopped the game), then slot 96. Slot 96 runs on both. A sub-group left with no unit is freed;
  else it goes to the back of the group's vector, which updates from the back.
- **The port** (`groups::switch_formation`, `groups::split`,
  `World::clusters_by_allowance`, 2026-11-28): the gate, the draw, mode 9 and the early end of
  1001, mode 10 on failure (saved), after the group's sub-groups the coin `U(0, 2)`, the
  clusters, `U(0, k − 1)` and the split into a fourth place of the group (`groups::SPLIT`,
  updated first), the task, points, aggressiveness, post and rally deadline copied, the split
  count `+0x1c8` saved. One place is enough: only land's rally splits, once a sub-group, and
  the split-off one cannot split again (since 2026-12-12 the sea has a place of its own for one too,
  `groups::SEA_SPLIT`). Respond (`computer::respond`) and the wonder response
  (`computer::wonder_response`) walk all four places. Not kept **[gap]**: slot 83's formation
  flags, the per-unit `+0x324..+0x32c` resets; `+0x68` is taken as 0.
- **Slot 96's sub-slots** (`RefreshDerivedState` 0045d7bb, read 2026-11-28, `port/units12`, the
  slots from vtables 00827620 and 00826ca8 in the binary) **[sure as read]**: with the march
  point `+0xe8` off the map and `DAT_00918e98` clear, slot 81 (the rally; the
  air's, 00442628, only stores the unforced position there, which starts its cache's five seconds
  as a new sub-group takes its first units in: ported 2026-12-22, `groups::gather_off_map`, NeoEE
  at 00442644 in oracle seed 50004); then slot 83, slot 19
  (`UpdateSpecialUnitFlag` 0045ac36: `+0x1e0` set when a member's class lists a tech node of kind
  5, or its stats' `+0xa0` exceeds 1.0, members from the last, stopping at the first), slot 20
  (Land's `RefreshCapabilityFlags` 004472a9: the 17-byte mask `+0x164` set to ones and narrowed
  by each member class's movement record, slot 10 of the class through `IntersectCapabilityMask_
  0044e4ba`, `+0x160` the player's `+0x45c`, `+0x171` and `+0x172` set), slot 102 (the empty
  stub 0056278e in both vtables) and slot 103 (`TagMovementTypes` 0045e148: the tag vector `+0x20`
  cleared, then 4 pushed when every member's record has byte 4, 3 when every one has byte 3).
  These are caches of the members; none of their readers is in the port (the mask goes to the
  route planner's modifier, slot 94, which the port's flood stands in for, no reader of the tags
  was found, and `+0x1e0` is read by the scan alone (0045bed4), which the port asks of the members
  then, `groups::minds_crowds`), so the split leaves nothing of them to copy. **The route planner, ported** (2026-11-28, `port/units14`, `computer::land_route`):
  slot 20's mask is **not** the AND of the members' tables, as read before: disassembled
  (004472a9..0044731b), each member's slot 10 writes its table over the record `+0x160` and
  `IntersectCapabilityMask_0044e4ba` is then called with `ecx` and its argument both `+0x160`,
  ANDing the record with itself, so the first member's table stands (its `memset` clears the
  rest), then bytes 13 and 14 are set **[sure]**. A sub-group with nobody left keeps the mask of its last
  members, for slot 96 runs slot 20 there only while somebody is left (0045d911, 0045ef65); state
  1001's entry runs it for nobody too, which opens every kind (0045be47, 004472bd). One that never had
  a member, or that a load made with none, has every kind shut (00459556). Saved game 07 with seed 8
  parted from NeoEE over it at physics tick 146,588: an emptied land group searched for a breach twice
  (`SubGroup::passed`, `land_route::keep_mask`). Slot 94 widens the mask by the weights (water
  kinds when entry 1 is not 1.0, cliffs for entry 5, forest for entry 0), clears the legs,
  releases the old query (slot 13 `ReleaseRouteQuery` 0045a2a7) and queues the planner's query
  (`EEAIGPGModifierLandAttackSubGroupRoutePlanner`, vtable 00825cc4: `GetEdgeCost` 004141e8,
  `AcceptNeighbor` 0041459a, the influence cost 0041404d), which replaces the search's own cost
  and acceptance (`FUN_004a65bc`, `FUN_004a65e4`). Its step cost has no 1 inside a sector (10
  along a sector row or column, else 14); every scaling stores the product as `f32` before the
  `fistp` (disassembled); a wall costs 750 whoever owns it: the code has 3750 for an own or
  allied one, but looks the owner up by the sub-sector's `+0x58`, which the constructor
  (0042e757, called only at 0041e9ab) sets to 0 and the cut never fills, so it always finds the
  world's player **[sure: read, and NeoEE's costs beside a computer player's own walls, mixed
  seed 310, 2026-12-22]**. The acceptance refuses own and allied walls. Condition 1004 reads
  the route into legs (slot 95 0045d663, slot 101 0045e0ff) and slot 97 walks them (see the
  module's header). The original saves no `+0x194`, so a query not read at a save is lost on
  loading; the port keeps a done one's tiles **[port]**. The weights read the members'
  boldness (`+0x64`) since 2026-12-12. Gaps: slot 137's landing, slot 146 as the ships stand-in. **For computer 10**: a group now holds `SUBS` (4) sub-groups, the last a split
  land one; code that walks a group's sub-groups by movement type should walk the places
  (`groups::type_at`).

**A member's personality** (`EECPAttackSubGroupUnit::RandomizePersonality` 00463340, read in
the decompilation and the disassembly, 2026-12-02) **[sure]**. Every draw is
`FUN_005531a8(low, high)`, `low + (high − low)·Generate()` on the simulation generator
(`URandom::Generate` on `+0x18` of the world, the same as the plain fraction at 0046345a). With
the member's unit `u` (`+0x44`), its class `c` (`u+0x2c`) and stats `s` (`u+0x34`):

1. Four plain draws into `+0x68`, `+0x64`, `+0x60`, `+0x6c`, in that order.
2. A class with no attack (`c+0x510` 0): `+0x68` and `+0x60` are 0, `+0x64` is `U(0.5, 1)`,
   `+0x6c` is `U(0, 1)`: six draws, the sequence the recorded games' restart makes.
3. A class with the `0x61a` trait: `+0x68` `U(0.45, 0.95)`, `+0x6c` `U(0.01, 0.1)`, `+0x60`
   `U(0.05, 0.25)` with the `0x61f` trait else `U(0.75, 1)`, then one plain fraction and
   `+0x64` `U(0.65, 1)` when it is at most 0.1, else `U(0.45, 0.95)`: nine draws.
4. Any other: `+0x6c` `U(0.69, 1)` when `s+0xa0` is not 0, else `U(0.35, 0.7)`; when `s+0xac`
   is at most 0.5, `+0x64` `U(0.05, 0.8)` then `+0x60` `U(0.25, 0.75)`, else `+0x60` `U(0.5, 1)`
   then `+0x64` `U(0.35, 1)` when `s+0xac` is above 0.75, else `U(0.35, 0.55)`: seven draws.
   From epoch 11 (`u+0x332`) `+0x6c` gains 0.1 on the stack, held to 1, and is stored.
5. Past epoch 10 (every branch but the first's own early exit), `e·0.1·0.1` (`DAT_00827810`,
   `DAT_008254f0`, stored as one `f32`), when above 0, is added to `+0x6c` and to `+0x60`, each
   held to 1.

The constants are `0x3f000000` 0.5, `0x3ee66666` 0.45, `0x3f733333` 0.95, `0x3c23d70a` 0.01,
`0x3dcccccd` 0.1, `0x3d4ccccd` 0.05, `0x3e800000` 0.25, `0x3f400000` 0.75, `0x3f266666` 0.65,
`0x3f333333` 0.7, `0x3eb33333` 0.35, `0x3f30a3d7` 0.69, `0x3f4ccccd` 0.8, `0x3f0ccccd` 0.55. The
port's restart (`crate::computer_restart`) makes them by class since 2026-12-12 (port/start1),
through the same `computer::claim::draw_personality` as every other member; the four recorded
games' restart holds Child Citizens and a Priest, which have no attack, so their six draws each
stand and the replays agree on as many ticks as before. The route weights (slot 21) read `+0x64` of each
member, its boldness (`computer::land_route`).

#### 5.2.6 Transports and sub-sectors, read in the decompilation and the disassembly

Read at 004491dd / 00448f51 / 0044c6db (Land), 0045e617 (slot 72, disassembled), 0045e888 (base
`CheckCondition`), 0045c821 (slot 51), 0045f1a3 (slot 77), 0045f234 (slot 113), 0044c4e9 (slot
105), 00446ca1 (slot 80), 0044bc57 (slot 94), 0044bdbf (slot 97), 0044c1ec (slot 146), 004612ce,
00425fd4, 0042c52f, 0047c5c6, the sector builder at 0042436c..004243e9, and
`EECPASGSeaTransport` (vtable 008270f8, `SetState` 0044fa00, `UpdateState` 0044fb92).

- **Sectors and sub-sectors** **[sure for the grid, likely for the sets]**. The continent
  manager cuts the map into square sectors (`FUN_00425fd4`: the sector at `x / side`, `y / side`,
  null off the grid) whose side the builder picks from the map's height (`+0x1816f4`, half the
  grid's side on a square map **[sure]**): below 43 tiles 7, below 59 10, below 76 12, below 106 15, below 161 19,
  below 221 21, and from 221 on 7 again, because that branch leaves the initial 7 **[sure as
  read]**. A sub-sector is a connected set of one area's tiles inside one sector, collected from
  each unassigned tile (`EEAIAStarPathSectorGoal::CollectTiles`, `CreateSubSector`), looked up per
  tile (`GetSubsectorAtTile_0042c52f`, 0 where no area lies). The areas themselves (a u16 per
  tile, `GetTileAreaId_00412f4c`, land kind 1 and water 2 with a continent `+0xda` and a water
  body) are read and ported (`game::continents`, `notes/movement.md` 2.1.1); the path areas
  that sub-sectors are cut from are not (2.1.2) **[gap]**. `FUN_004612ce` is a unit's **sector**, so
  condition 1001's arrival compares sectors.
- **Condition 1018** (slot 72) **[sure, disassembled]**: false for an inactive task; else the
  sub-sectors of the task's point `+0x100` and of the units' position (slot 18): different, true;
  equal, `FUN_0047c5c6` (both non-null and equal or linked), so true unless both are null. It
  holds for every active task on the map.
- **Land's legs** (004491dd) **[sure as read]**: 0 → 1018 → 1004; 1004: 1002 (slot 77) and 1013
  (units) → 2000, else 0. 2000's entry (slot 80): were the units' position off the map (x -10000), 2006
  with a transport, else 9001, but slot 16 never answers that (it takes a unit inside another at
  its holder's tile, 5.2.19), so always the route query (slot 94: the land route
  planner `EEAIGPGModifierLandAttackSubGroupRoutePlanner` between the two areas, queued on the
  path manager, `+0x194`). 2000 updates every 0.5 s: 4005 (a transport attached, `+0x23c`) →
  8000; not 1002 → 0; 1004 (the query done, `+0x194 + 0x4c`; with no query the task turns
  inactive and 1004 is false) runs slot 95, then → 2003; 1008 → 3000. Slot 97 walks the route's
  waypoints by sub-sector and area: at the first water area (kind 2, or 3 when not allowed) it
  records the crossing (`+0x224` the water waypoint, `+0x22c` the next land waypoint in another
  area), asks slot 146 for a transport and cuts the route there; with no transport the task turns
  inactive. 2003's entry clears the next point `+0xd0` (`FUN_0044e535` on `+0xcc`) and, with
  legs left (`+0x70`), takes the next (`FUN_0044cd5e`, `FUN_0044caaf`). 2003: the dispatch; 1008
  → 3000; with 1002, 1005 (`+0xd0` on the map) → 2001, 3009 → 6007, else 2004; else 0. Slot 63
  (0045d53b) writes `+0xcc` too, so a sub-group sent from outside while in 2003 with no leg left (an
  aid package's post, 00480eff) goes to 2001 (hunted game 20005, tick 2471). 2001: the
  dispatch; 1008 → 3000; with 1002, 5006 and 1007 → 2002, 1006 (settled) → 2003 (2002 when 1007),
  3009 → 6007, else stay; else 0. 2004: 4005 → 8000; the dispatch; 1008 → 3000; else 0. 8000's
  entry is a scan (slot 36 with 1); 8000: with 4005, 4008 (the transport's slot 4) → 2005, 1008 →
  3003, 1002 → stay, else 0; without, 0. 2005: without 4005, 0; with 1002 or 4004 (aboard): 4007
  false (slot 130 lists somebody without room) → 1007 (`push ebx` at 00449bae, 0x3ef), 4000 (all
  aboard) → 2006; 4009 → 2005; 1008 → 3003. 1007: its entry posts the split alone (slot 31 with
  0); without 1002 and 4004 it enters 0; without 4005, or with 5004 (slot 124: the transport's
  type takes none of the members), 0; else 2005. The port took 4007 false to 2006 until
  2026-12-22 and rode with the overflow still members (the emulator's game 30002, tick 5321). 2006's entry: slot 137 (the
  landing, by sea slot 134: one fraction against 0.1 for the area's shore point and one
  `PickRandomContinent` draw **[sure for the draws, gap for their use]**), the transport's slot 9
  with the landing. 2006: 4002 (none aboard) → 0; 4010 or 5001 → 2007; 4000 or 4002 → stay; else
  9002. 10000: 1008 → 3000; 3011 (not slot 113) → 0; else stay (5.2.2 had "no case": wrong).
- **The transport** (slot 146, `FUN_0045656e`) **[sure for the flow]**: the player's ships
  (selector kind 0x12) enough for the passengers' size over the capacity `+0x54c`, as an
  `EECPASGSeaTransport` sub-group in mode 3, or past epoch 10 with air passengers aircraft (kind
  0x11, mode 4); no draws; a shortfall is requested. Its machine (every 2 s): 0 → 1000 (no
  units), 1002 (3009), 2001 (active), 0; 2001's entry moves it to the point; 2001: 1002 → 8000;
  8000's entry (slot 121, then slots 130 and 131) packs the passengers by room and gives each
  ship an `EEUGLoadTransport` goal; 8000: not 4003 → 0, 4000 → 8001, 5005 → 9003 (a ±5 tile
  move, 5 s); 8001 sets its partner to 2006; 8002 lets the partner go and takes kind 8 at its own
  point.
- **Slot 113**, kind 2's re-test (condition 3011's negation) **[sure as read]**: when the region
  still holds the target (`FUN_00414bcb`, or the influence sum around it when the file's `+0x6c`
  is 0), the task ends once no enemy fighters are listed and the units stand within eight tiles
  or in the point's sub-sector; with fighters listed, or far in another sub-sector, it holds,
  unless the unit count equals `+0xa8`. That field is the sub-group's unit tallies' (`+0x84`,
  0x48 bytes) `+0x24`, which their reset `FUN_004504c1` (the constructor at 00459525, and every
  refresh `FUN_004504fd`, called at 0045abb7) sets to 0; the tally `FUN_00450554` adds to `+0x10`,
  `+0x14`, `+0x18`, `+0x1c`, `+0x20`, `+0x28`, `+0x2c`, `+0x3c` and the floats `+0x4..+0xc`, never
  `+0x24`, and no other instruction in `.text` writes `+0xa8` or goes through `+0x84` (read
  2026-11-28). With members the count is never 0, so the test ends nothing **[sure as searched]**. Without the presence, the same tests apply when
  the point is on the map.
- **What the port does** (`computer::sectors`, `groups`): the sector grid and sub-sectors as
  read, an area being the tiles the sub-group's lead class may stand on **[gap: the area
  builder]**, sub-sectors found by a flood inside their sector and identified by their first
  tile; condition 1001 by sectors; 1003 by sub-sector or eight tiles (links not kept); 1018 as
  read; states 1004, 2000 (0.5 s), 2003, 2001, 2002 (5.2.24), 2004, 8000, 2006 and 10000 with the
  transitions above, 2005, 2007, 3003, 9001 and 9002 not entered. The route is a stand-in **[gap]**: a
  flood of the lead class's area from the units' position, done at once; reaching the point it
  is one leg; else, when a unit fits a ship, one leg to the coast tile nearest the point (a
  passable tile beside deep water) and a landing at the deep water beside the coast of the
  point's area nearest that. At the query's end the player's idle ships with nobody aboard and
  no group are taken in unit order until their room holds the passengers (slot 146; none drops
  the task); 8000 gives each available unit the first ship with room for it (`order_load`), waits
  until nobody is still boarding, and rides (2006, `order_unload` at the landing); with nobody
  left aboard it lets the ships go and returns to 0, where the route is planned again from the
  far shore. The sea's kind 2 keeps its stand-in (straight to the point, the old 2000). Short of
  room with the epoch's sea transport trainable at a standing Dock, the sub-group keeps its task
  and waits at 2000 while the shortfall is asked of the unit manager (3.3.8).

#### 5.2.7 The air sub-group, the retreat and the attack order, read in the decompilation and disassembly

Read at 00442dba / 00442cf5 / 00443cd9 / 00443d6c (air, vtable 00826610), 004427cb (air slot 123,
not in the export), 00442b2b (air slot 124), 00443271 / 0044355f (air slots 63 and 64), 0045edf6
and 0045e4f9 (slots 110 and 106), 0045f1a3 / 0045f4f5 (slots 77 and 115), 00459c62 (slot 79),
0047c59b (`IsAdjacentTo`), 00459de3 (slot 6), 0055691a (`FindNearestOwnTown`), 004115b4
(`EEAIArea::GetRandomPoint`), 00459ca3 (slot 7) and 0046286f (`UpdateTarget`).

- **The air machine** **[sure]**, every 3 s, after the scan (or the prune) and the units:
  0: no units (1015) → 1000; the dispatch (slot 110) enters its own state; 3009 (an active
  kind 8, or no units) → 1002; 1002 (the task's re-test, slot 77) → 4001; else 0 again. 1000:
  1021 → 1002; 1000 → 0. 4001: the dispatch; 1002 holds; else 0. 6002: 1008 → 3000; 1002 false
  → 0; 3010 → 6008. 6006 (kind 7): 3004 → 6006; 1002 false → 0; 1018 → 4001. 6008: 1002 →
  6002, else 0. 10000: 3011 → 0. 1002, 3000 and 6007 have no exit **[sure as read]**: an air
  fight never ends by itself, and an air attack marches until its units are gone. 5.2.2's
  "never leaves 6007 or 3000" stands; its air row in 5.2.1 (no 1001) stands too.
- **The air's entries** **[sure]** (00442cf5): 0 with units and an inactive task takes the post
  (`FUN_004564fb` → `ChooseSubGroupPost_004543bc`, read below) and then slot 124, which with the
  task still inactive lets every unit's target go and marks it (`+0x81`), resetting a unit's
  `+0x28c` on a tile **[gap: meaning]**. 1002 is the air's slot 88 (00442c2a): each available
  unit's goal queue cleared (and `+0x28c`, its flight time, zeroed outside a container), then
  the removal is posted. The removal itself (slot 26, 0044265a, the air transports' too) clears
  goals alone: a sub-group removed out of another state, as one posted while it was empty and
  joined since, leaves its airplanes their flight times (seen in NeoEE, 2026-12-24).
  4001 is slot 123 (004427cb): each member's `+0x78` = now and `+0x81` = 1, then for an active
  task slot 63 to the location. 6002 is the base slot 87; 10000 is slot 79
  (`MoveToLocationIfNotAdjacent` 00459c62: unless the units' position and the location differ
  by under two tiles in both coordinates, `IsAdjacentTo` 0047c59b, slot 63 to it). The air's
  slot 6 (`RetreatToNearestTown`) is `DoNothing_005248d4`.
- **The air's post** (`ChooseSubGroupPost_004543bc`, read 2026-11-28 in the decompilation and
  disassembly on `port/computer16`) **[sure]**. The strike region (`FUN_00455d09`): the target
  player's regions (`FUN_0045590b`), filtered by the air's slot 122
  (`BuildInfluenceLocations_00443899`: from the back, kept and pushed where the task player's
  influence at the region, `FUN_004446ef`, is not zero and slot 121, 00443050, holds: slot 120 not
  zero), then walked from the back into a multimap keyed by `FUN_0042dd02`, which returns the
  constant 0.0 for any region; equal keys keep insertion order, so the map's first is the first
  region in list order passing both tests. Found, the task is kind 2, active, at it; else the
  guard-post chain (`ChooseGuardPost_004769f7`, its draws as for land); else kind 8 at the
  sub-group's point (`+0xe4`). The post kind `+0x1d8` is not written. Then slot 5, one
  aggressiveness draw. Slot 120 (`IsAnyUnitNearTile_004429fa`, disassembled): the members'
  count, less one for each whose holder (`+0x1d8`, else its airport `+0x1d4`) stands on the map,
  whose stats' flight time `+0x130` and top speed `+0xac` are positive, and whose holder's
  squared distance to the tile (`FUN_004446ae`: `fld x; fisub`, extended) is not below the range
  squared, `n × 0.001f × speed × 0.9f` computed twice on the stack, multiplied and stored as
  `f32` (`jb` keeps a member nearer or unordered). A member with no holder always counts. The
  air's slot 113 (00443d3b): the task player's influence at the location's cell is not zero (the sea's vtables hold the same function,
  so its re-test and its 3011 are this too; only land keeps the base's 0045f234); it is
  kind 2's re-test (slot 77) and 3011 is its negation, so the air holds a strike region (4001,
  10000) while the target's influence stays and takes a new post when it is gone. An attack's air
  sub-group starts inactive, as land and sea do, and takes its post at its first update (state
  0's fall-through re-enters 0). Ported in `computer::air_strike` and `computer::groups`
  (`air_post`, `air_present`).
- **The air's conditions** **[sure]** (00443cd9): 1000 is slot 4; 1002, 2000 and 2003 are slot
  77; 2001 is slot 25 false and 2002 slot 77 false; the rest are the base's.
- **The air's kind 1 test** (slot 115, 00443d6c) **[sure, disassembled]**: until the wait
  `+0x1bc` passes the task holds, wherever the units stand; then one fraction against 0.65f
  (`DAT_00825500`): at or under it, or with any mode other than 1, a new wait `U(15, 180) s` and
  the task holds; else it ends. Kinds 10 (the area clear of the player's units, `FUN_004a0651`)
  and 11 (a passenger left) differ. The base's (0045f4f5) first checks the location object and
  slot 51 (the units at the location: its sub-sector or eight tiles), then the wait, then one
  fraction against 0.5 or a mode other than 0 and 1, and `U(10, 120) s`. So an air defence,
  in mode 2, draws twice whenever its wait has passed, and never ends.
- **The kind 1 dispatch** (slot 106, 0045e4f9) **[sure]**: kinds 1, 10, 11; active; not in
  3000; no route query pending and no legs (`+0x70`); then within eight tiles (squared under
  65) of the location unless already in 6002, or farther only from 2004.
- **The air's move** (slot 63, 00443271) **[sure for the skip, likely for the actions]**: an
  aircraft (`class+0x4b4` 3) off the map is set to action 8000 and given the goal; any other
  member already in actions 1000, 1002, 1003 or 1012..1015 is passed over; the rest take a
  location goal with action 1000 when an aircraft stands landed (`+0x238` zero, or its height at
  ground), else 8000. Slot 64 (0044355f) does the same for one unit.
- **The retreat** (slot 6, 00459de3, disassembled) **[sure]**: the units' position (slot 16 with
  its flag), the area record there (`GetAreaRecordAtTile`), and the player's
  `FindNearestOwnTown`: the town containing the position (the point itself), else the town
  whose nearest point (its slot 5) is closest. Unless the position is inside it
  (`FUN_0040dd2e`), (distance, town) goes into a map keyed by distance. The ally loop that
  follows (`player+0x888`, from the back, skipping null and the player) calls
  `FindNearestOwnTown` with ECX still the player's own (00459f06..00459f1e), so it can only add
  the same town again: **allies' towns are never taken**, an original bug; this note's 5.2.2 and
  the port had them. The map's first town's slot 8 (`EEAIArea::GetRandomPoint`, 004115b4: a
  point of its sparse point set from the synchronized generator, (0, 0) when empty) becomes the
  task's location, and slot 63 moves the units; with no entry (no town, or inside one), or a
  point off the map, the task turns inactive and the units go to a random point of their area.
- **The attack order** (slot 7, 00459ca3) **[sure]**: called by `UpdateTarget` with the new
  target and the point `FindBestTarget` left (only set for a firing spot reached through another
  sub-sector). A target inside a container (`+0x1d8`) is replaced by it and recorded (`+0x48`,
  referenced); for an available unit, action 2016, or 2004 when its class converts
  (`class+0x484`, the conversion chance, dbobjects `+0x23c` × 0.01), in which case a target whose
  class has `+0x609` (dbobjects byte 0x245, unread) is not ordered; then, with a point, a
  location goal goes **before** it with action 8000 (00459dc6 passes `OrderUnit` 1, the flag to
  keep the head, 005f05bd): the unit walks to the spot and then attacks. Until 2026-12-22 the
  port had the spot behind the attack (hunt seed 50001, tick 2966).
- **`OrderUnit` counts only an order taken** (0045cc16) **[sure, read in the disassembly]**: the
  think's count (`+0x2c`) goes up past the tests for hit points, a place on the map and the frozen
  flag (`+0x33b`), so a frozen member adds nothing. The count spreads every retarget time of the
  rest of the think, 100 ms an order (0046371e).
- **`OrderUnit` only pushes** (slot 57, 0045cbea, and the air's 00442ad8) **[sure]**: it calls
  `PushUnitGoal` and `SetAction` and never `ClearGoalQueue`, so an order replaces the goal at the
  head and the goals behind it stay (`computer::order_unit`). Every other caller of slot 57 in
  00442000..00464000 passes 0 or a zeroed register, but the two members' own
  `OrderUnitToPoint` (0045d55b, 0044ffee), which pass their argument on; `AddUnit` gives them 1
  (004598d4, 00459969), for a unit off the map, which 0045cbea refuses. The last rush pushes the
  same way (004757bc, 0047586f).
- **What the port does.** `groups::air` runs the air machine as read over the states the port
  enters (4001 is `HOLD`; 6006 and 1006 are never entered), `air_defence_holds` the air's kind 1
  test, `release_targets` slot 124, `move_to_location` slot 63 (the air's skip of flight actions
  1000, 1002, 1003, 1012..1015; every unit takes the move order otherwise), and
  `move_if_not_adjacent` slot 79; `dispatch` takes slot 106 as read; the base kind 1 test takes
  slot 51 (`stands_at`). `retreat` takes the player's own town only; its random points and
  draws are now ported (5.2.9, which corrects this item's slot 8 and "inside"). `order_unit_attack` replaces a passenger by its transport and orders only an
  available unit **[gap: `+0x609`]**. The air's post, its 1002 goal
  clearing and its landed-aircraft actions are not ported **[gap]**. `cargo battle`'s checksum
  did not move: its groups meet none of these paths in 600 ticks.

#### 5.2.8 State 0 again, the position and the task hand-over, read in the decompilation and disassembly

Read at 004491dd (land), 0044ed11 (sea), 00442dba (air), 00448f51 / 0045e6d1 (`SetState`),
00459b93 (`TakeTask`, disassembled) and 00446c51 (land's), 00461319, 00459478 / 00453c0d (the
sub-group's and group's constructors), 0045a524 (`GetPosition`), 0045f734, 004164ef, 0055ce7d
and 004447a1.

- **State 0 is entered again** **[sure]**. When none of state 0's tests moves a sub-group and
  the task's re-test (condition 1002) fails, every machine calls `SetState(0)` with the state it
  holds (land 004492b4, sea 0044f090, air 00443018), so the entry runs again: land lets an
  attached transport go and, with units and the task now inactive, takes a new region; the sea
  takes its post; the air lets its targets go (slot 124). Where condition 1002 holds, the
  dispatch (slot 110) runs and sets a state or none, without re-entering. Land's 1004 also
  returns to 0 when 1002 fails, which the port already did; the re-entry matters where both
  sub-sectors are null (1018 false).
- **Land's 0 entry** **[sure]** (00448f51): slot 121 (`ReleaseTransport`) first when a
  transport is attached (`+0x23c`), before the base's region.
- **The sea's state 0** **[sure as read]**: 1015 → 1000; 1020 → 1006; the dispatch; then an
  active task by its kind before any enemy: 7 and 12 → 6006, 1, 10 and 11 → 6002, 2 → 10000,
  4 → 6003, 5 → 6005, 8 → 6007; then 1008 → 3000, 3009 → 6007, 1002 holds, else 0 again.
  10000: 1008 → 3000; 3007 (an active kind 1, 10 or 11) → 6002; 3003 → 6006; 3011 → 0; else
  stays. Its entry is the base's slot 32 with 0 (0045bbb7, the move unless within ten tiles),
  so a sea region is reached through 10000, not through a state of its own. Condition 3011 only
  evaluates slot 113, and only slot 77 stores its answer in the active byte (0045f1a3), so a sea
  sub-group whose region is done goes 10000 → 0 → 10000 at every think, its task never re-tested
  **[sure as read]**. Every state the
  sea does not list returns to 0. The sea's 1020 is its slot 91 (0044f0c2): its slot 119 (0044e836)
  counts the members of unit kind 21 (`class+0x4cc`, the submarines), and the answer is yes for some but
  not all. 1006's entry (slot 31, 0045bb4c) posts the orders of kinds 2 and 7, so the submarines
  leave for a sub-group of their own (slot 37, 0045082a) and the rest goes back to 0 in the same
  update **[sure]** (`computer::sea_split`, 2026-12-12; the submarines' own slot 91 answers no, and the
  port's submarines always have a sub-group of their own, so nothing asks it there). The new
  sub-group's type is that of the first unit that leaves (00456e92, 00455986), 6 for submarines:
  they scan as submarines (00450ad1) and ships do not join them (`sea_split::own_place`,
  2026-12-20). A group still has one place for what its ships split off **[port]**.
- **The sea's slot 51** (`HasReachedPoint` 0044eb47) **[sure]**: the base's, then, for a point in
  a sub-sector not beside its own: yes where no sub-sector lies, and within thirty tiles (900
  squared) of one whose kind its first member cannot enter (slot 20's mask, 0045ad2f), so a fleet
  sent to a point ashore has reached it off the coast.
- **Never called for the sea** **[sure as searched]**: slot 50 (`CanReachLocation` 0044eade), asked
  only by land's region (00455ecf), and slot 94 (`QueueRouteQuery` 0044f143), asked only by land's
  slot 80 (00446ca1); the sea's slot 80 does nothing.
- **`TakeTask`** (slot 5, 00459b93) **[sure]**: the task copied in; when the task's player
  (`+0x11c`) has index 0 (`+0x45c`; a null player reads -1 and is left), it becomes
  `FUN_00461319` of the group (`+0x18c`, the constructor's argument): the player of the group's
  own task (the group's `EECPAGTask` at `+0x28`, its player at `+0x48`) **[likely for the
  task's offset in the group]**. Then an inactive task becomes kind 8, active, at `+0xe4`; the
  aggressiveness; and, with members and outside 2006, `SetState(0)` (slot 59 with the clock).
  Land's override (00446c51) runs slot 121 first outside 2006 when a transport is attached.
- **`GetPosition`** (slot 16, 0045a524) **[sure for the flow; likely for the flag `+0x82`]**:
  without members, or not forced and before `+0x1c0`, the cached `+0x178` (the point `+0xe8`
  when the cache is zero). Otherwise the members from the back, the available ones
  (`IsUnavailable_004447a1`: the unit's `+0x3c` zero or the member's `+0x82`) and, when none,
  all; each replaced by its container (`+0x1d8`); one off the map stands at its floored float
  position, and is skipped when both are 0.0. The first sets the rectangle `+0x74..+0x80`, the
  rest widen it (`FUN_004164ef`); its centre is `(high − low) / 2 + low` (`RectangleCenter`).
  The list's back (`FUN_0055ce7d`, the first member) is the first answer; unless it is on the
  centre, entries from the second-to-last down replace it when strictly nearer, stopping at one
  on the centre. The answer is cached for 5 s. Almost every caller passes the flag 0 (the
  scan, slot 51, the retreat, the rally, the distances); route planning and the sea's facing
  pass 1. The port's earlier stand-in took the member nearest the units' mean.
- **What the port does** (`computer::groups`): `Step::again` re-enters 0 for land, sea and air;
  land's 0 entry and `take_aggressiveness` (slot 5) release the ships; the sea's machine runs as
  above over kinds 1, 2 and 8, with 3003 and 1020 false; `active` re-tests kind 2 through slot
  113 for the sea as for land; `position` as read, without the cache **[gap]**, a garrisoned
  member at its own tile **[gap]**. The task's player is the group's enemy for every sub-group,
  which the fix-up gives tasks naming the world's slot **[likely the same in play: the tasks
  read name the target player or none]**. The retreat's random points are ported in 5.2.9.
  `cargo battle`'s checksum did not move: its groups reach none of these
  paths in 600 ticks. (Since ported: 5.2.9.)

#### 5.2.9 Point sets, town points and the retreat finished, read in the disassembly

Read at 100601c4 / 1005faf4 / 1005fac2 / 100600ed / 10060443 / 100602a8 (`Low-Level
Engine.dll`, `U2DSparseArrayPointContainer`), 004115b4 (`EEAIArea::GetRandomPoint`), 004a6da1
(`EETown::GetRandomPoint`), 004a69e3 (`EETown::AddTile`), 0040dd2e / 0040dda4 / 0040ddc6,
00416945 / 00416ba8 / 00417bb1 (the hull), 00411423 (area slot 5), 0055691a
(`FindNearestOwnTown`), 00419ae0 (a continent's points) and 00459de3 (the retreat), with the
vtables of `EETown` (00827da8), `EEAIContinent` (008261c0) and `U2DConvexHull<>` (00825ddc).

- **An area's parts** **[sure]**: `+0x04` the sparse point set (its point count at `+0x1c`),
  `+0x20` the hull, whose box `+0x34..+0x40` is y high, x low, x high, y low.
- **The sparse set** **[sure]** (`rts_engine::points`): an array of columns from x `+0x14`,
  each null or runs of consecutive y kept in order and merged. `Create` sizes the array to the
  points' x extent; `Insert` grows it to a point exactly, but drops a point at x 0 left of the
  array (`x < 1`). The draw: a column `U(0, columns − 1)`, retried up to sixteen times past null
  ones; a run `U(0, runs − 1)`; a y `U(first, last)`; each draw `generate() × span + low`
  truncated toward zero (`GetRandomIntegerBetween`, `_ftol`), not rounded as the game's own
  helpers do. Sixteen null columns give `operator[](0)`, the leftmost column's lowest point.
- **The nearest point** (area slot 5, 00411423, forwarding to `GetClosestPoint`) **[sure for
  the container, likely for the forwarding import]**: the point itself when held; else the
  nearest, ties to the highest x and then the lowest y (the list runs from high x down).
- **The hull** **[sure]**: rebuilt from each column's lowest and highest point by a Graham scan
  keeping strict left turns (00417bb1), so counter-clockwise, from the pivot: the lowest y, the
  highest x among those (00417a32), the rest sorted by their turn about it (`FUN_00419015`), the
  nearer of two in line with it dropped (`FUN_0041904a`, `CompactUnflaggedEntries` 00417ac6);
  fewer than three points are left as they are (`FUN_004172b6`). The start counts: the centroid
  sums the vertices from the last (`rts_engine::points`).
  Slot 11 (00416945), which an earlier reading took for a discarded convexity check, is the
  point test: inside when every edge `v[i−1] → v[i]` has the point on or left of it
  (`FUN_00416ba8`, exact); the box first (`FUN_0040dda4`). `FUN_0040dd2e`, the area's own test,
  wants the hull and the sparse set both, so a town's area holds only its buildings' tiles.
- **A town's points** **[sure for one tile a building, likely for which tile]**: `AddTile`
  inserts the building's tile (its slot 20 with (1, 1)); a tile outside the hull, or on one of
  its vertices, rebuilds the hull and re-creates the set (slot 2, `EEAIArea::AddPoint`). Merging
  inserts the other town's points without a rebuild.
- **`EETown::GetRandomPoint`** (slot 8, 004a6da1) **[sure]**: with a map, up to sixteen points
  `(x_low + U(0, x_high − x_low), y_low + U(0, y_high − y_low))` of the box (`FUN_005531c2`),
  stopping at one on the grid inside the hull; else the area's sparse draw (004115b4: none
  for an empty set, which gives (0, 0)). So the retreat's slot 8 on a town is this, not
  `EEAIArea::GetRandomPoint` as 5.2.7 had it.
- **A continent's points** **[sure]**: `FUN_00419ae0` gives a new `EEAIContinent` its flood's
  tiles through slot 2 (`Create`); its slot 8 is `EEAIArea::GetRandomPoint`. Nothing in play
  changes them **[likely]**.
- **`FindNearestOwnTown`** **[sure, disassembled]**: the player's towns from the back. A town
  whose hull holds the point returns at once, with the point. Otherwise the first town examined
  is kept, with its nearest point and distance; a later town nearer than that replaces only the
  point, not the town, and the distance is then measured from the new point to itself, 0, so
  nothing replaces it again. Two original bugs, kept; the retreat uses the town alone.
- **The retreat** (00459de3) **[sure]**: position; the area record there; the town; unless the
  town's area holds the position (on a building's tile), the town's slot 8. A point on the grid
  becomes the task's location and slot 63 moves the units. With no town, standing on its tile,
  or a point off the grid: the task turns inactive and, with an area record, slot 63 moves the
  units to the record's slot 8 through a location built for the call, the task's own unchanged.
  5.2.7's "inside the town" (taken by the port as within six tiles of its centre) was wrong.
- **What the port does.** `rts_engine::points` keeps the layout as a view (`Columns`), the draw,
  `first_point`, a sorted set (`Sorted`: contains, closest) and the hull (built by a monotone
  chain, the same closed region). `computer::towns::towns_with_points` gives each rebuilt town
  its tiles fresh, as `Create` would; `nearest_own_town`, `area_contains`, `random_point` and
  `area_random_point` (a continent's columns read from the map's labels) port the functions
  above, and `groups::retreat` the retreat. **[gap]**: the original's sets and hulls keep their
  history (an array wider than its points after a loss, a hull stale after a merge, the x 0
  drop), which the port's rebuilt towns do not; town membership stays the rebuilt stand-in of
  5.4.2. No state is added, so saves are unchanged; `cargo battle`'s checksum did not move (its
  groups never retreat in 600 ticks), nor its speed.

#### 5.2.10 Boarding that never finished, read again 2026-11-27

Read at 004491dd (Land's 8000 and 2005), 0044c6db (Land's conditions), 00447013 (slot 120,
condition 4007), 00448667 (slot 127, 4009), 00448cde (slot 130), 00447a2a (slot 123), 00447079
(`ReleaseTransport`) with 004470d5, the sea transport's `SetState` 0044fa00 and `UpdateState`
0044fb92, its conditions (slot 75 of vtable 008270f8, 004502cd, not in the export:
disassembled), 004500dc (condition 5005) and 0044fe53 (9003's entry), and the naval
rendezvous 006072e3.

- **Where it stalled** **[sure]**. Traced on Small Islands (seed 7, player 3): the sub-group
  gave each member its ship (`order_load`); the first order sent the ship to its rendezvous and
  set it meeting, and every later passenger was sent to where the ship stood then, not where it
  was going. They walked to an empty shore, stopped there still bound for the ship, and the ship
  waited at its point for them; the sub-group waited in 8000 for good (twelve of sixteen members
  stood so from the 60th minute to the end at 90). The original gives the ship one
  `EEUGLoadTransport` goal and each passenger a clone of it (`AddLoadUnits_00613277` adds later
  ones to it), so all walk to the one rendezvous (`notes/movement.md` 5.2). Ported: a passenger
  ordered aboard a ship already meeting takes the ship's own point (`World::meeting_point`).
- **The naval rendezvous** (006072e3) **[sure for the flow, likely for the helpers]**: with ship
  and passenger in one area, the base's point; else two points, the passenger's from its path
  toward the ship (`FUN_00609869`) and the ship's shore tile near it (`PickShoreTileNear_00609523`),
  then `FindUnloadTile_00608e7f`. The port gave the passenger the ship's water tile, which a
  passenger far from it could not path to: its walk was dropped at once and it stood bound for
  good. Ported: the passenger takes the tile beside the ship's point that it may stand on,
  nearest it (`World::shore_side`) **[likely: the two helpers are not read]**.
- **Land's 2005** **[sure as read]**: without the transport (4005) → 0; with the task's re-test
  (1002) or someone aboard (4004): condition 4007 (slot 120: slot 130's list of members the
  transport's class refuses, `CanTransport` through class slot 63, is empty) false, or every
  member aboard (4000, slot 123's count against the members), → 2006; else 4009 → 2005 again,
  whose entry re-issues the loads (slot 131); else 1008 → 3003; else it waits. Neither 1002 nor
  4004 → 0. Land's 8000 goes to 2005 once the transport has its ships (4008 is the transport's
  slot 4, the base's condition 1000). **Condition 4009** (slot 127): packing the members not
  aboard into the ships by room, one whose path is done and settled (`+0x8c`, `+0x33e`) beside a
  ship as still, whose goal is not an `EEUGLoadTransport`, holds it.
- **The sea transport's give-up** **[sure]**: in 8000 (every 2 s), its partner without units
  (4003, which is also its 1002) → 0; all aboard (4000) → 8001, which sets the partner to 2006;
  else condition 5005 (004500dc: a still ship with a load goal and a passenger within a tile of
  it whose two turned steps are both closed to it) → 9003 for 5 s, a move to a point drawn
  within ±5 tiles (`FUN_0041da0d(5, 1)`, two `RandomIntInRange`, y first), then 8000 again with
  the loads re-issued. `ReleaseTransport` (00447079) runs slot 119, clears `+0x23c` and, when
  the transport points back, `ReleaseCarrier`, and clears the crossing (`FUN_004470d5`). There
  is no other timer: a member that cannot reach the shore is ordered aboard again every update
  while the task holds.
- **The port until 2026-12-12** (5.2.26 replaces it): 8000 held 2005's tests: no ships → 0;
  neither the task's re-test nor anyone aboard → 0 with the ships let go; nobody still on the
  way → 2006 (the stand-in for 4007 and 4000: the port keeps no refused list, as its
  `can_carry` lacks the naval area test **[gap]**); a member bound for a ship, stopped with no
  goal or order (the port's passenger carries its load as a move, so the goal's cast reads as
  the move gone), beside that ship stopped too → the loads given again (4009, without the
  packing walk **[simplified]**); else wait. Not ported: the sea-transport sub-group, 5005 and
  9003 with their draws, 1008 → 3003 **[gap]**.
- **After it** **[sure]**: Small Islands' player 3 boards and lands its groups; one member
  standing in a pocket its path cannot leave is ordered aboard again each update and its group
  waits, as the original's 2005 would with a passenger whose walk fails.

#### 5.2.11 The guard post and a loaded game's personnel group, read 2026-11-27

Read in the decompilation and disassembly of `FUN_00454485`, `ChooseGuardPost_004769f7`,
`GetMostCommonArea` (0045c5f0), `PickRandomHostilePlayer_0047d99a` and `FUN_00453e10`, and
paired with the live draw traces of the parity harness (`notes/parity.md` 7.13, trace19 draws
336 to 346) **[sure for the order of the draws]**.

- **The land post** (`FUN_00454485`, state 0's entry with units and no task): only while the
  sub-group's post `+0x1d8` is 0 or 2 is an enemy region sought, and
  `BestInfluenceRegionToAttack` (00455ecf) answers nothing at once when the group has an area
  (`+0x68`). A region found is taken (slot 5, an aggressiveness draw) and re-tested (slot 77);
  holding, it is kept and the post is 2. Otherwise the post becomes 0 and the guard post is
  asked; failing that, a group with an area takes a random point of its area record (slot 8,
  kind 1); failing that, kind 8 at the sub-group's point (`+0xe4`, checked on the map). The final
  task is taken through slot 5 again.
- **The guard post** (004769f7), each step only while no post is taken, every post kind 1 and
  active: a fraction against attribute 71's third (slot 44, `+0xbf0`), which, passing, lets
  the town search ignore the area; the most common area of the units (slot 46: counts per area
  id, area 0 left out, the lowest id among the most counted); with attacks recorded by the
  combat manager (`+0x14`, records of 0x34 bytes, which only the scenario's Modify AI Military
  Target fills, 6.3), a fraction against `max(0.9, 0.05 n + 0.5)` for a post at one
  (`FUN_00470160`); the sub-group's post kinds (`+0x24`): kind 4 a fraction
  against 0.8, kind 3 against 0.45; a fraction against 0.35 for a post on the area record's list
  at `+0xac` (`FUN_0047a519` its count, entries within 35 tiles); a fraction against attribute
  70's third (slot 42, `+0xbf8`) for one on its list at `+0xa0` (`FUN_0047a531`), the neighbours
  in a group of an area; a fraction against attribute 73's third (slot 45, `+0xc28`) for the most
  threatened town (`FindMostThreatenedTown` 004761b8, the area as its filter unless the first
  draw passed): a random point of the town, mode 1, post 3; with still none, one more fraction,
  unused, and slot 43 (attribute 72's third, read and dropped); then the area record at
  `DAT_00917c08[area]`, a random point of its tiles (`EEAIArea::GetRandomPoint` 004115b4),
  post 1. Slots 42 to 45 read the player's copies of attributes 70, 72, 71 and 73
  (`Initialize` 00431697 at 00431a3c..00431adb), each its third.
- **A loaded game's personnel** (`FUN_00450e07` → `FUN_00453e10`, 7.10 of the parity notes):
  the new group takes the unit's AI area (`+0x68`), then asks for an enemy
  (`PickRandomHostilePlayer`, the players whose `+0x9e4` stance word is non-zero, one draw when
  any, the world's player with none); the live trace has no draw there **[likely: the stances
  are not yet set]**. The land sub-group's task is kind 1 at the town's random point, active.

Ported in `computer::groups` (`region`, `guard_post`, `most_common_area`, `threatened_town`,
`take_guard`; `Group::area`, `SubGroup::post`) and `game::computer_restart`; the task
list's post since 2026-11-28 (`computer::tasks`, 6.3). Stand-ins: the port keeps neither area
list, so those posts are never taken, though their draws are made **[gap]**; the threatened town
is the defence's simplified threat **[simplified]**.

**The post kinds are the movement tags, read 2026-12-03** **[sure]**: the sub-group's `+0x20`
vector (begin `+0x24`) is filled only by slot 103 (`TagMovementTypes` 0045e148, run by slot 96
whenever the derived state is refreshed): cleared, then, counting the members (`+0x54`) from the
last whose class allowance table (slot 10, written as a player word and 17 kind bytes) has kind
4 (forest) and kind 3 (cliff), 4 pushed when every member walks forests and 3 when every member
walks cliffs; an empty sub-group gets both. So the guard post's 0.8 draw (`DAT_008254fc`) is
made for an all-forest sub-group (EE's infantry), and its post comes from the area record's
`+0x88` list (`FUN_00477c93`, entries within 35 tiles of the sub-group's position, `0x4c9`, a
`U(0, n − 1)` pick, post 3); the 0.45 draw (`DAT_008254d8`) for an all-cliff one, its post from
`FUN_0042559f` on the record's `+0xda` (post 10). The tag 4 search stops at the first 4 found
(the `break`), then the tag 3 search runs while no post is taken. Ported in
`computer::groups::movement_tags` (computed from the members when the guard post asks, not
cached) with both draws; the lists are not kept, so neither post is taken **[gap]**.

#### 5.2.12 State 6006 and the tasks at a unit (kinds 7 and 12), read in the disassembly (2026-11-28)

Read at 004491dd (land), 0044ed11 / 0044ec06 / 0044f201 (sea), 00442dba / 00442cf5 (air),
0045e6d1 / 0045e888 (base), 0045edf6 (the dispatch), 0045e59c (slot 108), 0045ec4e (slot 100),
0045f1a3 (slot 77), and slot 117 in the binary (base 0045f6f5, sea 0044f403; neither is in the
export) **[sure unless tagged]**.

- **The kinds.** Kind 7 is a task at a unit (Modify AI Military Target's, 6.3, and the
  launcher's wonder branch, 5.1.1); kind 12 is `AttackEnemyWonder`'s. A sub-group handed either
  keeps it as it is: the kind, the mode, the location (the target's tile at the hand-over) and
  the target `+0x118`. Its point `+0xe4` is not touched.
- **The dispatch** (slot 110, kinds 7 and 12 → slot 108, `IsFarFromTaskTarget`): an active task,
  a route query held and done (`FUN_0044e57e` answering no: 0045e5cb `call`, `test al, al`, and
  out with no when it is not zero, the other way round from slots 105 and 106, which want no
  query pending) and no legs (`+0x70`); then the target's tile read
  raw (`FUN_0047c859`: `+0x1c`, `+0x20`, so -10000 for a unit off the map); (0, 0), or a squared
  distance from the task's location (`+0x104`) of at least 0x40, enters 6006. So a target still
  on the tile it was given at is not chased until it moves eight tiles, and a sub-group that
  holds no route (the air, the sea, land that had none to walk) is not chased for at all from
  here: the sea enters 6006 from state 0 by the kind alone.
- **6006's entry** (every type: the base `SetState` calls slot 100, `ArmRetargetWait`): the
  retarget wait `+0x1b4` = now + `U(15000, 70000)` (drawn first, target or none); with a target,
  the location becomes its tile, or its container's (`+0x1d8`) when it is inside one, a unit off
  the map taking its floored float position; and when the location lies on the map
  (`FUN_0040dd00`) slot 63 sends the units there.
- **6006's exits.** Land: enemy fighters (1008) → 3000; condition 3004 (false in the base,
  which land, sea and air keep) would re-enter 6006; the re-test (1002) failing → 0; condition
  1018 → 1004; else it stays. Air: 3004; 1002 failing → 0; 1018 → 4001. Sea: 1008 → 3000; 3004;
  1002 holding stays, else 0. The sea's state 0 also enters 6006 for an active kind 7 or 12 by
  its kind, after the dispatch, and its 10000 does for condition 3003 (0045e888: an active kind
  7 with a target, kind 12 excluded) after 3007 (the sea's own 0044f201: an active kind 1, 10
  or 11).
- **The re-test** (slot 77 → slot 117 for kinds 7 and 12): the base's holds while the target
  has hit points (`+0x3c` above 0); the sea's also wants mode 3, or else the retarget wait to
  have passed (`setb`: `+0x1b4` below the time).

Ported in `computer::groups` (`PURSUE`, `target_moved`, `pursue`, `target_lives`; the
sub-group's `retarget_ms`, saved and hashed: save version 159). The launcher's wonder branch,
the wonder attack and the trigger's tasks no longer march (kind 8) on their target. The port
keeps no container for a garrisoned unit, so a target held off the map outside a transport
stands at its own position **[gap]**.

#### 5.2.13 The sea's own defence re-test and the influence grid, read in the disassembly (2026-11-28)

**The sea's slot 115** (`EECPASGSea::IsKind1TaskActive` 0044f23e) **[sure]**: until its wait
`+0x1bc` has passed (`now <= wait`) the task holds, wherever the units stand, with no draw. Then
by kind. 10: a location off the map ends it; else it holds while `FUN_004a0651(player, box, 0)`
finds influence of the players the sub-group's player is hostile to in the cells from two below
to two above the location's cell on each axis (the low corner held at 0). 11: a wait
`U(5000, 35000)` is drawn first; it holds while the target has hit points. Any other kind: one
fraction (`URandom` at `DAT_00919774 + 0x18`) at or under 0.35f (`DAT_008254d4`), or a mode other
than 0 and 1, holds it. Holding past kinds 10 and 1, a new wait `U(5000, 35000)` is drawn. The
port's sea took the base's test before (its arrival test, 0.5 and `U(10, 120) s`).

**The influence grid** (`EEInfluenceTable`, `DAT_00918e20`) **[sure for the structure and the
updates]**. `FUN_004a028d` builds an `RTSRegionTable` of
cells nine tiles on a side (`FUN_004a07c9(map, 9)`: `side / 9` rounded up on each axis), each
cell an array of per-player values by player index and one more for all players (the table's
`+0x18`, the player count). `EEUnit::SetTile` (00616f9d, calls at 00617120 and 006171f7) moves a
unit's class threat value (`class+0x540`) from its old tile's cell (`FUN_004a056b`: both its
owner's entry and the all-players entry, each held at 0) to its new one's (`FUN_004a04fd`), for
a class whose value is not zero; the player's slot 14 (`ReleaseUnitAndInfluence_00559db2`, in
the computer, human and base player vtables at 008264f8, 00827b7c, 0082d174) takes it out, and
`RelistUnitsAfterRestore_005313d6` puts every unit back after a restore. `FUN_0048082c` reads a
player's value at a cell (0 off the grid); `FUN_004a0651` sums the hostile players' (from slot
1 with the flag clear, the asker's stance word `+0x9e4` toward each not zero) over a box.

The port keeps no grid (`computer::influence`): its readers sum the threat values of the units
in the cells, which is what the grid holds for every unit on the map. A dead unit counts until
its player deletes it (slot 14 from `DeleteQueuedUnits` 0055f947, once its Dead action is over):
until 2026-12-20 the port stopped counting it at its death. Read so far: the sea's kind 10 re-test, and since `port/computer12` the kind 2 dispatch (slot 105,
`CanDispatchKind2`, base 0045e25a and land 0044c4e9, read in the decompilation **[sure]**: an
active kind 2 task, no route query pending, no legs; the position (slot 18) within eight tiles of
the location, squared below 0x41, or the state 2004, which land also wants with no landing point
`+0x22c`, `+0x230`; then `InfluenceValueAtPoint_004446ef` of the task's player (`+0x11c`,
`GetTaskPlayer` 004447b7) at the location's cell not zero, and the location's tile area
(`GetTileAreaId_00412f4c`) equal to slot 46's most common area: a region its enemy has left is not
arrived at), and since `port/computer13` the region scores (`FUN_0047d5c4`, 5.3). Still
unported readers: the resource sites' threat test (`004660b9`) and the air's slot 113
(`004446ef`).

#### 5.2.14 The sea's guard post, read in the disassembly (2026-11-28)

`ChooseSeaGuardPost_0045462a`, the sea branch of `ChooseSubGroupPostByKind_004564fb`, read with
0047d11c (`CollectFlaggedPlayerUnitsInArea`), 00425541 (`CollectAdjacentIds`), 004115b4
(`EEAIArea::GetRandomPoint`) and 00441fb3 (the task's constructor) **[sure]**:

- Its first test, `FUN_00456069`, clears the location and answers false: nothing is taken.
- **The enemy's ships.** One fraction (`URandom::Generate` on the stack, `fcomp`) **not above**
  0.25 (`DAT_00825450`, `ja` skips) looks for them. The sub-group's most common area (slot 46) is
  searched for the units of the group's target player (`+0x48`; the commander's file on it,
  `+0x44`, gives the player): its unit list (`+0x450`) from the head, each with a complex part
  (`+0x30`), hit points (`+0x3c`), a class that may enter deep water (`+0x5d7`), a tile on the map
  and, with an area given, that area. With none, the area's adjacency row (`+0xfc`, listed
  from the last id down) is walked from the back, so from the lowest id, to the first water area (record `+0xd8` 2), and its ships are searched
  instead (only that one). With ships, `U(0, n − 1)` picks one: a kind 7 task (go after it) at its
  tile (`+0x1c`, `+0x20`), its target set (`EECPAGTask::SetTargetUnit`). The list holds the
  player's projectiles too, so a shell in flight over the area is one of the ships (hunted game
  40009, tick 3409: NeoEE listed one before four ships, and drew another post).
- **Otherwise.** One more fraction, compared with 1.0 (`DAT_008254dc`, never refusing). With
  tasks on the combat manager's list (`+0x14`, 0x34 bytes each), a fraction under
  `max(0.9, 0.05 n + 0.5)` stored as `f32` asks `ChooseRandomTaskInRegion(out, 0, 1, area)`.
  Failing that (or with no tasks) the area's record (`GetAreaRecordById_0042c48a`; none, nothing):
  a water area is held at a random point of its own (kind 1, the location's area its `+0x60`,
  one `GetRandomPoint` draw); another area has its neighbours walked from the back, and **every**
  water neighbour takes the post in turn with its own random point (there is no break), so the
  highest id's point is the one kept (corrected 2026-12-22: the port walked both from the highest
  id) and each water neighbour costs a draw.
- With nothing, kind 8 at the sub-group's point (`+0xe4`). The task (mode 0, as constructed) is
  handed over through slot 5 once. The post kind `+0x1d8` is not touched.

Ported in `computer::sea_post` (with `groups::sea_post`), replacing the stand-in that sent the
sea sub-group to the attack's point. Stand-ins: a unit's complex part is not modelled, so every
unit on the list counts; at most 256 ships are listed.

#### 5.2.15 Making an attack group, read in the decompilation and disassembly (2026-12-03)

Read at 00450f36 (`CreateAttackGroup`, disassembled: Ghidra lost the strategy's fields),
00456077 (`GatherUnits`), 00494f0d (`SelectUnits`), 00493494 (the criteria), 00455251,
00454c70 (`AttackGroupCreatePersonnelRequests`), 00459980 (slot 2), 00482f68, 00481caa,
004825ba / 0048260c (the fill), 0048166a, 00484d5a, 0048294d (the personnel's update) and
004518a2. Ported in `game::computer::attack_group` and `selector::select_group` **[sure for the
flow and the order of draws]**:

- **The strategy.** On the stack: an `EECPCombatStrategy` (reset by 00473ca7) with favorites on
  (`+0x40 = 1`) and the mission kind (`+0x3c`, the argument, or 3), and its criteria (0x28 bytes,
  kind at `+0x24`, built by 0045182d / 0045185d): kind 2 then kind 0, or one kind 3 for mission
  kind 3. The pool of units at hand handed to `GatherUnits` is an empty vector, so the counter
  picks never take a unit at hand. A new `EECPAttackGroup` (0x6c bytes, 00453c0d, its id from
  the combat manager's counter `+0x58`) copies the task at `+0x28` (`FUN_004421fd`).
- **The selection** (`SelectUnits`, 4.4): the buildable map, the files' refresh, the size, the
  shares, the mission's prune of the buildable map (`FUN_00496134`, no draws: an attack keeps the
  classes for attacks, `+0x615`, a defence or raid those for raids, `+0x616`, and transports
  always; ported 2026-12-12 as `Buildable::pruned`), the moves, the criteria in order (the casters reading the
  land count after the split), the favorites of air, sea **and land** (`FUN_00492faa`), then
  `FUN_00494e6c` (no draws). The classes are appended in that order. The land favorite is the
  player's when it is a land class it can train, else one draw over the land candidates the
  favorite screen passes. `FUN_0045720d` follows when the game allows unit improvements
  (`DAT_00918e9b`, the world's `+0xb9b`, on by default), activity 8 (the combat manager's
  `+0x62`) is on and the difficulty is above easy (`+0xba4`); read 2026-12-03 in the
  disassembly (0045720d..00457534) **[sure]**: the selection's classes, one entry a unit,
  in order, then each unit at hand's class (none here), shuffled (`FUN_00440311`, the same
  `random_shuffle` as `FUN_00486c58`). It means to list each class once, but looks for it in the
  stats' vector (`ebp-0x38`, empty then) and not in the classes' (`ebp-0x48`), so a class comes
  once a unit; until 2026-12-21 the port listed it once, and a deathmatch of hard computers
  parted in its first tick (NeoEE drew 91 times there, 19 for each force of twenty; the port
  28). For each of the first attribute 46 (`+0xd84`, first
  value), the stats 0 to 15 `CanBuyUpgrade(class, stat, 0)` (00555575) passes, shuffled; for
  the first attribute 47 (`+0xd80`) of those, the `i`-th tried `i + 1` times, each time it is
  still buyable paid (player slot 44, 0055bf4a) and applied at once (`FUN_0055c0e0(class, stat,
  0)`: the 0 is the sell flag clear, so one level up), with no queue or time. Ported in
  `computer::improvements`.
- **The sub-groups** (`FUN_00455251`). Unless the task's kind is 1, 7 or 10 to 12, the task's
  player's regions are listed (`FUN_0047d258`, `computer::attack_regions`); with none, no
  sub-group is made, and with any, a task failing `FUN_0044e547` takes its location from the
  file (`FUN_0047c4e8`) **[gap]**. `FUN_00454c70` walks the classes from the back into a map by
  sub-group type (`FUN_00455986`: land 0, sea 1, air 2, then the special types 3 to 8), makes
  the sub-groups in the map's order, each with slot 2's request, and hands an active task over
  (slots 60 and 5). Mission kinds 0 and 4 set the sub-group's `+0x1d8` to 2, kinds 1 and 5 to 1.
  A region's score (0047d5c4) asks the influence grid, which holds a unit only from the end of
  the tick that makes it, so one made in the tick of the choice adds nothing **[sure]**. Until
  2026-12-22 the port summed the units themselves and counted it: in the emulator's mixed game
  5010 a unit made at tick 10,893 moved a region off the end of the list, and a helicopter flew
  to another goal than NeoEE's.
- **The request** (`FUN_00482f68`, `FUN_00481caa`): a slot `{0, class, -1, 0}` per class, pushed
  from the back of the type's vector, so the slots are in the selection's order; an expiry
  `+0x34` ten minutes on, five when the combat manager's `+0x61` is set (slot 2). It is filled at
  once (`FUN_0048260c`): the slots from the back; a class slot looks its class up in the
  personnel's pool (`+0x4`, a multimap by object id); with a unit there the slot takes it
  (`FUN_0048166a`: the slot's unit, its byte `+0xc` set, the filled count `+0x38` raised and the
  share `+0x24` recomputed) and the pool lets it go; with none, a slot not yet marked orders one
  unit from the unit manager (`FUN_00483a2b` → `RequestUnits` 0048fb70 with a count of 1) and is
  marked. The share is then recomputed (`FUN_00484d5a`).
- **Kept or deleted** (`FUN_004518a2`): a group with no sub-group (`+0x6a` set by
  `GatherUnits`) is deleted; otherwise it joins the commander's list.
- **The lapse** (`FUN_0048294d`, every 30 s): a request whose expiry has passed closes its open
  slots (`CloseUnfilledSlots` 0048199a, which cancels the units ordered for the request's town
  and area, `CancelUnitRequests` 0048eb80) and is dropped when `FUN_00484d94` says so.

The air's request is kept like the others' (since 2026-12-12; before, its units joined at once,
with no draws, and the units ordered for it never came): a new air sub-group goes 0 → 1000 →
0, whose entry's slot 124 (00442b2b) takes the request in through the air's own slot 85
(004426cc: a personality drawn for each unit, then slot 102's draws, 00443952), and the post is
taken as 0 is entered once more. While a request is held at the entry nobody's flight time ends.

The port's stand-ins: the pool and the offer are 5.2.16's; units ordered for a request join
in the order they came, where the original takes the slots from the back (the ones at hand, then
the classes' in their slots' order) **[gap]**; a sub-group holds at most 16 slots; and a
rally (1001) releases a request with slots still open without cancelling their orders
**[gap]**.

Read again 2026-12-03 (`port/computer24`), at 00454c70 and 00455251 in the disassembly, the
sub-group classes' vtables (land 00826ca8, sea 00826f10, air 00826610) and every caller
**[sure]**:

- **The task's hand-over.** `FUN_00454c70` copies the group's task (`+0x28`; its location is
  `+0x2c`, its kind `+0x50`). For a kind other than 1, 7 and 10 to 12 whose location names a
  point or a unit, the copy becomes kind 2, active, at that location (`FUN_0047c63c` first
  resolves a unit's position when the copy's point is zero). No caller ported names one: the
  launcher's and the epoch attack's tasks name only the player, so `FUN_00455251` resets the
  location (`FUN_0047c4e8`, a zero `EECPILocation`) and the copy stays inactive. Each
  sub-group, made land, sea, air, takes the strategy's post (`+0x1d8`: mission kinds 0 and 4
  give 2, a region; 1 and 5 give 1, an area), its request (slot 2: land 00459980, sea and air
  00444d9c, which differ only in the town branch) and, when slot 60 accepts the copy, slot 5
  with it (its aggressiveness drawn then). Slot 60 is the active byte for land and air
  (0045eb9b); the sea's (0044f0e8) also refuses an active kind 1 whose location is in no water
  area (`GetAreaRecordAtTile`, kind 2). The air's slot 5 (00442368) is 00459b93 and then sets
  each member's `+0x81`.
- **The callers.** `CreateAttackGroup(task, 0)`: the launcher (kind 0, inactive; its wonder
  branch kind 7, mode 3, active, at the wonder), `RespondToAttack` (kind 10, mode 2, active, at
  the tile), `AttackEnemyWonder` (kind 12, mode 3, active, at the wonder, one or five times).
  `CreateAttackGroup(task, 1)`: `DefendWonder` (kind 11, mode 2, active, at the wonder, naming a
  hostile player drawn) and `Raid` (0047462a: a hostile player drawn, none making nothing; the
  room asked again; kind 1, mode 1, inactive, at no location; then every sub-group's `+0x1d8`
  set to 1, which mission 1 already gave). `CreateGroupFromStrategy` (0045106c, the same body
  with a strategy given): the new-epoch attack (00470e16: mission 1, favorites on, kinds 2 then
  0, its task the constructor's, kind 0 inactive naming the player; and the Cruisers' strategy,
  mission 1, favorites off, its size preset to `U(1, 4)`, one kind 3 criterion naming class
  0xa3) and the naval top-up (004779fa, mission 5, not moved yet).
- **The selection by mission.** The size's draw (`FUN_00495569`) is made whatever the strategy:
  attribute 87's range for mission kinds 1 and 5, 13's otherwise, attribute 11 only for kinds 0
  and 4; a preset size (`+0x28`) then stands. The casters' chances (5.6.0) are drawn for every
  mission; the mission test then lets kind 1 take a class with `ai_raid_use`. A kind 3
  criterion (`AllocateAlreadyDefinedUnits` 004929ab) appends its class `size` times when the
  pool or the buildable map holds it, each taking a place of its movement type (floored at 0);
  no draws.

All of these now make their groups through `computer::attack_group` (`create_attack_group`,
`create_group_from_strategy`), with `selector::Strategy`. A mission kind 1 group is the port's
`Mission::Defend` (counted by the defence room). With nobody hostile, the answer's and the wonder
defence's task names no player; the port's names the world's slot **[port]**. The epoch
attack's and the raid's sub-groups, posted to an area, take a guard post after their rally
(`groups::region`). The town guard (004753a9) makes its group through
`CreateGroupFromStrategy` too since `port/computer30` (5.4, "Sending the group").

#### 5.2.16 The personnel's pool, read in the decompilation and disassembly (2026-12-03)

Read at 00483c59 (`AddNewUnitToPool`), 00482aba, 0048166a, 0048260c (the fill), 0048199a
(`CloseUnfilledSlots`), 00481857 and 00482908 (a request's deletion), 0048294d (the 30 s
update), 00483ccb (`RemoveUnit`), 00483a4d, 00482425, 00482520, 00450e07, 00471f29,
004707d8, 0043f7cd (`OnUnitCreated`), 0045b4fb, 00472037, 004716d1 / 00483114 and 00483a2b.
Ported in `game::computer::personnel` **[sure for what is listed as ported]**:

- **The explorers' requests** (2026-12-20): the exploration manager's (`+0x18`) are made by
  `FUN_00482f68` in the same list as the sub-groups', filled from the pool as they are made, then
  by the units offered, oldest request first, and closed by the same ten minutes
  (`Pool::explore_requests`).
- **The pool** (`EECPPersonnel+0x4`): a multimap from the class's object id (`+0x4b8`) to the
  unit, so sorted by class and, within a class, in the order the units came. `+0x1c` is a
  second set, of unit ids, which `FUN_00482425` files every unit it handles into and the
  loaded game's restart walks (`FUN_00482520`); the port keeps only the first.
- **`AddNewUnitToPool`** (00483c59), outside a load: the unit is offered to the requests
  (`FUN_00482aba`: the list `+0x14` from its front, the order they were made, skipping a
  request whose share `+0x24` is 1.0; `FUN_0048166a` takes it into the request's last open
  slot of its class, its id slots first); taken by none, its count `+0x4` is raised, an
  aircraft's flight time refilled from its class (`+0x130`), and it is inserted. Then, in any
  case, `FUN_00482425`: with the AI active (`+0xef9`), the game running (`0x918e97`), the
  continent manager's areas made, a class not of unit kinds 16 to 18 or 29 (`FUN_00482a7a`),
  no special sub-group taking it (`FUN_00470652`), the player still in (`+0x467`) and no call in
  progress (`+0x34`), the unit is tagged 0x46cd5 and put in an area group (`FUN_00450e07`;
  with the continent manager's byte `+0x130` set, tagged 0x46cd0 instead); otherwise tagged
  0x46cd2. Either way its id goes into the set at `+0x1c` **[sure]**. Not ported **[gap]**.
- **Who gains units.** `AddNewUnitToPool` is called by a request's deletion (`FUN_00481857`:
  its units with hit points, from the last), by the conversion pass (`FUN_00483114`, from
  `FUN_004716d1`: a fighter that changed to this player) and by `FUN_00471f29`, which
  `OnUnitCreated` (0043f7cd) calls only for a unit whose hold `+0x341` is set (cleared first)
  and that is a mobile fighter (`IsMobileMilitaryUnit_004707d8`: not held, a fighting class,
  a class, hit points, no chain `+0x1cc`, a speed above 0). `FUN_00483a4d` (the same, after
  asking that the unit is the player's, not held, and the player not out) is called by a
  disbanding sub-group for each member from the first (`FUN_0045b4fb` lists them from the back,
  then walks that list from its back; probed in NeoEE, mixed game 314, tick 6,959: ships 87 and
  9e went back in that order, and the next landing took the first), after closing and deleting its
  request, by `FUN_00472037` (a unit taken out of the groups) and by the
  explorers' update (`FUN_0047b395`). A freshly trained unit is in none of these: the fill's
  order (`FUN_00483a2b` → `RequestUnits(class, 1, group, region)`) carries the request's group
  (`+0x2c`, `FUN_00481c6b`), and how the made unit reaches its request is not read **[gap]**.
- **The fill** (`FUN_0048260c`): the slots from the back; a class slot whose unit is empty
  looks its class up (`find`, the lower bound): found, `FUN_0048166a` takes the unit and it
  leaves the pool; not found and not marked (`+0xc`), one unit is ordered and the slot marked.
  An id slot (a unit at hand) walks the whole pool for that unit, else finds the unit, takes
  it off every other request (`FUN_0048375a`) and takes it, else erases the slot.
- **`CloseUnfilledSlots`** (0048199a): every slot with no unit and a class, from the back, is
  cancelled with the unit manager (`CancelUnitRequests`, `computer::cancel`), marked or not,
  and erased; the share becomes 1.0. The update (0048294d) closes each request past its
  expiry `+0x34` and deletes it when no slot is left. A sub-group's `Disband` (0045b4fb) closes
  the open slots of a request it still holds too (0045b534), before its units go back. The
  second cancel's group and region are those of the entry `GatherUnits` (0048f18f) meets, which
  walks only the epochs from the tree's starting one (`+0x4e8`) to its highest (`+0x4ec`): with
  the class's epoch outside them they are zeros.
- **`RemoveUnit`** (00483ccb): erased from the pool, else from every request.

The port: the pool is kept per player beside the computer players' state (saved, version
202); a request carries its place in the personnel's list (`SubGroup::sequence`); the fill,
the offer, the lapse's closing (every open slot, as `CloseUnfilledSlots` does), the death's
erase, the island expansion's look-up and a disbanding sub-group's hand-back (its request's
units, then its members) are the original's. Stand-ins: the units the original's personnel
gains only through paths not ported (conversion, `FUN_00472037`, the explorers, a held unit
made again) never reach the pool **[gap]**; a mobile fighter a computer player makes is
offered to its requests as `AddNewUnitToPool` would, but not pooled, standing in for the unit
manager's hand-over **[port]**; a pooled unit is taken whatever holds it and whether it lives or not (1.6); the pool holds 4,096 units (`personnel::POOL_MAX`; 512 until 2026-12-23) **[port]**; `FUN_00482425`'s area groups
are not made **[gap]**, though they are made in live play too, not only at a loaded game's
restart. **Corrected by 5.2.17:** a freshly made fighter is pooled (slot 48), and conversion and
the explorers' hand-back are ported; `FUN_00482425` files the unit into `+0x1c` only when it
does not make an area group.

#### 5.2.17 How a made unit reaches the personnel, and the pool's other feeders (2026-12-03)

Read in the disassembly at 0043f702..0043f733 (a function Ghidra left out of the export),
00471f29, 00482425 (disassembled at 00482425..0048251d), 00483c59, 00483114, 004716d1,
0043d7cc, 0046f4c1, 00450dc2, 00453cf1, 0048206e, 00482344, 00472037, 00451684, 00482f68,
00483038, 0047b395 (at its explorer retirement), 0048fb70 and 0049014f, and the computer
player's vtable (the word at file offset 0x425388 is slot 50, 0043f7cd) **[sure]**:

- **Slot 48 is the hand-over.** `EEComputerPlayer`'s slot 48 (0043f702) calls the base's
  (`EEPlayer` 0055c315, a finished unit counted and a building added to its towns), then, with
  the AI active (`+0xef9`), the unit manager's `ChooseRally` (0046e0b9, `[this+0xb90]`) and the
  combat manager's `FUN_00471f29` (`[this+0xb8c]`). That one, for a unit with a game object
  (`+0x30`), outside a load (`DAT_00918e98`), with the AI active and a mobile fighter
  (`IsMobileMilitaryUnit_004707d8`), returns early only when the physics' queued swaps
  (`DAT_00919774+0xec`, eight-byte pairs) name the unit (`AttackPairRelation_00546478`), and
  otherwise calls `AddNewUnitToPool`. So every fighter a computer player trains is offered to
  the requests and, taken by none, pooled; the order the fill gave (`RequestUnits(class, 1,
  group, region)`) carries no request: its third word is an AI area id (`FUN_00481c6b`: the
  area at the request's point, `+0x74`), and `TrainRequest_0049014f` uses it only to pick a
  producer in that area (`FUN_005ecb95`, the producer's nearest area), else one in the region
  (`+0xda`). The port carries the group's town or area so since `port/computer42`
  (`attack_group::request_place`, `training::train_request`). Slot 50 (0043f7cd), named
  `OnUnitCreated`, runs as a unit goes idle, and reaches `FUN_00471f29` only for a held unit
  (`+0x341`), which it clears first. Ported: `World::personnel_gained`, called as a placed unit
  joins its lists.
- **`FUN_00482425`** sets the busy byte `+0x34`, and, with the continent manager's byte clear
  (`DAT_00917cf8`, 0x917bc8 `+0x130`), tags the unit 0x46cd5 and calls `FUN_00450e07` on the
  combat manager's `+0x48` (the attack commander); with the byte set it tags 0x46cd0 and files
  the unit's id into the set `+0x1c` (`TreeInsertUnique_00505007`). When a test fails it tags
  0x46cd2 and files the id. The area group path files nothing. Not ported **[gap]**: it needs
  `FUN_00450e07` (the groups of the unit's area from the last, each with room, through
  `FUN_00453e10`; else a new group of the area) and `FUN_00453e10` whole: a sub-group of the
  unit's type (5.2.18) with fewer than ten units takes it (slot 1, `AddUnit` 0045973a, whose
  personality draws six fractions); else the group draws its enemy (`PickRandomHostilePlayer`),
  makes a sub-group of the type (land 00446ad5, sea 0044e774, air 004422a5, helicopter 00446535,
  submarine 004506e8; types 3 and 4 make none) and adds the unit. A type other than 0, 5 and 8
  (`+0x1d4`) takes the area record's point (kind 1, `DAT_00917c08[area]`, slot 8); for those
  three one fraction (`URandomGenerateThunk_004446a5`): under 0.65, with towns (`+2000`), the
  town of the unit's area (`+0x70`) gives a kind 5 task at its point; at or over it, the
  adjacent areas (`FUN_00425834`), with any, are sorted by distance and the nearest gives a
  kind 2 task, and with none the towns are tried; failing all, the area record's point. The
  task is taken through slot 5. The port has the loaded game's restart
  only (`crate::computer_restart`, off-limits to this lane), which keeps one land sub-group and
  drops the personality; a live port needs the personality kept per member, the other types
  and the location branches.
- **The 30 s update's placement.** `FUN_0048294d` also walks the pool, collecting each unit
  (dropping null entries), and from the back hands each to `ChooseIdlePlacement_00483d97`,
  which picks an idle spot (draws) and holds it (`+0x341`, player slot 19); a held unit is then
  let go from the pool (`RemoveUnit_00483ccb`). When it goes idle at the spot, slot 50 clears
  the hold and pools it again. **Corrected 2026-12-03** (disassembled at 00483dc3..00483e2e)
  **[sure]**: the unit must have hit points, not be frozen (`+0x33b`), be on the map, **be** of a
  transport kind (`FUN_00404b37` on its class, `ecx = [esi+0x2c]`, and the `je` skips when it is
  not), **carry someone** (its occupant vector `+0x6c` non-empty, `FUN_004a670a`), have an empty
  goal or one of state 1, and stand in an area record; a flier then tries a random land
  continent's points, a ship the land areas touching its own (kind 1; shuffled with one draw)
  and the tiles of its own water body beside them (shuffled with another), each up to 21 times
  against `CanUnloadAtPoint_00615cbc`. The goal is made for the ship's own tile
  first (00615a1f), which its class refuses on water, so the shore tile a try keeps when its water
  point is land is 0, 0 at first, not the ship's own (`World::shore_when_made`). The first that will do becomes an unload goal and the ship
  is held. Ported 2026-12-12 (`computer::idle_placement`): a transport reaches the pool loaded
  when it idles with its hold lifted, and the return to the personnel (`FUN_00483a4d`) places
  one too before it would pool it. Without this a ship handed back with passengers kept them, and
  its player trained another for the next crossing.
- **Conversion and replacement** (`FUN_00483114`, the personnel's part of the computer
  player's slot 39, `ReplaceUnitsInGroups` 0043d7cc → `FUN_004716d1`, at the tick's swaps):
  ported as `World::replace_in_personnel` (5.2.16's pool and the requests), with the attack
  groups' claim on a won unit (`FUN_0046f4c1`: not a citizen's or boat's class, not a building,
  then `FUN_00450dc2` → `FUN_00453cf1` on each group from the last: the sub-groups of the unit's
  type whose position, slot 16 forced, lies within a distance, the nearest taking the unit
  through slot 1) ported since 2026-12-03 (5.2.21). A converted unit is pooled as it is made
  (its swap is queued after it), then taken out and gained again at the swaps: once in all.
- **`FUN_00472037(unit, hand_back)`** lets the unit go from every attack group
  (`FUN_00451684`) and, with `hand_back`, hands it to `FUN_00483a4d`. Its only callers, the
  request makers `FUN_00482f68` and `FUN_00483038`, pass 0 for each unit at hand, so it never
  feeds the pool.
- **The explorers.** An explorer of an epoch two behind, retired when a new one is filled,
  is stopped (its goal queue advanced; idle 5000, or 0x3f0 for a flier), its stance reset
  (`u+0x208` from class `+0x414`) and handed back (`FUN_00483a4d`). Ported but for the stance
  (`computer::explore`); the port's explorer, met by the newest idle unit of its class, takes it
  out of the pool, as the request's fill would.

#### 5.2.18 The sub-group types 3 to 8, read in the decompilation and the vtables (2026-12-03)

Read at `GetSubGroupKindForClass_00455986`, 00454c70 (its constructors' switch), 00453e10, the
RTTI hierarchy (`names/empire-earth/classes.tsv`) and the vtables word by word from the binary
**[sure]**:

- **The type of a class** (`FUN_00455986`, on the class's flags `+0x5d4`): land flag (2), or
  kind `+0x4cc` 0x1b (the limited units), is type 0. Else with the sea flag (4): object 0xb6 is
  7, a transport container kind (`IsTransportContainerKind_00404b37`: unit classes 0x10 to
  0x12, 0x1d) 3, unit class 10 (the submarines) 6, any other ship 1. Else with the air flag
  (1): object 0x294 is 8, a transport kind 4, a class whose slot 23 (`+0x5c`, the helicopter
  test) answers yes 5, any other flier 2. Anything else is 100, which no switch makes.
  Objects 0xb6 and 0x294 are two the targeting and the hurricane's placement also single out
  (`struck::UNTARGETABLE_OBJECTS`, `calamity_sites`): the Hurricane and the Anti Matter Storm.
- **The classes.** 0 `EECPASGLand` (00446ad5, 0x24c bytes, vtable 00826ca8); 1 and 7
  `EECPASGSea` (0044e774 with the type, 0x1e4, 00826f10); 2 `EECPASGAir` (004422a5, 0x1e4,
  00826610); 3 `EECPASGSeaTransport` (0044f741, 500 bytes, 008270f8: a sea sub-group with
  `EECPASGTransport` at `+0x1e4`); 4 `EECPASGAirTransport` (00444d19, 500, 00826818); 5 and 8
  `EECPASGHelicopter` (00446535 with the type, 0x24c, 00826a44: a land sub-group); 6
  `EECPASGSubmarine` (004506e8, 0x1e8, 00827318: a sea sub-group). `AttackGroupCreatePersonnel
  Requests` (00454c70) makes all eight; `FUN_00453e10` (an area group's unit) makes 0, 1, 2 and
  5 to 8, and nothing for 3 and 4.
- **What the subclasses change**, slot by slot against their base's vtable. The helicopter
  over land: 0 (destructor), 7, 21 (`ZeroFifteenWords_00444f6c`), 37 (land's split 00447c73 →
  004465a6), 43, 44, 50 (answers yes, 006751fd), 85, 86 (`FindEnemiesNear`, 004465f4), 91 (the
  formation switch, answers no, 00651420), 94 and 97. The submarine over sea: 0, 12, 86
  (`FindEnemiesNear`, 00450ad1), 91 (no), 96 and 121. The transports over sea and air replace
  most of the state machine (slots 5, 7, 12, 17, 34, 59, 62, 64, 68, 69, 75, 76, 84, 88, 90
  to 92, and the air's 123, 124).

The port makes types 0, 1, 2, 5 and 6 (`groups::place_of`, 5.2.25); the transports' units stay in
the land sub-group they carry.

#### 5.2.19 `GetPosition`'s cache and who forces it, read in the disassembly (2026-12-03)

Read at 0045a524..0045aa10 (slot 16 of every sub-group: the sea, submarine and sea transport
vtables hold the thunk 0044e7b7, which calls it with the same three arguments; the words
0045a524 and 0044e7b7 occur in eight vtables only) and at each call through `[reg+0x40]` on a
sub-group **[sure]**:

- **The arguments.** `GetPosition(out, unused, force)`: the out point is zeroed first; the
  second word is never read; the third, a byte, forces. Every caller passes 1 as the second.
  It answers 1 for a position from the members or the cache, 0 for the fallback point `+0xe8`.
- **The cache.** With no members (`+0x54..+0x58` empty), or unforced while `+0x1c0` is after
  now (`ja`, the clock `*(0x919774)+0xd0`): the cached point `+0x178` is answered when it is not
  (0, 0); else `+0xe8`, written into `+0x178` and into the box `+0x74..+0x80`, answering 0.
  Otherwise it recomputes (5.2.9's walk: the available members from the back, all of them when
  none is, each at its container `+0x1d8`'s tile, a unit off the map at its floored floats);
  with nobody listed it answers `+0xe8` (stored in `+0x178`, the expiry untouched); else the
  box `+0x74..+0x80` is the members', the expiry becomes now + 5000 and the nearest listed tile
  to the box's centre is stored in `+0x178` and answered. So a forced call recomputes only when
  the sub-group has members, and the box a scan reads is the last recompute's.
- **The 27 callers** (call address, function, force): forced (1) are 446fa8
  `FindClosestReachablePoint` (00446d69), 449d45 `PlanRouteAcrossSubsectors` (00449c96), 44a5a1
  `PlanSubsectorRoute` (0044a450), 44b183 `FindLandingPointForTransport` (0044b11b), 44f975
  and 4507c7 (the sea transport's and the sea's `FaceTile`, 0044f958, 004507aa), 44fe7d
  `PickRandomWaitPoint` (0044fe53). Unforced (0) are 442641 the air's `GatherAtPosition`
  (00442628), 44b3f1 `ChooseLandingPoints` (0044b30d), 44b924 `ChooseNextWaypoint` (0044b87d),
  44e7e4 `GetCurrentLocation` (0044e7cb), 44eb6f the sea's `HasReachedPoint` (0044eb47), 453d91
  `EECPAttackGroup::ScoreForUnit` (00453cf1), 459823 `AddUnit` (0045973a), 459e17
  `RetreatToNearestTown` (00459de3), 45ade3 `GatherAtPosition` (0045ad9b), 45b783 and 45b791
  `DistanceToSubGroup` (0045b752, the other's then its own), 45b7ed and 45b7fb
  `SquaredDistanceToSubGroup` (0045b7bc), 45be88 `ScanForEnemies` (0045be53, which then reads
  the box), 45c84a `HasReachedPoint` (0045c821), 45c91a `GetPositionPoint` (0045c904), 45e3dc
  `IsFarFromHome` (0045e325), 474986 `RetaskExistingDefenseGroup` (00474835) and 480fc9
  `PositionGroupsAtGuardPosts` (00480eff).

Ported 2026-12-03 (`port/computer28`) in `computer::groups::locate` (with `position` and
`position_at`): the cached point, its expiry and the box are saved per sub-group (save version
207), the scan grows the cached box and searches nothing when the answer byte is 0, and slot 51
(`stands_at`) is false on it (0045c84d). The port's callers by site: forced are the region's
reach (`FindClosestReachablePoint` 446fa8), the route planners 449d45 and 44a5a1 and a
transport in danger put in at a shore (44b183). The start of slot 80's query (00446ca1) goes
through slot 53 (45c91a) and the landing choices are 44b924 and 44b3f1, all unforced; the port
forced the three until 2026-12-21. Every other caller is slot 18 (`GetPositionPoint` 0045c904, through `[reg+0x48]`: conditions 1018 and
3010, slots 51, 79, 105, 106, 113 and 6002's entry, read in the disassembly) or a listed unforced
site (the scan, `RetreatToNearestTown`, `IsFarFromHome`, the retask, the attack answer's sort,
`PullBack`, the claim). A split copies the cached point and the box (`CopySettingsTo` 004478ed,
0045b382) and zeroes the expiry, as `groups::split_off` does since `port/computer32`.

#### 5.2.20 The guard post's lists and `FindEnemiesNear`'s two lists, read in the disassembly (2026-12-03)

Read with an agent in the disassembly of `ChooseGuardPost_004769f7` (476c52..477177),
`FUN_0042559f`, `FUN_00425834`, `BuildHills` 00423c9d, `FUN_004240d3`, `AddChokePoint`
00422d7b, `EECPASGLand::FindEnemiesNear` (00448011), `ScanForEnemies` 0045be53,
`CollectEnemiesInRect` 0044d85c and the readers named below **[sure unless marked]**. This
corrects 5.2.11's reading of the lists and the "fighters and buildings" labels of 5.2.2.

- **The continent manager's object vectors** (0x917bc8): `+0x3c` the area records (begin
  `DAT_00917c08`), `+0x6c` the forests (`EEAIForest`, begin `+0x70`), `+0x8c` the hills (begin
  `+0x90`), `+0x9c` the choke points (`EEAIChokePoint`, begin `+0xa0`). The names
  `ClearChokePoints_004231a4` and `ClearForests_004231bd` are swapped or wrong.
- **Every list post** keeps an object when the sub-group's position lies inside it
  (`FUN_0040dda4`) or within 35 tiles of its nearest hull point (squared ≤ 0x4c9, slot 6,
  `EEAIArea::GetClosestHullPoint` 004113e2); one `U(0, n − 1)` picks (only with n > 0); the
  location's id is the object's serial `+0x60`, its point a random tile of the object (slot 8,
  `EEAIArea::GetRandomPoint` 004115b4: **one more synchronized draw**), and `+0x28`, `+0x2c`,
  `+0x30` of the result are set.
  1. **Forests** (tag 4, post kind 3): the area record's `+0x88` list of forest ids (begin
     `+0x8c`), made at the map's analysis (a path area of type 4 makes an `EEAIForest`,
     `0042c901`; `FUN_004240d3` files it, sorted ascending) and shrunk as trees die
     (`OnUnitRemovedFromTile_004285c6`), walked from the last.
  2. **Touching areas** (tag 3, post kind 10): `FUN_0042559f` on the manager's touching matrix
     (`+0xfc`, side `+0x124`) for the area's id (`+0xda`), every other id from the highest down,
     computed at each call. The port has the touching pairs (`continents::Continents`).
  3. **Hills** (chance 0.35, post kind 7): the area record's `+0xa8` list of hill ids (begin
     `+0xac`, `BuildHills` pushing each hill into its area's, sorted). The port has the hills and
     their areas but no per-area list or hill tiles to draw a point from.
  4. **Choke points** (attribute 70's chance, a stored draw, post kind 2; read again in the
     disassembly at 4771bd..4773f1, 2026-12-03): with the map's table `+0xa0` not empty,
     `FUN_00425834(out, area, 0)` lists the area's choke points, the highest id first. The
     group's area word (`+0x68`) decides the rest: without it the pick is among those (none,
     no post). With it, none listed, or at most `+0xd94` (attribute 86's first, 3) with the
     first draw passed, lists every choke point of the map instead (`FUN_00425834(out, 0, 1)`);
     otherwise, with the position on the map (`FUN_0044e547`), they are put in a multimap by
     the squared distance from each one's nearest point (slot 5, 00411423, `GetClosestPoint`)
     to the position and the first `+0xd94` kept. `U(0, n − 1)` picks one; its point is slot
     8's random tile. The town's draw is stored too. Ported in `computer::guard_lists::
     choke_post`.
- **`FindEnemiesNear`'s lists** (land, slot 86, from `ScanForEnemies`, its only caller, after it
  empties both): `+0x30` (begin `+0x34`) and `+0x40` (begin `+0x44`), entries from
  `NewEnemyEntry` 0045b4a7. The query walks the unit grid's cells over the members' box grown by
  `min(+0x198, 20)`, rows then columns ascending, each cell's units from the last, keeping an
  enemy with hit points that `IsHostileTargetInRange` (00445c85) passes; a class covering
  several cells (`+0x58c > 1`) has the result sorted by pointer and made unique, an order the
  port cannot copy **[gap]**. Per unit from the last: a wall piece (`class+0x612` set, `+0x61e`
  clear) goes to `+0x40`, and in state 2002 also to `+0x30` when within 3 tiles (squared 9) of
  the point `+0x234` or on its sub-sector; anything else goes to `+0x30`, and also to `+0x40`
  when a tower (`+0x61e`), a gate (unit class 0x19) or of a wonder's or foundation's tech kind 4.
  The sea's (0044e959) splits the same without the state 2002 part; the submarine's (00450ad1)
  differs; the air's (0044281d) puts every hit in `+0x30`.
- **Readers.** Both lists: `FindBestTarget` 004620df (the first list, or `+0x40` first for an
  attacker of kind 20, the other only when the first gives nothing), `DropStaleEnemies`
  0045ef78, the scan's counts (the next scan 5, 8 or 19 s on by the totals). `+0x30` only:
  `TallyEnemyComposition` 00459a68, `CountEnemyCrowding` 0045eae7, slot 93 (0045d45c),
  `PullBack` 00462981, `IsInDanger` 00463b77, `ScoreCalamityTargets` 00461ec5, the prophets'
  candidates (00409e5f), condition 1008 **[sure]** (the sea's counts both, 0044e80b), and
  **[likely]** `ScoreTarget`'s crowding.

The port keeps one enemy list (`SubGroup::enemies`, every hostile seen unit within 13 tiles of
the box, nearest first) and none of the guard post's lists, so their posts are never taken
though their draws are made **[gap]**. **Ported since 2026-12-03** (`port/computer29`), below.

**The guard post's list posts, ported** (`computer::guard_lists`, disassembled again at
476c52..477177) **[sure]**: the position is slot 18 (`GetPositionPoint`, unforced), asked before
the first step. The three tables are distinct: the forest ids index the forests (`ecx` 0x917c34,
the manager's `+0x6c`), the touching ids the area records (0x917c04), the hill ids the hills
(0x917c54). "Inside" is the object's hull (`FUN_0040dda4` on `+0x20`, the hull's box and then its
slot 11), and slot 6 answers the point itself in that case, so the test is the squared distance
from the position to `GetClosestHullPoint`; every area class's vtable (`EEAIArea` 00825dac,
`EEAIContinent` 008261c0, `EEAIForest` 0082637c, `EEAIHill` 00825f24) holds 004113e2 in slot 6 and
004115b4 in slot 8. The touching list is built from the highest id down and walked from its last,
so the kept are in rising id order; the forests' and hills' lists are rising and walked from the
last, so the kept fall. Choke points stay a gap (the port builds none: `FUN_0047a531`'s count is 0,
so nothing past their fraction is drawn).

**The town post's kind, corrected** (00477556) **[sure]**: the town branch writes `+0x1d8 = 3`, but
every post but a listed task's then reaches `mov [edi+0x1d8], ebx` with `ebx` 1, so the town's
post ends as 1, as an area's. The port's guard post now leaves `POST_AREA`.

**`FindEnemiesNear`, ported** (`computer::enemies_near`; land 00448011 with `CollectEnemiesInRect`
0044d85c and `IsHostileTargetInRange` 00445c85, sea 0044e959 with 0044f490 and 00446124, air
0044281d with 0044445c and 00446026, all read in the decompilation) **[sure unless marked]**. The
box is the members' (`+0x74..+0x80`) grown by `min(+0x198, 20)` (`FUN_0041da0d(r, 1)`: the low
sides held at 0); the query is the region table's (`crate::regions`: cells x outer, y inner, each
from its last; the sort by unit id when a wide class is met). The test object holds the
land's point `+0x234`, the sub-group, its player (`+0x190`), the task's player id (`+0x11c`, or
-1), the scan's flag (1 from every `UpdateState`: any enemy), and the land's three flags (`+0x15`
and `+0x16` set; `+0x17` the point on the map and seen). The test: the unit not the player's, with
hit points; not frozen (`+0x33b`); the task's player's, or another's the player is at war with;
a targetable class; a building (class slot 21) by movement (land: not object 0xf0, not a
foundation not begun, a wall piece other than a tower or a gate away from `+0x234` only on its
sub-sector; sea: a foundation not begun, or a non-wall building not object 0xf0, or with `+0x1e1`
a tower or a wall piece on its island; air: a non-wall building or tower, not 0xf0, not a
foundation not begun); a class the editor lets the world place (`class+0x609`, dbobjects 0x245)
only while it attacks (`class+0x510` and the order goal's type 2); seen with whole-map sight, a
test hard skips for all but a cloaked and hidden unit. Land then, in mode 3 with a task target
(`+0x118`), asks what the **target** is: `GetUnitTypeTechNode_0040dce7` at 00445f1e is called with
the target still in ECX (corrected 2026-12-22; the port asked it of the unit, so a wonder's task
listed every ordinary enemy, and a sub-group sent at a wonder went on fighting: seen in a game at
tick 11,880). The target itself is kept; about a target with no tech node nothing else is; about
one that is not a wonder (kind 4) everything is. About a wonder, a unit whose player is at war
with the wonder's, or any building, is kept only within 6 tiles of it (`DAT_0082599c`, 36.0,
unrounded), but for a wall piece (a gate) within the root of 8 (9) of the point `+0x234`, or
anywhere while that point is not seen (00445fa5); then a worker (`+0x347`) only while its goal is
to build (type 4). The helicopters' test (004463a6) keeps neither such a building nor such an
enemy, near or not, and does not ask about workers. The scan's next time (0045bf2e..): `players × 500` in 3000, now itself in 2002, else `players × 1500`; then
by the lists' total, more than 29: under 40 adds 5 s, under 80 (or the first list under five)
8 s, else 19 s. The point `+0x234` and state 2002 are ported (5.2.24); the port
takes the sea's `+0x1e1` as clear **[unread]**, and bounds each list at 32 **[port]**.
`FindBestTarget` walks the first list, and the second only when the first gives nothing (the
other way for kind 20), as `computer::targeting::find_best` now does with the two lists.

#### 5.2.21 A won fighter claimed by an attack group, read in the decompilation and disassembly (2026-12-03)

Read at 00483114 (step 3), `AnyAttackGroupMatchesMobileUnit_0046f4c1`, 00450dc2, 00453cf1
(disassembled), `FUN_004446ae`, `AddUnit` 0045973a and `FUN_00455331` **[sure unless marked]**:

- **The order.** Step 3 of the conversion pass offers a won fighter (not a citizen's or fishing
  boat's class, its class fighting) to the attack commander first; only when no group takes it
  is it pooled (`AddNewUnitToPool`). `FUN_0046f4c1` also passes over a building's class (class
  slot 21).
- **A unit won inside another** is at (-10000, -10000) (`TakeUnitOffMap_005ef8a8` sets the tile and
  the position, 005f033a), so no group is within 18 tiles and it is pooled.
- **The groups** (00450dc2) from the last, each through `ScoreForUnit` (00453cf1) until one
  takes it. A group: the unit's sub-group type (`FUN_00455986`, 5.2.18); each sub-group from
  the last whose type `+0x1d4` matches, its position asked with force 0 (453d91), and
  `FUN_004446ae(x, y)`, the unit's `+0x13c`/`+0x14c` less the tile on the x87 stack, squared
  and summed, compared unrounded below 324.0 (`DAT_008275bc`, 18 tiles) and stored as `f32` for
  the key of a multimap (`FUN_00408f25`, ordered by `greater`: a key above a node's goes left,
  as the targets' scores do). With any entry, the first (the farthest within reach, the first
  met among equals) takes the unit through slot 1 (the port took the nearest before
  2026-12-14).
- **`AddUnit`** (slot 1): a member already holding the unit changes nothing (the members from
  the last). Otherwise `FUN_00455331` makes the record (its class by the unit's kind), whose
  constructor (00461551) draws the personality (`RandomizePersonality` 00463340); slot 18
  (`+0x48`, 005248d4 in the base vtable 00827844, read from the binary) is a bare `ret`;
  slot 83; then a unit not inside a container (`+0x1d8`) is
  sent, with action 8000 to the tile's centre (slot 57), to the next leg's point `+0xd0` when
  the sub-group is in 3004 and that point is set, else to the position (slot 16, force 0,
  459823). A flier inside a container takes a path search to its container's tile instead
  (not ported). Slot 96 ends it.

Ported in `computer::claim`. Stand-ins: none for the lists, which hold more than any game asks (`groups::MEMBERS_MAX`, 3,840 units); the
member keeps its personality's `+0x60` and `+0x64`, which the casters (5.6.2) and the route
weights read, and drops the other two, which nothing reads; the `+0x61f` trait (set by `EEUnitClass` 0061ce6b for a class whose buildable list
holds a tech whose record's `+0x48` is 5) is the class's powers (`Class::casts_powers`); slot 83 and slot
96 keep nothing. The rally's slot 85 draws each member's personality as it joins
(`groups::rally`, since 2026-12-03), and so does each unit a split moves into its new sub-group
(`groups::split_off`, 2026-12-03: the record's constructor 00461551 calls
`RandomizePersonality` 00463340 directly, for every record class `FUN_00455442` makes); the town
guard's group, made by `CreateGroupFromStrategy` since `port/computer30`, draws them at its rally
like any other; **[gap]** the restart makes none.

**Slot 81's point, corrected** (0045ad9b, disassembled 2026-12-03) **[sure]**: slot 81 calls
slot 16 with force 0 (0045ade3) and takes its **answer**, the out point `[ebp-0x18]` (the member
nearest the box's centre, or the cache), not the box's centre as 5.2.3 read it; a point off the
grid (`MapGetTile` 004039ac) or (0, 0) gives way to the first member's tile (or its
container's). `groups::rally_point` now does so.

#### 5.2.22 Slot 83: the members' order and `+0x1e1`, read in the disassembly (2026-12-03)

Read at 0045aa2f..0045abc0 (slot 83), 0046043c, 00460a7a and 00460849 (the sort), 00461551 (the
member record's constructor), 0045d7bb (slot 96), the sea's test 00446124 (disassembled at
004461d2..00446231), `FUN_0042c49a`, `FUN_0042c810` and `FUN_0042c8af`, and every call through
`[reg+0x14c]` (slot 83) and `[reg+0x180]` (slot 96) in `.text` **[sure unless marked]**:

- **Who runs it.** Slot 83 directly: `AddUnit` (0045973a, after the record, before the move),
  every `EnterState1001` (the base 0045bd56 after making the records and before slot 81, and the
  air's, helicopter's, land's and sea's), `CopySettingsTo` (0045b231, the split's new
  sub-group, then slot 96 on both). Slot 96 (`RefreshDerivedState` 0045d7bb: slot 81 when the
  point `+0xe8` is off the map outside a load, then slots 83, 19, 20, 102, 103) runs it too, and
  slot 96 follows `AddUnit`, slot 2 (`SetGoalLocation` 00459980, the request), the rally,
  `RemoveUnitById` (0045d814), `RemoveUnits` (0045d927), `RemoveUnit` (0045ef36) and
  `RepairPointers` (0045da13, a load).
- **Where a new airplane goes.** With no active goal, `AddUnit` sends one inside its Airport to a
  tile in the box of ten round it (`EEFOFindLocation` 00633277, ten tries, y before x). The only
  test asked is `MapGetTileAtPoint` (0040dd00), which finds nothing in the grid's corners outside
  the map's diamond, so an Airport near the edge can draw several pairs. The port took any tile of
  the square until 2026-12-22 (oracle seed 40004, tick 4347).
- **The sort.** `FUN_0046043c(begin, end, comparator)` is MSVC's `std::sort`: up to 16 elements
  (64 bytes) the insertion sort `FUN_00460a7a` alone, else the introsort `FUN_00460849` and the
  insertion sort's two halves. The comparator puts the record with the larger `+0x7c` (unsigned)
  first; the insertion sort moves an element only past strictly smaller keys, so equals keep
  their order. No draw.
- **The key**, `+0x7c`, set once by the record's constructor (00461551): the class's AI threat
  value (`class+0x540`) times a multiplier that starts at 1, or 76 (0x4c) for kind `+0x4cc` 0x1b,
  plus 3 for kind 0x14, 5 for the class's `+0x61f` and 2 when the unit's range (stats `+0x9c`)
  is above `DAT_00825ac4` (3.0).
- **The flags.** With members, `n · 0.25` (`DAT_00825450`, `fild`/`fmul`, stored as `f32`,
  `fistp` and raised by one when below) is `k`; when `0 < k < n`, the first `k` records get
  `+0x80` set. `FUN_004504fd` then refills the unit tallies `+0x84` from the members (5.2.6's
  slot 113 reads one of their words). `+0x80`'s reader is `EECPAttackFormation::AnalyzeUnits`
  (00451db0).
- **`+0x1e1`** is set first; with members it is cleared and the members are walked from the last
  while it is clear: a record with a unit (`+0x44`) sets it to whether the family table as read
  (`DAT_008d200c`'s pointer at `+0xb0`, row 44) is not 0.0 at its class's ammunition (`+0x4c8`).
- **The sea's test** reads it (as the query's `+0xf`): a wall piece (`class+0x612`) is taken when
  it is a tower (`+0x61e`) and the flag is set; or, with the flag and a difficulty above easy
  (`+0xba4`), when the area record at its tile (`FUN_0042c49a` → `GetAreaRecordAtTile`) lists
  that tile in its tile list (`+0x68..+0x70`, a binary search, `FUN_0042c810`); else it is
  refused.

- **How often** **[sure, the emulator's game 50001 at tick 7273]**. Slot 96 (0045d7bb) runs slot 83
  whatever changed, and `std::sort` reverses twenty equal records, so a long list of one class
  turns about at every run and its marks gather at both ends. `AddUnit` runs it twice (its own
  and slot 96; once for a unit it has), a removal twice (0045d814, 0045ef36), a split twice on
  each side (00447724, 0045b231), a rally twice (0045bd56) and a third time for land, sea and
  helicopters (00447b87, 0044e878, 0044658c), the air's request twice (004426cc), a load once.
  Several units gone before one update leave one at a time, from the last, two runs after each
  (`groups::prune`), so each shorter list marks its own quarters.
  The port sorted once at each and only marked after a removal, so of twenty AT guns the three
  hurt ones went into the big ring instead of their own.

Ported in `computer::member_order` (`port/computer30`): the sort at the rally (before its point),
`AddUnit` (the claim, the area groups), the split's new sub-group, the port's own group making
(`form_group`, the air's members) **[port]**; the sea's test with the flag
(`World::on_area_list` for the tile list). Stand-ins: the key is computed when sorting, 0 for a
member whose unit is gone **[port]** (`+0x61f` is `Class::casts_powers`); the tallies are not kept:
only their threat sum (`+0x94`) is read, by 00474835, and `computer::retask` sums it then. `+0x80` is kept since `port/computer32` (`Member::marked`, saved): never cleared, set
again after every removal (`RemoveUnitById` and `RemoveUnits` end in slot 96), and read by the
formation (5.2.23).

#### 5.2.23 The attack formation, read in the decompilation and the disassembly (2026-12-03)

Read at `FaceTile` (slot 84: base 0045bcea, sea 004507aa), `ClampLocationToMap` (slot 92,
0045d347), `MoveToLocation` (slot 63: base 0045d53b, land 0044b101, sea 0044f137), the formation's
vtable 00827544 (slots 1 `AnalyzeUnits` 00451db0, 2 `Rebuild` 0045206d, 3 `PlaceAt` 00452c88, 4
`ClearNodes`, 5 `DoNothing_00474e82`, 7 004520a6 → slot 11, 11 `LayoutPreset_00452361`, 14
`PlaceUnitsByClass_004524d5`, 15 `PlaceUnitsByRows_0045257a`), `CreateFormationGoals_0045379a`,
the sort (`StdSort_00452e74`, comparator 00453125), `EEFCircle` (`FUN_004d71f3`,
`LayoutPositions` 004d7235) and slot 57 (`OrderUnit` 0045cbea), the analysis, the rows, the
goals and slot 83 disassembled **[sure unless marked]**:

- **Who places in formation.** Slot 92 runs slot 84 on the leg's point `+0xd0` (from the task's
  location `+0x100` when (0, 0), from the march point `+0xe8` when off the map). Slot 92 is run by
  state 2001's entry (the base `SetState`) and by slot 63, which first copies its location into
  `+0xcc` (so the leg's point becomes it); land's slot 63 lets an attached transport go first
  (slot 121, `ReleaseTransport` 00447079). Slot 63 is reached from slot 32 (state 10000), 6002's
  entry, 6006's, 6008's, the fall-back (3004) and slot 79. The air has its own slots 63 and 92
  (00443271, 0044308a) and no formation. The rally (slot 81) and 6007 order each unit themselves.
- **`FaceTile`.** Slot 53 (`GetPositionPoint`, slot 16 unforced: it may refresh the cache), the
  angle to the tile (`FUN_0062d563`), slot 2, the byte `+0x18` (0; the sea's 1, which also writes
  2.0 into every node's `+0x6c`, read by nothing), slot 3 with the tile and the angle. The angle
  reaches only the nodes' slot 5, which does nothing.
- **The analysis.** Each member record in order, its unit's class `c` and stats `s`, into one of
  five multimaps (unsigned key `c+0x4b8`, the object, unless said; equals after those held):
  unit classes 13, 14, 26, kind 0x1b, or a record with `+0x80` whose `hp / max` as integers is
  below 0.45 (`DAT_008254d8`: any wound) → *kept* (`+0x34`); set 110 (`c+0x61d`, written by the
  class factory at 00621ed4) with `s+0xac` above 1.0 and kind not 0x18 → *quick* (`+0x10`); else
  `s+0x9c` at most 1.0 → *close* (`+0x1c`); kind 6 → `+0x4`; else keyed by the range as `f32`
  (`+0x28`). A lone quick member is moved into the close (the map cleared); a lone member of
  `+0x4` is inserted into `+0x28` by its range **and left in `+0x4`**.
- **The layout.** `U(0, 1)` is drawn first, every time, members or not: one synchronized draw for
  each placing. Then, each into a node of type 7 with flag 8 when the coin came up 1: the kept
  (slot 15), the range-keyed (slot 14: re-keyed by object), and `+0x4`, the close and the quick
  inserted by object in that order (slot 15). So a lone `+0x4` unit is placed twice and its last
  goal stands.
- **A node** (slot 15): the units sorted by the comparator (range longer first, then hit points
  `+0x3c` fewer; MSVC's `std::sort`, the insertion sort alone up to 16), and taken by one node from
  the back (the take is the whole count, so one node a call). The node's `+0x78` is the 1.0 the
  walk starts with; the radii it and the preset compute afterwards (`n · largest / 2π` against the
  last plus the largest sphere; 1.5 and 1.0 more) reach only `+0x6c`, which nothing reads.
- **The goals.** `PlaceAt` sets each node's point to the tile plus 0.5, height 0, and calls
  `CreateFormationGoals`: an `EEFCircle` (mode 2, facing away from the centre) with `+0x6c` the
  node's `+0x78` and, with flag 8, the arc `+0x60` π/2 (π as built); its layout puts a lone unit
  on the centre facing 0, else, from the node's last (the sorted first), each on the ring of
  radius `max(n · largest / 2π, 1.0)` (largest outer sphere from 0.5) a step of `2 · arc / n`
  further round. The commander's count `+0x2c` is raised by `n`; then each in turn: its lane
  `u+0x2dc` = `_ftol(j / n · 4.0)` when the movement mask's byte 2 (`+0x166`, water) is set, and
  an exact location goal (`FUN_00614d47(point, 1, byte == 0, 1, facing, 0, 0)`) through slot 57,
  which takes a living unit on the map and not frozen, counts it again, replaces its goal queue
  and enters 8000.

A member made anew in the tick of the think (an upgrade) is still the old, dead unit in its record
until the tick's swaps **[sure, NeoEE's sea game 842, tick 4,782]**: the analysis reads the old
class and no hit points, slot 57 refuses it though the node counts it, and the conditions that
count waypoints (`+0x8c`: 1001, 1006, 5006) find none, its kill having stopped it.

Ported in `computer::formation` (`port/computer32`) and through `groups::move_to` (slot 63) and
state 2001's entry: before, both sent each unit to the tile's centre and drew nothing, so every
placing left the generator one draw behind. Stand-ins: a point off the map is held to its edge
**[port]**; a unit no script drives takes a plain move to its point's tile **[port]**; the sort's
introsort for more than 16 is not needed, the port's sub-groups holding 16.

#### 5.2.24 The breach: state 2002 and its point, read in the decompilation and disassembly (2026-12-03)

A land sub-group walking its legs (2001) stops to break through the wall, gate or building in its
way. Land's `CheckCondition` (0044c6db) maps condition 1007 to slot 122 returning 0, 5006 to
`AreUnitsMostlyIdle_0044c5c9`, 5002 to `FindClosestReachablePoint_00446d69` and 5007 to
`PlanSubsectorRoute_0044a450` with the time. `UpdateState` (004491dd): in 2001, after the
dispatch and 1008, an active task goes to 2002 when 5006 and 1007 hold, else, settled (1006), to
2002 when 1007 holds (slot 122 asked a second time) or to 2003. In 2002, 1007 false returns to
0; then the dispatch; then 5002 and 5007 must both hold to stay, else 0. Entering 2002 does
nothing; entering 2003 zeroes the point `+0x234` (and `+0x238`). The scan runs at every update in
2002 (its time test is skipped) and sets its next time to now (0045bf31).

- **Slot 122** (`PlanRouteAcrossSubsectors` 00449c96, returns 1 for failure): with no point the
  front leg's, none without legs; the point's sub-sector and the units' (slot 16 forced) must
  exist and differ. Unless slot 140 holds on the point's, beside the units' sub-sector
  (`PointerListContains_0041e7c3` on its neighbours) the link must not pass
  (`AreAIAreasLinked_0042eae8` with the mask's kinds 13 and 14 cleared: no corner records, or a
  side of an allowed kind, passes), and the corner records of the units' sub-sector keyed by the
  point's, from the last, give the first side holding a target whose other side is not allowed
  (a structure, kinds 12 to 14, counting as not allowed); farther, slot 33 queues a route query
  (`QueueRouteQuery_004a15e7`, machine type 1, cap 10, no slice cap) with a planner of vtable
  00826efc, and its route is walked from the start the same way, a sub-sector holding a target
  taken first. The point found must be on the map, seen, and inside the members' box grown by
  13 (`min(+0x198, 20)`), low sides held at 0.
- **Slot 140** (00448564): on a structure sub-sector's centre tile, a living unit that is a wall
  piece, a gate the player may not pass (`FUN_0042e9de`) or a begun blocking building, of a
  player at war.
- **The planner's step** (0044695d): 10 or 14, doubled into a wall, doubled again when the link's
  corner records hold a wall side beside a wall or a disallowed kind; no influence.
- **5006**: members with under seven waypoints left, idle (5000) or in 9001..9005; above four
  members a share of at least 0.7, else all.
- **5002**: true with a coordinate 0; true when a member can attack (slot 11, 00463b0d) an enemy
  of the first list on the point's tile or sub-sector and has not marked it unreachable; else on
  a wall sub-sector the point moves to the wall's tile nearest the units
  (`U2DSparseArrayPointContainer::GetClosestPoint`), true when it moved.
- **5007**: false with no point; true until `+0x244`; then a search (cap 12) toward the first of
  the next three legs holding no target (else the task's location) holds when the point's
  sub-sector is on it as a target or a link's side; `+0x244` = now + 5 s.
- **Effects elsewhere**: `FindEnemiesNear` (00448011) with the point seen refuses a wall piece
  farther than √8 (a gate √9) from it off its sub-sector, and in 2002 lists a wall piece within 3
  tiles or on the point's sub-sector in the first list too; the targeting score (00461a8a) gives
  a wall piece on the point × 1.75 (× 0.25 when negative) in 2002.

Ported in `computer::breach` (`port/computer33`), the searches through `World::breach_route`.
Stand-ins: the mask is the members' now, not the copy `+0x160` from the last route query
**[port]**; a Priest's own slot 11 is not read **[gap]**.

#### 5.2.25 The helicopters' and the submarines' sub-groups, read in the decompilation and disassembly (2026-12-12)

**The groups' order** **[sure]**. The commander's list takes a new attack or defence group at its
back only when it is whole: 00450f36 and 0045106c build it, run `GatherUnits` (00456077), ask
whether its vector is empty (004518a2) and then push it (0045102e, 004510c8). A unit at hand the
personnel's pool does not hold joins its area's guards while the request takes it (0048375a), and a
new area group is pushed at once (00450f19), so it stands before the group being made. The port held
the new group's slot first and so had the two the other way round, until 2026-12-22
(`groups::to_back`). Shown on the emulator's seed 62002, whose two groups updated, and drew, in the
other order at tick 5457.

**The vector's order** **[sure]**. `AttackGroupCreatePersonnelRequests` (00454c70) makes the
sub-groups by type, its map's keys ascending: land, sea, air, 3, 4, helicopters, submarines; a
split is pushed to the back, and the group's `Update` (0045717d) runs them from the back. The
port's order was sea, land, air until 2026-12-12; it is now `groups::VECTOR`.
A sub-group's place in the vector is the store's own: `push` numbers the others afresh, so a copy
taken before a push and put back after it does not carry its old number (`store::Groups::put`).
Until 2026-12-22 it did. After a sub-group had gone from the vector, a land sub-group and the
transport it had just asked for then shared a number, and the transport updated last instead of
first. Shown on the landing game mx3v0, tick 8968: in NeoEE the transport goes 0 to 2001 with the
layout's draw (00452397) before the land sub-group's 2005 has it board (00445838); the port's
never entered 2001.

**Helicopters** (type 5, `EECPASGHelicopter`, vtable 00826a44) **[sure]** run land's machine, a
land sub-group by class (`FUN_004564fb`'s cast), so their region is land's (00455ecf). Their own:

- The route (slot 94, 004466bb) has fifteen zero weights (slot 21, 00444f6c), so neither measure is
  drawn, the members' mask as it is, and its own planner (00414a85, vtable 00825d0c): a step costs
  10 along a sector row or column and 14 across plus the influence times entry 4, zero here
  (004149bc), and is taken by the mask, the gate test and the link test alone (00414a3d: no
  refusal of a friendly wall, no water corner). Slot 97 does nothing, so no crossing is cut.
- The region (slot 50, 006751fd) is always reached: the last listed region is taken.
- The guard post's "anywhere" chance (slot 44, 004447e8) is 1.0, so the area is always ignored,
  its fraction still drawn. Slot 43 (00446924) scales `+0xbfc` by 1.15, which the chain never
  compares.
- `FindEnemiesNear` (slot 86, 004465f4, the walk 0044675e, the test 004463a6): a building unless a
  wall piece that is no tower, object 0xf0 or a foundation not begun; in mode 3 the target, or a
  class with a tech node that is no wonder's, or another wonder only if it is no building; and
  every hit in the first list alone.
- No formation switch (slot 91, 00651420) and so no draw and no split; slot 85 (0044658c) is the
  base's rally without land's split order, and slot 7 (00446578) the base's order to attack.

**Submarines** (type 6, `EECPASGSubmarine`, vtable 00827318) **[sure]** run the sea's machine.
Their `FindEnemiesNear` (slot 86, 00450ad1, the test 004462ad) accepts a building, walls too, only
with the byte `+0x1e4` set, never object 0xf0 nor a foundation not begun, and puts every hit in the
first list. Slot 96 (00450baa) refreshes the byte through slot 121 (0045073e): whether a member,
from the last, damages family 3 (`DAT_008d200c` as read); slot 12 clears it. Slot 91 answers no.

**The air's guard chances** **[sure]**: slots 42 and 45 (004447d4, 004447ef) read `+0xbf4` and
`+0xc24`, attributes 77 and 78, and slot 44 is 1.0; the port gave the air land's 70 to 73.

**Types 7 and 8** never arise in a selection: their objects have unit kind 0, which the buildable
map drops. `FUN_00453e10`, a split, a load or a claim could keep them; no unit of either class is
ever trained, so the port has no place for them.

**The selector's typing** **[sure]** (`computer::selector`). `CollectCandidates` (00494d39): a
flier that is no helicopter is the air's; a class on water the sea's; a walker or a helicopter the
land's. The buildable screen (0042d99d) asks: an epoch reached; `+0x430` above zero; attack use or
raid use (`+0x615`, `+0x616`) unless a transport; the tech neither obsolete nor disabled, nor its
first producer's unless one is held; for a flier trained by a carrier (objects 0x7e, 0x7f) a
carrier held or asked for; unit classes 3 to 5, 7, 8, 10, 13 to 18, 21 and 23; not family 0x16.
It never asks whether the tech can be had now. `KeepNewestEpochClasses` (00495dbc) sorts each
kind by epoch, newest first, and keeps the newest with the older of unit set 128 behind them; the
collection walks kinds ascending and each from the back. So the C-47, the Diplomat, the Child
Citizen, the Naval Mine and the Spy are out, and helicopters, the mechs of unit class 13 and the
carriers in. A favorite is typed by the flags alone, so a helicopter is an **air** favorite
(`flag_type`), and the group fill asks availability and the type's own screen (0042d629 air,
0042d732 sea, 0042d833 land), whose exclusions are in `military::screened`.

The order's change moves the draws of every attack, and a campaign then grew a computer player
past 512 town tiles, the port's pool: a town founded on a full pool was listed without a tile. The
pool holds 1024 now, and a full one founds no town (`town_list`).

#### 5.2.4 The pull-back's flee search, read in the disassembly

Read at 00462981 (`PullBack`), 005ec141 (the search), 00637b76 (the turn), 0062d528
(`AngleToPoint`) and 00463114 (the screen).

- **`AngleToPoint(a, b)`** **[sure]** is `UMArcTan2(a.x − b.x, b.y − a.y)`, the yaw convention
  of `notes/movement.md` §7 (0 faces +y). Used as `(cos θ, cos(π/2 − θ))` for x and y, it
  points a quarter turn clockwise of `b − a`.
- **The search** (`FUN_005ec141`, `this` the unit, 8 arguments) **[sure]**: θ =
  `AngleToPoint(from, unit)`, turned by `U(−18, 18) × 0.01 × 2π` (`FUN_00637b76`, which draws
  only when the bounds differ, then wraps into [−π, π]); then up to 12 tries at `r = U(3, 8)`
  (`DAT_00825ac4`, `DAT_008278e0`) of `(cos θ × r + x, cos(π/2 − θ) × r + y)`, stopping at the
  first the screen accepts. The screen (`EEFleeFromLocationScreenCheckPathAreaID`) takes a
  point on the map whose area body (`GetAreaBodyId`, land or water by class flag `+0x5d4` bit 2)
  is the unit's own. It truncates each coordinate first (`_ftol`, called at 00463123 and
  00463130), so a point between -1 and 0 is on tile 0. The goal keeps that raw
  point (`EEUGLocation_00614d47`), but PrepareToMove (006222a8) floors it to -1, the path request
  takes the map's nearest tile (004a668a), and the path, which leaves the edge tiles out, ends at
  the centre of the tile inside, never snapped to the point (005ee3d2) **[sure: read; no recorded
  game has shown it]**.
- **`PullBack`** **[sure]**: for state 901 (the prophet) a branch on the nearest unit of the
  unit manager's class entry 39 within 16 tiles (`afflicted::shelter`). Otherwise, with the
  sub-group's cluster point (slot 10 with 0, `GetUnitsClusterPoint` 0045a065: the members' tiles,
  each at its container's (`+0x1d8`), those off the map skipped, pushed from the last member to
  the first, then `FindCalamityClusterPoint_00409065` without its snap: `x ÷ n` summed from the
  list's back, so from the first member on, each sum stored, both truncated; (0, 0) with nobody;
  not the position of slot 16, which an earlier port took) on the map, not the unit's own spot
  and 401 or more away
  (`IntPointSquaredDistance`): `A` = the position's tile + 0.5, `A'` = the unit + 2 × the
  direction of `AngleToPoint(unit, A)`, and the search from `A'`. The two quarter turns cancel,
  so the steps fall towards the group, ±65°. A step found is ordered (action 8000), a location
  goal at the exact point found (`FUN_00614d47`, height 0). Then (also when nothing was found)
  the unit's class slot 16 runs: that is FleeDanger's entry (00620687), so a unit some enemy is
  attacking runs from the nearest such (`FindNearestThreat`, its draws), its goal replacing the
  step, and any other goes Idle, which takes the step up again. A unit whose action is then 5000
  takes the nearest listed fighter (`UnitSquaredDistance2D` on the stack against the least
  stored, 0.0 standing for "none yet") and searches from it: the step goes a quarter turn
  clockwise of straight away, as read. `OrderUnit` (0045cbea)
  refuses a goal for a unit with no hit points, off the map or frozen (`+0x33b`): of state 901's
  first two steps one taken ends the pull-back and one refused leaves the next to be tried, and
  a refused step towards the group ends it (00462f6a to 004630fb), slot 16 and its draws left out.
- **The port** (`groups::pull_back`, `groups::flee`, `cluster_point`, `World::flee_danger_now`):
  as above (the slot 16 call and the exact points since 2026-12-14; before, a unit given its
  step did nothing more and every step went to its tile's centre; a garrisoned member is
  skipped rather than standing at its building's tile **[gap]**), the screen taken as "a tile
  the class may stand on" (area bodies are not ported), at rest meaning action 5000 (no order
  for a unit with no script), `cos`
  from `rts_engine::scalar` rather than `UMCos`'s table and `f32` steps rather than the x87's
  80 bits, so close to the original but not proven bit-exact **[likely]**.

#### 5.2.26 The transports' sub-groups (types 3 and 4) and land's side of a crossing, read in the decompilation and disassembly (2026-12-12)

Ported in `computer::transport_group` (the transports) and `computer::landing` (land's slots).

- **The link** **[sure]**. A land sub-group's `+0x23c` is its transport, the transport's `+0x1e8`
  its passengers; `ReleaseTransport` (00447079) and `ReleaseCarrier` (00450c80) each clear both,
  the first also the crossing (`+0x224`), the far point (`+0x22c`) and the landing (`+0x20c`).
  The transport's `+0x1f0` is 1 once it boards and 2 once it unloads. The port keeps each side's
  place in the group; a link holds while both name each other.
- **Making one** **[sure as read, 0044c1ec, 0045656e]**. When slot 97 cuts a route at water:
  past epoch 10, with members a helicopter takes and an Airport (or the preferred transport a
  flier), type 4 of the epoch's air transport; else, with water on the map and the crossing's leg not
  on a cliff, type 3 of its sea transport; `ceil(population / capacity)` of them, through
  `SelectUnits` (00494f0d), so every draw of a group's selection (the size's, the shares', the
  move's) is made here too: 5.2.6's "no draws" was wrong. Its request (slot 2, 00444d9c) lapses
  after 600 s, 300 s while winning. None, or no member it can carry (slot 124): the task turns
  inactive. Some it cannot: formation 1 and an order of kind 2, which splits them off.
  A sub-group's constructor (00459478) names the group's player (`+0x48`) in its blank task
  (`+0x11c`, 00459681), so a transport of an area's group stays against the player the group had
  then, though 00453e10 draws the group another with each new sub-group. It shows once the
  transport is let go: its strike region (00443899) asks for that player's influence.
- **The request's water** **[sure, 00425a1c, disassembled]**. 0045656e gives the request the
  lowest-numbered area among the water areas beside both the crossing's point (`+0x224`) and the
  far one (`+0x22c`), and those two areas themselves where they touch, but only with both points
  set, and slot 97 sets them once slot 146 has returned. So **a first crossing names no water**:
  the ship may come from any Dock, as the port asks. Nor does a
  later one: each route begins with slot 80 (00446ca1), whose `ReleaseTransport` clears both points
  (004470d5), also those a split inherited. The branch never runs.
- **Which ships** **[sure, 0045656e, 004929ab, 00496056]**. The criterion names a unit class (18 the
  ships, 17 the helicopters), not the epoch's transport: that one only sets how many, `ceil(
  population / capacity)`. Each is then a draw of its own, `U(0, n - 1)` over the buildable map's
  transports, which keeps those of every epoch not yet obsolete, so an older, smaller ship may come.
  When the ships drawn hold fewer than the passengers, the first drawn is asked for once more.
- **No air transport to be had** **[sure]**. When the selection names no air transport, 0045656e
  marks the land sub-group (`+0x248`) and tries the sea; from then on its route weights (slot 21)
  count nobody as fitting a helicopter, which also saves their draw. The mark is never cleared and
  a split does not take it (`SubGroup::grounded`, saves since version 231).
- **The landing is chosen at once** **[sure]**. Slot 97 ends, with a transport linked, by slot 137
  (0044c1bd): the place is picked while the units are still ashore, and 2006 keeps it unless it
  was refused or is in danger.
- **The far point** **[sure]**. For the air the first later leg in the last leg's area; for the
  sea the first later leg in a land area other than the water's.
- **The sea's machine** (0044fb92, 0044fa00, 004502cd; every 2 s) **[sure]**: 0 without ships →
  1000 → 1001 → 0; 0 with nobody to carry → 1002, which marches to the point (slot 71) and
  disbands; with passengers → 2001 (to the task's location, the sea guard post its state 0
  chose) → 8000. 8000 boards; everybody aboard → 8001, which sends the land sub-group to 2006;
  a beached ship (5005, 004500dc) → 9003: a tile of the box of ±5, y drawn first, and 8000 again
  5 s later. 8001 and 8003 wait until nobody is left aboard once unloading → 8002: both let go,
  a station chosen (slot 34, 0044f807: the Docks scrambled by one draw, the first's way out), and
  → 1002.
- **The air's** (004455ef, 00445457, 004458f1) **[sure]**: the same with 1000 → 0, 4001 for 2001
  and no 9003. Its station (00444fbd) is a coin (allies too or not), a draw scrambling the
  players, a draw scrambling the first's towns, and a random point of the first town.
- **Land** (004491dd) **[sure]**: 2000 and 2004 with a transport → 8000; its ships at hand (4008)
  → 2005, whose entry has the transport board again (slot 135); enemies → 3003. 2005: neither
  the task nor anyone aboard → 0; somebody the ships cannot hold (4007) or everybody aboard →
  2006; a lost load (4009) → 2005 again. 2006: nobody aboard → 0; the landing changed (4010) or a
  laden ship at rest (5001) → 2007; some aboard → 9002, which splits off those ashore
  (formation 11) → 2006. 2007: everybody aboard → 2006, nobody → 0, else 9002; 4000 is asked
  first and compares counts (0044c98e), so a party with no member left enters 2006 once more, and
  its landing is covered again (0046ff24; ported 2026-12-22, oracle seed 40004, tick 7,466). 9001 waits while
  the units' position is off the map (5003), which it never is; nothing enters it.
- **Who boards which ship** (slots 127, 130, 131) **[sure]**: the members in no container, first
  to last (131 only those available); those the first ship's class test refuses are left; slots
  127 and 130 fill the ships from the last, 131 from the last available; each ship takes until the next
  would pass its capacity, counting whoever rides in it already (00448929: the capacity less
  the room left, `+0x2a4`). The loads are given from the last packed ship; whoever is left
  walks to the first packed ship's meeting point and is split off.
- **A lost load** (4009, slot 127, 00448667) **[sure]**: a member packed for a ship, both without
  waypoints (`+0x8c`), whose order goal (`+0x1ec`) is not a load goal, whatever else it is (the
  cast to `EEUGLoadTransport`, 004488a2). The passenger's own clone counts though its ship has
  dropped the load and gone idle: the party waits, the passenger asks how its ship is doing
  (12004) and goes idle, and only then are the loads given again. The path-received byte
  it asks of both (`+0x33e`) is always 1: the constructor (005ecd26) and the path's delivery
  (004a24e1, 004a2b29, 004a32c0) set it and no instruction clears it.
- **Whom a split leaves** (slot 37, 00447c73) **[sure]**: with formation 11 everybody ashore; with
  no ship at hand yet, slot 129's list (00448b9a: carriers, classes the transport's kind does not
  fit, and whoever stands on water, or for a ship on a cliff or an edge area); with ships, first
  slot 139's (00447dec): the available members ashore and without a load goal of their own (the same cast,
  00447f1e) whom the class test of the transport's first unit refuses; only with none, whoever there is no room for.
- **The cover** (`FUN_0046ff24`) **[sure]**. It has the combat manager answer for the landing as
  for an attack there (`RespondToAttack` 0046f1ef, no new group made, no chat): by sea one answer
  by aircraft or ships, by air one by aircraft and then one by ships, never by land units or a
  transport (0046f015). 2006's entry asks it every time, after the landing is chosen and before the
  ships are sent, for a player above easy (`+0xba4`); slot 134 asks it, whatever the difficulty,
  when a wall piece (`class+0x612`) of a player it is at war with stands on the tile chosen,
  before it gives the task up. So a landing is escorted by whatever attack or defence group has
  aircraft or ships free, one sub-group at most, and by nothing when there are none: no size or
  strength of the party or of the shore is looked at anywhere, and the towers' fire on arrival is
  the original's. The party is 2006 (aboard) before the cover is asked, so a group made for it
  passes the party's units over (00495a9f; mixed game 5013, tick 3,711).
- **States 1006 and 6000** **[sure]**: land tests and leaves them but nothing sets them. No
  instruction stores 1006 into land's state (the sea's 0044ed11 sets its own 1006), and
  6000 comes only from a task of kind 3, which no task constructor's caller makes.
- **The landing by sea** (slot 134, 0044b87d) **[sure]**: one chosen stands,
  unless three quarters of the ships are in danger (slot 17, 00444ea6: hurt and attacked, 0.75
  at least when a laden one is), when slot 145 takes the shore nearest the ships (of two as near
  the lowest area id's: 00425541 and 0042559f list the touching areas from the last id down and
  every reader walks the list from its back; hunt seed 10006, tick 5607) and the
  transport goes to 8003; or, with no far point, a draw of at most 0.1 chooses again; or, out of
  danger, a ship stands idle with somebody aboard and no search waiting (0044b9f2 to 0044ba68, the
  transport's members, ported 2026-12-12 as `landing::laden_at_rest`), which chooses again. Chosen, it
  is the tile nearest the far point among the landing area's tiles on the body there (slot 141),
  the first of the list (sorted farthest first, taken from the back) that is neither deep water
  nor cliff, carries no blocking unit and was not refused. Every tile taken: the task is given up
  for a random tile of a random land area (two draws), which becomes the landing too (0044bc13).
- **By air** (slot 132, 0044b30d) **[sure]**: two ways in a shuffled order, a draw each: when at
  most 0.2, the enemy's last farm (object 0x2a, not a town centre, as the port took it until
  2026-12-12) of those `FUN_0047d1c0` lists in the area; sixteen random tiles of the
  area; then the free tile nearest the units.
- **Unloading** (00445a0f) **[sure]**: each laden ship from the back that may unload at the
  landing goes; the landing is refused for 30 s (00446bb6) for the others, which move to a random
  tile of the box of ±7. A refused landing bars the tile for as long as it is listed (0044a9c5 asks
  no time), and letting the transport go forgets them all (00447079 calls slot 119, 0044706e,
  first), so the next crossing may land there **[sure]**. A ship an upgrade replaced in the same
  tick is, to its group, still the old one: empty, since the new one took its passengers over
  (00638b72), and dead, so it draws its tile and takes no order, and the landing is not refused
  **[sure: NeoEE, mixed game 5070, tick 7,421]**.
- **Checked on an island map** (2026-12-12): `cargo randommap "Large Islands" 2 3 7`, sampled
  twice a minute. Player 3 sailed with 16 fighters at 66 minutes and had 10 ashore on the enemy's
  island at 68; player 1 sailed with 14 at 70 and had 9 more ashore at 72. The towers there (16 a
  player) had killed both landings within about a minute. On Small
  Islands nobody built a Dock then (3.3.9 has why; fixed the same day). At 10ef01f4
  `cargo randommap` gives, at 90 minutes (Docks; transports; units on another island): Small Islands
  2 2 5: 5, 6; 4, 1; 11, 6. Small Islands 2 3 7: 6, 6, 6; 3, 2, 2; 16, 14, 8. Small Islands 3 4 11:
  7, 7, 6, 7; 3, 1, 4, 3; 7, 6, 17, 6. Large Islands 2 3 7: 7, 2, 7; 0, 0, 1; 7, 2, 5. On the
  smallest, Small Islands 1 3 7, nobody has a Dock at 90 minutes. Those games start with every
  citizen the script places (about 20 a player), where a base game's lobby keeps five, so they
  show that crossings happen, not when **[port]**.
- **Beached ships, corrected 2026-12-12** **[sure]**. 5005 (004500dc) and the walk of whoever is left
  ashore (0044ac8e) read the ship's load goal. The port looked for the unscripted ship's marker, which
  a ship with the game's own script never has, so no ship was ever beached and those left walked to the
  ship's tile, not to its passengers' (`+0x5c`). The tiles beside the ship are tested as
  `IsTilePassableForUnit` (0062c7c8) tests them, blockers included, and neither unit may be frozen.
- **Whom a beached ship waits for** **[sure]** (2026-12-22). 5005 walks the load goal's own set
  (`+0x28` to `+0x2c`), which keeps a passenger sent elsewhere until the goal goes or the clone is
  taken from its queue. The port asked only for those still boarding. Shown on mx3v0, tick 9269: a
  passenger a tile from its ship had been given a place to walk to, and NeoEE's ship was beached
  by it. The idle hook's citizens (0048ce8f, 00664fda on `goal+0x20`, disassembled) are of the same
  set. Both now ask `World::member`.
- **One player sitting on 13 or 14 transports** (reported on Small Islands 2; not seen again in the
  games below). By the reading the original would not keep them **[sure as read; not watched in the
  original]**: a crossing asks for population over capacity ships, from the pool first, and a ship
  handed back with passengers is sent by the pool to an idle spot where it unloads (00483a4d,
  00483d97, 5.2.17), after which it can be taken again. The port handed the ship back still
  loaded, and a loaded ship is never taken, so every crossing after it trained new ones. Since the
  idle placement is ported, `cargo randommap` gives at 90 minutes, before (89c40ed8) and after:
  Small Islands 2 2 5: transports 4, 0 then 3, 0, units aboard 10, 0 then 0, 0, on another island
  1, 0 both times; Small Islands 2 3 7: transports 0, 4, 0 then 0, 2, 0, aboard 0, 13, 0 then 0,
  on another island 0, 8, 0 then 0, 16, 0; Large Islands 2 3 7: aboard 11, 0, 0 then 0, 0, 1, on
  another island 6, 5, 8 then 7, 9, 4. One game each, so the last figures are no trend **[port]**.
- **The transports' own entries** **[sure]**. The sea's `FaceTile` (0044f958) is the sea's with
  goals that do not engage; both take the position afresh. The air's 0 (0044525d) takes its
  request in after the post is tested, so its task stays inactive, and its point is where the
  fliers stand; its 4001 (004451e5) moves only for a task of kind 1 or 10 to 12, which a transport
  never has; its 1002 (00445363) ends the flight time and empties the goals of fliers whose class
  has one. The sea's slot 64 (0044ffee) is never called: `AddUnit` (0045973a) calls slot 64 for a
  unit inside a container and the bomber's record (00406bf9) for a bomber, and no ship is either.
- **Read again and corrected 2026-12-12** **[sure]**. Slot 134 ends by looking, with a landing that
  stands, for a ship of its transport (`+0x23c`) that carries somebody, is idle (5000) and has no path or route
  search waiting (004a151c, 004a14ce): it has the landing chosen again (`landing::laden_at_rest`).
  Slot 141 lists the water bodies both areas touch (`+0xbc`) when the reference has none. The
  stall (0044c9b2) counts every laden ship with no waypoint whose head goal is gone or whose
  action is 5001, those standing by too. The unloading (00445a0f) puts the goal over the ship's
  head goal at the tile the approach gives, and sends the others to the tile's corner; aground
  (0044fe53) works its position out afresh; and the air's 8001 (00445457) does nothing on entry.
  Land's enemy town (0047d1c0) is the last town centre of the player's own list in the area. A
  ship lost while its passengers board has every ship left load again (slot 76, 00450401). Those orders
  are in the commander's count too (`+0x2c`, 0045cbea), by which the next member to choose a target in the same
  think waits longer (0046371e): in NeoEE a ship chose with ten of them counted, the port with none until
  2026-12-25, and a user's save parted 9 seconds later **[sure]**.
- **Gaps** **[gap]**: the port keeps eight refused landings.

### 5.3 Targets

**Region** (`BestInfluenceRegionToAttack` 00455ecf, reached from `FUN_004564fb` and land's
`FUN_00454485`), read in the decompilation **[sure for the flow]**: with the group word `+0x68`
clear and the location on the map, the candidates are the target player's (the group's `+0x48`)
regions from its intelligence file (`FUN_0045590b`, `FUN_0047d258`, read in the disassembly
2026-11-28, **[sure]**; `computer::attack_regions` gives the steps): the target's complex
buildings on the map (slot 21) in its unit list's order, or with none every complex unit on the
map in reverse, its path points (object 223) and projectiles among them, so that a player whose
towns are gone is still attacked where its patrol points stand (0047d2e1 asks only `+0x30` and
the tile; seen in NeoEE 2026-12-22, a game where the target had five path points and nothing
else); `std::sort` by influence cell (y up, then x down: `FUN_0047f922`,
`FUN_00417aa4`) and `std::unique` per cell, so one region per cell, the first the sort leaves;
each scored by the target's own influence in its cell and the ring two cells round it
(`FUN_0047d5c4`, `FUN_00633338(x, y, 2)`, `FUN_0048082c`), plus the target's largest town's size
for a region on the asker's largest town's continent when the two largest towns' continents
differ (`FUN_0047e5be`); then `std::sort` by `FUN_0042dc21` (one of unit class 19 against one
not: "before" both ways; both 19: lower score first; neither: higher first). **No address is
compared** in either sort or the unique: an earlier reading took the pairs to be sorted by
their unit pointers. Complex units come from a pool (`UMemoryPool<EEComplexUnit>`, 500 a block,
up to 40, `FUN_005ea0d9(500, 40)`, `FUN_005f22dc`, `FUN_005f21f1`, `FUN_005f20fb`) that hands out
a block's highest free index first and takes a freed slot back on top, so addresses fall with
creation within a block; a slot returns when the unit's last reference is released (slot 13,
`FUN_005ed71e`, through `FUN_004fcad3`), which the port does not track; but no search read so far
compares units' addresses. The sort that searches use once a unit wider than a
tile is listed (`VectorSortUniqueErase_00411bd1`) is by unit id, lowest first (`+0x24`;
`game::regions::sort_by_id`), the House search's neighbours (`FUN_00488b73`) among them.
Every candidate then scores the same constant (`FUN_0042dd02`), so the multimap keeps them in
the reverse of the list's order and the first that slot 50 accepts wins: **the last reachable
region**. Slot 50 (`CanReachLocation` 004482be) for land: no units, or the location's area in
the units' continent (`+0xda`), true; no area, or area kind 3 (cliffs), false; else a unit fitting a
helicopter or a ship (`+0x601`, `+0x603`), a helicopter alone where every area touching the
location's is cliffs (`FUN_004264fc`); for an area of water also a unit that may enter deep water
(`+0x5d7`); and, where the cliffs close it in, a helicopter transport (unit class 0x11) among the
classes the player can build now (`FUN_00431269`). Ported (`computer::land_reach`). The task
becomes kind 2, active, and is re-tested at once (slot 77, so slot 113); failing, the guard-post
chain (`ChooseGuardPost_004769f7`, with its draws), the area record as kind 1 when `+0x68` is
set, and last kind 8 at the sub-group's point `+0xe4`. The port (`groups::region`) takes the
target's buildings in the world's unit order **[gap: the influence sort]**, the re-test, and kind 8 at the point when nothing
holds **[gap: the guard posts]**. The air strike (`FUN_00455d09`) and the sea's
`ChooseSeaGuardPost` are read since (5.2.7, 5.2.14). Routes use the
`EEAIGPGModifier*RoutePlanner` influence costs **[gap]**.

**Per unit**, read in the decompilation and in the disassembly of the user's `Empire Earth.exe`
(`EECPAttackSubGroupUnit` vtable 00827844; the port is `game::computer::targeting`):

- **`ScoreTarget`** (slot 9, 00463173) **[sure]**, an integer, no draw (an earlier reading's
  "jitter" was the truncations). The `dbaiunittargeting` row (`FUN_004cef72` keeps words 0..8
  from 0x6c and word 9 from 0x9c) is Melee for range (stats `+0x9c`) at most 2 (`DAT_00825784`),
  Short for range at most sight (stats `+0xa4`) + 0.5, else Long. Score 5, or word 0 + 5 when
  the candidate's action is attacking this unit; + word 2 when the squared tile distance to
  the candidate's nearest footprint tile (`FUN_0061680d`; 1 when 0) is at most range²; + word 4
  when its attack (stats `+0xd8`) is greater; + word 3 when its speed (stats `+0xac`) is
  greater; + word 8 (-500) when its speed is 0; + trunc(word 7 / that distance) unless it is a
  building (class slot 21); + trunc(word 6 × `FamilyDamageFactor`). The schema's
  `target_hit_points_score` and `dead_target_score` are these speed words. As read, the family
  factor is the attacker's ammunition against **the attacker's own** family: the call passes
  the attacker's class where the candidate's is expected.
- **The sort score** (slot 2, 00461854) **[sure as read]**: 0 when the attacker's ammunition
  does not hurt the candidate's family (`FUN_00464f8a`); else, storing to `f32` after each step:
  factor × 9; + min(score / (word 9 × 3) × 20, 20), word 9 of the Melee row when the class is
  melee (`+0x61a`), else Long when range > sight + 0.5, else Short; + (1 − min(d² / s, 1)) × 20,
  d² between positions and s = 256, 400 or 576 by that row; + min(threat ratio × 0.5, 1) × 8
  (slot 26, 004617ec: `+0x540` of the candidate over the attacker's, 0 unless both positive);
  + damage × 8 (slot 25, 004617c3: 1 − min(hp / max hp, 1)); + clamp(attack ratio, 0.01, 1.5)
  × 9 when both attack; + c × 12 + c × 9 + min(kills `u+0x332` / 12, 1), c from slot 24
  (00461768: 0 when the candidate's kind is one of the attacker's three counter kinds
  `+0x4d0..+0x4d8`, `FUN_00409835`; 1 when the attacker's is one of the candidate's; else 0.5);
  + 5 when the candidate's area effect (stats `+0xa0`) exceeds 1, + 10 when the attacker's does;
  × 1.75 (× 0.25 when negative) for a wall (`+0x612`) on the tile of a sub-group in state 2002;
  + 40 for an attacker of kind 20 against a `+0x61e` class; + 5 × the count at the candidate's
  `+0x70`; + 8 for a candidate of kind 3; + 10 when the candidate belongs to the task's player
  (`+0x11c`) or is not hostile to it; a building that cannot move and that the attacker does
  not counter × 0.4 (when negative × 1.4, a wall × 2.1); within range, × 1.1 for melee, else
  when positive or with class flag `+0x5d4` bit 2 × 6.75 for kind 10 and × 1.4 for the rest;
  with the task active and its target unit's tech node of kind 4, × 3 and the sign of a
  negative flipped, then × 10 or × 0.1 (task player's) and × 0.25 or × 1.25 (others'); last,
  when nonzero and the candidate's `+0x318` is positive, a crowding factor 1 − min(0.068 ×
  (`+0x318` or its excess over the sub-group's units per listed fighter), 0.98), halved for
  kinds 10 and 20 in range (1 + it when the score is not positive), 0 becoming 1.
- **`FindBestTarget`** (slot 4, 004620df) **[sure for the flow]**: over the fighters' list then
  the rest (the other way round for kind 20), each from its back, skipping candidates marked
  unreachable and those scoring 0, it fills a multimap highest first, an equal score after
  those already in (`FUN_00408f25`). The best is taken, except: when neither it nor the current
  target (if listed) is a still building (slot 21, class speed 0 and attack 0), the current is
  kept unless the best beats it by 28 (`DAT_008278f0`); when both are still, the current stays
  (but for a non-wall best against a wall current, compared as before); when only the best is
  still, the first candidate in order that is not is taken. The second list is tried only when
  the first gives nothing.
- **The tests of a new choice** (004624b2 to 00462837, read in the disassembly) **[sure]**. The
  current target is taken untested. Any other that fails is given up for 30 s
  (`MarkTargetUnreachable_005e8651`), taken out, and the next best tried. In order, with `R²` the
  unit's squared range: (1) its sub-sector was given up by an earlier failure of this search;
  (2) when closer than `2R²`: a target standing still at `R²` or more, for a class that is not
  melee and sees as far as it shoots; one within the class's minimum range; or a blocked line of
  fire (00637f5a), unless the class shoots over obstacles or high; each passes when the last
  blocker found is the target; (3) `CanReachTargetSubsector_0062a522`, counted in the commander's
  `+0x2c`, whose failure gives up the target's sub-sector; for a wall `CanPathToUnit_0062d696`
  too; (4) when 0062a522 left a point in a sub-sector that is neither's: it passes when that
  opens into the target's and the target's is a building's, a wall's or a gate's; else a melee
  class fails, as does a point `2R²` or more from the target's tile or with a wall between
  (00637d65; a wall that is not the target gives up the sub-sector); else the point is the spot
  the unit goes to behind its attack (slot 7).
- **`CanReachTargetSubsector_0062a522`** **[sure]**: true at once for a class that does not move
  or needs no path, for one sub-sector, or for a tile in none; false for a unit or target held by
  another. Else a route query of no unit from tile to tile with the class's allowance, run to its
  end, of 10 pops, or 25 when the squared distance is above 64. Its last sub-sector must be the
  target's, or open into it when that is a building's, a wall's or a gate's; or, for a class that
  is not melee, hold a tile within range of the target's (the nearest one,
  `U2DSparseArrayPointContainer::GetClosestPoint`), which is then the point left. Port of both:
  `computer::reach`.
- **`UpdateTarget`** (slot 5, 0046286f) **[sure]**: with nothing found the old target stays;
  the same target is re-ordered only when the unit's action is not already attacking it; a new
  one is stored and ordered through the sub-group's slot 7.
- `CanAttackTarget` (slot 11, 00463b0d) uses the family table as read (`DAT_008d200c`) and the
  unreachable mark; the walk above does not call it.

The fields, read again (0061c35b, 005e8715, 0060ad45) **[sure]**: `+0x70` is the begin of the
candidate's occupant vector (`LoadOccupant` 005e8715 pushes; garrisons do not), counted by a
generic vector size (0042e347, 00461b1c) and × 5 (`DAT_00825acc`); `+0x612` is membership of
dbunitset 9 (walls, 00621eb4); `+0x61e` is object 0x2f or 0x1cd..0x1d2 (0061ccc3), + 40 for an
attacker of kind 20 (00461af9); `+0x5d4` bit 2 is a unit class in {4, 8, 10, 14, 18, 21, 22,
27}, tested on the **attacker's** class (00461c51): within range a non-melee attacker scales
when the score is positive or it has the bit. The still-building factor is × 0.4, or when
negative × 2.1 for a wall (`DAT_008278d4`) and × 1.4 otherwise (00461bd2). In `FindBestTarget`,
when both are still, a wall current against a non-wall best compares by 28, otherwise the
current stays (0046247c). `+0x318` counts the live computer `EEUGAttackUnit` goals aimed at
the unit (raised in the constructor 0060ad45 when the attacker's owner is a computer and its
`class+0x620` is clear, lowered in 0060ae77, reset in 005ed238), not the sub-group's units.

The port scores and chooses as above, with the occupants (passengers of a transport class,
`World::aboard`), the wall set, the `+0x61e` objects (the class index taken as the object id),
bit 2, and the crowding count `+0x318` (`game::crowding`: a counter the goals' constructor
raises and destructor lowers, not a census; a goal's in-place change of target moves nothing,
so the first target keeps its raise). The factor, disassembled (00461d7a..00461ea5): with the
score nonzero and the count `c` positive, `q` = the sub-group's units (`+0x54`, `FUN_00409870`)
over its listed fighters (`+0x34`), the share is `c × 0.068` (`((c − q) + q) × 0.068` on the
x87 when `q < c`); an attacker of kind 10 or 20 reloads it stored to an `f32`, halved in range;
at most 0.98 (`DAT_008278c0`); the score times `1 − share`, or `1 + share` when not positive,
stored, 0 becoming 1. Its gaps, each taken as the value that leaves the score alone **[gap]**:
aircraft parked in
an airport as occupants and the task target (the port's are never set); the
unreachable marks (a 30 s per-unit list, `MarkTargetUnreachable_005e8651`) and the tests after
the choice (sector, line of fire, path, linked areas). The calamity escapes are in 5.2.31. The candidate's kill counter `u+0x332` is
kept (`Unit::kills`): one for each direct hit, main or splash, that leaves its victim below one
hit point (0061de61, 0061dae6; a projectile's kills count on the projectile, so they are lost)
**[likely]**, added last as `min(kills × 1/12, 1)` to the unstored sum (00461a28) **[sure]**.
The task's player is the sub-group's own (`+0x11c`) **[sure]**: `TakeTask` copies it with the
task, and a post chosen in state 0 names the group's (`+0x48`: 00454485, 004543bc, 0045462a), but
an attack's answer (0047111d) and a wonder's defence (0047283e) name the hostile player they
draw, a wonder's attack (00472427) the wonder's owner, and a listed task (0046f289) its target's
owner or a draw, which only the sea's post (0045462a) keeps: the guard post of land and air
(004769f7) stores the group's player over it (00476c49). The port kept the group's for these until 2026-12-22, so a ship of an answering
sub-group scored the group's enemy 10 too high (seed 30002 at tick 6,658). Steps between stores are in `f64`, not the x87's 80 bits **[likely]
bit-exact**. The rows default to the 1.13 data (`targeting::SHIPPED`, checked against the user's
file by `users_targeting.rs`); `Computers::set_targeting` takes another table.

**Response to being attacked**: see 5.3.1, which corrects the earlier summary here (the
buckets count lost citizens, not hits, and "5" is a swept unit's order point, not a ranged
attacker).

- **The conditions, disassembled 2026-12-14** **[sure]**. The sea transport's (004502cd, also the
  sea's vtable 008270f8 slot 75) and the air transport's (004458f1) answer, before falling back
  to the sea's (0044f201) or the base's (0045e888): 1000 slot 4; 1002 and 4003 the partner
  (`+0x1e8`) has members; 2002 (sea) no partner; 3009 no partner, no members, or an active
  kind 8; 4000 the partner's members inside a transport (land's slot 123, 00447a2a) equal its
  member count; 4002 no partner, or none of them inside and the passage `+0x1f0` 2; 4001 and
  4004 false; 5005 (sea) the beached test 004500dc. The air's also answers 2000 and 2003 as
  "the partner has members" and 2002 as "no partner". The port had 4002 count what rides in the transport's own
  ships (mixin slot 1, 0044f7c4), which nothing calls; it now asks land's slot 123. That slot
  counts a member inside any container that lists it (`+0x1d8`, 0044e4e0), not only the party's
  own ships, so one riding a ship its transport has lost is aboard for 4000, 4002 and 4004. The
  port counted its own transport's ships alone until 2026-12-22.

#### 5.3.1 The hit buckets and the answer, read in the disassembly (2026-11-28)

**The callers of `RecordAttackOnUnit` (0046fd28)** **[sure]**. Two, both direct: the combat hook
of `EEComputerPlayer::OnUnitKilled` (slot 49, 0043f736 → `CombatHookOnUnitAttacked_00471f8e`,
which slot 19, 004301cd, runs on a living unit too, 4.2;
`ret 4`, `this` the combat manager in ECX, its argument the dead unit) and slot 43 (0043f4ed,
the path manager's sweep). The hook, with the unit's complex record (`+0x30`) and the game not
loading (`DAT_00918e98` clear, or `DAT_00918ea3` set, which it is while a load kills the stranded, 1.6): a fighting class
(`IsCombatUnitClass_00470823`) leaves the personnel (`RemoveUnit_00483ccb`) and the attack
commander (`RemoveUnit` 00451684); otherwise a unit with `u+0x347` (unit classes 6 and 22,
set at birth by `EEComplexUnit::Initialize_005ed24b`) calls `RecordAttackOnUnit(unit, 0)`. Both
branches return first when the game's unit pairs (`+0xec`, `AttackPairRelation_00546478`) name
the unit as the first of a same-owner pair (1). Slot 43 calls it with 1 for a unit with
`u+0x347`.

The civilization manager's hook runs before it (0043f75e → `CivManagerOnUnitAttacked_0046e246`,
0046e252 → `RequeueDeadUnit_00490866`), so when the answer is made the dead unit has left its
class's record: the citizens over their share (0042d0de) and the room of the group the answer
forms no longer count it (NeoEE, deathmatch 1125, tick 14,310: a room of 0, where counting it let
another citizen go and made the room 1).

**`RecordAttackOnUnit(unit, flag)`** **[sure]**. Nothing unless the influence grid
(`DAT_00918e20`) exists, `DAT_00918e98` and `DAT_00918e99` are clear, the manager's `+0x64` is
set (0 only while the think's end kills the swept units, 0043fb00), its player is in and the
unit stands on the map (`+0x1c` not -10000). The cell is the tile over the grid's side (`+8`, 9:
the grid's constructor `FUN_004a028d` passes 9 to `FUN_004a07c9`), weight 1; with the flag and
an order (`+0x1ec`), its slot 10 point, when either coordinate is above 0.0 (`DAT_00824e64`),
floored, gives the cell and weight 5. The map at `+0x04` (`FUN_00472d82`, keyed by the cell
pair) inserts a new cell with the weight; a known one adds it and, past 20 (`0x14 <`),
`RespondToAttack(player, unit tile, 0, 0, 1, 1, 1)` (slot 1) runs and the cell is erased
(`FUN_00416e8f`). A dead unit has no order: `EEComplexUnit::Kill` (005ed43f) empties every goal
queue (005ed6ac) and clears `+0x1ec` (005ed704), so a citizen the think killed, handed over once
more by the next sweep while its body lies there, counts one at its own cell. The port leaves a
dying unit its goal for its script, and counted five at its site until 2026-12-23: four such
citizens made a computer player answer an attack NeoEE did not (`respond::order_point`). Nothing else reads or clears the map. The answer runs inside the call, so in a
sweep it comes between two units handed over: a citizen it lets go to make room for the group's
fighters (`FUN_00430d40`) stands on the think's kill list between them and dies between them, and
which citizens are free to take over a dead builder's site depends on that order (a saved battle
parted from NeoEE after 10,237 ticks by it, 2026-12-22; `Computers::take_swept`).

**`RespondToAttack`** (0047111d) is described in 8.y; what the helpers do **[sure]**:
`FUN_004737e7` and `FUN_0047384b` walk the attack commander's groups (`+0x14`) from the last,
each one's sub-groups from the last (`FUN_00473a06`, `FUN_00473a8c`), into a vector the caller
then walks from its last into the multimap, so equal distances keep groups first to last.
`FUN_00473a53` keeps a sub-group with units, not in 2006, active and of kind 10. `FUN_0046f015`
(the bytes: near water, then the caller's 6th, 8th and 7th arguments, all 1 from both callers)
keeps, after a guard (no units, 2006, post 2, or active in mode 3: only mode 3 with units, post
not 2, and a target that is no wonder passes), by the sub-group's kind `+0x1d4`: 0 the second
byte, 1 and 6 the first and the third, 2 the fourth, 3 and 4 never, 5 the second or the fourth,
others always. The re-test in the edge-area branch is slot 77 (0x134, `0045f1a3`), whose kinds
1, 10 and 11 share slot 115 (0x1cc) and 7 and 12 slot 117 (0x1d4). The "near" walk reads the
area record's tile list (`+0x68`, its vector `+0x6c..+0x70`), squared distance below 37, only
when the map's water tiles (`DAT_00917ce4`) are above 300. The needed strength
(`FUN_0047051f`: the player's slot 0x7c(0), `_ftol`) feeds only the overwritten sum. The flare
hook (slot 38, 0043d724): a computer player still in (`+0x467` clear) calls slot 1 with the
sender, the tile and five 1s.

Ported in `computer::respond` (the buckets, saved and hashed once one counts; both hooks; the
flare's; the answer and its group), with the task kinds 10 and 11 held as kind 1 is throughout
`computer::groups` (`groups::holds`). Since `port/computer12` the answers run inside the
world's step: the hook notes the answer, and the world calls its players' hook at once, asking
for answers (`game::participants::Asked::Answers`, `World::answer_now`, which `Computers::step` answers with the sweep's
hand-over and the answers alone, and `Triggers::step` and lockstep's `Scenario` pass over):
after each command (a flare, a kill), after the path sweep (slot 43's units are taken there),
after the area effects, after each unit's or shot's turn, after the calamities and after the
trigger pass. Since `port/computer16` a death is answered inside its `Kill`, as the original
does (`computer::kill_answer`): the computer players lend the world a copy of what their answer
reads that the world does not hold (the attribute table, the roster, the targeting rows, the
game's difficulty and options) at every step, and a bucket passing 20 runs `RespondToAttack`
there and then, before the rest of the dying unit's or shot's turn draws. A world loaded from a
save asks its hook to lend at the start of its first tick. Since `port/computer18` a death in the
trigger pass (after the computer players have stepped and put their state back) is answered
inside its `Kill` too. Stand-ins: while a computer player thinks (`World::thinking`, its state
held apart from the world) a death's answer still waits for the hook's end; the port's
sub-groups are listed in slot then type order, and a swept unit's point is the head goal's raw
point when the port keeps one.
Since `port/computer10`: the flare's sender, when a person, hears the reply (the chat byte is
the "may make" byte from both callers; `computer::chat`, 5.7), and a made group's casters join
its land sub-group as every group's do (5.6.0). A computer player's fighter (`IsCombatUnitClass_00470823`: a class that moves, of unit class 3, 4, 5, 7, 8, 10, 13 to 18, 21, 23 or 26 to 28, not class 0x182) leaves its sub-group as it dies (`RemoveUnit` 00451684 → `FUN_004570e5`, groups and sub-groups from the last), not at its next update (`groups::drop_member`). A sub-group it empties posts its own removal (kind 1) and stands in the vector, updated like any other and free to take a new unit, until its group's next update runs the order after its sub-groups' updates. Its leaving the personnel, read in the decompilation (2026-11-28) **[sure]**: `EECPPersonnel::RemoveUnit_00483ccb` erases it from the pool (the multimap by object id `class+0x4b8` at `+0x4..+0x8`) or else offers it to every request (`ReleaseUnitFromPersonnelRequests_0048375a` → `FUN_0048206e`: the slot erased, the filled count `+0x38` lowered, the share `+0x24` recomputed, 1.0 for an empty list); when found and not a transport container (`FUN_00482a7a`), the area groups (those with `+0x68` set) let it go (`FUN_004717e1` → 00451557 → `FUN_004570e5`, from the last) and its `+0x324` becomes 0x46cd6; then the hook's `RemoveUnit` 00451684 walks every group. The port makes the same three walks since `port/aimil3` (`World::remove_from_personnel`, with `personnel::release_requests`, `groups::leave_area` and `groups::drop_member`): a unit can stand in a request and an area group, or twice in one. The walk of a group's sub-groups ends at one that empties, and goes on past one with units left (004570e5). The dying unit's `+0x324` is not kept.

#### 5.2.26 Standing by, and the Priest's record, read in the disassembly (2026-12-12)

**Standing by** **[sure]**. Slot 9 of a sub-group (0045a01e) stores a byte in `+0x1df` and in the
record byte `+0x82` of each member whose unit has hit points. With 1 it is called from
`FUN_00454b90(player, 0)`, for every sub-group of every group whose enemy (`+0x48`) is that
player: `EESMEffect::Execute`'s diplomacy effect (005ae5cd), once it has set a stance that is not
war between two different players, calls the acting player's slot 22 (0043033e, through
`FUN_0046fd01` and `FUN_004510f2`). The other caller is a land sub-group's own state as its sea
transport takes it (00449159) **[not ported]**. A member standing by is unavailable
(`IsUnavailable` 004447a1), as one with no hit points is: it is given no order (slots 7, 63, 81
and 131), `GetPosition` (0045a524) lists it only when no other member answers, and slot 111
(0045f154) runs no update of its own. A split (00447984, 0045b407) marks the records it makes
when the byte `+0x1df` it copied is set. The formation's analysis (00451db0) does not ask.

**Who has one** (004553e2..0045540c, disassembled) **[sure]**: a unit of unit class 13, 14 or 26
whose object is the Priest (`class+0x4b8` 1) gets kind 6, and one in the cybers' set (`+0x622`)
kind 7. The rest of those unit classes get the plain record: the Mech Tempest (object 267, unit
class 13) is sent at enemies like any fighter. Until 2026-12-22 the port went by the unit class
alone, so a computer's Tempest took only what a Priest may convert, and stood idle (fleet game 381).

**`EECPASGUPriest`** (vtable 00825708; the MechPriest's 00825458 has the same slots) **[sure]**:

| Slot | At | Where it differs from the base |
| --- | --- | --- |
| 4 | 00409acd | The target `FindBestTarget` chose is given up when the Priest may not convert it (`FUN_0062d65d`, the class's slot 55); the search's mark `+0x74` still says one was found. |
| 5 | 00409afe | Orders only when the class has action 2004, where the base asks for 2016; and the same target is no new order only while the unit's order (`+0x1ec`) attacks it, where the base looks at the queue's last goal too. So a Priest walking to its firing spot is ordered again at each retarget, and the attack replaces the walk (seen in an emulated game). |
| 11 | 00409b9b | The base's test, then the conversion test. |
| 25 | 00409aaa | The share of hit points **left**, at most 1, where the base gives the share lost. |

The Prophet's slot 11 (0040c6e5, shared by the Hero and the MechProphet) asks its calamity
analyzers first: from the last, one not spent (`+0x35` 0) with a family set (`+0x14`) answers by
whether the set holds the target's class, and only with none does the base's test run. The test
builds no analyzers: the record's first update does (0040c58d), and the scan (0045be53) runs
before the members' updates (0045f154). So the first scan after a caster joins a new sub-group
drops, in slot 93 (0045d45c), every enemy that only its powers could touch, and it stands idle
until the next scan (seen in an emulated game: a Prophet moved to a group of its own with an enemy
13 tiles off cast nothing at the scan after). A record's next time (`+0x70`), 0 until its first
update and in no file, tells the two apart in the port (`prophets::affects`).

Ported in `computer::groups` (`stand_by`, `ready`, `locate`, `update_members`, `split_off`),
`computer::targeting` (`priest_takes`, `damage_and_threat`) and `computer::breach::can_attack`.

#### 5.2.27 The area groups, live, read in the decompilation (2026-12-12)

`AddNewUnitToPool` (00483c59) always ends in `FUN_00482425`, and the continent manager's byte
`+0x130` that would stop it is 1 only while the map's areas are made (`FUN_00426a47`). So **every**
fighter the personnel takes in play, not only a restart's, joins a group of its area **[sure]**.

- `FUN_00482425` asks: the AI active (`+0xef9`), the game running, the areas made, not a transport
  class, not taken by `FUN_00470652` → `FUN_00451391` (asked for classes with bit 1 of `+0x5d4`
  alone), the player still in (`+0x467`), the busy byte `+0x34` clear.
  `FUN_00470652` clears `al` before it tests the class, so it answers no for every ship and flier
  **[sure, disassembled]**: one handed back while it still guards its area (a request deleted,
  00483c59) is offered to the area's groups again, and is in two sub-groups when its own is not
  the last with room (`AddUnit` on its own only runs slot 96, the air's draws).
- **The storms** **[sure, NeoEE game 1114]**. The Hurricane and the Anti Matter Storm a computer
  player's prophet calls up move (`+0x430` above 0) and are of fighting unit classes, so
  `IsCombatUnitClass_00470823` takes them, their player's slot 48 hands them over as any unit
  made, and each guards the area it was made in until it ends, in a sub-group of type 7 or 8.
  Such a sub-group may always answer an attack (0046f015) or a wonder (00473b26).
- A unit leaves by `FUN_004570e5`, group by group from the last (00451557, 00451684): each
  sub-group from the back lets it go (slot 76); one that empties ends the walk with a yes, and
  past one that keeps members it goes on, the group's answer being the last one asked's. So a
  unit in two sub-groups leaves both, unless the first it leaves is emptied **[sure]**.
- `FUN_00450e07`: the groups whose `+0x68` is the unit's area, from the last, each with a
  sub-group at least, are offered it through `FUN_00453e10`; else a new group of the area.
- **The player it is against** is drawn for each new sub-group (`PickRandomHostilePlayer`
  0047d99a) and put in that sub-group's own task (`+0xfc`, its player `+0x11c`, which the score of
  an enemy reads at 00461b64); the group's own (`+0x48`) is only the last drawn. The port kept the
  group's alone until 2026-12-22 (seed 50004 of the emulator parted on it at tick 3532).
- `FUN_00453e10`: a transport without the land flag is refused. From the last, a sub-group of the
  unit's type with fewer than ten units takes it. Else `PickRandomHostilePlayer`'s draw (or the
  unit's owner) is the group's enemy and a sub-group of the type is made (0 land, 1 and 7 sea, 2
  air, 5 and 8 helicopter, 6 submarine; 3 and 4 make none). Types other than 0, 5 and 8 take the
  area record's point (location kind 1). Types 0, 5 and 8 draw one fraction: under 0.65
  (`DAT_00825500`) with towns, the player's towns sorted (`StdSort_0045887a`) and walked from the
  last for the first in the unit's area (kind 5, its slot `+0x20` point); else the adjacent areas
  (`FUN_00425834`; with none, the towns branch): by squared distance, four kept, shuffled
  (`FUN_00458937`), the first (kind 2). Failing all, the area record's point. The task is kind 1,
  active, taken by slot 5. Its location names the town (`+0x60`, 004541ba), so a land task ends at
  its next re-test once the town is gone, as when two towns join (slot 115) **[sure: party game
  7013, tick 7,974]**.
- **A new sub-group's position** **[sure]**. The first unit's `AddUnit` (0045973a) ends in slot 96
  (0045d7bb), which finds the new sub-group's point `+0xe8` off the map and calls slot 81 (the
  air's 00442628, the base's 0045ad9b). That asks the position (slot 16, unforced), so the point is
  the units' position and the cache's five seconds (5.2.19) start as the unit joins. An airplane
  stands at its Airport's tile then, so its first scans grow a box round the Airport, not round
  the airplane. The port took the unit's own tile and left the cache empty until 2026-12-22
  (NeoEE, computer game 10005: the scan at tick 15862 listed three enemies too many, and a B-52
  took one of them for its target at 15916).
  The base's slot 81 then orders every member that can take an order to the point, the last first
  (0045af18..0045af6b, `OrderUnit` with action 8000), so a new sub-group's first unit gets two
  orders, its join's (0045987a) and this one, and both count in the commander's `+0x2c`, which
  sets the retarget times of the same think (0046370e). The port gave and counted only the first
  until 2026-12-22 (oracle seed 40004: a retarget time 100 ms early at tick 8,071 made a third
  member choose at 8,161). The air's slot 81 orders nobody.
- **An area group made while a file loads** **[sure: read, and probed in one scenario]**. Slot 96
  runs slot 81 only with `DAT_00918e98` clear (0045d7d4), and the set-up of a file's game sends the
  computer players' pools to their area groups with it up. So those sub-groups have a task and
  members, each with its join's order, but a point still off the map. The first unit to join one in
  play, or to leave it with somebody left (0045d91d, 0045ef36), has slot 81 take the point and order
  every member there, each order counted. In Warriors from the Sea a unit leaves such a
  sub-group at tick 31, and two warriors left in it turn from their patrol to its place (NeoEE at
  0045d7e6, in the removal that returns to 0045d91d). The port gave the point and the second order
  during the load, and called nobody as a unit left, until 2026-12-23 (`claim::gather_lost`).

What leaving one looks like **[sure]**: a unit may be in the pool or in a request and in an area
group at once. It leaves the area group when its request is taken in at 1001 (00482028 →
`FUN_004717e1` → `RemoveUnitFromActiveGroups` 00451557, which asks the groups with `+0x68` set),
when it converts (00483114) and when the personnel lets it go (00483ccb). A disbanded area group
(`Disband` 0045b4fb with `+0x68` set) hands each unit but a transport to `FUN_00450e07` again, not
to the pool. The re-task (00451334), the defence groups' list and the orders to a side skip groups
with `+0x68` set; the claim (00450dc2) walks them all.

**The port** (2026-12-12, port/start1), `computer::area_groups`: `place` is `FUN_00482425` with its
tests, `join` `FUN_00450e07` and `offer` `FUN_00453e10`, run at the end of every `AddNewUnitToPool`
(`World::add_to_personnel`), for each member of a disbanded area group, and for each pooled unit
of a loaded game's restart, which had a single land group of its own before. At that restart the
enemy draw is left out, as the live trace shows none (`notes/parity.md` 7.14): with it all four
replays differ from tick 0 **[sure]**. `groups::grouped`
answers no for a member of an area group alone, so the launchers, the defences and the explorers
still find it at hand; `groups::leave_area` (00451557) lets it go as the rally takes it in, as a
defence takes it, and as it leaves the pool. An area group makes no split (slot 91 asks for
`+0x68` clear).

Read again 2026-12-14 (`port/attack`) **[sure]**: `FUN_00450e07` offers the unit to each group of
the area with a sub-group, from the last, until `FUN_00453e10` takes it, and that one refuses only
a transport without the land flag; so in the original one group of an area takes every unit,
pushing a new sub-group to the back of its vector (`FUN_0045756b`) whenever the last of the type
with room is full. The walk for room is the vector's, from the back: the count is tested first
(`FUN_004a670a`, under ten), then the type (`+0x1d4`). The port now keeps an area group's vector
in the order its sub-groups were made (`groups::vector`, `push_area`), and the claim (00450dc2)
walks every group's vector so. Until 2026-12-25 a group kept 25 places for land's sub-groups, nine
each for the sea's and the air's and five each for the helicopters' and the submarines', and passed
a unit past them to a further group of the area, with that group's draws; and a player kept eighty
area groups, past which a unit stayed in the pool alone. Now one group takes them all, as the
original's does (256 of each type, 5.2.34).

At a loaded game's set-up and start the AI's slot 55 runs `UpdateAllGroups` (004514a5, through
`FUN_004716bc`): each group from the last runs its slot 2 (`CountUnitsByArea` 00456154): each
sub-group from the back runs slot 65 (`ApplyObjectLocation` 0045d624), and an area group's area
becomes the one where most of its units stand, the sub-groups' units counted in each sub-group's
most common area (slot 46), the lowest id of the most, or 0 when no sub-group stands in one
(ported, `area_groups::refresh`, but for slot 65). No draws. Types 7 and 8 are left out, as everywhere. The tag `+0x324` (290002, 290005) is not
kept: nothing was found to read it but the copies a save and a swap make **[likely]**.

A land or sea sub-group is split at the rally too, ported 2026-12-12. Land's 1001 (00447b87)
counts its members' areas (slot 29, 0045b826, those inside something left out) and the sea's
(0044e878) their water bodies (slot 30, 0045b9bd); with more than one it posts a split (kind 2).
Land's then goes by the sub-group's mode, 0, so the coin `U(0, 2)` is drawn and the first half of
the members leave, whichever area they stand on (`groups::drawn_half`, 0045bfc9's last branch);
the sea's (slot 37, 0045082a) hands over the largest body's members, with no draw. The same half,
with its coin, is what land's slot 37 (00447c73) falls back to for a transport with no ships yet
that can take everybody. The sea transports keep
0044e878 as their slot 85, so ships taken from two lakes part as well: those that leave are a
transport's sub-group with nobody to carry (type 3 from 00455986), which disbands (0 → 8002).

**A group's orders** (`EECPAGOrder`, 0045717d, 004562c0) **[sure]**. A group has one queue, run
from the front after its sub-groups' updates. What a sub-group posts between updates waits there
too: its removal when its last unit dies (004570e5), and the split of whoever a lost ship's
passengers leave without room (00450401, 0044ac8e). Two splits of one sub-group posted in an
update both run, the second on what the first left (00456e92 gives up with fewer than two). The
removal (00455790) drops the sub-group's other orders. `groups::Group::post`, `run_posted`; saved
since version 282.

`BoardTransport` (0044ac8e) splits its list by a ship's class once, with the group's first ship
(slot 63, 0060a1fe), and gives each ship's load goal to everybody packed into that ship: neither it
nor the goal's constructor (0061487f, 00613080) asks the ship they go to. The island load
(0048cc10) asks nothing at all of its citizens. So one the ship cannot take sets out for it all
the same. The port asked each ship again and sent the refused walking (`World::load_list`,
`First::Anew` and `First::Clear`).

**The transports made with a group** (00454c70, 00455251) **[sure]** stand in its vector where
their type does, 3 and 4, between the air's and the helicopters', and are given the post, the
objective and the task like the fighting sub-groups, drawing for the task in their turn.

**Land's post off the map** (00454485) **[sure]**: with no active task, land takes its post as its
location, but where `MapGetTileAtPoint` (0040dd00) finds no tile there, the place its units stand
(slot 18). The sea's (0045462a) and the air's (004543bc) do not ask.

#### 5.2.28 The air's orders, read in the decompilation and the disassembly (2026-12-12)

An airplane at rest is inside its Airport and off the map (`+0x1c` -10000, its holder at
`+0x1d8`). The base's `OrderUnit` (slot 57, 0045cbea) refuses a unit off the map; the air's
(00442ad8) takes one with a holder, and the Airport launches it on the goal it finds in its
queue. Every order of an air sub-group ends there, so this one exception is what makes a computer
player's air groups fly **[sure]**. The port asked for units on the map alone, so its air groups
never left; `computer::air_orders` has the air's own orders now (its header lists them by slot: 7,
26, 57, 63, 64, 88, 102 and 124).

- None of them counts among the think's orders: 00442ad8 has no counter, the base's raises
  `+0x2c` of the attack commander.
- Slot 63 sends to the tile's corner, slot 64 to its middle; both at height 0.
- Slot 102 (00443952) runs with every change of members (slot 96) and draws `U(0.15, 0.4)`,
  `U(0.35, 0.7)`, then a fraction a family an airplane's ammunition hurts (Bombers 36 and 32, the
  rest 20). What it picks goes on a list (`+0x14` of the record) nothing reads.
- Slot 120's reach and the post are 5.2.7's and `air_strike`'s. Slot 50 (004428dd) and slot 125
  (004430b6) are never called for the air: 00455ecf, slot 50's one caller, serves land's region.

The same reading settled the base's re-test of a defence (0045f4f5): kind 10 holds while enemies
stand in the influence cells round its point, the world's slot counted too (`FUN_004a0651`'s flag
is 1 for land, 0 for the air and the sea), and kind 11 while the wonder has hit points, its wait
drawn first. And `HasTargetDrifted` (0045c9ce) measures from the middle of the members' box (slot
40, 0045c4fe, truncated) to the target tile's corner, where the port had taken a member's tile.

#### 5.2.29 The airplanes' records in a sub-group, read in the disassembly (2026-12-12)

The Bomber's `UpdateTarget` (00406b25) keeps a living target within ten tiles, whatever scores
better. Transports and aircraft carriers never look (slot 5 is 00651420, `return 0`), and an
airplane's record never pulls back (slot 7 is 005248d4, empty) **[sure]**; all in
`computer::air_members`. `IsInDanger` (00463b77) and `ScoreTarget` ask whether the other unit's
**head** goal (`+0x1f0`) is on ours; only the re-order test of `UpdateTarget` reads the order goal
(`+0x1ec`). State 0 of the fighter's
`UpdateState` (00406e73, disassembled) sends a free member (no goal, not circling, flight time
left or inside something, the task active) out to the task's location, or goes to 800 with an
enemy listed; the Bomber's (00406bf9) orders a free one at the task's target while its player is
at war with the target's, else at the location, and stays in 0. State 700 sends a free one out too
and returns to 0; only the fighter's enters 700 for an airplane off the map **[sure]**. So an
airplane is sent out again every second it stands idle in its Airport (`air_members::update`).

#### 5.2.30 Splits at the rally (2026-12-12)

Land's by area (00447b87), the sea's by body of water (0044e878) and its submarines' parting
(1006): read and ported twice the same day; `computer::sea_split`, `landing::shed` and
`groups::drawn_half` are what runs, described with the sea's machine above.

#### 5.2.31 The sick and the healthy in a sub-group, read in the decompilation and disassembly (2026-12-12)

A contagion marks the units it holds (`u+0x250`: plague 1, famine 2, fire 4, the battle cries
0x40; `World::afflictions`). Whom a mark can pass to is the unit set of the calamity class at
`dbcalamity` position 7, 8 or 10 (`IsTargetOfCalamityFlag_0061e45d`; it knows marks 8 and 0x10 too,
which nothing sets).

- **Condition 901** is the unit's own mark; **301** that slot 3 (00461ec5) finds a listed enemy
  without one of its marks, who can catch it and stands under no shield against this player's
  calamities (an area of kind 3, a temple's). **902** (slot 28, 00463beb): the last scan's tally saw
  a mark (the byte at the sub-group's `+0x15c`, the makeup's `+0x2c`, written by 00459373), and a
  marked enemy of the list within eight tiles could infect the unit where it stands. **302** (slot
  19, 00464207): the target is gone, dead or carried, or shielded from the unit's mark.
- **From 300**: 901 and 301 → 301; 902 → 901; then as before. **From 301**: once 302 holds, 301
  again when 901 and 301 hold, else 0. **From 901**: 901 and 301 → 301; 901 without 902 → 0; once the
  path has fewer than three waypoints, 901 again under 902, else 0. With no enemy listed, 0.
- **301's entry** (slot 1, 00461827): slot 3 scored, from the list's last, a draw for each mark the
  enemy lacks: 10 a neighbour (the entry's crowding), 40 within five tiles, 20 within nine, else 5,
  and `U(5, 25)`; the highest, the first inserted of equals. Slot 15 (00463eac) then walks the unit to
  the middle of that enemy's tile.
- **901's entry** (slot 7, 00462981, its first half): the player's nearest temple (unit manager
  record 0x27), when the *last* temple of the record is within 16 tiles and the nearest shares the
  unit's area: a tile in the box of its shield (15 tries, y drawn before x), then `U(0.05, 0.95)` into
  it each way, y first. Else a flee step from the nearest listed enemy that could infect the unit.
  Else the ordinary pull-back.
- **The port**: `computer::afflicted`, called from `groups::member_state` and `groups::enter_member`.

#### 5.2.32 The object a task's location names, read in the decompilation (2026-12-14)

Read at 0047c4bd, 0047c4e8, 0047c502, 0047c537, 0047c63c, 0047c6cc, 0047c879, 0047c8b7 and
0044e535 (`EECPILocation`), 0045a11d (slot 11), 0045f4f5 (slot 115), 0045d55b (slot 64), 0045d624
(slot 65), 004753a9 (the town defence), 004769f7 (the guard post), 0047111d, 0047283e, 00459de3,
0045ec4e, 00454485, 00455ecf and 00470160.

- **The location** **[sure]**. An `EECPILocation` is a tile (`+4`, `+8`), an object id (`+0xc`),
  a kind (`+0x10`) and a player (`+0x14`); a task's is at `+0x100` of the sub-group, so its
  object is `+0x10c`. The point constructor (0047c4bd) and the reset (0044e535) clear the id,
  kind and player; the copy constructor (0047c502) and `Assign` (0047c8b7) copy all five.
  `FUN_004111f6` finds the object by its id (`+0x60` of an AI area), and its slot 8 is the
  object's random point (`EETown::GetRandomPoint` 004a6da1 for a town, `EEAIArea::GetRandomPoint`
  004115b4 for an area).
- **Who names one** **[sure]**. The town defence (004753a9): the town's `+0x60`, kind 5, the
  town's owner, resolved to a random point of it (0047c879). The guard post (004769f7): every
  post it takes names its object: a zone of forests (3), a choke point (2), hills (7), cliffs
  (10), the threatened town (5) and the area (1). Bare points, naming nothing: the response to
  an attack (0047111d), the wonder's defence (0047283e), the retreat (00459de3), the pursuit
  (0045ec4e), the land region and its fallbacks (00454485) and the listed tasks (00470160).
- **The sub-group's point names one after a load** **[sure]**. The point is a location too (`+0xe4`),
  and wherever it becomes the task's, `Assign` copies the object with the tile: the march (0045e0f7), the
  posts' last choice (00454447, 004545b3, 00454afb), a taken task's (00459bf5), the crossing without a
  continent (0044b827, 0044bc0e), the ships' landing (00445516, 0044fb77) and a split's settings. Play
  writes the point's tile alone (0045aebf, 00442647, 0045e00d, 004451aa, 0044f923), so its object is
  none until the load's repair gives it the area at its tile (0045db69). From then on it is that area,
  whatever tile the point takes, and the task marches with it: slot 11 then draws a point of that area.
  In the port, `Head::point_object`; until 2026-12-25 the task's object was none there.
- **A loaded game names more** **[sure]**. The load's repair (`EECPILocation::RepairPointers`
  0047c676) gives a location that names nothing (kind 0) the AI area at its tile
  (`RefreshArea` 0047c6cc), and slot 65 then takes it again from the tile. So a bare point stays
  bare only until its game is saved and loaded; after that slot 11 draws a point of the area for
  it. In the port, `computer::groups::load` `saved_object`. A forest (3) or a choke point (2)
  becomes the tile's area too: the repair runs as the file is read, before the set-up floods
  either (00427d42), so the search finds none (at 0047c743 and 0047c750 in every file tried,
  NeoEE's and the port's) and clears the kind but not the id. A guard post in a forest then
  outlives it: in a loaded game, 3,347 ticks on, the port ended one whose last tree was used up,
  and NeoEE planned a route to it (2026-12-23). Hills (7) and cliffs' areas (10) are there.
- **Slot 11** (`RefreshLocationFromObject` 0045a11d), state 6008's entry before slot 63
  **[sure]**: the location copied, then, with the task active and its object found, the
  object's slot 8; a point on the map (`MapGetTileAtPoint` 0040dd00) is assigned back (the id,
  kind and player kept) and `+0x1bc` = now + `U(6000, 35000)`. Otherwise nothing: **no draw**,
  and the wait stays. The answer's low byte is cleared, so it is always false.
- **Slot 115** (`IsKind1TaskActive` 0045f4f5, land's) **[sure]**: a non-zero `+0x10c` whose
  object is gone answers false at once; then slot 51 at the location (false: true), the wait,
  and the kinds as 5.2.2 and 5.2.13 read. The sea's (0044f23e) and the air's (00443d6c) do not
  look at the object.
- **Slots 64 and 65** **[sure]**: `OrderUnitToPoint` (0045d55b) resolves the object (0047c879,
  its draws) only when the location's tile is off the map, then orders the unit to the tile's
  corner (no +0.5) with action 8000; `ApplyObjectLocation` (0045d624) re-reads the area id
  from the tile by its kind (0047c6cc) when an object is named.
- **The port** (`computer::location_object`, `SubGroup::object`, saved, version 248): the town
  of a town's defence (`aid`) and of the guard post's threatened town, by the port's town id,
  and (version 254) the continent a scenario's attack on a place names, which the group's making
  draws a tile from when the tile is (0, 0) (`attack_group::located`, 0047c63c),
  carried by the group's task and copied by a split. Slot 11 is `groups::refresh_location` and
  the object test opens `groups::active` for land. Before this, 6008's entry drew `U(6, 35)` s
  for every active task, so a response to an attack (kind 10, mode 2) that came back to 6008
  drew where the original draws nothing, and a town's defence missed the town's random point.
  A scenario's Modify AI order on a place names the continent at its anchor (location kind 1,
  005ab8be): the port's `LocationObject::Area` (2026-12-14, audit8; saved as kind 1 in the same
  two words), set by `scenario_ai` for every order without a target, so a defence of the place
  draws a new point of the area and the wait at each 6008, as the original does; before, it
  drew nothing there.
  The guard post's forest (kind 3, `LocationObject::Forest`, 2026-12-22, save version 308) is
  kept too: a forest is freed as its last tile loses its trees (004285c6), so slot 115 ends the
  post there with no draw, and state 0 takes a new one (fleet game 384, tick 6,826, where the port
  drew for the old post's wait). Before, this note held that no zone goes in a game.
  So are its other objects (choke points 2, hills 7, cliffs 10 and the area 1, 0047754a), and
  what the sea's post (0045462a, kind 1) and an area group's new unit (00453e10, kinds 1, 2 and 5)
  are sent to (2026-12-23, save version 328). They stand all game, but their tasks do reach 6008:
  in party game 7036 a land sub-group takes its area's post at tick 7,786 and at tick 28,726 draws a
  new point of it and a wait, four draws the port did not make (NeoEE, 0045a15e and 0045a1a2).
  Before, this note held that those tasks never enter 6008.

#### 5.2.33 Land boarding near its transport lists only the wounded, read in the decompilation (2026-12-14)

Read at 00445c85 (land's `IsHostileTargetInRange`), 0045b7bc (slot 28),
0045b752 (slot 27), 0044ac8e (`BoardTransport`), 00448f51 (land's `SetState` 2006), 00446ad5 (the
constructor) and 00447079 (`ReleaseTransport`); slots read from the binary's vtables 00827620,
00826ca8, 008270f8 and 00826818.

- **Boarding twice** **[sure, 2026-12-22]**: `BoardTransport` makes every packed ship a new load
  goal (0061487f) and orders it (slot 57, action 8000) whether or not it is already meeting
  passengers, so a ship under way sets out again, to a rendezvous asked of the new set; the
  player's message (004b9446) adds to the goal the transport holds. The port added in both, and
  the emulator's game 30002 parted at tick 5367, the second boarding 14 ticks after the first.
- **`+0x240`** **[sure]**: 0 from the constructor; 1 when `BoardTransport` gave at least one
  ship its passengers' load goal (its answer, `local_9`); 2 when land enters 2006 with a
  transport (`+0x23c`), also when the ship's own entry to 8001 puts it there (0044fadc, the
  land's slot 59). The port's ship set the state and told the ships to unload but left the 1, so
  a party that had landed from its first crossing still scanned as one boarding and saw one
  enemy of fourteen (the emulator's game 10001, tick 4259). Nothing else writes it: not
  `ReleaseTransport`, not a split's copy.
- **The test** **[sure]**: after the sight test, for any unit (buildings included), a land
  sub-group with a transport and `+0x240` 1, whose transport's slot 4 holds (condition 1000:
  units, no request, or a full one; every transport keeps 00459aad), asks slot 28 of itself on
  the transport: both positions (slot 16 called with 1 and 0, its force flag being the second,
  so unforced; the transports' slot 16 is the base's),
  0.0 for the same tile, else `FUN_0041210d`'s squared tile distance. Below 100.0
  (`DAT_00825238`) the unit is kept only when `hit points / class maximum` (`+0x3c` over the
  stats' `+0x144`, on the x87) is at most 0.15 (`DAT_00825504`); then the mode 3 wonder test.
  So a landing party at its ships ignores healthy enemies. Slot 27 (0045b752) is the same with
  the distance's root (`004120d7`); no caller was found.
- **The port** (`enemies_near::Boarding`, `groups::boarding_near`, `SubGroup::boarding`, in the
  route flags): the distance is measured on copies before the search and the two positions'
  caches are kept only when some unit reached the test, as the original's calls would have
  left them. (First landed reading them forced; corrected the same day.)

#### 5.2.34 Where the groups are kept: lists that grow, and the port's pools (2026-12-20)

Every list here grows in the original. The commander's groups are a deque (`+0x04..+0x24`). A
group's sub-groups are a vector of pointers (`+0x08` first, `+0x0c` end): the update
(`FUN_0045717d`) walks it from the back, then runs the orders posted from the front; a fighter
offered to an area group (`FUN_00453e10`) looks from the back for a sub-group with fewer than ten
members and otherwise makes a new one at the back, whatever the vector's length; a split
(`FUN_00456e92`) makes another each time. A sub-group's members are a vector (`+0x54`) with no
limit in the claim (`FUN_00453cf1`) or the join. A personnel request's slots are a vector of 16
byte records (`FUN_00481caa`): the units given from the last, then the classes asked for from the
last, with no limit either.

The port is `no_std` and does not allocate, so `computer::groups::store` keeps them in pools, one
set a player: a table of sub-group heads, an array of members and an array of request slots,
each sub-group holding a span of the last two. A group holds, for each place (`groups::SUBS`),
which head is there. An update takes a working copy (`Groups::sub`, a `SubGroup` with lists of
its own), and puts it back (`Groups::put`); a reader takes a `View`, which copies nothing.

| Bound | Port | Longest in the user's 52 saves |
| --- | --- | --- |
| members in a sub-group (`MEMBERS_MAX`) | 3,840 | 130 |
| slots in a request (`SLOTS_MAX`) | 3,840 | 409 |
| land's, sea's, air's, helicopters', submarines' in a group (`groups::places_of`) | 256 each | 17, 2, 2, 0, 1 |
| transports' in a group (`FERRIES_MAX`) | 200 | 5 |
| groups a player (`GROUPS_MAX`) | 160 | 39 |
| sub-groups a player (`store::KEPT_MAX`) | 512 | 65 |
| orders a player's groups have waiting (`POSTED_MAX`) | 1,024 | not counted |
| members a player (`store::MEMBER_POOL`) | 4,096 | 256 |
| slots a player (`store::SLOT_POOL`) | 16,384 | 850 |

What bounds a request in the original is its group's size (`ComputeGroupSize_00495569`): the enemy's
strength, held to the military's room and the units at hand **[read]**. With NeoEE's limit of 4,000
and eight seats a share is 500, the own cap 605 with the team's population wonder and the tech, and
a hard computer's target 847, of which 381 may be citizens. While an enemy team holds the wonders to
win, the room is 0.95 of the own cap, 575, and an attack on the wonder lets all but five citizens go
for 376 more: 951 of one type, and the casters that join. In a game of two seats it is about 3,800
(`groups::longest_request`). Until 2026-12-23 the port kept 512: past it the rest were left out,
counted, and the selector's picks and their draws stopped there too, which nothing said. Now more
than a list holds stops the game (an assertion), except where a file or a trigger gives the figure:
a scenario's order is held to 3,840 and counted, and a saved group past it is not loaded.

A place says the type of the sub-group there (`groups::type_at`, `is_helicopter`,
`is_submarine`), so each type has a range of its own. The saves said little of how many transports a
group comes to hold: each crossing's is pushed (`FindTransport`, 0045656e) and those let go stay
until they are removed. A group on Small Islands (hunt seed 7052, tick 37,094) held twelve, all the
places there were until 2026-12-23, and made a thirteenth in NeoEE; the port refused it, chose no
landing (0044b87d) and so missed its four draws. They were one land sub-group's: it planned its
route again every 140 ticks, letting its transport go each time, and a transport whose ship is still
to come waits five minutes for it. NeoEE's letting go (00447079, 00450c80) clears the two links and
removes nothing either **[read]**, so one land sub-group can have about thirty waiting. There are now
two hundred. What a bound refuses is told by `cargo capture
replay` ("had no room for"): look there first when a computer player's game parts. The order of the vector is not the places':
`Groups::vector` puts the pushed ones in the order they were pushed (`Head::ordinal`), and every
walk of the fighting sub-groups goes by it (`Groups::fighting`). Lists over sixteen are sorted as
the library sorts them (`crate::stl_sort`), which the members' order (slot 83) and the formation's
rings now reach. A split in mode 9 clusters at most as many units as one order moves (120); those
past it stay, counted **[port]**.

The save and the checksum take each sub-group with how many members and slots follow it
(`View::words`, save version 264), so a long list costs its own length and an unused place
nothing.

A player at its own limit of units (some 2,400 of a two-player game's 4,000) has about 240
sub-groups of ten in its area groups, so the table's 512 leaves as many again to its attacks. A game
that needs more groups, sub-groups, transports or waiting orders than there is room for stops (an
assertion), since going on would part it from its peers. The orders waiting are kept together for all of a
player's groups, each group's in its own order (`groups::store::Queue`): each sub-group posts its removal
once however often it is asked, so 1,024 is the removal of all 512 and a split of each. Until 2026-12-25 a
group kept 240, which a blow that empties a player's one area group at its limit of units reaches.
What a file holds past a bound is counted **[port]** (`World::groups_refused`). The counts are told, never read by the simulation, so they are
neither saved nor hashed.

A sub-group's place, its partner's and its rank in the vector take a half word each. In the words of a
save and of the checksum a place that fits a byte is written as it was (there were 253 until
2026-12-25); one from 255 on is written after a mark (`groups::FAR_PLACE`), and the others' high bytes
go into bits that were always zero. So a save from before reads as it did, and a game whose groups stay
small has the checksum it had. Saves since version 347 may hold the mark.

### 5.4 Defense (`EECPDefenseCommander`, 00476428) **[likely]**

The port (`game::computer::defense`) runs the look every 8 s, the activity 6 check, the
replenish timer (first after attribute 89's range, then attribute 88 by difficulty), the room
(attribute 20's share of the soldiers, without groups to subtract) and the draw against
attribute 90; the group sent is sized against the target's owner with attribute 87's range
(5.2) and held to the room, then raids a hostile player drawn in slot order or guards the base. It guards
the most threatened of the player's towns (`game::computer::towns`, 5.4.2, rebuilt from its
buildings when wanted), visited smallest first: a town's threat is the strength of the hostile
armies the intelligence clusters (5.4.1) within the difficulty's radius (15, 30, 55), less our
own armies within 15 tiles, over our own threat total, capped at 1, none below a sum of 1; the group
is made as the original makes it (`DefendTown` 004746ad, "Sending the group" below). The draw is the port's generator's
fraction, not `URandom`. Military aid is ported (5.4.3), and so are the ships and the bonzai rush (5.4.7).

Needs activity 6; otherwise re-checks every 8 s. Each update:

1. Refresh intelligence (`EECPIntelligence`, `FUN_0047cbcc`, every 30 s: per enemy counts,
   strength and last-seen armies, clustered into `EECPIArmy`; threat = attr12 weights × unit
   counts).
2. Military aid: for allies whose threat exceeds attr 69, create an `EECPMilitaryAidPackage`
   (scan order from `NextInSeries`); packages re-send every attr 4 (human ally) or attr 114
   (computer ally; attr 115 in deathmatch) minutes.
3. Replenish when due (first after `U(attr89)` minutes, then every attr 88 minutes; attr 116
   in deathmatch): room = attr20 × military − units already in groups; one `URandom` draw
   `>= attr90` sends a group toward a random enemy (`FUN_0047d99a`), otherwise it defends the
   most threatened town. The "town from the list, shuffled 25% of the time" branch exists in
   the code but cannot be reached as read. The details are below.
4. Bonzai (`00475120`): first at attr 1 hi minutes, then every 80 s after the first attack;
   when the army count is below attr 120, rush with citizens (`FUN_0047562c`), then wait 300 s.
5. Ships (`004779fa`): every attr 118 minutes, top up to attr 5 (attr 44 in deathmatch).

Guard posts for a returning sub-group (`004769f7`; sea `0045462a`): a chain of `URandom` draws
picks, in order, respond to a recent attack (probability `min(0.9, 0.5 + 0.05 n)`), guard a
unit of the home building (0.8), a building (0.45), a home list entry (0.35), a chokepoint
(attr 70; air attr 77; trimmed to attr 86), the threatened town spot (attr 78), else the home
building. High ground (attr 72) is effectively unreachable. The number of draws varies with
the path taken.

**Replenish in detail** (`FUN_00474cc8(now)`, run when `now >= commander+0x3c`)
**[sure unless tagged]**:

1. `FUN_00475fe1` computes the room. With no room, nothing is drawn and the step only
   re-arms.
2. **Draw 1.** `u = URandom::Generate()` on the world's synchronized generator
   (`DAT_00919774 + 0x18`, through `FUN_004446a5`). The disassembly at 00474d01..00474d18
   compares `u` with attr 90 (`player+0xbd8`, 0.45).
   - When `u ≥ attr90`, it raids (`FUN_0047462a`). `FUN_0047d99a` gathers the hostile players
     (war table `player+0x9e4[slot] ≠ 0`) in slot order. When there is at least one, **draw
     2** is `FUN_005531c2(0, n−1)` (through `FUN_004605b6`), which picks one. With none, it
     falls back to player slot 0 and makes no draw. If there is room, a group is built with
     `FUN_00450f36(task, 1)` (§5.2 draws), and its units are tagged `+0x1d8 = 1`.
   - Otherwise it defends. `FUN_004761b8(player, task, 0)` picks the town, as described
     below, and makes no draws. It returns 0 when no town has a threat above 0, and then
     **nothing is sent**. Otherwise `FUN_004746ad(player, town id, 1)` runs.
3. **The dead branch.** The task's threat `task+0x24` must be ≤ 0 for the code to take the
   town list path: copy the town list `player+0x7cc`, sort it by `+0x78` descending, keep the
   first three, `URandom ≤ 0.25` (`DAT_00825450`), then `random_shuffle` (`FUN_00478f04`) and
   take the first. `FUN_004761b8` only returns a town whose threat is strictly above 0 when
   it is given our own player, so this path is unreachable from here **[sure as read]**.
4. `FUN_004775f3` re-arms the replenish timer to `now + attr88` (attr 116 in deathmatch) by
   difficulty `player+0xba4`.

**The most threatened town** (`FUN_004761b8`, `this` = defense commander) **[sure]**:

- **Candidates.** `FUN_00478c6e` collects the player's town list `player+0x7cc`. Each entry
  carries a continent id at `+0x70`, a town id at `+0x74`, a size at `+0x78` and a position
  at `+0x44/+0x48`. The filter (here 0) keeps every entry. The list is sorted by `+0x78`
  descending (`FUN_004788ef`, an insertion or intro sort on `+0x78`) and walked from the
  back, so the smallest towns come first.
- **Threat per town.**
  - If the commander's map `+4` (keyed by town id) already holds a defense task for the
    town, its stored threat `task+0x24` is reused.
  - Otherwise the threat is computed fresh with `FUN_004759ce(town, &enemy_slot, …, 0)`. For
    every player hostile to the town's owner, it sums the strength `+0x78` of each
    intelligence army (`EECPIArmy`, position `+0x44`) that is inside the town or whose
    squared distance is below a radius². The radius² is 3025 (55²) on difficulty 0 when the
    owner's slot `+0x74` is true and 225 (15²) when it is false, 900 (30²) on difficulty 1,
    and 3025 on difficulty 2.
  - It then subtracts our own armies near the town (closer than `DAT_008279a8`, 225.0:
    15 tiles squared).
  - The result is the sum divided by our own unit counts (`file+0x50 + 0x54 + 0x58`), capped
    at 1. A sum below 1 gives 0. The function also returns the slot of the leading
    threatening player. **[likely for the meaning of the fields]**
- **Choice.** It keeps the town with the strictly greatest threat, starting from 0. Ties go
  to the town visited first, which is the one with the smaller `+0x78`.
- **Output.** It writes `task+0x24 = threat`, `task+0x28 = town id` and the town's position
  into `task+0x14/+0x18`, and it returns the town id. The town's position is the
  destination.
- **Read again 2026-12-02** **[sure]**, correcting the above where they differ. `this` is the
  commander; the arguments are the town's owner, the task and an area filter (a short). The
  candidates (`FUN_00478c6e`) are the owner's towns (`+0x7d0`) walked **from the back**, those
  whose area `+0x70` is the filter's or all with filter 0, so the list starts with the last town;
  the sort (`FUN_004788ef`) is an insertion sort with a strict comparison up to 16 towns
  (`FUN_0047933a`), stable, and MSVC's introsort past them (`FUN_00478e00`). So of equal sizes
  and equal threats, the town earlier in the owner's list wins. The commander's map is looked
  up by town id (`FUN_0055d907`): with a task, its stored threat (`+0x24`); without, a fresh
  `FUN_004759ce`, which writes the leader into the one variable every fresh measure shares, so
  the leader written to `task+0x38` is the last fresh measure's, not the winner's. When the
  owner is not the commander's player and the commander's player is not at war with it, each
  untasked town is recorded (`FUN_0047a6c9`). With no town strictly above 0: the first recorded
  (the smallest untasked ally town) with threat 0, else 0 is returned and `+0x38` is left. A
  threat below `DAT_00824e64` (0.0) is 0. The aid (`FUN_00474e85`) falls back, on 0, to the
  ally's last town of more than two tiles (`+0x1c`) with no task, in list order. Ported in
  `computer::threatened` (the packages stand for the map, matched by centre; past 16 towns the
  library sort through `crate::stl_sort`, whose shape `FUN_00478e00`, `FUN_00479446`,
  `FUN_004793cb`, `FUN_00479405` and `FUN_00478ed3` repeat), used by the town
  guard, the guard post (with its area) and the aid.

**Sending the group** (`FUN_004746ad(player, town id, 1)`):

- If a task for this town already exists, the existing task is reinforced through
  `FUN_004777ea(task, 1)`.
- Otherwise it makes a new task of 0x3c bytes (`FUN_004808d5`). The task gets the town id,
  the town position, the threat from `FUN_0047a686` (the same `FUN_004759ce`) and the
  threatening player's slot at `+0x38`. When no threatening player is found, a random enemy
  is chosen with `FUN_0047d99a`, which is **one more draw** if anyone is hostile. With no
  enemy at all it answers the world's player (`DAT_00918374`), whose index 0 drops the task
  (004746ad). Every other caller's `!= 0` test passes on that pointer, so the raid, the naval
  top-up, the epoch attack and the start forces make their group against the world (ported
  2026-12-14).
- The task's expiry `+0x34` is now + attr 114 or 115 (`+0xe98..`, `+0xea4..`). It is cleared
  when `player+0x9b8` is set.
- `FUN_004777ea` accepts only a town owned by us or by a player we are not at war with. It
  allows the movement types 0, 2 and 5, plus 1 when town `+0x98` is set (water access
  **[guess]**). With `1` as the last argument it skips reusing existing groups and calls
  `FUN_004753a9`.
- `FUN_004753a9` builds the group with `FUN_0045106c`:
  - For an ally's town, it picks our nearest own town (`FUN_0055691a`).
  - The target is the town's region `+0x60` with kind 5 and the owner's slot.
  - The combat strategies are kind 2, then kind 0.
  - Every unit in the group is tagged `+0x1d8 = 3`, where a raid tags 1.
  - The group-size draws are those of §5.2, using attr 87.

**`FUN_004753a9` read again in the disassembly (2026-12-03, `port/computer30`)** **[sure unless
marked]**: the package's `+0x38` zero makes nothing. The town is looked up by its id (`+0x28`,
`FUN_0055706e`); for an ally's town, our nearest own town (`FUN_0055691a`) is found. With room
(`FUN_00475fe1` above 0), the location is the town itself (`+0xc` the town's id `+0x60`, `+0x10`
kind 5, `+0x14` the owner's index `+0x45c`), resolved by `FUN_0047c879`: the id is looked up in
the continent manager (0x917bc8, `FUN_004111f6`, which holds towns among its areas) and its slot 8
called, `EETown::GetRandomPoint` 004a6da1 (up to sixteen pairs of draws in the hull's box, then the
point set's draw), so the location costs draws. A point off the map (`MapGetTileAtPoint` 0040dd00)
makes nothing. The task (`EECPAGTask` at `ebp-0xa0`) takes the location (`FUN_0047c8b7`), kind 1
(`+0x28`), mode 2 (`+0x2c`), active (`+0x30`) and player `DAT_00918374[+0x38]` (`+0x20`); the
strategy (`ebp-0xe4`, reset by 00473ca7) mission 1 (`+0x3c`), favorites on (`+0x40`), criteria of
kinds 2 then 0, and `+0x20` the nearest own town's `+0x74` (`+0x24`, a short, the town's area
`+0x70`, when there is none) **[what reads these two is not found]**. `CreateGroupFromStrategy`
(0045106c, `ecx` the commander's `+0x34`) makes the group; each of its sub-groups from the last
then gets `+0x1d8 = 3` and its id `+0x1a0` pushed onto the package's list (`+0x4`). Nothing
reads the movement types `FUN_004777ea` lists (0, 2, 5 and 1 near water): they are built and
destroyed unused, so a sea sub-group is made for any town, and only its slot 60 (an active kind 1
off the water is refused) differs. `FUN_004777ea`'s flag 0 (the own-town pass, the aid and the
package's reinforcement) re-tasks an existing group first (`FUN_00474835`); the replenish's flag
1 never does. The aid's package (`FUN_00474e85`) copies `FindMostThreatenedTown`'s task, so its
`+0x38` is that call's leader (0 on its fallback town, which then gets no group).

Ported in `computer::aid` (`defense_group`, `defend_town`, `port/computer30`): the package keeps
its enemy (save version 213), the replenish's guard is `DefendTown(player, town, 1)`, and the own
town pass, the reinforcement and the aid all make their groups this way. Stand-in: the aid does
not re-task an existing group for an ally's town **[port]**.

**On arrival** **[gap]**: the group is an ordinary `EECPAttackGroup` running the sub-group
state machine (§5.2) toward the town's region. Nothing defence-specific runs at the town as
far as read. Its sub-groups fight what they meet, and when one needs a new post it goes
through the guard-post chain (`FUN_004543bc` → `004769f7`, above), unless
`EEAIFOBestRegionToAttackAirStrike` (`FUN_00455d09`) finds a region first. How mission kind 5
differs from an attack in states 6000..6008 was not read.


### 5.4.1 Intelligence (`EECPIntelligence`, `EECPIntelligencePlayerFile`)

Read with an agent; the army constructor's constants and the refresh interval were checked
against the code by hand **[sure where marked]**.

**Objects.** The intelligence (constructor 0047d87b, `player+0xb8c → +0x50`) maps each player
to a file (0xac bytes, 0047c8de), made on first use (`FUN_0044471f` → `FUN_0047d90b`) with its
timer at 0. File `+0x44` is the player observed. **[sure]**

**Who and when.** Each defense update (`FUN_00476428`) calls `FUN_004747c6`, which refreshes
every player slot from 1, ourselves and allies included (hostility is the consumers' concern),
with clustering on, forced when the file has no armies. The attack launcher (`FUN_0046f4ff`)
and `FUN_00495c89` refresh without clustering. A refresh runs when forced or when the game
time is strictly past `file+0x5c`, and ends by setting it to now + 30 000 ms **[sure, checked]**.
It draws no random numbers. It begins by clearing the counts and deleting every army, so a
refresh without clustering leaves none, and the next defense update forces a full one. **[sure]**

**The scan.** The observed player's units are walked in list order, from their real state: no
fog of war or explored test. Dead units are skipped. Each live unit is counted (below) and its
upgraded attack summed into `+0x88`. Complex units are then clustered, and their position (the
container's tile if garrisoned, else their own; at a tile x of −10000 the floored float
position) widens the file's bounding box. Land citizens gathering (`EEUGGather` goals) add
their site to a set, counted per resource type into `+0x8c..+0xa4`. **[sure]**

**Counts and strength.** Citizens (kinds 6 and 22) are counted in `+0x70`. Armed non-citizens
(attack above 0 or certain class flags) add their `ai_threat_value` (dbobjects 0x370, forced to
1 when 0 and the attack is positive) to one of three sums by class flags `+0x5d4`: bit 0 to
`+0x58`, else bit 2 to `+0x50`, else `+0x54`, each with a count. The threat function divides
by these sums, so they are threat totals, not unit counts. Strength `+0x4c` is attribute 12's
first weight times the citizens plus its second times the three counts. **[sure for the
arithmetic, likely for the meanings]**

**Armies.** Only armed, mobile non-citizens with class flag bit 1 are clustered
(`FUN_0047c94a`). Every existing army that accepts the unit is found, last to first
(`FUN_0047bee9`): an army accepts when it is empty, when the unit's tile lies in its box, or
when the squared distance from the tile to the box is at most army `+0x80`, which the
constructor sets to 0x90, so 12 tiles **[sure, checked]**. (A land-region test is in the code,
but its field is never written, so it always passes.) No army: a new one. One: the unit joins
it. Several: a keeper is chosen, starting from the oldest, switching to another whose point
count exceeds the keeper's strength (a count compared with a strength, apparently an original
slip to reproduce); the others are merged into it without widening its box, and deleted. A
unit joining adds its tile to the army's point set and box, and its threat value to the army's
strength `+0x78`. Garrisoned units are placed at their container, and a container that is a
building is accepted by no army. **[sure as read]**

**Finish.** The lists are sorted, the counts finished, strength computed and the timer re-armed;
then each army's convex hull is built from its points, and its position `+0x44/+0x48` becomes
the hull's rounded vertex mean, with the box replaced by the hull's in a coarse grid **[likely]**.
Armies are not aged or sorted: they are rebuilt on every refresh. An army's count (`+0x1c`,
the one compared with a strength) is of its distinct tiles, since the point set holds each once,
and the position is the hull's of those tiles **[sure, disassembled 2026-12-12]**.

**Counts, read in the code** (`FUN_0047d7ed`, `FUN_0047d675`, `FUN_0047d6d9`, the end of
`FUN_0047cbcc`) **[sure]**:

- Every scanned unit with hit points above 0 adds one to its unit kind's count (`+0x28`).
- Unit classes 6 and 22 (`+0x4b4`) count as citizens (`+0x70`) and nothing else.
- The rest go by family (`+0x4c4`). Family 3 adds to `+0x6c` unless `+0x612` is set. Families
  0, 1, 0x11, 0x12, 0x16, 0x18, 0x23, 0x33 and above 0x38 are skipped. The others go on.
- The class list (`+0x18`, records of 12 bytes: count, family `+0x4b8`) counts them.
- When the class is armed (attack `+0x510 > 0`, or `+0x61f`, `+0x624`, or `+0x484 ≠ 0`), it
  adds its threat value `+0x540` and one to a count, by the flags `+0x5d4`:
  - bit 0 to `+0x58` and `+0x78` (air);
  - else bit 2 to `+0x50` and `+0x74` (sea);
  - else `+0x54` and `+0x7c` (land).
- **Strength** `+0x4c` = `+0xc60` (attribute 12's second, 0.4) × citizens + `+0xc64`
  (its first, 0.6) × (`+0x74 + +0x78 + +0x7c`): the three armed **counts**, not the threat
  sums. The timer is re-armed to now + 30 000 at the end.

**Who refreshes, read in the code** **[sure]**: the launcher (`FUN_0046f4ff`) refreshes
each candidate enemy's file **forced**, without clustering, before it scores them. The defense
update (`FUN_004747c6`) refreshes every player's file from slot 1 with clustering, forced when
`FUN_0040dd91(1)` returns 0 (the army count **[likely]**). The selector (`FUN_00495c89`)
refreshes the target's file and then ours, unforced and without clustering.

The port keeps a file per computer player and observed player in the world, saved and
checksummed (`game::computer::intelligence::File`). It refreshes on the same rules: the defense
forced only when the file holds no armies, the launcher forced, the selector unforced. The
group size reads the file's strength, and the town threat our own file's threat sums. Since
`port/fight` (2026-12-14) the armies stand as the last clustering refresh left them
(`computer::standing`: each army's position `+0x44` and strength `+0x78`, all its readers take),
so a town's threat (004759ce) is measured against the armies of the defence's last refresh, up
to 30 s old, or none after a launcher's or selector's refresh deleted them (0047d06b), as in the
original.
Since `port/computer39` the counts are the code's: the family filter, every armed flag
(`+0x61f` powers, `+0x624` unit set 129, the healers, `+0x484` the conversion chance), and the
movement by the flags at `+0x5d4` as 0061ccec sets them by unit class (`+0x4b4`): bit 0 for 3, 7,
17, 26 and 28 (so helicopters are air), bit 2 for 4, 8, 10, 14, 18, 21, 22 and 27, bit 1
for 5, 6, 13, 16, 23 and a tower (2 with `+0x61e` or object 0x43). `ClusterUnit` (0047c94a) takes
a unit with bit 1 that is no citizen, has an attack and a speed. The
per-object list (`+0x18`), which `SelectCounterUnits` (0049352a) reads, is kept as the set of
classes the file saw when it was last refreshed, so the scores see what the file saw and not the
units then living. A held unit joins the armies at no tile: its threat makes an army of nobody,
which the next unit afield joins. Not kept: the per-kind counts (`+0x28`) but for the
anti-aircraft kind, the only one read; and family 3's `+0x6c`.

**Open.** What `+0x80` measures (a percentage of a 1 800 s timed condition, perhaps a timed
victory **[guess]**); army `+0x64` (6); whether the point set drops duplicate tiles (it affects
the keeper choice); the centroid's exact arithmetic (needs the disassembly).


### 5.4.2 Towns (`EETown`)

Read with an agent; the 16-tile join distance was checked against the code by hand.

**What a town is.** An `EETown` (an `EEAIArea`, 0x9c bytes, constructor 004a67a5) is a cluster
of one player's immobile buildings. Every player from slot 1 keeps a list of them, people
included, in `EEPlayer` (the vector's begin and end at `player+0x7d0/+0x7d4`; `+0x7cc` is the
container callers pass). Each has a town id from a counter all players share (`+0x74`), its
area kind 5 (`+0x64`), the continent of its first tile (`+0x70`) and a centre (`+0x44/+0x48`,
the area's, refreshed as points are added) **[sure; the centre's arithmetic likely]**.

**Who belongs.** A building joins towns (`FUN_004a6e54`) if it is not ambient scenery (family
35), is a building with no speed, stands on a land tile, and, for a wall, only when the owner
allows walls in towns **[sure]**. Units never found or join a town. A building belongs to a
town of its owner when the town is empty, or its tile's continent is the town's (or the town
has none) and the tile is in the town's area or within 16 tiles of its nearest point (`+0x94`
= 0x100, squared: `FUN_004a6b7f`, compared in `FUN_004a7295`) **[sure, checked]**.

**Founding, growing, merging** (`FUN_00554f11`). No town takes the building: a new town is made
for it. One: it joins. Several: they merge into the one with the most tiles (scanned from the
back), the others' counts and points added to it and the others deleted; then the building
joins. Losing a building (`EEPlayer::OnUnitKilled` → `FUN_00559eca`) takes it out of each town
holding its tile, and an emptied town is deleted; towns never split. None of this draws random
numbers. **[sure; tie order likely]** **Corrected in `notes/players.md` 9.11** (disassembled):
the keeper has the most points (`+0x1c`), a tie going to the earliest town, and the patrol
groups' points that a sync makes do draw. The list is `game::town_list`.

**Size.** A town's size `+0x78` is the sum of its buildings' threat values (`ai_threat_value`),
a wall adding a tenth of its value rounded, so the defense's largest town is the most
threatening one, not the one with most buildings. Counts per kind sit beside it: all buildings
`+0x90`, docks and navy yards `+0x88`, airports `+0x8c`, walls `+0x7c`, others `+0x80`/`+0x84`.
**[sure]**

**When.** The joins are switched on at game start (UI code 0065f4c6, 0065f6cd), which then
sweeps every player's buildings into towns; afterwards, an added building joins as it is added
**[sure for the calls; when the switch turns off is open]**.

**Corrections to 5.4.** `FUN_00478c6e`'s `this` is the player, and it collects the towns whose
continent equals its filter, or all with filter 0. `DAT_008279a8`, the radius within which our
own armies are subtracted from a town's threat, is 225.0 (15 tiles squared).

**Open.** `EEPlayer::Update` (55a14a..55a16f) appears to pass every object of a player to
`FUN_00554f11` each update, which would inflate the counts unless the object field `+0x14`
that the join test requires is usually 0; what writes it is not found. Also open: what turns the
joins off, the meanings of `+0x84`, `+0x6c` (a group made for towns with more than one point)
and `+0x98` (likely water access), and the centre's arithmetic.

### 5.4.3 Military aid, read in the decompilation

Read at 00476428 (the update), 0047793a, 00480c7f, 0048149d / 004813ae / 004814f3 / 0048143e
(the re-send modes), 0047a606, 004808d5 (the package's constructor), 00474e85 (the aid),
004777ea and 004759ce.

- **Correction to 5.4: the look.** The update re-arms itself 8 s on only while the Defend
  toggle or activity 6 is off. Otherwise its next look is what `FUN_0047793a` returns: 30 s,
  or a package's sooner re-send. **[sure]**
- **The order of an update** **[sure]**: refresh the files (`FUN_004747c6`), the packages
  (`FUN_0047793a`), a task for each of our own towns that has none (`FUN_004751f1`, which calls
  `DefendTown(town, 0)`), the aid (`FUN_00474e85`), the replenish when due, the bonzai rush
  (`00475120`) and the ships (`004779fa`).
- **A package** (0x3c bytes) **[sure for the fields, likely for meanings]**: `+0x1c` our
  player, `+0x20` the town's owner, `+0x24` the town's threat, `+0x28` the town id, `+0x2c` a mode
  (0..3), `+0x30` the next re-send, `+0x34` an expiry, `+0x08` a vector of attack group ids. The
  constructor sets the expiry to now + attribute 114 by our difficulty (`+0xe98..+0xea0`; 115,
  `+0xea4..`, in deathmatch), already in milliseconds in those fields; the aid clears it to 0
  when the ally is human (`player+0x9b8`). Attribute 4 is not read on this path **[gap: where
  it is]**.
- **The packages** (`FUN_0047793a`): for each, if its re-send time has come, `FUN_00480c7f`
  re-sends and returns a delay. The package is kept when `FUN_0047a606` says it is still
  needed (threat above attribute 69, `+0xc48`, and a group listed), or when the town is ours
  and the group list is not empty, or before its expiry; otherwise it is deleted. The look is
  the smallest non-zero delay of the kept ones, at most 30 s. **[sure]**
- **A re-send** (`FUN_00480c7f`) **[sure]**: drop groups that no longer exist; with none left
  the delay is 35 s. With the town gone, release the groups and zero the expiry and threat.
  Otherwise by mode: mode 0 measures the threat (`FUN_0047a686`) and, above attribute 69,
  switches to mode 1 and reinforces (`FUN_0048098a`), 20 s; else 35 s. Mode 1 measures again
  and reinforces above, 20 s, else returns to mode 0 (standing down, `FUN_00480bcc`, not read),
  35 s. Modes 2 and 3 are the same with 25 s and 30 s. Reinforcing builds another group only
  when the package has fewer groups than the hostile armies near the town and its expiry has
  passed (`ReinforceTownTask(package, 0)`). No draws on this path.
- **The aid** (`FUN_00474e85`) **[sure as read]**: one `URandom::NextInSeries` draw divided by
  the generator's range and rounded to nearest, so 0 or 1, scrambles a copy of the player's
  ally list `player+0x884` (the list flares and shared sight go to) with the fixed scramble
  `FUN_0040cfc7` (5.6.1). The draw is made every update, allies or not. The list is walked from
  the back, skipping ourselves. For each ally: its most threatened town
  (`FindMostThreatenedTown`, threat as in 5.4 but for the town's owner: the owner's enemies'
  armies within the radius, less the owner's armies within 15 tiles; on easy the radius is 55
  when the owner is human); with none, its town list from the back, the first whose `+0x1c`
  exceeds 2 and has no package. The town gets a package when it has none, the room
  (`FUN_00475fe1`) is positive, and either its threat is above attribute 69 **or** the ally is
  not ourselves and we are not at war with it; since every entry is an ally, the second always
  holds, so attribute 69 does not gate the aid. `ReinforceTownTask(package, 0)` then accepts a
  town of ours or of a player we are not at war with, allows movement types 0, 2, 5 and, when
  the town's `+0x98` is set, 1, and first tries existing groups (`FUN_00474835`, not read),
  else builds a defence group (5.4); if that fails the package is deleted. At most one
  package is made per update; finding none, the walk goes on to the next ally.
- **Reinforcing** (`FUN_0048098a`) **[sure for the flow, likely for meanings]**. The hostile
  armies near the town are listed (`FUN_00475270`, records of 0x1c bytes). With fewer groups than
  armies, or, at our own town, fewer than twice as many and a positive sum over the armies of
  their `+0x28` less `+0x2c`, it calls `ReinforceTownTask(package, 0)` once the expiry `+0x34` has
  passed, and then re-arms the expiry: now + attr 114 (115 in deathmatch) by difficulty for a
  computer owner, now + attr 4 (`+0xcc0..+0xcc8`, already in ms) for a human one. So attribute 4
  is read here.
- **Standing down** (`FUN_00480bcc`, mode 0) **[likely]**. The package's groups, from the back:
  a living group whose units are tagged 3 (town defence, `+0x1d8`) gets `+0x128 = 2`, any other
  has its byte `+0x12c` cleared. What those fields do in the group was not read **[gap]**.
- **Gaps.** `FUN_00474835` (reusing groups), the group fields `+0x128` and `+0x12c`, what `+0x1c`
  of a town counts, which movement types 0, 1, 2 and 5 are, and whether the ally list holds the
  player itself. Reinforcing and standing down are ported since 2026-11-28 (5.4.5).

The port (`game::computer::aid`) makes the draw and the scramble, walks the allies (the
player's `+0x884` list in its order, `World::allies_of`), keeps a player's packages in the
world (saved and checksummed), re-sends on the 20 s and 35 s delays and keeps and drops
packages as above, and sets the look. The commander keeps its packages in a map by the town's id
(`+0x28`, the town's `+0x74`, unique from the world's counter: `FUN_00477e9d`), so the walk of
`FUN_0047793a` goes in ascending ids and a re-send finds its town by id (`FindTownById`
0055706e) **[sure]**; since 2026-12-12 the port's packages carry the id and stand in that order,
where it matched towns by their centre within 16 tiles and reused free slots (a world whose towns
are rebuilt, in tests, has no ids and still does). The port holds at most sixteen packages
**[port]**. The room subtracts the units in defence groups. The group is a defence group (5.2.1): it gathers, rallies and
attacks the hostile unit nearest the town within the difficulty's radius, or holds at the town.

### 5.4.4 Tasks at the player's own towns, read in the decompilation

Read at 004751f1, 004746ad (`DefendTown`), 004777ea (`ReinforceTownTask`), 00474835,
004753a9 (`BuildTownDefenseGroup`) and 0047d99a.

- **When** **[sure]**. Each defence update, after the packages and before the aid (5.4.3),
  `FUN_004751f1` walks the player's own town list (`player+0x7d0..+0x7d4`) from the back. A town
  whose id (`+0x74`) has no task in the commander's map (`+4`, keyed by town id, the same map
  the aid's packages go in) gets `DefendTown(player, town, 0)`.
- **`DefendTown`** **[sure]**. A new package (0x3c bytes; its expiry now + attribute 114 by
  difficulty, kept since the owner is not human) takes the town id, its centre and its threat
  (`FUN_0047a686`, as in 5.4, which also gives the leading threatening player). With no such
  player, `FUN_0047d99a` draws a random hostile player (one draw `U(0, n − 1)` when any is
  hostile); with none at all the package is dropped. Then `ReinforceTownTask(package, 0)`; if it
  fails the package is deleted, else it enters the map.
- **`ReinforceTownTask` with 0** **[sure for the flow]**. The town must be ours or a player's we
  are not at war with. The last argument 0 (the aid passes 1) first tries to re-task an existing
  group (`FUN_00474835`): among the groups a list built by `FUN_00478c09` yields **[gap: which
  groups]**, those not already tasked (`+0x1d4 == 0`); with no hostile armies counted near the
  town, the one nearest it, else the one whose size (`+0x94`) is closest to the armies' count. It
  is sent to the town (area kind 5) and its units tagged 3. Failing that it builds a defence group
  (`BuildTownDefenseGroup`, 5.4): an enemy is required, the room (`FUN_00475fe1`) must be positive
  (otherwise nothing is built and nothing drawn), and the group-size draws of 5.2 follow.
- **`RetaskExistingDefenseGroup` (00474835), read 2026-11-28 in the decompilation and the
  disassembly, ported on `port/computer16` (`computer::retask`)** **[sure for the flow; the
  filter's sub-group fields likely]**. The
  candidates: `ReinforceTownTask` builds a filter (`FUN_0042d2d9(0, 1, 0)`: continent
  adjacency on, `+0x2a` = 1, which 00477865 sets again, the "any package" byte `+0x2b` clear;
  **corrected 2026-12-12**, the port took only the town's own area before) with the town's continent (`+0x70`) and the movement
  types 0, 2, 5 and, with the town's `+0x98`, 1; `FUN_0042d421` collects the ids of every
  sub-group already in one of the commander's packages (`+4`); `FUN_00478c09` walks the combat
  manager's groups from the back, takes those whose word `+0x68` is 0 (no area group,
  `FUN_0042d32c`), and `FUN_004792ed` keeps, from the back, each sub-group the filter accepts
  (`FUN_0042d33c`): one with units (`FUN_00409870`), not (`+0x12c` set and (mode `+0x128` not 0
  or 1, or kind `+0x124` 2, or slot 0xbc)), whose type `+0x1d4` is in the set and whose
  continent (slot 0xb8) is the town's or, with the adjacency byte, borders it
  (`DAT_00917cc4 + a + b × DAT_00917cec`), and whose id `+0x1a0` is in no package. Then 00474835,
  with a list not empty, a town centre (`+0x20`) and the town found (`FUN_0055706e(+0x28)`):
  the hostile armies near the town (`FUN_00475270`) are walked, and the value kept is the
  **last** army's `+0x28 − +0x2c` (stored over at 004748f9 each time, not summed). The list
  from the back: only sub-groups of type `+0x1d4` 0. With that value below 1, the one nearest
  the town's centre (`+0x44`; slot 0x40 its position, `FUN_00409914`, strictly nearer replaces);
  else the one whose threat tally (`+0x94`, the tallies' `+0x10`: the members' class threat
  values) is closest to the value (strictly closer replaces). The chosen one gets a task at the
  town (`+0x60` the town id, kind 5, the town owner's index), its position set when the town's
  point is on the map (`FUN_0044e547`, `FUN_0047c8b7`), its post `+0x1d8` = 3, and its id is
  pushed on the package's list (`FUN_0040fecc`); the answer is whether one was chosen.
  Read again in the disassembly (004749cc..00474a49) **[sure]**: the task (kind 1, mode 2,
  active, at a location of kind 5, the town) is built in a stack object and destroyed at the
  end; it is **never handed to the sub-group**, which keeps its task and only takes post 3 and
  its place in the package. Its location is resolved all the same (`ResetTileToArea_0047c879`,
  called at 004749ef with the town's id set): `EETown::GetRandomPoint` (004a6da1) makes its draws
  once a sub-group is chosen, and the point is thrown away (this note said "No draw" until
  2026-12-12). The value's test is `jle`: at most 0 takes the nearest. The filter
  (`FUN_0042d33c`, 0042d33c..0042d41e): with the task active, a mode other than 0 or 1 or kind 2
  turns it away, and so would slot 47, which is `xor al, al; ret` (0x4b129f) for every
  sub-group; the area test passes when the town has no area. Since only type 0 is looked at,
  the type set decides nothing.
- **How long** **[sure]**. The packages' rule in 5.4.3 keeps a package whose town is ours while
  its group list is not empty, so an own town keeps its defence group for as long as the group
  lives; when the group is gone the package lasts until its expiry, and the next update after
  that makes a new one.

So a computer player at war keeps a defence group at each of its towns, up to the room
(attribute 20's share of its army, less the units already defending), before it aids anyone.

The port (`game::computer::aid`, `own_towns`) makes these tasks with the draws in this order,
re-tasking an existing land sub-group first (`computer::retask`). Its stand-ins: the package
holds the re-tasked sub-group's group, which a dropped package leaves as it is (a defence group
it made is freed); the hostile strength for the re-task's choice is the town
threat's last record's `+0x28 − +0x2c` (5.4.5); a package holds at most sixteen sub-groups; a
player keeps sixteen packages and 60 groups (32 before 2026-12-20), which its own towns, its aid and its attacks share
(the original has no such limits).

### 5.4.5 The town threat and the aid's reinforcing, read in the disassembly (2026-11-28)

Read at 004759ce (`ComputeTownThreat`, every instruction), 00475270
(`ListHostileArmiesNearTown`), 00478b49 with 00479aac and 00479caf (the leader's sort),
00477f67 and 00417aa4 (the records' map and its order), 0041210d, 0040dda4, the hull's slots 5
(0041553f) and 7 (00415dcf), 0048098a (`Reinforce`), 00480bcc (`StandDown`), 00480c4d
(`SetMode`), 00480c7f with 0048149d, 004813ae, 004814f3 and 0048143e (the re-send modes) and
0047a606. This corrects 5.4's threat in four places **[sure]**:

- **Distance counts, and inside counts double.** A hostile army inside the town's hull
  (`FUN_0040dda4` on the town's `+0x20`) counts `_ftol(2s)`. Outside, `d²` is the squared
  distance from the hull's nearest boundary point (slot 5) to the army's position (integers,
  `fild` and `fiadd`, `FUN_0041210d`); below the radius² it counts `s + _ftol(d² / r² · s)`,
  the quotient and product on the x87 stack. A farther army in the radius counts more.
- **Our own armies near the town offset little.** One inside the hull takes `s` away; one
  outside with `d² < 225.0` (`DAT_008279a8`) takes `_ftol(d² · (1/225)f32 · s)`
  (`DAT_008279a4`, 0x3b91a2b4), so an army at the town's edge offsets almost nothing.
- **The ratio.** A sum below 1 gives 0; otherwise the sum `fidiv`'s the observer's file's
  totals (`+0x50 + +0x54 + +0x58`, as a signed dword), 1.0 when they are 0 or the quotient is
  not below 1.0, else the quotient stored as `f32`.
- **The leader is the strongest anywhere.** Every hostile player (slots 1 up to the last, the
  owner's war table `+0x9e4`) is pushed from the last slot down with a sum; each of its armies
  adds its strength to that sum **wherever it is**, before any distance test. The list is
  insertion sorted greatest first (equal sums keep the push order, so the highest slot leads),
  and the first's slot is the leader whenever anyone is hostile, even with no army anywhere.

**The records** (`param_5`, set only by `ListHostileArmiesNearTown`). A map from a point to a
0x1c-byte record, ordered by y and then x **descending** (`FUN_00417aa4`: `a < b` when
`a.y < b.y`, or equal y and `a.x > b.x`). A counted army's key is the hull vertex (slot 7,
`GetNearestVertex`: the last vertex, then any strictly nearer from the back) nearest the
function's point variable `[ebp−8]`, which slot 5 sets for an army outside and slot 7 then
overwrites with the key; an army inside makes no slot 5 call, so its key comes from the point
the previous army left ((0, 0) at first). A hostile army outside adds its `_ftol(d² / r² · s)`
to the record's hostile weight (`+0x14`, the node's `+0x28`), one inside `_ftol(1.5 s)`
(`DAT_00827584`); our own outside army adds its offset to the own weight (`+0x18`, the node's
`+0x2c`); our own inside army makes no record. A new record is built from the same stack words
each time (`[ebp−0x64]..[ebp−0x4c]`, zeroed once), so a hostile record starts with an own weight
of 0 and an own record with the hostile weight of the **last hostile record made**. Every
record then takes the leader's slot at `+0x0c`. `ListHostileArmiesNearTown` copies the records
into a vector, sorts it, keeps the first three (`erase(begin + 3, end)`) and sorts again; its
callers read only the vector's count and the map's records: `RetaskExistingDefenseGroup` the
last record's `+0x28 − +0x2c` (in key order: the greatest y, then the least x) and `Reinforce`
the sum of them all.

**The re-send modes.** `SetMode(m)` (00480c4d) stores `+0x2c` and runs `StandDown` for 0,
`Reinforce` for 1, `FUN_004813a6` for 2 and `FUN_00480b4e` (mode 3) for 3. Mode 0's re-send
(0048149d): above attribute 69, `SetMode(1)`, 20 s; else 35 s. Mode 1's (004813ae): above it,
`Reinforce`, 20 s; else `SetMode(0)`, 35 s. Modes 2 and 3 reinforce with 25 s and 30 s.

**`Reinforce`** (0048098a): the list's count `n` (at most 3); with none, nothing. With fewer
groups than `n`, or at our own town (`+0x20 == +0x1c`) fewer than `2n` and the records' sum of
`hostile − own` above 0, and the expiry `+0x34` at most now, `ReinforceTownTask(package, 0)`
runs, and whether or not it sends anyone the expiry becomes now + attribute 114 by difficulty
(115 in deathmatch) when the owner is null or its `+0x9b4` is set, else now + attribute 4
(`+0xcc0..+0xcc8`). No draw of its own.

**`StandDown`** (00480bcc): the package's sub-group ids (`+0x08`) from the back; each that still
exists (`FUN_004512f3`) with units (`FUN_00409870`): posted at a threatened town (`+0x1d8` 3), its
task mode `+0x128` becomes 2; any other has its active byte `+0x12c` cleared. No draw.

Ported in `computer::town_threat` (the threat, the leader and the records, for the defence's
guard, the guard post's threatened town, the aid and the own towns, and the re-task's value) and
`computer::aid` (the modes 0 and 1, `Reinforce` and `StandDown`). Stand-ins: the town's
hull and its nearest boundary point are the port's; modes 2 and 3 are not entered (nothing read calls `SetMode` with them). 5.4.6 has what its
sub-groups do.

### 5.4.6 A package's sub-groups and the defence's room, read in the disassembly (2026-12-12)

**The list holds sub-group ids** **[sure]**. A sub-group takes its id (`+0x1a0`) from the combat
manager's counter `+0x5c` as it is constructed (00459584..00459596). `+0x04` of the package is a
vector of them (`FUN_0040fecc`, a push that looks for no copy): `BuildTownDefenseGroup` (004753a9)
pushes its group's from the last, the re-task (00474835) the one it chose, for an ally's town as
for our own, and the guard post's town branch (`ChooseGuardPost` 004769f7, 0047742c..004774cd)
the sub-group's own, when this commander holds a package for the town chosen (`FUN_0047a65c`).
That sub-group's post ends 1 all the same, so a stand-down takes its task away.
`RemoveMissingGroups` (00481186) drops the ids whose sub-group is gone (`FUN_004512f3`), and
`ReleaseGroups` (00481248), run as a package is deleted and when its town is gone, gives each
sub-group left task mode 0 and an inactive task: **the groups live on**.

**`FUN_00480eff`** (`PositionGroupsAtGuardPosts`). `Reinforce` always ends in it when an army is
listed, after the decision to send a group and before the expiry is re-armed. With the town found
and ids listed, it walks them from the last. A sub-group is passed over when it has no units or
has legs left (`+0x70`); when its position (slot 16, unforced) is more than 1200, squared, from
the town hull's nearest vertex (slot 7 of `town+0x20`) and outside the hull; when it is within 144
of that vertex and a listed army's point is that vertex; and when its task is active and a listed
army's point is the task's (`+0x104`). Any other takes the point of army `k mod n` as its task's
location, owned by the town's owner, with mode 2; `k` then counts it. The location is cleared
first (0044e535 at 0048109c), so a guard post's or a defence's town is no longer named and state
6008's entry draws no point of it: in hunted game 20009 (tick 2345) the port's still named it. It marches there (slot 63)
when it is more than 144 from it, unless its state is 1000, 2002, 2005..2007, 3000, 3003, 8000 or
8001. No draw of its own; the formation's are the march's.
The legs left are those of the last route, whatever became of its task: a sub-group's waypoints
(`+0x60`) are emptied only by the next route query (slot 94: 0044bc57, 004466bb, 004437c4,
0044f143) and by slot 101 (0045e0ff). Taking a task (slot 5: 00459b93, land's 00446c51) and
choosing a post (00454485, 004543bc) leave them, so a sub-group whose march was broken off, and
which holds a post since, is passed over here until it plans another route. The port emptied them
with each new task: in seeded mixed game 5068 (tick 6406) it sent such a sub-group to an army's
vertex, which the original left where it stood.

**The armies' order** matters there. `ListHostileArmiesNearTown` sorts its vector by the hostile
weight (004795c4, `jg` at 004795fb and 004797fc), keeps three, and sorts them by the hostile
weight less our own (0047981a, 00479a79), each greatest first with equals in place.

**`ComputeDefenseRoom`** (00475fe1). The military's share of the population cap is `_ftol((1 −
attribute 3's third) × cap)` on the stack (`FUN_0047051f`; 0.95 for the share under the unit
manager's flag `+0x61`). What defends already is the population of the sub-groups
`CollectRetaskableGroups` (00478c09) lists for no area with `FUN_0042d33c`: of the groups with no
area (`+0x68`), those with units whose task is inactive, or of mode 0 or 1 and not at an enemy
region (kind 2), their types 0, 1, 2, 5 and 6; a sub-group with a request counts the units held
there instead (`FUN_00481c10`). The room is `_ftol((attribute 20 − held / military) × military)`,
0 once the share is reached, and what defends itself with no cap. So a town's defence group
(mode 2) takes no room and an idle attack group does.

**The expiry** (the constructor at 00480944, `Reinforce` at 00480afb) reads attribute 115 in a
deathmatch, 114 otherwise.

Ported in `computer::aid`, `computer::town_threat::TownThreat::armies` and
`computer::defense::room`. A package lists at most 64 ids and a player keeps 48
packages **[port]**. The commander's queue turns as its update takes groups from the front
(004516c6, 5.4.7), so every walk's order turns with it.

### 5.4.7 The commander's queue and the bonzai rush, read in the disassembly (2026-12-12)

- **The combat manager's update** (004720d8) **[sure]**: the attack commander, the defence
  commander when its look is due, the personnel when due, the attack launcher, and the wonder check
  while `+0x61` is set. The port ran the defence after the scouting; it runs in this order now.
- **The attack commander's update** (004516c6) **[sure]**. The groups are a deque. `quota` is
  their count over the players' (`DAT_009183cc`), and the order counter `+0x2c` starts at 0. Each
  turn stops the walk first if 35 orders or more were given and `quota` groups have had theirs;
  else the front group is updated, pushed at the back and popped from the front. A walk stopped
  early so leaves the rest at the front for the next think.
  A group made by an update (a landing's cover, `FUN_0046ff24`) is pushed at the back at once, so
  it stands behind the groups already turned and in front of its maker: made by the first turn, it
  is the front of the next think. The port turned only the groups the think began with and left
  the new one last, which had a transport draw its station before the new group's selector
  (seed 30002: from tick 6,546, shown at 6,848). Corrected 2026-12-22.
- **The clean-up** (`DeleteFinishedGroups` 0045113f) **[sure]**: after the walk when the player has
  no unit (`+0x450`), is out (`+0x467`) or `+0x24` has passed. It deletes the groups marked
  finished (`+0x6a`) or with no sub-group, and sets `+0x24` 45 s on. A stance change (004510f2)
  ends in it too, given `+0x24` itself as the time, so the next comes 45 s later than it would. Until
  then a finished group stays in the queue and counts in `quota`. The port holds 160 groups a
  player, closed up as each think begins; a new one goes after the last, and with no slot after it
  the game stops **[port]**.
- **The bonzai rush** (00475120, 0047562c) **[sure]**, `computer::bonzai`: the timer `+0x44` is
  armed at the first look to the later of attribute 1's two, in minutes. Past it, and after a later
  attack (`+0xf05`), a count of the player's buildings (walls and Farms left out) every 80 s: under
  attribute 120 it draws a hostile player and rushes it, and waits 300 s. The rush attacks the
  enemy's most valued unit as an enemy wonder (00472427) and sends every unit of classes 6 and 22 to
  that unit's tile, from the last: an armed one by a player's goal on which it fights, an unarmed one by its
  own.
- **Bodies are not sent** **[sure]** (2026-12-21, read in the disassembly). The gathering screen
  (00827994, slot 3 `004742a1`) asks only the class's unit class (`+0x4b4` 6 or 0x16) and appends
  the whole record, so a body that a switch-on registered again (`RegisterAllPlayerUnits`
  0048fab5, the dead included; A Change of Heart's trigger 16) is in the list. The walk of
  `BonzaiRush` then tests each unit before anything else: hit points `+0x3c` above 0 (0047574f,
  `jle`), tile x `+0x1c` not -10000 (00475763) and the frozen flag `+0x33b` clear (0047577b);
  a unit failing one gets no goal, no action and no allocation, and nothing is drawn for it. A
  body's hit points are 0, so unlike research and training at a body (3.4.2) the rush never
  touches one. The building count's screen (00827980, slot 2 `004741e7`) likewise counts only a
  unit with hit points (00474202), so a building's body does not hold the rush off. The port
  tests the same three (`computer::bonzai::send_citizens`).

### 5.4.8 The ships' strategy and a deathmatch's start forces, read in the disassembly (2026-12-12)

Read at 004779fa, 00474a6f with its screen 0082796c (slot 1, 004743c6), 00430205, 00495055 to
0049506b and 0042f7a5 **[sure]**.

- **The shares can be preset.** `ComputeMovementShares` (00495033) first adds the strategy's
  three shares (`+0x14`, `+0x18`, `+0x1c`) and draws none when the sum is 100.0 (00825238). The
  naval top-up sets the sea's to 100, so its group is ships unless no ship is a candidate, when
  `FUN_00494b46` moves the count. It names mission kind 5, one criterion of kind 0 (no casters)
  and the favorites on (`Strategy::of_ships`).
- **The start forces** (00474a6f, three in a row at a deathmatch's first think). The screen takes
  a class of the player's epoch or before that moves, with `ai_raid_use`, a tech and a first
  producer that are open, unit class 5, not of family 0x16, casting no power, no healer, whose
  script has action 2016, of none of the unit kinds 3, 10, 13, 16, 20, 28 and 30; and nothing at
  all where the least number of military buildings in a deathmatch is 0. The classes are listed by
  unit kind, then id. One is drawn; then the room for defenders, held to 20, is the size; then the
  hostile player is drawn. The strategy is mission kind 5, no favorites, one criterion of kind 3
  naming the class; the task is the constructor's, inactive. Ported in `computer::start_forces`.
- **The population target in a deathmatch** is the player's own cap (0042f867), as it is while a
  team the player is not in holds the wonders to win (the list at 0x918300 is the teams, 24 bytes
  each, the object's `+0x14` its wonders). The port had left both out, which held a computer
  player in a deathmatch to a mix of its cap and the largest human population.
- With nobody hostile both name the world's player (`DAT_00918374`), which has no region to
  attack: no group comes of it, but the selection's draws are made. The port makes none **[gap]**.

### 5.5 Scouting (`EECPExplorationManager`, 0047b395) **[sure]**

Every 30 s when the Explore toggle `+0xefd` and activity 7 are on: count explorers (current
plus requested). Request one land explorer below attr 8 (compared unsigned, any number a scenario
sets, so one below 0 asks at every look), sea below attr 9 (needs water and
object 0x7e7), air below attr 10 (only after the first attack; needs object 0x2718). The type
is the buildable one with the highest dbobjects `+0xac` (speed **[guess]**), screened by
`EEAIFOAcceptableComputerPlayerExplorerUnitScreener`. The explorer gets an `EEUGExplore` goal
(action 0x2afa) and a stance from `DAT_008d2044[difficulty]`. The manager itself makes no
random draws; the goal does (below).

**Where an explorer goes** (`EEUGExplore`, vtable 00831ae8; target picker `FUN_0060eda9`)
**[sure unless tagged]**:

- **Goal fields.** `+0x20` is a `U2DSparseArrayPointContainer` of tiles already tried.
  `+0x3c/+0x40` is the target tile. `+0x44` is the search radius. `+0x48` is re-scout mode
  and `+0x49` is skip-search; both are u8.
- **The loop.** Action 0x2afa is FindUnexploredArea 11002. Entering it runs the unit class's
  `EnterAction` (0061ad41), which calls the goal's hook `EEUGExplore::EnterAction` (0060f34e).
  That hook calls the picker and then slot 23. Condition 11003 SearchingForAreaToExplore
  (hook 0060f568) is `+0x44 ≠ 0` and loops back into FindUnexploredArea. 8009
  NoUnexploredAreasLeft is never true (`notes/actions.md`). So each entry searches one more
  band of rings until a target is set, which also resets `+0x44` to 0, and then the unit
  moves.
- **Ship with the Lighthouse.** On entry, a ship (family 9, `class+0x4c4`) whose owner has
  object 59 (the Lighthouse at Alexandria wonder, counted by `FUN_006363cd(59, slot)`) gets
  both `+0x48` and `+0x49` set. This happens only while `+0x48` is still clear.
- **Mode.** If the owner's virtual `+0x74` is false, `+0x48` is set: re-scout mode. If
  `+0x49` is set, or the owner has the world visible (`player+0x465`, copied into `+0x49`),
  or `+0x48` is set, the ring search is skipped and the fallback runs. Note that `+0x48` is
  tested only after the mode is set. **[sure; the meaning of `+0x74` likely "is a computer
  player", §6]**
- **Ring search.** The search centre is the unit's tile `u+0x1c/+0x20`, or its home unit's
  `u+0x1d8` when that tile is −10000. If the centre differs from the stored target, the old
  target is added to the tried set.
  - `max` is the rounded diagonal of the bounding box of the AI area containing the unit
    (`FUN_00492948`, area table `0x917bc8`) when the unit is in no group or a group of fewer
    than 5. Otherwise it is 30.
  - Let `LOS = round(stats+0xa4)`. Then `+0x44 += 5`, and if `+0x44 + LOS > max`, `+0x44`
    becomes `max − LOS`.
  - The rings `ρ = LOS + r − 5 … LOS + r − 1` are tried in increasing order, with
    `r = +0x44`.
  - Each ring (`FUN_00633338`) is the square of Chebyshev radius `ρ`: the top row
    `y = cy+ρ` with `x = cx−ρ..cx+ρ`, then the side pairs from `y = cy+ρ−1` down, then the
    bottom row. That is `8ρ` tiles.
  - Each ring is **shuffled with `std::random_shuffle`** (`FUN_0042f21c` → `FUN_0042f275`),
    then walked from the last element to the first.
- **Acceptance.** A tile must pass every test below, in this order:
  - it is on the map (`FUN_004039ac`);
  - it is not on the diamond's edge (`FUN_00492878`);
  - it is not explored for the owner (low byte of tile `+0xc[slot]` is 0, and the world is
    not visible). In re-scout mode it is instead not currently visible (counter < 2), so
    fog counts as a target;
  - the class flag `+0x5d4 & 1` is clear. With the flag set, every tile fails, so such
    units always end in the fallback **[meaning of the flag: guess, "flies"]**;
  - it is not in the tried set;
  - for a unit in a group (`u+0x1c8`), no group member has claimed the same point or the
    same coarse cell (`FUN_005df23d`);
  - it is passable for the unit (`FUN_0062c7c8`); a tile that fails here is added to the
    tried set.
- **Route check.** A route query (`FUN_004a15e7` on 0x917d00) follows. The tile is accepted
  when the route's end lies in the tile's area (`FUN_0042c52f`), when `FUN_0042eae8` links
  the two areas, or when the tile and the centre share a continent id (area `+0x7a`). It is
  rejected otherwise, which adds it to the tried set. The first tile accepted becomes the
  target. **[likely for the meaning of the route test]**
- **Not found.** While `LOS + r < max`, the picker returns, `+0x44 ≠ 0`, and the next entry
  tries the next band.
- **Fallback.** Once the band reaches `max`, `+0x48` is set (only for a unit in no group or a
  group of fewer than 5), and the target becomes one of these:
  - a unit without flag bit 0 goes to the centre (virtual `+0x20`) of the AI area it stands
    in (`FUN_0042c49a`);
  - a unit with flag bit 0 goes to the centre of a random `EEAIContinent`. `FUN_00426168`
    picks among the areas whose `+0xd8 ≠ 4` with **one draw** `FUN_0063323f(0, n−1)`; if the
    area chosen is not a continent, the target is unchanged;
  - a unit whose tile is outside the map draws **two** values, `a = FUN_005531c2(0, W−1)`
    then `b = FUN_005531c2(0, H−1)` (`W`, `H` = `map+0x1816f8`, `+0x1816f4`), and goes to the
    diamond tile `(a + b, b + H − a)`.

  Then `+0x44 = 0`.
- **Group claim.** A unit in a group records its target in the group (`FUN_005df33d`), so
  other members avoid it.

**Draws, in order.** Every draw is on the world's synchronized `URandom`; each helper loads
`DAT_00919774` and adds 0x18. **[sure]**
- One entry draws `Σ (8ρ − 1)` over the rings it shuffles: `random_shuffle` draws
  `FUN_005531c2(0, k)` for `k = 1 … 8ρ−1`. The whole ring is shuffled before any tile is
  tested, and the search stops after the ring in which a tile is accepted.
- The fallback adds 0, 1 or 2 draws, as listed above.
- A ring of radius 0, which happens when `LOS < 5` on the first band, lists the centre twice
  and makes one draw.

The route query (`QueueRouteQuery_004a15e7(player, centre, tile, allowance, 1, 10, 0, 1)`) is a
sub-sector route of ten expansions run to its end at once; the area compare after it is of the two
path areas (`+0x7a`). Slot 23 after the picker sets the goal's attempts (`+0x18`) to 0. Neither
draws **[sure, 2026-12-12]**.

#### 5.5.1 The manager's update, read again 2026-11-27

Read at 0047b395 (`Update`), 0047ac74 (the request), 00482f68 (the personnel request),
005bb2b2 (`GetTechStates`) and 0043f91a (the first think). Ported in `game::computer::explore`.

- **The gate** **[sure]**: the Explore toggle (`+0xefd`), the timer `+0x28` passed, `+0x2d`
  (activity 7) and the player's whole-map sight `+0x465` clear. With any of them failing nothing
  happens and the timer is left; otherwise the timer is set to now + 30 s at the end.
- **The counts** **[sure]**: the explorers list (`+0x08`, unit ids; one that is no unit any more
  erased; a body still counts, but an explorer leaves the list as it dies, `OnUnitKilled` 0043f736 to
  `FUN_0047b2f9`, so only a file can list a body) and the
  outstanding requests (`+0x18`; one whose unit list is empty erased) are counted by kind: land
  is `class+0x5d4 & 5 == 0` (neither flying, bit 0, nor naval, bit 2), sea bit 2, air bit 0. A
  kept explorer counts only when its class's epoch (`+0x508`) is at least the player's less one.
  Land asks when the count is below `+0xd90` (attribute 8); sea below `+0xe18` (attribute 9)
  when the Dock's tech (0x7e7, 2023) is researched and not obsolete (`GetTechStates`: node `+4`,
  slot 2) and the map holds water (`DAT_00917ce4 > 0`); air below `+0xcd4` (attribute 10) only
  once `+0xf05` is set (the later attack timer) and the Airport's tech (0x2718) is researched
  and not obsolete.
- **The request** (`FUN_0047ac74(kind)`) **[sure for the flow; guess for the rank]**: of the
  classes the player can build now (`EEAIFOCurrentlyBuildableUnitScreener`) that pass the
  explorers' screen (0042db66, `computer::explore` `explores`), not fishing boats (unit class
  0x16), of the kind, the one with the highest `+0xac` of the player's record of it is taken (its
  speed), if that is above 0; a sea request also carries the largest water area (00425db0). A
  personnel request (`FUN_00482f68`) is made for it, which asks the unit manager at once
  (`OrderRequestedUnits`) and lapses after ten minutes (`+0x34 = now + 600000`).
- **A request met** **[sure for the flow]**: its unit (`FUN_0047bdab`) takes the place of the
  first explorer whose class's epoch is below the player's less one, which is stopped
  (`AdvanceGoalQueue`, Idle, or 0x3f0 for a flyer) and handed over (`FUN_00483a4d`, not read),
  and joins the list.
- **The explorers** **[sure]**: each living one with no goal (`+0x1f0`, its first queue's head),
  when it is in no container (`+0x1d8`) or of an air traffic kind (class `+0x28`: an airplane in
  its airport), the last of the list first, takes the difficulty's stance (`DAT_008d2044`, easy and
  hard only), a fresh `EEUGExplore` and action 11002.
- **The whole map is explored for a computer player** **[sure]**. The first think's
  `MarkAllTilesExplored` (005190ae) sets every tile's counter for the player from 0 to 1
  (`SetPlayerVisibilityCounter` 0051979c) before anything else. So a computer player's searches
  that ask for explored ground (`FindMineralSite` 0048c204, `FindFoodGatherSite` 0048bba8 through
  `TileIsExploredByPlayer` 00404a8a) know every site from the start; exploring does not open
  them. Its explorers still walk: the goal's re-scout mode for a player that is not human
  (`+0x48`) looks for ground not in sight rather than unexplored.

The port (`game::computer::explore`) keeps the list and the requests in the world, saved and
checksummed. The explore goal is made with 0 (`FUN_0060ec79`'s argument, `+0x1c`), so it is no
player's order. The
port's explore goal (`game::behavior::explore`) sends a computer's explorer straight to the
fallback, as the original's re-scout flag does (below).

**The fallback, read again in the decompilation (2026-11-27)** **[sure]**: in `FUN_0060eda9`,
`+0x48` is set when the owner's slot 29 (`IsHuman`) is false, and then the ring search is
skipped outright (the test at its top reads `+0x49`, then `+0x48`): a computer player's
explorer never searches rings, so "re-scout mode" never tests a tile. The fallback's target is
not a centre: slot 8 (`+0x20`) of an area is `EEAIArea::GetRandomPoint` (004115b4), a draw over
the area's sparse point set. So each entry of a computer's land explorer draws a random point of
the area it stands in (`GetAIAreaOfUnit_0042c49a`), a flyer's a random point of an area picked
by `PickRandomContinent_00426168` (the areas of kind other than 4, listed from the back of the
manager's `+0x40` vector, one `FUN_0063323f(0, n - 1)`: the same rounding as `FUN_005531c2`).
Ported in `game::behavior::explore` (`World::explore_fallback`), for humans' explorers too once
their band runs out, at the area box's diagonal (30 in a large group). The fallback bullets above ("goes to the centre") are corrected by this.

### 5.6 Priests, prophets, heroes

**Joining a group** (`FUN_0049400d`) **[sure]**: for priests (attr 49), prophets (50) and
heroes (51), if `URandom <= chance` (third value), add `U(1, min(max, group - 1))`, capped at
`ceil(ratio × group)` (second value × 0.01) and, for heroes, the hero limit. (Corrected
below: the chance is the second value and the cap is a share of the population cap.)

#### 5.6.0 The joins, read in the disassembly

Read at 0049400d..004948d7 and the loader 00431697 (stores at 00431aec..00431b0a,
00431cff..00431d41) **[sure unless tagged]**.

- **The fields.** For each kind the loader stores the first value as the most per group
  (`+0xdfc`, `+0xe00`, `+0xd7c`; carriers `+0xcd0`), the third as a share (`+0xc4c`, `+0xc54`,
  `+0xc34`; `+0xbc0`), and the second × 0.01 as the chance (`+0xc50`, `+0xc58`, `+0xc30`;
  `+0xbbc`). With the user's data: priests 3, 15 %, 0.02; prophets 1, 15 %, 0.2; heroes 1, 2 %,
  0.02. So the table in 2.3 ("max, ratio, chance") has the hero's last two swapped.
- **Order and guards.** Priests when the strategy's land count (`+0x38`) is at least 1;
  prophets, then heroes, when the group size (`+0x28`) is above 1; carriers when the sea count
  (`+0x34`) is positive and the size above 1. Each starts with one `URandom::Generate` draw,
  made whenever its guard holds.
- **The mission test.** The chance passes only together with: mission kind (strategy `+0x3c`)
  4 or 5, or kind 0 with the class flag `+0x615` set, or kind 1 with `+0x616` set. The flags
  are read on the priest (class 1), the prophet (216), class 165 for heroes and class 126
  (`DAT_00941a98`) for carriers; for heroes and carriers a missing class also passes. `EEUnitClass`
  copies them from `dbobjects` 0x2eb and 0x2ec (0061c35b); both are set on the priest and the
  prophet, so they join attacks (kind 0) and raids (kind 1).
- **The count.** `hi` is the most per group held to the land count less one (the sea count
  for carriers), 1 when that is below 1; one draw `U(1, hi)` (`FUN_005531c2`).
- **The cap.** `ceil(share × slot 31)`: the share of the player's population cap (its target,
  3.1.1), not of the group. From it are taken the units the unit manager already holds or asked
  for of that class (priests, prophets) or unit kind (27 heroes, 15 carriers), counted by
  `FUN_0048f18f` **[likely: requests and living units]**. Nothing joins at or above the cap.
  Heroes also stop when `DAT_00918819` is clear and the hero limit `player+0xae8` is at most
  the player's slot 20 count (the test `CanBuildTech` makes) **[sure]**: the port's
  `World::limited_units_full`, so a computer player's heroes pass the limit only in a scenario.
- **Where they come from.** Priests and prophets: if the at-hand pool (`FUN_0042d1a8`) yields
  the class, it is added `n` times; else free units of the defending-group list (`+0x78`) of
  that class are taken; then, if the buildable map holds the class, it is added for the rest.
  Heroes: one from the pool by kind (`FUN_0042d24d`), then free units of kind 27, then, if the
  buildable map has kind 27, **one draw** `U(0, len - 1)` over its classes
  (`UnitSelectorPickRandomInGroup` 00496002) and that class added for the rest. Each one added
  lowers the land count (the sea count for carriers), floored at 0.

The port (`game::computer::casters`) makes these joins for every mission, carriers included, with
the draws in this order (2026-12-12): the units at hand first (4.4.2), then the buildable map's.
The held units are the living, the asked for and those in production. A hero is
refused at the limit by that count, outside a scenario's game (`DAT_00918819`). The
pool at hand is asked first, as above (`computer::at_hand`, 2026-12-21). A land count below 1 skips the prophets and heroes
too: the jump at 00494066 goes straight to the carriers.

**Priests** (`EECPASGUPriest::UpdateTarget` 00409afe) **[sure]**: convert the best-scored enemy
of categories 0xd, 0xe or 0x1a that the class can convert (command 2004), without re-issuing
the same target while its order is on it. No random draws.

**Prophets** (`EECPASGUProphet::UpdateTarget` 0040c03c) **[sure]**: one analyzer per calamity
in the unit's ability list (prophet: earthquake, hurricane, plague, famine, volcano, fire,
negative morale; mech prophet adds shield battery, time warp, teleport, inferno, anti-matter
storm, nano virus). Each `Evaluate` returns a score with one random jitter draw (for example
volcano: `U(0.45, 0.95) × (base + 0.65)`, × 0.25 on our territory, × 1.75 on enemy land; its
target is a random enemy building). The prophet casts the best one (`FUN_0060e2ff(unit, target unit,
x, y, calamity id, 1)`, priority 8000), switching only for a score 2.59× the current. It waits
`U(10000, 20000)` ms between tries, repositions up to 13 times at `U(4, 12)` tiles, and pulls
back at 40% hit points when threatened.

#### 5.6.1 Prophet calamity analyzers

Read for porting; constants from `.rdata`, float operands checked in the disassembly.
Correction to the paragraph above: the cast is `FUN_0060e2ff(unit, target unit, x, y, calamity
id, 1)` (push order at 0040c2dc) **[sure]**.

**The pieces** **[sure]**. `P` is the prophet unit (`asgu+0x44`), `G` its attack group
(`asgu+0x4c`). `G+0x34` is the group's target list: entries with the enemy unit at `+4` and an
integer `c` at `+0xc` (its meaning is a **[gap]**; it is the "most engaged" count below). Each
analyzer (0x3c bytes, constructor 00409c85) holds the ASGU (`+0xc`), the calamity id (`+0x18`,
the ability record's `+0x4c`), the calamity object (`+0x10`), its affected unit set (`+0x14`,
class slot 7), its power cost (`+0x24`, class slot 4; 50 earthquake, 60 volcano, 75 fire, 100
hurricane, plague, famine), the target tile (`+4`, `+8`), the target unit (`+0x38`, set by
`FUN_004098ed`) and the last score (`+0x20`). Vtable slots: 2 power check (00409d66), 4 find
target, 5 `Evaluate`, 6 precondition.

| Ability kind (record `+0x44`) | Analyzer | Vtable | Find target | Evaluate | Precondition |
| --- | --- | --- | --- | --- | --- |
| 3 | Earthquake | 008258f4 | 0040a48e | 0040a8e3 | 0040bd68 |
| 4 | Hurricane | 00825918 | 00408206 | 0040b7a0 | 0040be06 |
| 7 | Plague | 0082593c | 0040ad45 | 0040b050 | 0040bdb7 |
| 8 | Famine | 00825960 | 0040b2b8 | 0040b575 | 0040bdb7 |
| 9 | Volcano | 008258d0 | 0040a0c0 | 0040a2fc | 0040a260 |
| 10 | Fire | 00825880 | 0040a973 | 0040ac26 | 0040bd68 |
| 14, 20, 21, 22 | NegativeMorale | 008258a4 | 0040b850 (slot 8) | 0040b96b | 0040be89 |

**Shared tests** **[sure]**:
- *Affects(u)*: the analyzer's affected set contains `u`'s family (`type+0x4b8`, `FUN_0052bfa4`).
- *Castable(x, y, u)*: the calamity object's slot 15 (`+0x3c`) returns 0 for caster `P`, the
  tile's centre `(x + 0.5, y + 0.5, 0)`, the tile, and target unit `u`.
- *Own town*: `P`'s tile lies in one of its own player's towns (`FUN_00556a8c` on `P+0x18`,
  §5.4.2).
- *Zone*: the map (`DAT_00917bc8`) has a zone object at `P`'s tile (`FUN_004257c2` via
  `FUN_0040dd52`); what the zone means is a **[gap]** (the paragraph above calls it enemy land).
- *Enough power*: `P+0x2d0 >= cost` (slot 2).
- *Crowded*: let `n` = target list size and `m` = `G+0x54` list size (the group's units,
  **[likely]**). Every precondition first fails when `n < m` and `n < 5` and the prophet is not
  in danger (ASGU slot 12, 00463b77: hit points below 25% of maximum and either `P+0x1dc != 0` or
  a target whose current action is an attack on `P`).
- *Tallies*: `G+0x134 + 4k` are counters the group adds per kind `k` (`FUN_0048c595`); `k = 0,
  1, 2, 4` are read here. What each kind counts is a **[gap]**.

**Candidate lists** **[sure]**. `FUN_00409e5f` walks the target list from its back to its front
and appends each entry passing a filter, so a candidate list is the target list reversed. The
filters: *A* affects (00409c5b); *B* `c > 0` and affects (00407e64); *Bld* the unit's type says
building (type slot 21) and affects (0040a209); *Abil* the type's ability record (`type+0x4e0`)
has kind 4 and affects (0040a89d); *Rng* range `stats+0x9c > 1.0` and affects (0040b00c).
Two sorts, both MSVC 6 `std::sort` (introsort, insertion sort under 16, not stable; a port
must copy it or tie order differs): *near* (`FUN_0040cee3`, comparator 00409bcb) by squared tile
distance to `P`, nearest first; *engaged* (`FUN_0040d189`, comparator 0040721a) by `c`
descending, ties by distance descending. Lists are consumed from the back: take the last
candidate, and if not *Castable* on it, drop it and retry, until one is or the list is empty
(the back is the farthest for *near*, the lowest `c` then nearest for *engaged*).

*Cluster point* (`FUN_00409065`, snap on): the mean of the candidates' tiles, computed in `f32`
as the sum of `x_i / n` from the last candidate to the first, truncated (`_ftol`, 0053ba92). If
it is a candidate's tile, use it; else the candidate tile nearest to it by squared distance,
scanning from the last to the first with `<=`, so ties go to the lowest index **[sure]**.

**Find target per calamity** (the target is unit `u` at its tile) **[sure unless tagged]**:
- *Earthquake*: if `G+0x138 > 0`, list *Abil* sorted *near*, consumed from the back. If that
  gave nothing: list *Bld*; take the cluster point, find (from the back) the candidate standing
  on it, use it if *Castable*; otherwise consume the unsorted *Bld* list from the back.
- *Hurricane*: list *A*; cluster point, then the same fallback as the earthquake's second step.
- *Plague* and *Famine*: list *B* sorted *engaged*; if nothing, list *Rng* sorted *engaged*.
- *Fire*: list *B* sorted *engaged*; if nothing, list *A* sorted *engaged*.
- *Volcano*: list *Bld*; if not empty, one raw draw `k = round(Generate() / max)` (x87 round to
  nearest, so 0 or 1), then if `n > 1` the fixed scramble `FUN_0040cfc7`: with `s = k mod n`, for
  `i = n-1, n-3, ...` while `i > 0`, swap `a[i]` and `a[s]` (unless equal), swap `a[i-1]` and
  `a[n-s-1]` (unless equal), then `s = (2(n-s-1) + 1) mod n`; if `i` ends at 0 and `s != 0`,
  swap `a[0]` and `a[s]`. Then consume from the back. So the "random building" is one of two
  fixed orders **[sure for the draw; the scramble likely]**.

**Scores** **[sure]**. `r = U(lo, hi)` is one `FUN_005531a8` draw, the first thing each
`Evaluate` does. Factors apply in this order; a score whose find-target step leaves no unit is 0.
- *Earthquake* (0040a8e3): `r = U(0.35, 0.7)`; × 0.05 in an own town; × 1.35 when the first
  *Bld* candidate (the target list's last building) stands in a town of its owner that no other
  town of that owner exceeds in size (`+0x78`, 0040a3cf); × 1.45 when `G+0x138 > 0`.
- *Hurricane* (0040b7a0): `r = U(0.6, 1.0)`; × `0.28 × G+0x144` when that tally is positive and
  the target list not empty; then, if `G+0x144 > 0`, plus the sum over *A* candidates of the
  unit's `+0x332` (16-bit; meaning **[gap]**).
- *Plague* (0040b050): `r = U(0.45, 0.9)`; × 0.02 in an own town; × `(1 + 0.055 t)` where `t` is
  the number of targets whose type class `+0x4b4` is 6 or 22 (if any); × `(1 + 0.15 c_max)`,
  `c_max` the largest positive `c` among affected targets (if any).
- *Famine* (0040b575): `r = U(0.45, 0.9)`; × 0.05 in an own town; × `(1 + 0.035 t)`;
  × `(1 + 0.25 c_max)`.
- *Fire* (0040ac26): `r = U(0.75, 0.95)`; × 0.05 in an own town; × `(1 + 0.75 c_max)`.
- *Volcano* (0040a2fc): `r = U(0.45, 0.95)`; `s = r × (asgu+0x64 + 0.65)` (`asgu+0x64` is a
  **[gap]**); × 0.25 in an own town; then `FUN_00409ec0`: if *Zone*, × 1.75 and aim at the
  truncated mean of all targets' tiles (snap off), moved by the zone (zone slot 6) unless the
  tile is in the zone, then by zone slot 8 if not *Castable*; neither castable makes the score 0.
  Only a non-zero score runs the find-target step (and its draw), which replaces that point.
- *NegativeMorale* (0040b96b, base-game prophets have it too): `r = U(0.45, 1.0)`; the best
  target by slot 9 (0040ba0d, `Castable` targets only, first inserted wins ties) gives
  `s = 0.45 r + best`, or 0 with no target; below 0.12 it becomes 0 and the analyzer is flagged
  (`+0x34`) to be skipped once by the retreat test. A target's value is `0.06 × min(u+0x332,
  27)`, + 0.18 for type `+0x4cc == 3`, + 0.10 for class 21, + 0.23 for type flag `+0x61f`, + 0.33
  when `type+0x4cc` equals `G[0x2e]`, + 0.18 if its attack order is at this caster, or else
  + 0.23 if it is at a member of the sub-group with `+0x80` set (slot 61, 0045cf87; Time Warp,
  0040736f, the same with 0.13 and 0.2 **[sure, probed in NeoEE]**), + `0.32 × min(1, attack × 0.003227)` **[likely]**.

**Preconditions** (slot 6, after *Crowded*) **[sure]**: earthquake and fire `G+0x134 > 0`; plague
and famine `G+0x13c > 0`; hurricane `G+0x144 > 0` (no water test of its own; *Castable* decides);
volcano passes if `n >= 9` or `G+0x134 >= 1`, else needs *Zone* or the last target standing in
one of its owner's towns; morale passes outright when `n > 1`. No cooldown exists in the
analyzers; the ASGU's timer is the only pacing.

**UpdateTarget** (0040c03c) **[sure]**. Runs only if `P+0x2d0 > 0` and `P+0x14 != 0`. The
analyzer list is built once (slot 34, 0040bee7: the unit type's abilities of kind 5, walked from
last to first and appended), and walked from its back, so analyzers run in the unit type's
ability order. For each: *Enough power*, then the precondition, then `Evaluate`; a score above 0
goes into a multimap ordered by score, highest first, equal scores after earlier ones
(`FUN_00408f25`). Then, with `best` the first entry:
- If `P`'s current order is not a cast this prophet can still complete (slot 31, 0040bf71:
  the order's calamity is *Castable* at its point), cast `best`. Neither the point (the goal's
  slot 10, 0060e80b) nor *Castable* (004a8952, slot 19) asks whether the target lives, so a cast
  at a unit that has died stands until its body is deleted (2026-12-22, the emulator's powers
  908, tick 44,006: a hurricane at a unit killed that tick; the port looked again instead, seven
  draws short).
- Else if `best` is the current order's calamity: recast only if its tile differs.
- Else look up the current calamity's score in the map: cast `best` only when
  `best > 2.59 × current`; if the current one has no positive score, keep the current order.
- Casting needs the target tile on the map (`FUN_0040dd00`); the order goes to the group with
  priority 8000 and is deleted if refused. No entries: nothing happens.

**When it runs** **[sure for SetState; likely for the flow]**. Only `SetState(300)` (0040c34c)
calls it, then draws `U(10000, 20000)` (`FUN_005531c2`) and sets the retry time `asgu[0x1e] =
now + delay`. `UpdateState` (0040c58d) in state 300: no targets (condition 3) → state 0; order
done or invalid, or in danger → 800 (the base then returns to 300, re-evaluating at once);
retreat test (slot 29, 0040c74f) true → 0x389 (base pull-back, 00462981); retry time reached →
300 again. Reposition (slot 32, 0040c390) aims along a fixed direction from the unit at
`P+0x1f0` through `P` and tries up to 13 times, drawing one `U(4, 12)` distance per try, until
the tile is on the map and on `P`'s continent. (Corrected in 5.6.2.)

**Draw order per evaluation** **[sure]**: for each analyzer in ability order that passes power
and precondition: its `U(lo, hi)`; for the volcano, then one raw `Generate` when the score is
non-zero and a building candidate exists. Then `U(10000, 20000)`. Selection and casting draw
nothing.

#### 5.6.2 The casters whole, read and ported (2026-12-12, `port/computer39`)

Read in the decompilation, the operands and constants in the disassembly **[sure unless
marked]**. It closes the gaps of 5.6.1.

- **`c`**, an enemy entry's `+0xc`: how many other listed enemies stand within a squared tile
  distance of 1.8 (`FUN_0045eae7`), counted at the scan and not again.
- **The tallies** `G+0x130 + 4k` (`FUN_00459a68`, `FUN_00459373`), also made only at the scan:
  how many listed enemies are of each make: buildings, ships, aircraft and so on
  (`analyzers::makeup` names the eight). `G+0xb8` is written by nothing, so the morale analyzer's
  "class equals `G[0x2e]`" test holds for unit kind 0 only.
- **The zone** is the choke point at the tile (`GetChokePointAt_004257c2`): its slot 6 is the
  nearest hull point, its slot 8 a random point of it, which draws.
- **`asgu+0x60` and `+0x64`** are the record's courage and boldness, two of the four numbers
  `RandomizePersonality` (00463340) draws; the first decides when an armed caster flees (hurt
  past 1 less its courage, or under 0.4), the second weighs the volcano. `u+0x332` is the unit's
  kills, and stats `+0xd8` its attack.
- **Three classes, one machine.** The prophet (vtable 008257f0), the cyber (`EECPASGUMechProphet`
  00825540) and the hero (008253c0) share `SetState` (0040c34c), `UpdateTarget`'s switch at 2.59,
  `Reposition` (0040c390) and `CanAttackTarget` (0040c6e5: any power that affects the target
  passes it before the base's damage test is asked). The cyber's factory knows the six powers
  of its own; the hero's `ShouldRetreat` (00407089) is its own: under a quarter of its hit points
  with an enemy that can hurt it within 7 tiles. The cyber asks whether to retreat before it
  looks again (800), the others after.
- **The preconditions of the cyber's powers** (00408c1a and its neighbours): Time Warp and
  Teleport with at least three enemies or at least as many as its own units; Nano Virus with a
  cyber listed, Inferno with foot, the Anti-Matter Storm with aircraft.
- **`Reposition`'s caller** is PostCalamityFlee's entry (`NotifyComputerPlayerOrIdle_005edf00`,
  2029), for a caster an attack group holds. The angle from the cast's point to the unit is
  turned by `U(-20, 20)` hundredths of a turn (00637b76), then up to 13 draws of `U(4, 12)`
  tiles, taking the first on the map and in the unit's land group; it walks to the exact point.
- **The base pull-back** (00462981) takes casters' 905 as everyone's 105, and its tiles are tested
  by path-area group (water for ships, land for the rest).

Ported in `computer::analyzers` (the thirteen) and `computer::prophets` (the rest). Not ported:
the analyzers' slot 1 (`ScaleByPowerRatio` 00409d13) and the base's `FindTarget` (00409dac), which
nothing calls. `+0x35`, a second skip byte, is never set.

Carriers use attr 52 the same way **[likely]**.

### 5.7 Diplomacy and chat **[sure]**

`EECPDiplomacyManager` does nothing. `EECPPlayerInteractionManager` sends AI chat lines
(Language.dll 12000.. 12500: attacking a wonder, defending a wonder, replies to the human's
requests) chosen by `(time + seed) % 10` without repeating the last line, with a 5 s cooldown.
It uses no `URandom` draw.

Read again in the decompilation (`FUN_00484eb3`, `FUN_00484fd8`, the constructor 00484e25)
**[sure]**: a message whose cooldown entry (the map at `+0x08`) has not passed is not said. Its
category (12000: 1; 0x2f44 and 0x2fa8: 2; 0x302a, 0x300c and 0x3048: 3; 0x3070: 4; 0x30d4: 5;
others 0) picks the last line in the vector at `+0x14` (eight entries of -1); the line is
`(now + seed) % 10`, one on when it equals the last, and is kept as the last. The seed `+0x24`
is the player's index modulo ten (`player + 0xca0`, from the loader 00431697 and the first
think 0043d8ed). The string `message + line` is loaded, and when it has words `FUN_00484fd8`
posts it under the player (`AddChatLogEntry` 00661e91, the asked duration) and sets the
message's cooldown to now + 5000. Callers ask only on the machine where the person answered is
the local one, so the manager's state is that person's view's. The port (`computer::chat`)
notes each request in the world for the view (`alerts::ComputerLine`, never saved or hashed),
and the app's `computer_lines` runs an `Interaction` per computer player for its person. Asked:
`RespondToAttack`'s replies to a person's flare; `AttackEnemyWonder`'s 12000 (00472427: a wonder,
no check timed yet, `+0x409` clear, to the wonder's owner, and with a team marked winning to a
person whose stance word toward that owner is zero); `DefendWonder`'s 0x2f44 (0047283e: its wonder byte, cleared for a unit
that is no wonder, to the wonder's owner); and the key's 0x30d4 (0046ffb7, after its attack,
with no test of the person: on every machine). Read with them: `AttackEnemyWonder` and
`DefendWonder` take every eligible sub-group for a unit that is no wonder (the key's).

---

## 6. Scenario trigger AI effects (category 6)

The effect kind at `+0xe4` follows the editor's combo order (Language.dll 29690..29696). Each
effect applies to the computer players of its player spec (`+0xdc`, `FUN_005a23f6`) and skips
human players (vtable `+0x74`).

| Kind | Editor name | Handler | Effect |
| --- | --- | --- | --- |
| 0 | Modify AI Military Target | `FUN_005ac03f` | retarget: area `+0x120` gives a location, object `+0x124` gives the attack group its units belong to; flags `+0x18a`/`+0x18c` choose between `FUN_004718ba(location)`, `FUN_004716f9(group, 1)`, `FUN_0046f3a6`, `FUN_0046f289` on the combat manager **[likely]** |
| 1 | Create AI Military Group | `FUN_005ab8be` | a group from the listed objects' units, or wanting their counts drawn `U(min, max)` of their classes, at the area or the target (§6.3) **[sure]** |
| 2 | Build Object | `FUN_005ab55d` | a group at the player's first town wanting object `+0x124`'s count drawn of its class (§6.3) **[sure]** |
| 3 | Maintain Object | `FUN_005248d4` | **does nothing** (empty function) **[sure]** |
| 4 | Set AI Toggle | `FUN_005b16ef` | sub-toggle `+0xec` set to `+0x188` (§6.2) **[sure]** |
| 5 | Set AI Variable | `FUN_005b0581` | attribute id `+0xe8`, values `+0x114`/`+0x118` (ints) and `+0x110` (float) written over the player's dbcpbehavior fields, one value for every difficulty **[sure]** |
| 6 | Set Favorite Units | `FUN_005b152a` | favorite land `+0xba8` (from `+0x114`), sea `+0xbac` (`+0x118`), air `+0xbb0` (`+0x158`), each written only when the class moves (`+0x430` above 0), is no projectile (`+0x620`) and is of the type: land neither a building nor afloat, flying only as a helicopter, of unit class 5 to 8, 13, 15, 16, 23 or from 26; sea afloat with an attack (`+0x510`); air flying, no building, with an attack. The fields are the picks' own (4.4), so the next epoch's pick replaces them, and the tech is not asked **[sure]** (`computer::favorites`) |

### 6.1 Set AI Variable details **[sure]**

The switch case is the attribute id. Examples: 1 sets `+0xd28`/`+0xd2c` as (max, min) of the
two values; 4 sets all three `+0xcc0..+0xcc8`; 6 sets attack frequency and **immediately
recomputes the attack timer** (`FUN_0043dd2f`); 30..42 call build-manager setters
(`FUN_005b4c79`, ...) with the building type `+0x114` and the float `+0x110`. Case 2 writes
`+0xba4`, the difficulty, so "attribute 2" in a scenario changes the AI's difficulty rather
than the attack delay modifier.

#### 6.1.1 The switch read in the disassembly (005b0581..005b133d, 2026-11-28) **[sure]**

Each case writes the fields the setup (`Initialize` 00431697) fills from the attribute's
three slots, from the effect's two integers `v1` (`+0x114`), `v2` (`+0x118`) and float `f`
(`+0x110`), for the players of the spec walked from the first, humans (slot `0x74`) passed by.
Where the setup converts a slot, the effect mostly does not, so:

- Ranges store `min(v1, v2)` low and `max(v1, v2)` high: 1 (`+0xd2c`, `+0xd28`), 6 (`+0xd00`,
  `+0xcfc`, then `SetNextAttackTime` 0043dd2f at the game time), 13, 16, 19, 21, 28, 87, 89.
  Case 19 sets the first attack's bounds (`+0xd24`, `+0xd20`, read at 0043ddb4) and case 21
  the later attacks' (`+0xcf8`, `+0xcf4`, read at 0043de48); the setup fills both from 19.
- Case 2 writes the difficulty `+0xba4`; attribute 2 (the attack delay modifier) cannot be set.
- Integer slots: 7, 23, 102 (`v1`, `v2`); 29 and 96 both write 29's `+0xd60`, `+0xd64`; 5 and 44
  (`v1`, `v2`, `_ftol(f)`); 11 (`v1`, `v1`, `_ftol(f)`: medium takes `v1`); 97 and 98 (`v1`,
  `v2`, `fistp(f)`); 4 (`v1 × 60000` twice and `_ftol(f × [0x82793c])`); single fields from `v1`
  for 8 to 10, 15, 18, 25 to 27, 46, 47, 55 to 66, 86, 99, 100, 103 to 106, 113, 118, 120.
- Case 12 stores `v1 × 0.01f` then `v2 × 0.01f` to the same field `+0xc64` (`eax` reused), so
  the military weight takes `v2` and the citizen weight `+0xc60` is untouched.
- Float fields from `f` as is: 20, 22, 43, 45, 48 (the setup squares it), 53, 68 (`+0xc5c`),
  69 to 85, 90, 91, 111, 112, 119 (`+0xc3c`, which the setup scales by 0.01); 54 and 110 both
  write `+0xbd0` (110's), so 54 (`+0xbd4`) cannot be set; 67 stores `f × 0.01f` to `+0xbb4`,
  which the reader scales again.
- 49 to 52: the maximum `v1`, the chance `v2 × 0.01f`, the share `f`.
- The milliseconds fields take the raw integers: 88 (`+0xeb0..+0xeb8`), 114 to 116; the setup
  multiplies by 60000 (00431f63), so a trigger's 10 is 10 ms. Case 14 writes `+0xe10`
  unrooted (the setup roots it, 004320db).
- Buildings 30 to 42, 108, 109: the desired number (`v1`) and the cap (`fistp(f)`) through
  their setters (`SetBuildingDesired_005b4c79`, `SetBuildingCap_005b4889`, ...); 95 the
  Tower's desired number and its cap `+0xdd0` (the setup's second slot). Cases 30 to 42 then
  set a flag never cleared, so every later player of the loop appends a copy of the effect to
  the scenario's effect list (`RecordEffectCopy_0059fe04`, player spec `+0xdc` = slot + 6).
- 121 to 123 write only the difficulty's slot (`SetIslandExpansionTimer` 0043f4b4, 0043f442,
  0043f47b: `+0xba4` 0, 1 or 2, else nothing); 122 and 123 store `f` unscaled where the setup
  stores a hundredth.
- No case: 3, 17, 24, 92 to 94, 101, 107, 117.

Ported in `computer::variables`: per player, the attribute slots each case reaches as the port
derives them, and the fields it cannot derive (the later bounds, the raw milliseconds, the
unrooted distance, the plan's float seconds, the siege share, the deathmatch scales) as
themselves; the world keeps them (saved, hashed once set) and `Computers::load_player` applies
them before each player's work. Case 6's re-timing is posted and made at the computer players'
next step, from the effect's time **[port: its draw falls a tick later]**; the effect copies
are not recorded **[gap]**.

**The setters and their readers, checked one by one 2026-12-12** **[sure]**. Every field
`Initialize` (00431697) and the setup (0043103f) load was set against its effect case and its
readers. The table is at `0x8cfa80 + 56 × id`: the first value at `+0x10`, the second at `+0x1c`,
the third at `+0x30`.

| Attributes | The original's field | Computed | Read |
| --- | --- | --- | --- |
| 30 to 42, 95, 108, 109 | desired `+0xe50..+0xe8c`, most `+0xd98..+0xdd4` | desired is the first value; most is the third truncated (95's is its second, as its third is the reach `+0xc70`) | at each count of a building; the effect (005b480b to 005b4f6d) writes desired and rounds most with `fistp` |
| 68 | `+0xc5c`, a float | the **third** value, 30.0 s (its first and second are 0) | `SetNextPlanTime` 0043dcf4, after each plan |
| 88, 116 | `+0xeb0..`, `+0xebc..` | minutes × 60000, by difficulty | `SetNextReplenishTime` 004775f3: 116's in a deathmatch, else 88's |
| 114, 115 | `+0xe98..`, `+0xea4..` | minutes × 60000, by difficulty | the aid packages' expiry: 115's in a deathmatch |
| 4 | `+0xcc0..+0xcc8` | the third value's minutes are truncated after the product (the port rounds, 1 ms at most) | the attack timers |
| 16, 17 | their firsts | written by case 16 | nobody |

The port read attribute 68's first value, so every computer player planned each second instead of
each 30 s; it took attribute 88 in a deathmatch; and cases 115 and 116 wrote minutes where the
readers take milliseconds. All three are fixed (`computer::Computers::next_plan_ms`,
`computer::defense`, `computer::variables`).

### 6.2 AI toggles (kind 4) **[sure]**

| Sub | Name | Field | Read by |
| --- | --- | --- | --- |
| 0 | Active | `+0xef9` via `FUN_0043f3e7` (also stops/starts the unit manager) | the scheduler (§1.3) |
| 1 | Cheat | `+0xefb` | cost scaling (`virtual_27`, attrs 67/96) |
| 2 | Attack | `+0xef4` | attack launcher (§5.1) |
| 3 | Defend | `+0xf00` | defense **[likely]** |
| 4 | Build/Repair | `+0xefc` | build manager, repair, upgrades |
| 5 | Explore | `+0xefd` | exploration; idle citizen sweep |
| 6 | Ignore | `+0xf02` | population target and epoch pacing ignore other players **[likely]** |
| 7 | Gather | `+0xeff` | resource manager |

All default to on except Ignore.

### 6.3 Create AI Military Group and Build Object (kinds 1 and 2), read 2026-11-28

Both walk the spec's computer players from the last (`FUN_005a23f6`, the vector from the back,
each cast to `EEComputerPlayer`), build a task (`EECPAGTask`) and a strategy
(`EECPCombatStrategy`), and when `FUN_0047067a` holds have the combat manager make a group
(`CreateGroupFromStrategy` 0045106c) **[sure for the flow]**.

**Kind 1** (005ab8be). With `+0x189` the task's location is area `+0x120`'s: the rectangle area
made of it (location kind 8), else the AI area at the anchor (kind 1), unless the anchor
is unset or negative. **Corrected 2026-12-25** **[sure, in the disassembly]**: the vector at
00917c74, held here to be written by nobody and so always empty, is the continent manager's own
(`+0xac` of 0x917bc8), filled as every game is set up. The entry sought is the one whose `+0x78`
equals the area's `+0x64` (the record's last word, read and written after `+0x60` by 005aa1e1 and
005aa4da), from the vector's end.

**The rectangle areas** (`EEAIRectangleArea`) **[sure]**. `FUN_00427d42`, called at 0052ee7a by
the set-up and at 0065f53d by the editor's way into play, ends with 00424a53: the scenario's areas
are walked from the last to the first, and each with a width and a height above 0 is made a record
(0042ee12): kind 8 at `+0x64`, its place in the vector at `+0x86`, the next serial of the map's
records (`+0x104`) at `+0x60`, the area's id at `+0x78`, its bounds truncated at `+0x68..+0x74`.
`FUN_00422f63` files it and `FUN_0042ee4c` measures it: the land tiles (`+0x7c`) and the water
tiles (`+0x80`), and the main body (`+0x84`), which is the greatest area id in it and not the one
with the most tiles. An original bug: the vector is sized by the areas whose anchor is set, and one
with none is filed past its end, where no search looks. Seventeen of the shipped campaign
scenarios give such an area to these effects. The serials run: areas, hills, for each player the
towns founded as it is repaired after the load and then the herds of its list in the file, from
the last (`RegisterHerds` 00556d0d, called at 0055a2f4), path areas, forests, choke points (the
pruned ones too), rectangle areas; in play each path area, town and herd made takes the next.
Checked against nine games NeoEE loaded and saved: all 24 serials of forests and choke points in
their attack groups' locations are the port's. A saved task holds the serial, and a load
numbers everything anew, so the task then means whatever has that number.

A rectangle's random point (`GetRandomPoint` 0042ef94) is a draw over all its tiles
(`EEAIArea::GetRandomPoint` 004115b4: the column, the run, the row); where that is off the map, its
tiles on the map are listed and shuffled, a draw for each but the first, and the first is taken.
The task's tile is that point, or one of the area at the anchor's tile (`GetAreaRecordAtTile`
0041c537 at `+0x2c`, `+0x30`, both not negative) where there is no rectangle, and none where that
tile has no area either (`ResetTileToArea_0047c879`), drawn before the hostile player; with no
location and no target nothing is drawn and no group is made. Ported (`game::rectangle_areas`,
`game::record_serials`, `triggers::ai` `area_location`).

Without `+0x189`, object `+0x124`'s stored list (`+0x1c`, not resolved again) gives the target, its first living unit (walked from the back, `SetTargetUnit_00442246` on
each). The id looked up is the first living unit's, or the first listed's when none lives; read
again 2026-12-22 **[sure]**: a unit no longer in the world, or a plain one, draws a hostile player
(005abc7a) and makes no group, one dead but still there makes none and draws nobody, and the id 0
is taken for no target (005abc54, an original bug). With no location, the target's position and
owner (`+0x18`) make the location and the task's player; with a location, `PickRandomHostilePlayer` (0047d99a, one draw) gives the
player. The flag `+0x18a` means "against an enemy": the task's kind is then 2 with no target,
7 at a hostile target, else 1 (kind 1 without the flag), and the strategy's mission 4 (else
5), `+0x18b` its favorites byte. Then each object of the effect's list (`+0x4..+0xc`, from the
back) is resolved (`EESMObject::Resolve` 005b5cae, its shuffle's draws): one with units adds
them all to the strategy's units; any other adds a requirement (criteria kind 3) of its count
drawn in its range (`RandomIntInRange_005531c2`, no draw for 0 to 0, after which no later
count is kept) and its class by its type filter (0 the unit type when its class has `+0x5f8`,
1 to 14 the player's land favorite `+0xba8`, 15 to 70 a word `+0x1c` the selector never reads,
71 to 112 the unit kind `+0x20`, past 112 nothing). Read again 2026-12-12 **[sure]**: the counts
drawn are summed in the strategy's size (`+0x28`), which an object with a range of 0 to 0 empties
and closes to the later ones (`local_5`, never cleared between objects nor players); the
requirements' own counts are never read. `AllocateAlreadyDefinedUnits` (004929ab) walks `+0x2c`,
the size, taking one off it on every turn (`FUN_00497401`), so the first requirement takes the
whole size and the later ones nothing: a class its tech or the buildable map gives once a turn, a
unit kind drawn afresh each turn (`UnitSelectorPickRandomInGroup_00496002`). One that neither
moves nor fights is a building's and goes to `QueueBuildingAt` (00468189) at the task's tile. The units then keep only the player's own living mobile fighters
(`IsMobileMilitaryUnit_004707d8`), whose `+0x341` is cleared. `FUN_0047067a` asks for units or
requirements and `TargetOwnerMatchesHostility_004706de(location, target, kind != 1)`: with a
location of an area that is no town, true; else the target's owner hostile when asked, not
hostile (or the world) when not.

**Kind 2** (005ab55d). The task goes to the player's first town (`+0x7d0`'s first, location
kind 5), else the largest land area (`FindLargestAreaOfKind_00425db0(1)`), else the largest area of any kind (00425db0 asked for kind 0); none skips the player. Its tile is a random point
of the town or the area (0047c879, its draws first). The local holding the town is not cleared
between players, so a player without a town takes the town of the one walked before it. Its player is a hostile one drawn, its kind 1, active; the
strategy's mission 1, favorites off, wants object `+0x124`'s count drawn of its class as kind 1
does.

Ported in `triggers::ai` (the effect) and `computer::scenario_ai` (the group, made inside the
effect with the kit the computer players lend the world, so that each player's selection draws
before the next one's effect; only before their first step does it wait for that step). The group
is `CreateGroupFromStrategy`'s as any attack group's (`computer::attack_group`, the units named
first), its criteria `selector::Criteria`. A player at war with the owner of the town kept from
the one before makes no group for kind 2. Kinds 0 and 1 aim by object `+0x124`'s list as stored:
a frozen object's members, or a dynamic one's last listing, which is kept for the objects these
effects name (`Object::listing_room`, 64 units at most **[port]**).

**Kind 0** (005ac03f). The location from area `+0x120` as above, the target
the first living unit of object `+0x124`'s stored list (or -1). Unless `+0x18c` is set and
`TargetOwnerMatchesHostility(location, target, +0x18a)` fails: with `+0x18c` clear, the
combat manager's task for the location (`RemoveMilitaryTaskForTarget_004718ba`) or for the
target (`RemoveMilitaryTaskForGroup_004716f9`) is erased, and the sub-groups on it have
`+0x12c` cleared (`FUN_0047056a`, `FUN_004705cb`); with it set, a task is added to the combat
manager's list `+0x14` (`FUN_00472ddf`; with `+0x18a`, to `+0x24` instead, see below): at
the target (0046f3a6 without `+0x18a`, 0046f289, the target's `+0x30`, with it), kind 1 when the target is the player's own else 7, mode 2; or
at the location with a hostile player drawn, kind 1. 

**The task list, read again 2026-11-28** **[sure]**. The kind 0 effect is the list's only
writer: `FUN_00472ddf` is called from 0046f3a6 and 0046f289 alone, and those only from
005ac03f. `RecordAttackOnUnit` (0046fd28) fills a different container, the hit buckets at
`+0x04` (a map of cells to counts, answered by `RespondToAttack` past 20), not `+0x14`; earlier
readings here had it filling the list. So in a game without that effect the list is empty and
its reader draws nothing. Details:

- The location is read from area `+0x120` and the target from object `+0x124` whatever
  `+0x189` says, and the location variable is cleared once before the players' loop, not per
  player. The target walk starts from the list's first stored id and takes, walking from the
  back, each living unit's id, so a list of only dead units names its first entry.
- The hostility test applies only when adding (`+0x18c`); removing takes the target's task
  (`004716f9`, which then clears the active byte `+0x12c` of every sub-group whose task's
  target `+0x118` has that id, `004705cb`) or, with no target (-1), the location's
  (`004718ba(location, 0)`: no sub-group is touched, so `0047056a` is never reached from here).
  Each erases only the last matching task.
- `0046f3a6` (and `0046f289`, whose target is the unit's `+0x30`, itself when complex): with a
  target, the task's player is its owner, kind 1 when that is the computer player, else 7, and
  the location is left empty; with none but a location, a hostile player is drawn
  (`PickRandomHostilePlayer`) and the kind is 1. Mode 2; the active byte stays clear. A target of
  0 counts as none here (0046f3f8), though 0 is the id of the world's first unit.
- **The two lists** (disassembled 2026-12-25; **corrected**, both adds were held to write `+0x14`)
  **[sure]**: 0046f3a6 pushes to the vector at `+0x10` (0046f4a3; its data `+0x14`) and 0046f289 to
  another at `+0x20` (0046f388; its data `+0x24`). Every reader and both erases use `+0x14`; the
  second is touched only by the constructor, the destructor, the load, its repair and the save.
  So a target listed with `+0x18a` changes nothing in play but the draw of a place's player.
- A task's location holds the serial (`+0x10`) of the area's rectangle and kind 8, or of the
  continent at its anchor and kind 1, its point left at (0, 0) (0046f47d), and `004718ba` erases by
  that serial: by the rectangle, so another area's task on the same continent stays.
- `0046f3a6` casts its target to `EEComplexUnit` (0046f3e0), so a tree or a rock listed as one is
  no target: the task is added with none, kind 7 and player 0, and the next prune erases it.
- **Saved** (`LoadCombatManager_004708a1`, its save 00471d16, the repair 00471980): each vector's
  count, then its tasks from the last to the first (`EECPAGTask::Load` 0044203e, 42 bytes: the
  point, the area's id, its kind and owner, the target's id or -1, the player, a float, the kind,
  the mode, two bytes). The repair (004420da) looks the target up by its id and takes the area at
  the point; (0, 0) lies in none, which clears the kind and keeps the id (`FUN_0047c6cc`), so
  the task still names its area.
- The reader is the land guard post (`ChooseGuardPost_004769f7` at 00476b3f..00476c36) and the
  sea's (`ChooseSeaGuardPost_0045462a`). With `n` tasks the chance is `0.05 n + 0.5` on the
  stack, compared with 0.9 by `fcompp` and kept **only when not below it** (`ja` at 00476ba3
  keeps 0.9): so `max(0.9, 0.05 n + 0.5)`, stored as `f32`, against an unstored `Generate`. The
  call passes the area (0 when the first draw let the post ignore it) and two bytes cleared by
  the group's kind `+0x1d4` (kind 0 clears the second, kinds 1, 3 and 6 the first).
- `ChooseRandomTaskInRegion_00470160` first prunes (`004717f0`: from the back, a task whose
  location resolves to nothing and whose target is gone or dead), then with an area not 0 walks
  the tasks from the back: one with a living target counts when the target's AI area
  (`GetAIAreaOfUnit_0042c49a`, `+0xda`) is the area; one without counts only at a rectangle
  area (land tiles `+0x7c` with the first byte, water tiles `+0x80` with the second, each byte once), once
  when its main body `+0x84` is the area, else once per tile of it in the area. One draw
  `U(0, n − 1)` picks; the task is copied, its location moved to the target's tile when it has one;
  without one its point, (0, 0), is off the map, so `EnsureTileOnMap` (0047c537) draws a random
  point of the rectangle. The result is whether an AI area lies at that tile. The out task's active byte is then set to the
  result, and the post kind `+0x1d8` is left as it was.

Ported in `computer::tasks` (the list, saved and hashed once a task is listed, the adds, the
erases, the prune and the choice) and `triggers::ai` (the effect, in the trigger pass); the
land guard post draws as above, and the sea's reads it too (`computer::sea_post`). A task at a
continent is never chosen; one at a rectangle is. The first list is read from an original save and written back; the second
is not kept. Stand-in: a task of kind 7 enters state 6006 in the
original, which the port does not run, so it marches on its target.


---

## 7. Commands and determinism

**The AI does not send command messages.** No AI code builds an `EEM*` message. It calls the
same internal functions the message handlers call, directly on its own units **[sure]**:

| Action | AI path | Human path |
| --- | --- | --- |
| gather | `new EEUGGather` + `FUN_005f05bd` + action 0xfb7 | `EEMGatherResource` |
| build | `FUN_0062ef8a` foundation + `EEUGBuildRepair` (`FUN_0060bad0`) + `FUN_005f05bd` | `EEMBuildUnit::Execute` 004b3d85 |
| train, research, epoch | `FUN_005e8908(building, tech, flag)` | `EEMResearchTechnology::Execute` 004bbe02 |
| attack | `new EEUGAttackUnit` (0x40) + `FUN_005f05bd` + action 0x7e0 | `EEMAttackUnit::Execute` 004b3958 |
| move | `FUN_00614c86` / `FUN_00614ce6` / `FUN_00614d47` goals, action 8000 | `EEMPathTo::Execute` |
| explore | `EEUGExplore`, action 0x2afa | `EEMExplore` |
| calamity | `FUN_0060e2ff` | prophet command |

Because the AI runs in the physics tick on every peer (§1.3), every machine computes the same
AI decisions and installs the same goals; nothing about the AI travels over the network.

**Random draws.** The AI draws heavily from the synchronized `URandom`, in the order the
managers run. Draws found:

- Every think: none in the plan, resource, build, research or unit managers, except the
  epoch delay (`SetNextEpochAdvanceTime`, one float) and catch-up (`FUN_00431533`, one int).
- Attack timer (`FUN_0043dd2f`, one int), attack launcher (one or two `Generate`), wonder
  fractions (one float), group size (one float), priest/prophet/hero joins (up to two each).
- Caster joins (`FUN_0049400d`, 5.6.0): one `Generate` per kind whose guard holds, then
  `U(1, hi)` when the chance passes, then for heroes `U(0, len - 1)`.
- Unit selector picks (`FUN_0049352a`, `FUN_00492faa`, `FUN_0049400d`, `FUN_00495033`,
  `FUN_00496002`, `FUN_00496056`), favorite unit re-picks on a new epoch (`FUN_00430367`,
  `FUN_00430492`, `FUN_004305bd`, two each), the name pick (`FUN_0043d3ab`), the shuffle in
  the plan (`FUN_00440311`).
- Defense: first replenish, town guard vs raid, enemy pick (raid, or a defense task with no
  known attacker), guard-post chain (variable count), idle placement (`FUN_00483d97`, two).
  The town shuffle (0.25) is unreachable as read (§5.4).
- Explorers: one `random_shuffle` per ring searched (`8ρ − 1` draws each) and 0 to 2 draws in
  the fallback (§5.5). These run in the unit's action entry, not in the AI think.
- Sub-groups and units: re-target waits, aggressiveness (`0045af8c`, three), jitters, per-unit
  "personality" floats (`EECPAttackSubGroupUnit` slot 8, 00463340, 15 draws), hold times,
  formation coin flips, every calamity `Evaluate` (one each), prophet waits and repositioning.
- Civ manager rally choice (`FUN_0046e0b9`, `URandom > 0.5`).

For the port: the AI must run inside the simulation tick, in this order, drawing from the
simulation generator; any change in the number or order of draws (including short-circuited
chains like the guard-post choice) changes every later random outcome.

---

## 8. Porting notes and gaps

- Port order that keeps the game playable: scheduler and activity plan (§1), citizen targets
  and gather orders (§3.2), build queue and placement (§3.3), training (§3.4), epoch pacing
  (§3.6); then the attack timer and launcher (§5.1) with a simple single sub-group, then
  defense, scouting and casters.
- Time: the AI is paced by game milliseconds and runs at most once per physics tick; with the
  port's fixed 50 ms tick, one AI per tick at a `1000 / count` ms interval reproduces it.
- Gaps: town center and capitol upgrades (`FUN_0046e51e`, `FUN_0046e817`), the 120 s build
  pass (`FUN_00465a8e`), the placement test (`FUN_004686e0`) and food/wood site choice
  (`FUN_0048bba8`, `FUN_0048c060`); where attrs 43, 45, 46, 47, 113 are read;
  `FUN_004a670a` (the air test in the moves, 4.4.1); region scoring floats (`FUN_00455d09`,
  `FUN_00455ecf`); sub-group conditions 1000, 1001 and 1021 and the rally point (5.2.1),
  states 2000.., 3000.., 6000.. and 10000..10003; reusing groups for aid (`FUN_00474835`)
  and own-town tasks (`FUN_00474835`, 5.4.4); the group fields standing down sets (`+0x128`,
  `+0x12c`, 5.4.3); the list of groups `FUN_00478c09` offers for re-tasking; the plan's second
  list and shuffle; the unit list `+0xb80` call at the end of the think; the wall rows' variant
  test (`FUN_0040dd91`, 3.3.1), the wall planner's path costs and `FUN_006036c7`; the explorer's
  route test (`FUN_004a15e7`, §5.5); what a
  defense group (mission kind 5) does at the town; the remaining calamity analyzers.

### 8.x State of the "AI players" work after `port/computer5` (2026-11-28)

Done: the gatherer lists and the full citizen assignment (3.2.2: `computer::gatherers`,
`computer::assign`, `computer::food`; save version bumped; the lists are saved and, for players
that built them, hashed). The library sort question (from the coordinator): every `std::sort`
instantiation the port cites (00440338/00440855/00440c47, 0048d6b1/0048db18/0046b0c5 with the
heap 0048e212/0048e256, 00639427/0063a780/0063b27b/0063b200/0063b23a) is the same code: a depth
budget starting at the count, halved at each partition, a heap sort when spent, and a median of
three put in place by swaps. `behavior::approach`'s copy was the faithful one; `game::stl_sort`
lacked the budget, the heap sort and the swaps. The fix (one shared `stl_sort`, `approach`
calling it) is on `port/computer5` after the landing of 0a03e8dd, gated on its own.

Next, in order (the coordinator's list):
1. The rest of the assignment's gaps: the forests' list (`+0x74`, `FUN_0048b778`'s first part,
   `FindWoodGatherSite` 0048c060 over forest areas), the island expansion (`FUN_0048a382`:
   `TryPreferredTypeRequests_0046d0ef`, a transport task `FUN_00482f68`, `FUN_0048cc10`), the
   threat test (004660b9), a manager's hold `+0x341`, and the dead-citizen demand
   (`FUN_0048b2d5`'s `AddDemand`).
2. `RespondToAttack` (0047111d, decompiled in this note's 5.3): the hit buckets (`FUN_0046fd28`),
   the needed strength (`FUN_0047051f` times 1, 1/0.75 `DAT_008257b0`, 1/0.5 `DAT_00824ad0`,
   rounded up), the groups within 300 re-tasked (kind 10) on our territory or a new group of the
   units within 36 (`CreateAttackGroup_00450f36`), the chat replies (`FUN_00484eb3`); it also
   answers flares (`crate::flares`).
3. The unit selector's draws when a group forms; 4. the enemy-wonder attacks; 5. the Airport
   search, the AA gun's third pass and the rest of the placement test; 6.
   `EECPWallManager::FindLine` (004985c9).

### 8.y State after `port/computer6` (2026-11-28), and `RespondToAttack` read in the disassembly

Done: the shared library sort (`game::stl_sort` with the budget, the heap sort and the swapped
median; `behavior::approach` calls it; the expansion test's centre moved to (25, 32), the tile
the partitions leave first), and the Airport's search (3.3.13, `Computers::airport_site`).
The four parity replays hold at 112, 189, 204 and 204 with both.

**`RespondToAttack`** (0047111d, `ret 0x1c`: seven arguments after `this`, the combat manager)
**[sure for the flow, read at 0047111d..004716b9]**. Arguments: the asking player, the
location, a "may make a group" byte, a "chat" byte, and three bytes the body only copies.
`RecordAttackOnUnit` (0046fd28) calls it with (its own player, the hit's tile, 0, 0, 1, 1, 1).
1. The location's area record (0041c537) and map tile (004039ac); the needed strength
   `FUN_0047051f` (0 unless the player's slot 0x7c(0) is positive, then `FUN_0053ba92`); a task
   of kind 10, mode 2, active, at the location, its player from `PickRandomHostilePlayer`
   (0047d99a: **one draw** when anyone is hostile).
2. The strength by difficulty (`player + 0xba4`): 0 as is, 1 times `DAT_008257b0`, else times
   `DAT_00824ad0` (`fmul`, `fstp dword`, `fistp`, then one more when the stored integer is
   below), rounded up.
3. The groups `FUN_004737e7` lists (on `+0x48`) from the back, summing `FUN_004a670a` of each
   (`group + 0x50`) while below the need. The result byte is then overwritten in both branches,
   so the sum decides nothing **[sure: 004712fb and 00471314 store over it]**.
4. No area record, or its kind (`+0xd8`) 4: no new group. Every listed group goes into a
   multimap by its distance (slot 0xd4, 00409914) to the location; walked nearest first, each
   has `+0x1bc` cleared and slot 0x134 called with the game time (`DAT_00919774 + 0xd0`); the
   first whose `+0x12c` is clear, or that has units (00409870) and is within 300, is taken, and
   the walk stops; those with no units, or farther, are passed over.
5. Otherwise a new group is wanted. "Near" is set when the tile's kind (`+4`) is 1 or 10, else,
   when `DAT_00917ce4` exceeds 300, when any of the record's points (`+0x68`, eight-byte
   entries, from the back) lies within 36 of the location. `FUN_0047384b` lists groups by that
   byte; they go into the multimap by distance, and walked nearest first each is taken while
   its state `+0x1d0` is 3000 or 3004, the walk stopping after the first that is not (taken too).
6. With groups taken: when the asking player is the local human and chat is on, the first
   group's kind `+0x1d4` picks the reply (1 or 6: 0x3048; 2 or 5: 0x302a; else 0x300c), sent
   through `FUN_00484eb3` on `player + 0xb9c` for 15000 ms; then each taken group from the back
   gets the task (slot 0x14). With none: the group byte is ANDed with the "may make" argument,
   and the local human asking with chat on hears 0x3070.
7. With the byte set, `CreateAttackGroup_00450f36(task, 0)` on `+0x48`. So from a hit (the
   "may make" argument 0) a group is made only in step 5's branch when groups were taken,
   besides their re-tasking **[sure as read; odd]**.

Next, in order: `RespondToAttack` with `RecordAttackOnUnit` and its hook (done on
`port/computer9`, 5.3.1); the unit selector's draws; the enemy-wonder attacks (done on
`port/computer8`, 5.1.1); the AA gun's third pass and the rest of the placement test;
`EECPWallManager::FindLine` (004985c9, 380 lines).

### 8.z The build, economy and research managers after `port/computer11` (2026-11-28)

Two agents share this milestone: `port/computer10` the combat manager, state 6006, towns, the
influence grid and the group forming; `port/computer11` the build, resource and research
managers. Done on `port/computer11`:

- The build queue's entries keep a tile (`QueueBuildingAt` 00468189, `Request::spot`, saved):
  a House is filed with the spot `QueueHouses` found, a lost wall piece off the last line with
  its own tile (`FUN_00499c79`), and `PlaceBuilding` (0046580a) lays a wall piece alone there,
  takes any other entry's tile instead of a site search, and first needs a free citizen at all
  (3.3.2). The rotation keeps the tile.
- `RecoverFailedBuilds` (00465c9f, 0048f09f, 0060cdcf) and the epoch's obsolete-request
  clean-ups (0048feb9, 00468386) (3.3.4).
- The resource manager's forest list (`RefreshResourceSites_0048b778`) and its wood site
  (`FindWoodGatherSite_0048c060`), `computer::forests` (3.2.2).
- Research filed by `id / 1000 − 1`, and a missing producer asked for when a research tech is
  filed (`QueueResearch` 00485f57) (3.5.1).

Done on `port/computer14`: `FindBuildingSpot` (004874f6)'s House, Temple, University,
Hospital and Settlement cases, `FindCivicBuildingSite` (004668cf) with its sort, `FindGranarySite`
(00466abe) and `QueueHouses` (0046d06b) over the resource centers (3.3.14).

Done on `port/computer15`: the placement test's threat test (strict or not, and in the
gatherer searches and the Airport search), hill and Airport keep-out (3.3.15), and an epoch's
filing tests (3.5.2).

Left in these managers, largest first: the placement test's zone (choke points, 3.3.12); the
unit manager's records (`RegisterUnit` 004905df, `CancelUnitRequests` 0048eb80,
`DistributeTrainingToNewBuilding` 0048ee84; read in 3.4.2), which would give the research's producer record and
the start's "a record with no units" branch; the island expansion
(`AssignOneGatherer_0048a382`).

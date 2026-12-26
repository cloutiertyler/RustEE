# Empire Earth scenario triggers: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) runs the triggers stored in chunk 6 of a `.scn` file
(`EEScenarioManager`), as input for running the campaigns in the port. The byte layout is in
`triggers-format.md`; this file describes behavior. Addresses are in the base-game EXE; `FUN_x`
are unnamed functions in `named/src/empire-earth/`. Constants were read from `.rdata`. Counts are
from the 37 campaign scenarios (`trig.py`, `t6count.py` in the scratchpad).

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed.

---

## 1. The model

The scenario manager (`EEScenarioManager`, vtable 008306e8, the global `DAT_00918e24`) owns five
indexed lists and a queue **[sure]**:

| List | Manager field | Getter | Element | Index 0 |
| --- | --- | --- | --- | --- |
| triggers | +0xe8 | `FUN_0057ed54` | `EESMTrigger` | first file trigger |
| conditions | +0xf8 | `FUN_0056d186` | `EESMCondition` | built-in "none" (always true) |
| effects | +0x108 | `FUN_00573183` | `EESMEffect` | built-in "none" (does nothing) |
| objects | +0x118 | `FUN_00579460` | `EESMObject` (a unit query) | built-in empty object |
| areas | +0x128 | `FUN_0056dfb7` | `EESMArea` | 0 "none", 1 a second built-in |
| pending effects | +0x168 | `FUN_005a9d66` | 12 bytes: effect, due ms, cinematic flag, done | — |

Conditions, effects, objects and areas are **shared pools**: a trigger does not own its
conditions; it holds a list of references, and many triggers can point at the same condition or
effect. Objects and areas are referenced from conditions, effects and other objects. The
built-in index-0 entries (seeded by `FUN_0059f9a8`) are why file record `i` lands at `i+1`
(`i+2` for areas).

A trigger is: name, active flag, looping flag, has-fired flag, cinematic flag, an optional
"conditions must hold for N seconds" timer, an ordered list of condition references (each with a
NOT bit and a link to the next: AND, OR, or end), and an ordered list of effect references (each
with a delay in seconds and a link: AND, OR, or end) **[sure: the text dump
`EEUIESaveScenarioTriggersOnly::ProcessEvent` 0058ca8c prints exactly these]**.

## 2. When triggers run

### 2.1 The clock **[sure]**

`FUN_005a1ed2` is called once per simulation tick from `EEPhysics::virtual_8`. Each call:

1. `dt_ms = (game seconds per tick, EEPhysics +0x8c) * 1000`. During a cinematic it is divided by
   the game speed `DAT_009183c0`, so cinematic time runs at real speed. Inside a cinematic that
   speed is always the one its Start Cinematic set (4.5), so the port's tick adds
   `50 / speed` ms, an `f32` division (`Triggers::step`, `Scene::speed`) **[sure]**.
2. Adds `dt_ms` to the scenario clock (+0x210) and to the pass accumulator (+0x214).
3. Does nothing more unless a human player (slot 29) is still in the game (`+0x467` clear),
   looking from slot 0. The world's own player is an `EEHumanPlayer` (005261a3), and `+0x467` is
   written only by the constructor (0055fb5f, clear), for a closed seat (005262c9) and by
   `SetPlayerOutFlag` (0053124e), which nothing calls for slot 0 but a victory or defeat effect
   whose drawn player is the world. So the test always holds **[sure]**. It shows only when
   every seat is out in an ending cinematic, which holds back the victory check: otherwise that
   check ends the game in the same tick and nothing after the tick's draw runs again. The port does not mark the world out for such an effect
   **[port]**.
4. When the accumulator reaches **500 ms** (`DAT_008306dc` = 500.0), runs one **trigger pass**,
   then resets the accumulator to 0 (it is not decremented, so passes are at least 500 ms apart
   and quantized to ticks).

Every file stores the accumulator as 500.0, so the first tick of a scenario runs a pass.

### 2.2 A pass **[sure]**

1. Evaluate every trigger in list order (`FUN_005b93b0` with the clock as argument).
2. Walk the pending-effect queue in order; each entry whose due time is <= the clock and whose
   effect exists is marked done and executed (`FUN_005ad29b`). During a cinematic, entries
   without the cinematic flag are skipped (left for later).
3. Remove done entries (walking backwards).
4. Clear the per-pass chat buffer (manager +0xc0, a string: +0xc4 its bytes, +0xc8, +0xcc), so a
   chat condition only sees text typed since the last pass **[likely]**. The buffer is written by
   `EEMInGameChat::Execute` (004b78c7: `UWideString::operator=` on `DAT_00918e24 + 0xc0`, read
   from the disassembly at 004b7a8c), with the line of every in-game chat message (0x7d) the
   communications tick executes, whoever hears it **[sure]**: the last line wins. Port:
   `game::chat`.

**The queue's order [sure].** `QueueEffect` pushes the entry and stable-sorts the whole queue by
due milliseconds (`SortPendingEffects_005a5bba` → `StableSortPendingEffects_005a5fda`, a buffered
merge sort whose insertion step `InsertionSortPendingEffects_005a8051` compares the unsigned
words at `+4`), and `EndCinematic` sorts again after its shift. So the queue is always in due
order, equal entries in queuing order, and effects falling due in one pass run soonest first.
The port inserts each entry after every entry due no later (`Triggers::push`); an earlier
version appended, which ran a trigger's references in their listed order instead.

Effects therefore never run inside the evaluation loop: firing a trigger only queues its
effects, and they all run after every trigger has been evaluated. Trigger flags that the
evaluator itself sets (has-fired, active) are visible to later triggers in the same pass;
flags set by effects are visible from the next pass **[sure]**.

### 2.3 Evaluating one trigger (`FUN_005b93b0`) **[sure]**

- Skip if not active. During a cinematic (`DAT_00918ea0`), skip unless the cinematic flag is set.
- Combine the conditions left to right (below). If false, reset the timer start to 0 and stop.
- If true and the trigger has a "true for N seconds" timer: on the first true pass record the
  clock (truncated to an int by `_ftol`, 005b949c) as the start and stop; on later passes stop until
  `(clock - start) / 1000 >= N`. A false pass in between restarts the wait.
- Fire: set has-fired, clear the timer start, and clear active unless looping. A looping
  trigger fires on every pass its conditions hold.
- Queue effects: due time = `(int)(delay * 1000.0 + clock)` per effect reference, the sum on
  the stack truncated by `_ftol` (005b954b) (`FUN_0059fe52`), carrying the trigger's cinematic
  flag. Outside a cinematic the clock is whole and nothing is cut; inside one (its ticks add
  `50 / speed` ms) the fraction is dropped, not rounded.

### 2.4 How conditions combine **[sure]**

Each reference evaluates its condition (`FUN_005b95aa` → `FUN_005aa80b`), flips it if NOT, and
then looks at its link:

- link 0 (end): the trigger's result is this value.
- link 1 (AND): if true continue; if false, skip forward to the next reference whose link is OR
  and resume after it (result false if there is none).
- link 2 (OR): if true, stop with result true; if false continue.

That is a sum of products with AND binding tighter than OR, short-circuited: `a AND b OR c`
means `(a AND b) OR c`. Conditions after the deciding one are not evaluated, which matters
because some evaluations have side effects (object queries lock their membership, random player
picks draw from the generator). A missing condition index evaluates to false.

Campaign use: 1,527 triggers have one condition, 389 two, up to 17; 995 references use NOT;
188 links are OR.

### 2.5 How effects combine: OR means "pick one group at random" **[sure]**

When a trigger fires it counts the effect references whose link is OR. If there are `k > 0`, it
draws `g = FUN_005531c2(0, k)` (uniform in `0..=k` from the synchronized `URandom`) and runs only
the `g`-th group, where groups are separated by OR links; AND just continues the group. With no
OR links every effect runs and nothing is drawn. 37 triggers in the campaigns use random groups.
3,258 effect references have a non-zero delay.

## 3. Condition kinds (`FUN_005aa80b`, switch on +0x40)

Player specs (`FUN_005a23f6`) appear in conditions, effects and objects **[likely]**:
0 = world player 0; 1 = all human players; 2 = all computer players; 3 = any human player;
4 = any computer player; 5 = every player (0..n-1); 6 = every player but the world (1..n-1);
`6 + p` = player `p` (7 is player 1, as the campaigns name their objects: "P1 Any Grigor" is
spec 7) **[sure]**. The third argument picks one player instead of the list: effects pass 1
(specs 1 and 2 then name the first after a shuffle, 5 and 6 a drawn player), conditions and
objects pass 0. The draws happen either way. "Any" makes the per-player tests OR together, the
others AND (the helper returns -1 for "any"). Kinds 5 and 6 draw from `URandom` on every call.
Human/computer is the player's `EEHumanPlayer`/`EEComputerPlayer` pointer at +0x9b8/+0x9b4.
Every person's player holds an `EEHumanPlayer` on every peer, so the port's setup
(`rules::Setup::humans`, given by `crates/app/src/triggers.rs`'s `Script::start`) names every
person of a network game, not only the local one: specs 1 and 2 shuffle by the lists' lengths,
and peers that counted differently would draw apart.

| Kind | Editor class | Fields | What it tests | Defined / files / references |
| --- | --- | --- | --- | --- |
| 0 | `EESETSCTAlwaysTrue` | — | always true (also the built-in condition 0) **[sure]** | built-in / 37 / 506 |
| 1 | object (`EESETSObject`) | +0x60 object | the object's query matches (§5) **[sure]** | 3,929 / 37 / 2,020 |
| 2 | `EESETSCTPlayerResource` | +0x64 players, +0x50 attribute, +0x44 op, +0x5c value; or +0x85 with +0x68 players, +0x54 attribute | player attribute compared with a constant or with other players' attribute **[sure]** | 147 / 30 / 207 |
| 3 | `EESETSCTPlayerResearch` | +0x58 epoch or tech, +0x64 players | epoch < 14: current epoch >= it; else tech is researched **[sure]** | 6 / 4 / 6 |
| 4 | `EESETSCTTriggerAttribute` | +0x78 trigger, +0x80, +0x81 | true; or the trigger's has-fired (+0x81); or its active flag (+0x80, wins) **[sure]** | 270 / 37 / 485 |
| 5 | `EESETSCTDiplomacy` | +0x64 players, +0x68 others, +0x4c stance | player's stance toward each other player (`player+0x9e4[other]`, 0 toward itself) equals the stance; the others are resolved again, draws and all, for each player, and an others spec that is not an any-spec fails for every player after the first (005aa987) **[sure]** | 21 / 5 / 132 |
| 6 | `EESETSCTGame` | +0x83 with +0x6c..+0x70 s; +0x84 with +0x74; +0x82 with +0x48 | clock seconds within [start, end] (the clock times 0.001f on the stack, unrounded, against the bounds as integers, so exactly `end × 1000` ms is past the end: read at 005aab9e, ported 2026-12-14); hour of day at least the bound (4.8); difficulty equals (`DAT_009193f0`, `notes/combat.md` 1.3) **[sure]**; tests AND together | 12 / 6 / 10 |
| 7 | `EESETSCTChatMessage` | +0x2c text | the chat buffer contains the text, both lower-cased by `_mbslwr` (`UString::Find` on the buffer, which returns the buffer's length when it finds nothing; disassembly at 005aac34) **[sure]** (cheat-like hooks, e.g. `"help"`) | 42 / 11 / 3 |

Kind 2 attribute ids (`FUN_005aacc4`) **[likely]**: 0 = a random one of 2..6 (draws `URandom`),
1 = sum of the five stockpiles, 2..6 = single stockpiles (player +0xaf8..+0xb08; condition
names in the tutorial show 5 = food and 4 = wood), 7 = population (`FUN_00556e11`), 8 = a player
virtual, 9 = +0x460, 10 = a computer-player value, 11..20 = a ten-slot table, 21..30 = the
tributes by resource (below), >= 31 = a per-class statistic. The campaigns use 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 22,
24, 28, 37, 43, 44. Comparison ops: 0 `<`, 1 `<=`, 2 `==`, 3 `>=`, 4 `>`, all unsigned
(`FUN_005aa6e4`) **[sure]**.

**How kind 2 walks its players [sure]** (`FUN_005aa80b` case 2; port `game::triggers::compare`).
The players of `+0x64` are walked in list order; each one's attribute is read (attribute 0
draws then) and compared with the constant, or with `+0x85` set, with each player of the
other spec `+0x68`, **which is resolved afresh for every player walked** (so its draws, for
specs 1, 2, 5 and 6, happen once per walked player) and read with attribute `+0x54`. Over the
other players an any-spec (3, 4) holds at its first passing comparison and stops; any other
spec holds when every comparison does, and once one fails the rest are not compared but
their attributes are still read (and drawn). The walk over `+0x64` is the same: an any-spec
stops at the first player that holds, any other reads every player. An empty list fails.

**Ids 11 to 20 are ten scenario variables per player [sure].** `GetPlayerAttribute_005aacc4`
reads word `id + 0x286` of the player (`+0xa44 + 4 × (id − 11)`), and the resource effect
(`TriggerChangeResource_005ac7f5`, player kind 4) writes `+0xa18 + 4 × id`, the same word: set
for operation 0, else add (operation 2 negates the amount first), in `int`, with no clamp. The
player's reset (the function ending at `FUN_0055ef60`, part-031) zeroes the ten words,
`EEPlayer::Save` (0055aaa8) and `EEPlayer::Load` (005575f3) carry them, and the scenario files
store them as zero (`notes/scenario-players-format.md`). No other reader or writer was found, so
they are counters a scenario keeps for itself (57 campaign triggers use 11, 12 or 13).

**Ids 21 to 30 are the tributes by resource [sure].** `GetPlayerAttribute_005aacc4` reads 21 as
`+0xab8`, 22 as `+0xacc`, 23 as `+0xabc`, 24 as `+0xad0` and so on: a `[2][5]` table at
`+0xab8`, row 0 what the player sent and row 1 what it received, by stockpile slot 2 to 6
(food, wood, stone, gold, iron), so odd ids are sent and even ids received. Its writer is
`AddTributeStatistic_004c00d8(row, slot, amount)`, which adds to the word and raises statistic
17 (row 0) or 18 (row 1); `EEMPayTribute::Execute` (004ba6be) calls it for the sender before the
resource moves and for the receiver after. The resource effect writes the same words
(`TriggerChangeResource_005ac7f5` cases 0x15 to 0x1e): operation 0 sets the word and reports the
statistic at that value (`FUN_0055dc0d`), any other adds through `AddTributeStatistic` (2
negated first). The reset clears the ten words (0055ef60's loop at `+0xab8`) and `EEPlayer::Load`
reads them as two rows of five (005575f3). Port: `World::tributes` (saved, checksummed),
`World::change_tribute`.

## 4. Effect kinds (`FUN_005ad29b`, switch on category +0x100, then a per-category field)

Counts are defined / files / references from triggers.

### 4.1 Object effects (category 1, kind at +0x104; act on the units of object +0x158)

| Kind | Handler | What it does | Count |
| --- | --- | --- | --- |
| 0 | `FUN_005acd49` | create units: if the object has no fixed units, a count drawn in [min, max] (`URandom`) of its unit type for its owner, placed at a free spot in its area; else one per listed unit **[likely]** (`EESETSETObjectCreate`) | 593 / 37 / 610 |
| 1, 2 | `FUN_005af0bb(1/0)` | freeze / unfreeze: stop the units and set or clear their hold flags **[likely]** (`EESETSETFreezeObject`) | 117, 78 / 31, 24 / 121, 103 |
| 3, 4 | `FUN_005af26f(1/0)` | kill each living unit through slot 24 (`Kill`): 3 animated (Dying, its body decays), 4 at once (Dead, no body); a unit without a body (`+8` 0) is queued for delete directly. A frozen object is walked as stored, not resolved **[sure]** | 82, 208 / 24, 31 / 107, 225 |
| 5 | `FUN_005b1f5b` | orders toward object `+0x168` (`EESETSETObjectToObject` edits `+0x168` and `+0x160`; `notes/trigger_object_effects.md` 3): orders 0 to 6 by group, `game::triggers::toward` (2026-12-20); casts on a unit (7 on), `game::triggers::cast_toward` (2026-12-03) **[sure]** | 228 / 33 / 244 |
| 6 | `FUN_005b32cb` | object to **area** `+0x164` with order `+0x160` (`EESETSETObjectToArea` edits both; earlier read as object to object): one tile drawn from the area (below) **[sure]** | 569 / 37 / 596 |
| 7 | `FUN_005b1826` | behaviour switch on +0x15c: 0 explore, 1 stop, 2/3 lock/unlock (+0x33c on the unit and its gate's parts 1 and 3), 4 patrol its town (not ported), 5 to 10 stances (`notes/trigger_object_effects.md` 2) | 75 / 21 / 77 |
| 8, 12 | `FUN_005b1b4c` | set an attribute: index +0x148 < 20 per unit (`FUN_005b8823`, value +0x14c, op +0x108); >= 20 for the whole unit class **[likely]** (`SetObjectAttribute` / `SetObjectClassAttribute`) | 259, 233 / 34, 32 / 260, 229 |
| 9 | `FUN_005acc11` | change owner to player spec +0xd8 (`FUN_00638670`): resolve, sort the living units (class 0x2a, the Farm, last; then id descending: `CompareUnitsForTransfer_005acb49`), and name the owner per unit (`FUN_005a23f6(spec, 0, 1)`, so a drawn spec draws for every unit); -1 (an any-spec) and the world give nobody the unit **[sure]** (`EESETSETSetObjectOwner`) | 151 / 28 / 158 |
| 10 | `FUN_005ac64e` | rename: an object frozen, testing anything or with a parent is resolved. The name (+0x8c) goes on a **class record of a player** (`player+0x878[class]`, string `+0x4c`, 005b4775), which every unit of the class he owns shares through `+0x34`: for each living unit listed, its owner's record of its class; with an empty list (a fixed list whose units are gone is not empty: `Resolve` erases only from a list it has just made), for each player the owner spec names (picked, with draws), the class `PickUnitClass_005b636a` gives (with its draw). The status panel shows it in place of the class's string (006549c1) **[sure]** (`EESETSETSetObjectName`; `triggers::class_names`) | 325 / 36 / 351 |
| 11 | `FUN_005aee9a` | face: each living complex unit, idle if a script drives it, with an angular speed, facing a degree or more off `+0x14c` degrees (`DAT_00830798`, compared unwrapped, the heading read from the first column of its transformation, 005aefab, which leaning both ways turns from its yaw) turns: with `+0x190` snapped (`SetOrientationYPR`, aligned to the ground), else its goals dropped and a turn goal pushed (action 8000) **[sure]** | 85 / 15 / 100 |

**Object to area (kind 6, 005b32cb) [sure unless marked].** With both the object and the area
present: unless the area's anchor is unset (-10000) or negative (`IsPointUnset_005aa1aa`,
`IsPointNegative_005aa1bf`), one draw `RandomIntInRange(0, n − 1)` picks a tile of the area's
tile list (`EESMArea::GetTiles` 005aa1e1: mode 0 the rectangle, x from least to greatest and
for each x every y, keeping tiles on the map; mode 1 the anchor's continent, as
`U2DSparseArrayPointContainer::BuildPointList` (`Low-Level Engine.dll` 1005fc87, 1005f9be) walks
it: x from the greatest down, each column's runs of y upward **[sure]**; mode 2 the towns'
tiles; the list is kept, below). The object is resolved; each living unit with a body, not dying, frozen or accepting
commands is unfrozen, accepts commands and takes its class's stance. A unit off the map (and
not an airplane in a container) is placed in the area through `PickTargetPoint_005b65a5` with
the object's area test borrowed (more draws); one on the map joins its owner's group. Each group
then (a new `EEActiveGroup` per owner, players 0 to 15, with its own short line; the members
that can move, `FUN_005dee09`): orders 0 and 2 walk to the tile's corner at height 0 (the
player's location goal `EEUGLocation(point, 1, order == 0, 0, 0, 0, 0)`: its **no-engage**
byte `+0x30` set for order 0 and clear for 2, so 2 is the attack-move; `SetGoal(goal, 0)`,
action 8000, `DispatchGoal`, which lays the group out as a player's move,
`IssueMoveGoals_005db641`); a group whose first member is an airplane in Idle instead gives
each member that goal itself, and those not held take off (1000); 1 patrols a new patrol group
of the first member's tile (when on the map) and the tile (`AddPoint` 00552616, PathPoints with
their draws), action 8013; 4 gives each member an unload goal (a loaded transport that may
unload there) or a location goal, action 8000; 7 on cast calamity `order − 6`; 3, 5 and 6 do
nothing, though the group is built **[sure: the disassembly of 005b32cb..005b40ef]**.

The casts (005b3b4c..005b3dc6) **[sure: the disassembly]**: for each owner with units, before
its group is made, a list of tech ids is cleared and the owner's tree walked
(`CollectAllEpochTechIds_005bbad8` into a second list that is never cleared, so later owners see
earlier ids again, harmlessly) for each node whose record `+0x44` (`calamity_index`) is the
power and whose slot 1 (available) answers true. The power's class
(`EECalamityManager_cpp_004a8fb7`) must answer 2 from slot 5 and cast to
`EELocationCalamityClass`. Each member then asks the class's slot 19 (the place test alone:
neither `CanCast`'s power nor its explored test), finds the first listed tech its object may
cast (`UnitMayCast_005befcb`), and takes `EEUGCastCalamity(member, 0, x, y, tech, 1)` after
`AdvanceGoalQueue(0)`, action 8000; no group goal is dispatched. A unit off the map coming back
(placed or negative area) that a transport carries (`+0x1d8`) is unloaded from it there
(`UnloadOccupantById_005ef068` → `UnloadOccupant_005eed30`) instead of the transform being
committed, then takes 1008 (an airplane, unit class 3, with flight time `+0x28c` or a home
airport `+0x1d4`) or 5000. What is committed, either way **[sure: 005b383e..005b39fc]**: the yaw read
back from the axes it left with (`UMArcTan2(+0x140, +0x130)`); the ground's pitch and roll at the
point sampled along an identity matrix, as one facing 0 would lean (0051216a, 00512257), by the
class's flags alone (`+0x5f3`, `+0x5f4`), an airplane's too; an angle whose flag the class lacks is
the one the effect wrote last, for the two are cleared once, before its first unit (005b33aa..005b33b1),
and passed for every one (005b39c7..005b39d1), so a soldier put back after a tank leans as the tank does
until it moves (an original's oversight, reached by a campaign's mixed army); and the height it left with, but in a
placed area the tile's lowest corner (`+0x10`), or for a class that flies, only where that corner is
above it, the flight height `class+0x418`. A class more than a tile wide (`class+0x58c` above 1) then
has half its width added to its place on both axes, its tile unchanged (005b3a26..005b3a56, `operator=`
on the unit's own `+0x130`; an earlier reading took it for a local). The last step is `FlushPendingUnitQueues_0053066a`: the active list takes its joiners
and leavers at once (`notes/units.md` 2.3) **[sure]**. Ported in `game::triggers::to_area` (2026-12-03), whole; the cast goal
names the power rather than the tech (`behavior::Target::Cast`), so any such tech serves.

**`PickTargetPoint_005b65a5` is the object's [sure].** Its fields `+0x3c` (area), `+0x40`,
`+0x44`, `+0x68` and `+0x6c` are the *object's* area and proximity fields: placement keeps to the
object's own area test and stays clear of its proximity object. Read in full (2026-11-26, with
the disassembly), ported in `game::triggers::placement`:

- **Branch [sure].** The random branch runs for a "not in area" test when the caller allows a
  retry (its fourth argument) and the area exists, or for a "not near" test whose object
  exists; anything else lists tiles.
- **Random branch [sure].** A "not near" object is resolved once; then 25 times
  `a = RandomIntInRange(0, w − 1)`, `b = RandomIntInRange(0, h − 1)` (`w`, `h` the map's
  `+0x1816f8`, `+0x1816f4`) give the diamond tile `(a + b, h + b − a)`, kept unless the area
  holds it (`ContainsTile`) or a unit of the proximity object is near it
  (`IsAnyUnitNearPoint_005b5af3`: the squared distance from the unit's anchor tile centre, or for
  a larger footprint its nearest tile centre at the ground's height against the point at height
  0, within its sight squared, its weapon's range, or 2.0).
- **Listing branch [sure].** "In area": an anchorless area answers at once with the unset point
  (-10000), after the proximity part below has drawn what it draws; a negative anchor lists
  nothing; else the area's tiles (`GetTiles`). "Not in area" (reached only on the retry): a
  region's own tiles, then a walk over the diamond, `(c + i, c + h − i)` and the tile after it,
  adding a tile when the anchor is unset, when the area is a region (its test searches a list
  that is still empty, so every tile passes), and for a rectangle when `x_max < x < x_min` and
  `y_max < y < y_min`, which no rectangle meets: a rectangle's "not in area" listing is empty
  **[sure: the comparisons at 005b6861..005b68a5]**. Near: the proximity object, resolved unless
  it tests selection and holds units, gives for each living unit the disk of its sight (mode 0)
  or range (1) around its anchor tile's corner (`FUN_00635288`: the tile holding the centre for a
  radius of 1 or less, else each tile whose near edge on each axis lies within the radius), or
  the ring around its footprint, sides then corners, corners between walls left out (mode 2,
  `EEGetSquareRing`, `EEGetCornerTiles(0, …)`). A missing or dead unit re-appends the previous
  unit's tiles (its lists are not cleared) **[likely; the port lists only the living]**. The
  result: the near tiles for no area test, the area's for no proximity test, the area's tiles
  that are also near for both, and nothing for neither.
- **Choosing [sure].** The list is shuffled (`RandomShuffle_0042f21c`: each element from the
  second swapped with `RandomIntInRange(0, k)`) and walked for the first tile where
  `CanPlaceBuildingOnRect_0062e940(no player, class, x, y, s, s)` passes (`s` the footprint,
  `class+0x58c`): every tile on the map with its four neighbours, of a tile class the class may
  enter (`+0x5d6`), flat unless the class builds on elevation (`+0x5ff`), with no object in the
  way (`FUN_0062e5d2`: anything alive or a resource but objects 0x104 and 0xdf, fliers in the air,
  the class's overlap set `+0x59c` and classes with `+0x5fb`). A footprint above one tile also
  needs its far corner `(x + s − 1, y + s − 1)` listed. For class 0x24 when found, and for 0x41
  whatever the corner, the find is replaced by whether a tile around the footprint is land; 0x41
  can thus succeed without the point being written. Nothing found after a random branch asked
  with the retry tries once more without it.

The port reads the tile's object list as the units whose footprints cover it, and reads
`+0x5fb` (`dbobjects` 0x249) and the placed class's `+0x59c` (`dbobjects` 0x348) through
`World::never_in_the_way` (`crate::sites`, 2026-11-27); mode 1's weapon test is the range
**[likely]**.

**`CreateObjectUnits_005acd49` [sure unless marked].** An object neither frozen nor holding
units (or dynamic) clears its list and draws its count, `RandomIntInRange(min, max)`, always one
draw; each time its owner spec names its player (with 1: one, drawn), `PickUnitClass` picks the
class (with its draw), and `PickTargetPoint(class, retry)` the place; a building is laid at the
tile plus 0.5 and finished at once (`SetConstructionFinished_005eff65`), anything else made on
the tile's centre (the class's slot 12, `CreateUnitAtTile` 0061ed60, takes the point truncated
and adds half a tile; the ships' own, 00607173, and the submarines', 006087d4, add none, so a
ship stands on the tile's corner; the ships' turns it nowhere, yaw 0, where the others turn to π)
**[sure]**. Each unit made is taken in at once, before the next
one: by its player (slot 1 with 0 and 1, `AddPendingUnits` 0055f8bb), then by the world
(`FlushQueuedPlacements` 0053b8ac), so the trigger's next effect, or another's in the same tick,
finds it (Heroes and Combat Skills makes a transport and sends it off with two effects of one
trigger) **[sure]**; a flier (its class's `+0x5d4` bit 0: airplanes,
helicopters and birds) is given its flight time (`+0x28c` from its owner's stats `+0x130`, a bird
too), its rounds (`+0x2e4` from its class's `+0x5a0`) and a turn, level: the yaw is
`UMArcTan2(-dx, dy)` of the normalized vector from the picked point `(x, y)`, not from the tile's
centre it stands on, to the middle of the map, `dx = N/2 - x`, but with `dy = x - y` where
`N/2 - y` was surely meant (005ad0fd, `notes/original_bugs.md` 70); only the transformation is
written, so its own orientation (`+0x188` to `+0x190`) keeps the π and the tilt it was made with,
and its first step starts from those **[sure: read in the machine code, 005ad0a5 to
005ad16c; NeoEE's yaws at 005ad15a are the port's, bit for bit, for the airplane Cavalry of the Sky
makes at tick 1 and the three balloons of The Red Baron, 2026-12-25]**;
a unit whose class keeps mana gets all of it (its
stats' `+0x148`, where one trained starts with none; a priest of We Band of Brothers converts with
it at tick 813); with an attribute test the unit's attribute is set to a value
`SetUnitAttribute_005b8823` draws to pass it (a draw between the bounds unless the upper is 0,
then for "outside" a draw in `0..=low`, or as a percentage in `0..=low + 100 − high` moved past
the range); the new ids are kept and become the object's list, which, the object not being
dynamic, the next resolution treats as a frozen membership. An object holding units makes one
unit of each living member's class, all for the owner of the first member still in the world.
At the unset point (an "in area" test of an anchorless area) `CreateUnitAtTile` gets −10000,
adds nothing, and makes the unit off the map; its `AddUnit` does not activate it (`+0x1c` is
−10000). The port makes it held (`World::spawn_made_off_map`), with the factory's draws, and a
later "kept" point stays off the map as the original's does **[sure]**; a building made there
skips its owner's `OnUnitGained` **[gap]**.

**`EESMArea::ContainsUnit` (005a9e1d) [sure].** An area whose anchor is unset holds exactly the
units off the map (x = -10000); one whose anchor is negative (the built-in area 1, at -1, -1)
holds a unit whose tile (`+0x1c`, `+0x20`, -10000 off the map) loaded as floats equals its
body's `+0xdc`, `+0xe0` (`game::stood`: where object to area last took it off the map, -10000
until then), so every unit no trigger took off that is off the map; any other holds the units on tiles
`ContainsTile` holds: kind 0 the rectangle, kind 1 a tile not below zero in the anchor's land or
water area (`GetTileAreaId_00412f4c`), kind 2 a tile the kept hull of a town holds whose hull
holds the anchor (players from the last down to 1, each one's towns from the last,
`FUN_0040dda4`; ported 2026-12-03 over `game::town_list`). The object area test keeps a unit for test 1 when the area exists and holds
it, for any other test when it exists and does not; a missing area fails both. So "in area 0"
(17 campaign objects) means "off the map" and "not in area 0" (12) "on the map".

**Object to area, the rest [sure].** With an unset anchor no tile is drawn and every listed unit
that is not a building leaves the map (`TakeUnitOffMap_005ef8a8`), each first remembering its
transform's translation in its body's `+0xdc`, `+0xe0` (a building too, which stays; an airport
or carrier leaves its air traffic control); with a negative one each unit off the map goes back
to that point, unless it is the unset mark (`EEComplexUnit::Reset` sets it, `Restore` reads it
from the record's step 8), and idles, with no draw and no order (`game::stood`, ported
2026-12-03); with a
placed area a unit off the map (not an airplane in a container) is placed by the object's own
`PickTargetPoint` with the effect's area lent as an "in area" test and no proximity test, then
idles. In the campaigns 66 object-to-area effects name area 0 and 15 area 1.

Most effects resolve their object first (`FUN_005b5cae`), which can lock the membership (§5).

### 4.2 Player effects (category 2, kind at +0xf8; for each player in spec +0xdc)

| Kind | What it does | Count |
| --- | --- | --- |
| 0 | victory for the player (`FUN_0055bcea(1)`, `FUN_0052e2b7`); computer players' AI stops **[likely]** | 38 / 37 / 39 |
| 1 | player view: if it is the local player, a camera key (`FUN_005b007c`, `BuildZoomKey_0051ddd7`) to object +0x17c's first unit, or with byte +0x18f set to area +0x178, looking toward object +0x124, over +0x114 seconds, at zoom `(+0x118 − 1) × 0.02 − 1` in zoom mode 3 when +0x118 is not 0 **[likely]** | 753 / 37 / 707 |
| 2 | defeat (`FUN_0055bcea(2)`) **[likely]** | 41 / 29 / 85 |
| 3 | diplomacy: set stance +0xcc toward players +0xe0, resolved again for each player (`FUN_0052d5d7`); if not allied, notify **[sure]** | 206 / 29 / 238 |
| 4 | resource: `FUN_005ac7f5(player, resource +0xc8, op +0x170, amount +0x174)` **[sure]** | 193 / 31 / 246 |
| 5 | technology +0x10c: with +0x191 clear, take it away (drop it from production, make it obsolete); set, open an epoch or open and grant a tech (`notes/economy.md` 4.6.2) **[sure]** | 330 / 28 / 326 |
| 6 | civilization points: adds +0x16c to both counters of the player's civilization (`FUN_00521b3f`: +0x34 and +0x38, clearing +0x3c), then refreshes the interface **[sure: the add; likely: that it is the player's civilization, the decompiler drops `this`]** | 46 / 30 / 131 |
| 7, 8 | fade in (7) / fade out (8, only in a cinematic) over 3 s for the local player: messages 0x506 and 0x507 to the graphics thread (`EEGraphics::HandleMessage` 004fedef) run the scene's light multiplier `DAT_008a7f68` up to 1 (`FUN_00504442`) or down to 0 (`FUN_0050448b`); `SetWorldFog` 005047b2 scales the lights' colours by it **[sure: the direction; earlier read the other way round]** | 13, 17 / 11, 15 / 16, 24 |
| 9, 10 | set / clear player flag +0x465, whole-map sight (§4.7), and refresh the map if it is the local player **[sure]** | 31, 32 / 27, 28 / 66, 103 |
| 11 | minimap flare at object +0x17c or area +0x178 (`FUN_0055eda6`) **[sure]** | 20 / 9 / 3 |

### 4.7 Whole-map sight (`EEPlayer+0x465`)

The flag player kinds 9 and 10 write is the one the reveal-map cheat toggles
(`EEMMakeWorldVisible::Execute` 004b99db flips it) and a player marked out of the game gets
(`EEWorld::MarkPlayerOut_0052e2b7` 0052e2b7) **[sure]**. The two tile tests read it: `FUN_00404a8a`
(explored: the player's counter is not 0, or the flag) and `FUN_0044e46e` (seen: the counter is
at least 2, or the flag) **[sure]**. Those tests serve the simulation as well as the view:
`EEUGExplore::PickTarget_0060eda9` 0060eda9 looks only for tiles neither test passes, so a player
who sees everything finds nothing to explore **[sure]**. What the other readers do with them:

- The computer's site searches, `FindFoodGatherSite_0048bba8` and
  `EECPResourceManager::FindMineralSite_0048c204`, test each candidate site with the explored
  test, so with the flag every site is a candidate **[sure: the call; likely: that the tile is the
  site's, the decompiler drops `this`]**. The food search ends at the first unexplored site in
  its list and returns the best so far **[sure]**; the list's order is not read **[gap]**.
- `CanGatherTarget_00616255` tests the target's tile with the explored test when fog is on
  (`DAT_009183bc`) and its caller does not waive the test (fifth argument) **[sure]**; which
  callers waive it **[gap]**.
- `EEUCBasicPriest::ConvertTarget_006000c6`: when the converting player has `+0xb3d`, units
  around the converted one also convert, each only if the seen test passes for the priest's
  owner **[sure: the call]**.
- `IsUnitVisibleToPlayer_00631b64` uses the seen test only with its third argument 1; with 0 it
  reads the counters itself and ignores the flag **[sure]**. The trigger objects' +0x74 test
  passes 0, so whole-map sight does not make units visible to that test **[sure]**.

The computer player's
resource manager skips one periodic step while the flag is set
(`EECPResourceManager::Update_0048d263`, its `+0x17c` timer) **[gap: what that step does]**.

### 4.8 The time of day (`EEWorld+0xb74`, `DAT_00918e74`) **[sure unless marked]**

The sun's position is a fraction of a day. The world's constructor (0052ccc9) puts it at 0.35
(`DAT_008254d4`); loading a game puts back the record's `+0x4d8` (`FUN_0052e7c8`), which a
scenario's or saved game's world chunk fills (`notes/saved-games-format.md` 2) **[likely: for a
scenario as for a saved game]**. `UpdateWindAndSun_00547b6b`, each tick, first moves the sun
while the day cycles (`EEPhysics+0xe0`, cleared by the physics' constructor): the tick's game
seconds (`+0x8c`) times `DAT_0082cbcc` (about 1/600: a day of ten game minutes) plus `+0x90`
(always 0: it holds the step only when the step is negative), added to the sun on the stack,
0 from 1.0 on (`DAT_008254dc`), stored through `FUN_00531292`; then makes the wind's draw.

- Game effect kind 0 (005add76): the sun at `((+0x134 + 18) mod 24)` loaded whole times
  `DAT_00830790` (1/24 as an `f32`), so the editor's hour 6 is the day's start.
- Game effect kind 1 (005add33): the cycle on when `+0x138` is not 0, off otherwise.
- Game condition `+0x84` (005aabee): `h = (int)(sun × −24.0)` (`DAT_00830768`, `_ftol`
  truncating), then `(30 − h) mod 24` as unsigned words, `(6 + ⌊24 × sun⌋) mod 24`, holds when it
  is **at least** `+0x74` (`cmp; sbb al, al; inc al`); the decompiler's `1 − (x < bound)` says
  the same, which this note once read as "less than". Only while the window test before it holds.
- The engine messages 0x502 (switch the cycle) and 0x503 (stop it and put the sun at 0.35) reach
  the physics thread (`EEPhysics::HandleMessage` 00546b26) from the debug messages
  `EEMToggleDayNight` (0x62, 004bf620) and 0x63 (004bf209).

The fog's colour and the ambient sounds read the sun (`notes/rendering.md`, `notes/sound.md`).
Port: `game::day` (`World::sun`, `World::hour`, saved and checksummed); the time of day is put
back from the world chunk by `game::original`.

### 4.3 Trigger effects (category 3, kind at +0xfc; trigger +0x180) **[sure]**

| Kind | What it does | Count |
| --- | --- | --- |
| 0 | activate (and clear its timer start) | 838 / 37 / 880 |
| 1 | deactivate | 526 / 35 / 602 |
| 2 | set has-fired | 2 / 1 / 0 |
| 3 | clear has-fired | 1 / 1 / 1 |

### 4.4 Media effects (category 4, kind at +0xf0) **[likely]**

| Kind | What it does | Count |
| --- | --- | --- |
| 0 | play sound `Sounds\<+0xa0>` | 12 / 7 / 37 |
| 1 | change a scenario text (+0x144: 0 hints, 1 the briefing ("Instructions"), 2 history): string +0xb4 is added on a new line, or with +0x18e the text is cleared; sound 0x1b7 plays and the briefing button blinks (`FUN_005d6cfe`) **[sure]** | 209 / 33 / 359 |
| 2 | message for the local player if in spec +0xd4: text +0x50, sound +0xa0, shown +0x140 s, optionally pointing at object +0x158; queued (4.4.1) **[sure]** | 1,082 / 37 / 1,135 |
| 3 | timed on-screen text (+0x140 s) for the local player if in spec +0xd4, one drawn as for kind 2: with two people, "every human" costs a draw (NeoEE's "William, Duke of Normandy" at tick 4005) **[sure]** | 318 / 37 / 335 |

### 4.4.1 Dialog messages (`EESMDialogMessage`, manager `+0x148`) **[sure unless marked]**

Media kind 2, for each player of its spec (one, drawn) who is the local player, resolves its
object (`EESMObject::Resolve(0)`, with its draws and freezing) and queues a 64-byte message
(`QueueDialogMessage_0059fdf2`): the text, `+0x140 × 1000` ms, the queuing trigger's cinematic
flag (`Execute`'s second argument, `+0x3c`), the first unit's class, id (`+0x38`) and the
effect's camera mode `+0x114` (`+0x2c`), and the sound. Each tick `UpdateTriggers` shows the
next while nothing shows (`+0x237` clear). `ShowNextDialogMessage_005a45ca` clears `+0x237`;
outside a cinematic it takes the first waiting, in one the first with the cinematic flag; it
stops one-shot sounds when the message has one, posts it to the label (0x422), glides the
camera to its unit when `+0x2c ≥ 0` (π yaw for 0), erases it and sets `+0x237`; with none it
hides the label (0x432). The label (`ShowMessage_0064e711`) scrolls for the voice's length plus
300 ms, or without a voice for the message's milliseconds, and its end posts 0x508 to the
physics thread, whose handler (`EEPhysics::HandleMessage` 00546b26) calls `ShowNextDialogMessage`
**[sure]**; so does Escape over the game with no mode under way (`EEUIEMGCancelUpdateState`
00649fee → `FUN_0054768f`), which skips the message showing (`Triggers::skip_dialog`,
`Presentation::skip_message`). While the game stands paused (the client's `+0x2d`) it does
nothing.

Game kind 5 (End Cinematic) ends the cinematic only when nothing shows and the queue is empty
(`DialogMessageCount_005b47a8`); otherwise `SetPendingEffectFlag_005a437b(effect, 0)` clears
byte `+9` (**done**, not the cinematic flag as first read) of the first done entry of that
effect, so it stays queued and is tried on every pass until the messages are over. Start
Cinematic hides the label and drops the waiting messages without the cinematic flag; End
Cinematic hides it and drops those with it.

The port (`game::triggers::dialogs`) keeps the queue and the showing message's end as
simulation state, saved and checksummed: a message is queued when the spec names a human of the
setup **[port: the original's local player]**, shows for its voice plus 300 ms (the app measures
the voices: `Triggers::set_voice_milliseconds`) or its seconds, timed on the trigger clock
**[port: the label times real milliseconds]**, and hiding ends it **[likely]**. The app shows the
messages from its own queue by the same rules.

**In a network game each machine's own clock ends a message** **[likely: read in the code, not
measured on two machines]**. The label counts its time only as it is drawn
(`UITLScrolling::CopyData`, 1007d2fe of `Low-Level Engine.dll`), and what it posts at its end
(0064a045 → `FUN_0054768f`) goes to that machine's own physics thread, not through the ordered
messages every peer runs. The band over a cinematic (4.5) is the same: its place `DAT_008a7f74` is
written by the frame (005017b2), and `UpdateTriggers` (005a1ed2) calls `FinishCinematic_005a1c33`
only once it is 1.0. The triggers wait for both: End Cinematic for the messages, and every trigger
without the cinematic flag for the band. So two machines whose frames differ may end a cinematic a
tick or more apart, and which effects run on which tick then differs between them: the original can
lose its own synchronization over a scenario's cinematic, with no other program in the game.

RustEE has no such difference between its own peers' clocks: both are timed on the trigger clock,
which every peer computes alike. Against the original it can only be as near as the original's
frames are to that clock, a frame or two. One thing is still each machine's own: the length of a
voice is read from that machine's files (`crates/app/src/voices.rs`), so two RustEE peers of whom
one lacks a voice's file would time that message differently **[gap: the peers do not compare
them]**.

### 4.5 Game effects (category 5, kind at +0x13c)

| Kind | What it does | Count |
| --- | --- | --- |
| 0 | set the hour of day: `((+0x134 + 18) mod 24) / 24` (4.8) **[sure]** | 16 / 10 / 17 |
| 1 | turn day/night cycling on/off (+0x138, 4.8) **[sure]** | 19 / 13 / 32 |
| 2 | calamity +0x128 (0 = random 1..22 from `URandom`) at the area +0x12c (flag +0x192) or on the object +0x130's units (below) **[sure]** | 37 / 13 / 43 |
| 3 | graphic effect +0x128 at the area +0x12c (flag +0x192) or on the object +0x130's units (below) **[sure]** | 113 / 14 / 232 |
| 4 | start cinematic: hide UI, game speed from +0x134 (`FUN_005a1cda`) **[sure]** | 46 / 37 / 120 |
| 5 | end cinematic (`FUN_005a18d0`) **[sure]** | 37 / 37 / 122 |

**Calamities and graphic effects [sure]** (005ad6f0 to 005adcf5, read with the disassembly;
`game::triggers::game_effects`). Both read the effect's own area `+0x12c`, object `+0x130` and
the flag `+0x192` that picks the area, not the object fields of category 1. A calamity's class
(drawn when 0) must exist; each start is tested with `CanCast` and no caster (player 0: only the
tile on the map and, for a class that respects it, calamity immunity; then the class's slot 19)
and starts with caster −1 for player 0. A place calamity at an area whose anchor is set and not
negative shuffles the area's tiles (`RandomShuffle_0042f21c`, a draw for each tile after the
first) and starts one at the first; on the object (resolved, with its draws) it starts one at
each unit's tile `+0x1c`, `+0x20`. A unit calamity on the object starts one on each unit; at the
area it walks the tiles in order, unshuffled, and starts one on each unit of each tile's list
not yet struck, testing every one at the list's first tile. A graphic effect must be one the
game loads (`dbgfxeffects` id at least 1); at a placed area its tiles are shuffled the same way
unless it is rain (0x2a) or snow (0x3d), and on the object the object is resolved.

**Starting and ending a cinematic [sure unless marked].** `StartCinematic` acts only when no
cinematic is on (an ending one included) and saves the clock at `+0x218`. `EndCinematic`
(005a18d0), run by game kind 5 and by `EEMEndCinematic` (0x9d), acts only when one is on and not
already ending (`+0x238`): with `length` the clock less `+0x218`, it puts every queued effect not
from a cinematic trigger off by `length + 3000` ms, marks the cinematic triggers' queued effects
done (dropped, not run), adds `length + 3000` to the stored hold start of every trigger without
the cinematic flag that has a hold time (timing or not), drops the cinematic's queued messages,
shifts the wonders' timestamps by the length (`EEPlayer::ShiftUnitTimestamps_00554932`, ported as `World::shift_wonders`; `notes/players.md` 8), opens the
band over 3000 ms (0x509), sets `+0x238` and puts the camera back. The cinematic flag
`DAT_00918ea0` stays on until `UpdateTriggers` sees the band fully open and calls
`FUN_005a1c33`, so for those three seconds only cinematic triggers run. The port waits 3000 ms
of trigger clock instead of the band (`game::triggers::Triggers::end_cinematic`).

**Skipping [sure].** In a cinematic the main game form is in mode 0x11, whose keyboard handler
(`FUN_00659a3b`, slot `+0x564` of the per-mode table at `+0x520`) turns Escape (DirectInput 1),
newly pressed and down, into `EEUIEndCinematicModeEvent` (vtable 00834d88), which sends
`EEMEndCinematic`; its `Execute` calls `EndCinematic`. It asks the keyboard for key 1 and only
when that lookup fails for key 0x3b (F1); the lookup of key 1 never fails, so F1 does not skip
(an earlier reading here had F1 skip as Escape does). So Escape skips to the end as the end
effect would, except that the cinematic's remaining queued effects (camera moves, messages, its
own end effect) never run; triggers waiting on what those effects would have done wait on. Not
while the game stands paused (the communications object's `+0x2d`, set by any pause, alone or
over the network). F3 still pauses (`EEUIEMGPauseGame`) unless the cinematic is ending
(`main::interact` toggles the pause, as the options form's Pause Game does); F9 posts message
0x41b (`FUN_00661b04(-1, 1, 0)`), the frame's picture with the interface. That branch is reached
only when the form's keyboard update (0065c99d) has not already taken F9 for `EEPostF9Key`
(it does unless a text box has the focus or `DAT_00918e98` is set), so the port's F9
(`crate::screenshots`, taken on every form) covers it; mode 0x11 ignores the mouse
(`EEUIFMainGame::UpdateMouse`). The port: `crate::presentation::skip` in the
app, which a recording keeps (`lockstep::replay::Skipped`). Over the network the port's Escape
skips nothing **[port]**: the message reaches no other peer (no factory makes one of 0x9d), so a
skip would part this peer's triggers from the others'.

**The cinematic's speed [sure].** Game kind 4 calls `StartCinematic` and then, whether or not
a cinematic was already on, sets the game speed `DAT_009183c0` to `(float)+0x134 × 0.1f + 0.1f`
(`DAT_008254f0`, computed on the x87 and stored), and calls the speed's listener (`DAT_00918300`
slot `+0x2c`). The editor shows the setting as `(value + 1) × 0.1` with one decimal
(`EESETSETGameStartCinematic::WriteControls` 00575df4). `StartCinematic` saved the speed before
(`DAT_00918e70`) and `FinishCinematic_005a1c33` puts it back. The campaigns' 46 Start Cinematic
effects carry 0 (once), 4, 6, 9 (23 of them: speed 1.0), 10, 14 and 15 (1.6); Waterloo's
opening plays at 1.1 (`crates/scenario/tests/users_triggers.rs`). Since the trigger clock is
divided by the speed (2.1), the units run at the cinematic's speed while the cinematic's timing
keeps to real time. The port keeps the speed with the cinematic (`Scene::speed`, saved and
hashed) and the app plays a cinematic's ticks at it (`Session::cinematic_speed`, from
`Triggers::speed`), the person's own speed coming back once the band is open **[port: not over
the network, where the host's turns pace the game; what the original does to the other peers'
speed is a gap]**.

**Victory and defeat end a cinematic [sure].** Player kinds 0 and 2 call
`EEWorld::MarkPlayerOut` (0052e2b7) for each named player still in the game (`+0x467` clear),
after `SetGameResult`, and it calls `EndCinematic`; a computer player named then stops
(`SetActive(0)`). The port marks the world's player out with the result
(`World::conclude_by_trigger`, whole-map sight and the out time with it, `notes/players.md` 2)
and asks the end from the effect, for a player whose outcome is still playing and who was still
in, applied after the walk as game kind 5's is **[port]**. Defeat by the rules (`victory`) and resigning also reach `MarkPlayerOut`; the port ends the
cinematic there too, at the next trigger step (`World::take_cinematic_end`, set by
`victory::conclude`), which gives the same length and shifts.

**The end, once the band is open [sure].** `UpdateTriggers` ends each call with: when
`+0x238` is set and the band's position `DAT_008a7f74` equals 1.0, clear `+0x238` and call
`FinishCinematic_005a1c33`, which restores the game speed, clears `DAT_00918ea0`, calls the
speed's listener, sets the main game form back to mode 0, clears the game form's `+0x5de` and
the cursor mode (`DAT_009197a8 + 0x98`, 6 in a cinematic), centres the mouse in the window and
clamps it, posts 0x506 with 0 and stops every one-shot sound. The port: the flag and the speed
(above); the mode is the app's input hold, and a captured pointer goes to the middle of the
frame (`Presentation::take_recentre`, `platform::Window::centre_pointer`); the one-shot
sounds are stopped at the start and the finish (above). The call on the sound manager's `+0x70`
(its `SEMixer`) at slot `+0xdc` with 300 at the start and 100 at the end is the mixer's
`SetLatency` (`SESoundManager::SetLatency`, lle 1000bcda, forwards there): the milliseconds the
driver mixes ahead, 200 in play and 500 before a briefing's sound (005d7226). The port's audio
output keeps its own buffer, so nothing is to port **[sure]**.

**Before the first cinematic [sure].** The main game form is put in mode 0x11 when the game
screen loads (`EEMLoadMainScreen::Execute` 004b8250) and back to 0 as the game thread starts
(`EEClient::virtual_20` 004b100a posts 0x404, waits, `SetMode(0)`), before any tick. Nothing holds
input until the triggers start a cinematic, so a scenario whose opening trigger has a hold time
(Waterloo's "Opening Sequence": 3 s) is playable for those seconds, in the original as in the
port.
| 6 | the weather on or off (+0x188, `SetEnabled` 005244a9; `notes/weather.md`) **[sure]** | 5 / 5 / 5 |

### 4.6 AI effects (category 6, kind at +0xe4) **[sure: read in `notes/computer_players.md` 6]**

Every effect, these and the class attribute (category 1, kind 12) included, calls
`ResolveTriggerPlayerSpec_005a23f6` with its third argument 1: specs 1, 2, 5 and 6 name one drawn
player, and only the any-specs 3 and 4 reach several. Conditions and an object's owner test pass 0
and take the whole list **[sure, every call read]**.

| Kind | Handler | Count |
| --- | --- | --- |
| 0 | `FUN_005ac03f` Modify AI Military Target (the combat manager's tasks; not ported) | 51 / 15 / 60 |
| 1 | `FUN_005ab8be` Create AI Military Group (`triggers::ai`) | 19 / 13 / 25 |
| 2 | `FUN_005ab55d` Build Object (`triggers::ai`) | 5 / 2 / 6 |
| 3 | `FUN_005248d4` Maintain Object (does nothing) | 7 / 3 / 7 |
| 4 | `FUN_005b16ef` Set AI Toggle | 25 / 12 / 27 |
| 5 | `FUN_005b0581` Set AI Variable (`computer::variables`; +0x110 the attribute's float) | 146 / 20 / 152 |
| 6 | `FUN_005b152a` Set Favorite Units | 14 / 7 / 14 |

The editor classes for this tab are `EESETSETAI`, `ToggleAI`, `SetAIAttribute`,
`SAAAttributeChange`, `CreateAIMilitaryGroup`, `CAMGModifyObject`, `ModifyAIMilitaryTarget`,
`SetFavoriteUnit`; the mapping to kinds is not read yet.

## 5. Objects: unit queries (`FUN_005b5cae`)

The per-unit tests run in this order, each only while the unit still passes: goal (+0x78),
attribute range (+0x70), the +0x7c test against the players of +0x60 (the player's `+0x9bc`
slot 3 on the unit, or the player's `+0x9d8` unit), unit visibility to those players (+0x74,
`IsUnitVisibleToPlayer_00631b64`), area (+0x68), proximity (+0x6c) **[sure: the order]**. The
format notes call +0x74 the relation test and +0x7c the visibility test; the code reads them the
other way round **[sure]**: +0x74 calls the visibility function, +0x7c reads the selection.

A unit that is missing, or dead (hit points +0x3c below 1, unless its class has the byte
+0x619, the tree's: resource type 3, set at 0061d471 **[corrected 2026-12-20: not the byte of
`dbobjects` 0x3ae, which goes to +0x618 and most buildings have]**, or the goal type is
0x1771..0x1774; so a felled tree stays a candidate until deleted, `Class::is_tree`) never reaches the tests; one that does is tested in
full, so a failed goal or attribute test still names the +0x7c players (`FUN_005a23f6`, with
any draws a random spec makes) before the unit is dropped **[sure]**.

**The selection test (+0x7c) [sure].** `EEPlayer+0x9bc` is the player's selected group:
`EEMUnselectAllUnits::Execute` (004bf9c7, through `FUN_0055c618`) clears it with its slot 9
(+0x24); `EEMSelectUnit::Execute` (004bcf73, `FUN_0055b2e2`) clears it and adds the unit, and
slot 3 (+0xc) asks whether it holds a unit (`FUN_00554e85` adds through slot 1 only when that
answer is no). `+0x9d8` is the one unit of another player a player has selected to look at
(`FUN_0055bb9f` sets it and clears the group). So selecting is lockstep state, changed by the
selection messages (0x48, 0x49, 0x4a, 0x4b, 0x76, 0x96). Test 1 keeps a unit every player of
+0x60 has selected either way; any other value keeps a unit none of them has. The loop is an AND
over the list whatever the spec (an any-spec, 3 or 4, is not an OR here **[likely]**), and an
empty list keeps the unit. In the campaigns it is test 1 for player 1 (spec 7): tutorials that
wait for the person to select a unit.

**The proximity test (+0x6c) [sure: the disassembly at 005b599a].** The other object is +0x44,
fetched once per resolution; when it does not exist both test values fail. For each unit `U`
that reaches the test, `FUN_005b599a` (this = the other object) returns false at once when `U`
is off the map (x = −10000); else it resolves the other object (`Resolve(0)`, the full query,
with its draws and its freezing) and walks its list in order until one member `M` is near:
members missing, equal to `U` or off the map are passed over. `M`'s point is the tile of `M`'s
footprint nearest `U`'s anchor tile and `U`'s point the tile of `U`'s footprint nearest `M`'s
anchor (`NearestFootprintTile_0061680d`: the anchor, unless a tile on the footprint's edge,
walked column by column, is strictly nearer by `TileDistanceSquared_00545a2a`); `d²` is the
integer squared distance between the points. Mode +0x40 = 0: near when `d² ≤ los²`, `los` the
member's stats `+0xa4`; 1: `UnitInWeaponRange_005f0ce8` with the member's weapon (+0x30) on
`U`, false for a member without one; 2: `d² ≤ 2.0` (`DAT_00825784`); any other mode is never
near. Test 1 keeps `U` when near, any other value when not near. The fourth argument (0 here)
would swap whose sight or weapon counts; the object tests never set it. The other object's list
is used as resolved: a query's matches shuffled and cut to its maximum, or a frozen object's
whole membership (the dead still listed, and passed over).

Campaign use: 298 objects test proximity (109 near and 16 not near by sight, 7 and 12 by weapon,
144 and 10 within 2); 7 of them name an object that tests proximity in turn.

**The action test (+0x78) [sure: `EESMObject::Resolve` 005b5cae].** The format notes call it the
goal test and `+0x5c` the goal type; it reads the unit's current action. With a body (`+0x30`),
the action object at body `+0x1e8` and its id at `+0x24` (0 with none): test 1 keeps the unit when
the id equals `+0x5c`, any other non-zero test when it differs; a unit without a body fails either
way. A unit dropped here is not given the attribute test. Independently of the test, `+0x5c` in
6001..6004 (the dying and decaying actions) lets dead units be candidates, as does `Resolve(1)`.
Campaign use: 47 objects ask for Idle (5000), 8 for not Idle, 12 for 6002, a few for 2021, 4002
and 1002. The port reads the scripted action (`Unit::action`); an unscripted unit counts as Idle
while it has no order and as no action while it has one **[likely: the port's own model]**; an
object naming 6001..6004 is not simulated.

**The visibility test (+0x74) [sure: the loop; likely: the footprint].** Only a unit still kept
after the selection test reaches it, and only then are the `+0x60` players named again (with any
draws). For each of them `IsUnitVisibleToPlayer_00631b64(unit, player, 0)`: test 1 keeps a unit
every player sees, any other non-zero test a unit none sees; an empty list keeps it. With its third
argument 0 that function returns true when fog is off (`DAT_009183bc`) or the player's sight flag
`+0x466` is clear; false for an enemy's unit (stance `+0x9e4[owner] != 0`) whose body has both
`+0x339` and `+0x33a` set; otherwise, for a unit whose footprint side (`class+0x58c`) exceeds 1 or
a gate (`class+0x4b4 == 25`), whether any tile `ListFootprintTiles_00635629` lists (its footprint, an Airport's with its
runway, or every part of a gate's chain **[sure]**)
has the player's counter at 2 or more, and for any other unit whether the tile at its point does.
Off the map there is no tile, so nobody sees it. Whole-map sight (`+0x465`) is not read (§4.7).
The port assumes fog on and sight enabled, and has no hidden units **[gap: what sets `+0x339`
and `+0x33a`]**. Campaign use: 36 triggers test "seen", 7 "not seen".

The attribute test **[sure]** reads attribute id +0x4c with `GetUnitAttribute_005b6fa0` (as a
percentage when +0x82 is set) and keeps the unit when the value, compared signed, lies within
[+0x50, +0x54] (test 1) or outside it (any other non-zero test). Its ids follow kind 8's: 0 hit
points, 9 the garrison count, 16 the construction-finished byte (`+0x340`; 1 for anything not a
foundation **[likely]**), 17..19 the unit's marks (`notes/trigger_object_effects.md` 1), 20..41
class stats less their base, and further class fields up to 74. A percentage is 100 when the
maximum is not positive or the value equals it, 0 for a zero value, else `value × 100.0 / max`
truncated (`fild; fmul [00825238] = 100.0f; fdiv; call _ftol` at 005b794a: `_ftol` 0053ba92
truncates the stack value, `notes/parity.md` 8.2, so every value this function makes whole is
cut toward zero, not rounded as first read) **[sure]**; the maximum is the player's stats max hit points (`+0x144`) for 0 and the class's
garrison capacity (`+0x550`) for 9. Mana (14) falls through into the rot timer's case: a
missing `break` in the binary (below).

Ids 1, 14 and 15, read from the binary **[sure]**: 1 is the unit's `+0x40` (005b7038), a
resource's amount or a gatherer's load (the port keeps them apart, `Unit::amount` and
`Unit::load`), as a percentage of the stats' carry capacity (`+0x14c`, an integer). Case 14
loads the mana (`+0x2d0`) and computes its percentage, then runs on into case 15 with no
`break` (005b7277 falls through to 005b7279), so 14 and 15 both read the rot timer `+0x2a8`, as
a percentage of the class's rot time (`class+0x548`: `dbobjects+0x1a8` seconds × 1000.0f,
truncated by `_ftol` at 0061c703), 100 when that is not positive or the timer equals it, 0 for a stopped
timer; a unit without a body reads 0. Only the death actions write the timer (ResourcesRotting
6001 counts it up to 4000 ms per unit of resource lost, UnitRotting 6002 down from the rot
time: `EEUCLand::UpdateUnit` 00605347, `FUN_006256fb`); `EEComplexUnit::Reset` (005ecd26)
zeroes it and `EEComplexUnit::Restore` reads it (at 68 in step 5), 0 in all 20,969 campaign
complex units. So a living unit reads 0, or 0 or 100 percent (the tutorials' "mana" tests
never see mana). Port: `game::triggers::stats::{read_carried, read_rot}`, `Class::rot_milliseconds`.

Two class ids the campaigns test, read from the jump table at 005b79d6 **[sure]**: 60 (case at
005b78cf) is the player's top speed for the class (stats `+0xac`) times 20.0 (`DAT_00825994`),
truncated; as a percentage, that value × 100 over the class's base speed (`+0x430`) times
20, truncated, or 100 when the base is not above 0.0001 (`DAT_00827ac0`). 66 (005b7974) is the
footprint side, `class+0x58c`, and 100 as a percentage, as for every id from 64 to 74 (64 is
`class+0x54c`, 65 `+0x558`, 67 and 68 the floats `+0x418` and `+0x41c` truncated, 69 to 72 the bytes
`+0x601..+0x604` as 0 or 1, 73 and 74 zero). The campaigns test 60 in 42 objects and 66 in 21.

An object is a saved query that yields a list of units **[sure]**:

- Candidates: units of the owner spec's players whose type passes the filter (type id, and an
  epoch/class/category/custom-set filter; walls, projectiles and similar types never match),
  or, with a parent object, the parent's current units. The players come in the spec's order
  (the shuffle's, for specs 1 and 2) and each one's units in its own list's order (`+0x450`),
  which is the order the shuffle below starts from. A parent is resolved first and in full, as
  if it were asked alone: its own draws, minimum, shuffle, cut and freezing, then the child's
  filters over the list it leaves. Only a chain's head counts; its parts are passed over.
- Each candidate is kept only if every enabled test passes: in/not in area; near/not near another
  object (within LOS, attacking it, or within a fixed distance); attribute within/outside a
  range; doing/not doing a goal type; visible/not visible to, and a relation with, the players
  of a second spec.
- The query is true when it keeps at least the minimum count; fewer keep nothing. The kept
  list is shuffled (`FUN_00440311`, drawing from `URandom`) and truncated to the maximum.
- A frozen object skips the candidates but still applies its tests to each member: it is true
  when any living member passes them, whatever its owner spec, type or minimum **[sure]**.
- If units were found and the object is not dynamic (+0x81 = 0), it sets +0x80 and keeps that
  membership from then on: later evaluations pass over the dead, whose ids stay in the list
  (005b5cae erases an id only when the same call made the listing, its `local_5`) **[sure]**.
  1,669 of 3,929 objects are stored already frozen with their unit ids.
- A unit replaced by a new one (an owner change, a conversion, an upgrade: a new unit with a new
  id, `notes/units.md` 5.3) stays in the lists that held it **[sure]**: the replacement queues
  the pair (`EEPhysics::QueueUnitSwap` 0054770c), and at the tick's end
  `ReplaceUnitEverywhere_00546f84` calls the scenario manager's slot 18
  (`EEScenarioManager::ReplaceUnit` 005a2fd4) with the old and new ids, which has every object's
  slot 6 (005b7e32, not in the export; read from the disassembly) put the new id wherever its
  list holds the old. Until then the old unit is dead and still listed, so a second effect of
  the same tick on the object changes nothing: We Band of Brothers gives the Earl to player 1
  and thaws his object in one trigger (32). The port dropped him from the object there, and the
  mission was lost by "Defeat - Earl Died" (fixed 2026-12-20). Specialized Buildings depends on it: trigger 5 gives player 2's Capitol to
  the person, and trigger 6 waits for the person to select it through object 15, frozen on the
  Capitol's old id. Ported as `Triggers::replace_units`, run at the end of the triggers' step
  on the swaps queued so far (nothing reads the lists between then and the tick's end; the
  port's queue holds a trigger's owner changes since 2026-12-03, `World::set_owner`). The port's
  research, garrison and gate upgrades queue theirs too (`World::queue_replaced`, from
  `research.rs`, `garrison.rs` and `chains.rs` `rebuild_gate`), before the triggers' step.

So "units in area", "player owns N of type T", "unit destroyed" (a frozen object whose count
falls below its minimum, usually wrapped in NOT) are all kind-1 conditions over objects.

### 5.1 Unit types and type filters (`EESMObject::UnitQualifies` 005b58a3) **[sure]**

Read from the binary (005b58a3 to 005b5997), since the decompilation hides one argument.
A class qualifies for an object when:

1. With a unit type (`+0x30`), the class is that type; with none, the class is one the
   editor lists (`class+0x5f8`, the byte `dbobjects+0x318`: 0 on 200 records, the
   projectiles, scaffolding and the "ME" variants among them).
2. Its unit class (`class+0x4b4`) is not 9, 11, 12 or 20.
3. Unit set 0x79 does not hold it, as `UnitSetContains_004a7618` asks: the original pushes the
   **unit class** value (`eax`, just loaded from `+0x4b4`, at 005b5916) where the call expects
   an object id, so the class whose id equals that unit class is what the set is asked about.
   The port asks the same.
4. The type filter (`+0x2c`) matches: 0 any; 1 to 14 the class's epoch plus one
   (`class+0x508`); 15 to 71 its family plus 15 (`class+0x4c4`); 72 to 112 its unit kind plus
   72 (`class+0x4cc`); 113 and up unit set `filter − 113`, through
   `FamilySetContains_0052bfa4`, when the set table is that long and the entry is not null.
   All comparisons are unsigned (`ja`).

The class's epoch (`class+0x508`, `EEUnitClass::EEUnitClass` 0061c35b) is its tech's epoch when
`FUN_004019a1` finds the tech (`dbobjects+0x40` tech id: ids 0 to 13 are the epochs themselves,
any other id gives `id / 1000 − 1`, as the tech loader 005bec77 sets node `+0x14`), else the
record's own epoch (`dbobjects+0x70`).

`PickUnitClass` (005b636a), for effects that need one class from an object with no units,
walks every class slot (`DAT_009418a0`, 0x300 of them) in id order and draws one with
`FUN_005531c2(0, n − 1)` among those in use, not of unit classes 9, 11, 12 or 20, matching the
same filter. It asks neither the editor's listing nor set 0x79. With no candidate it draws
nothing and gives none (-1).

Port: `game::triggers::types`. A unit is a candidate when its owner is named and its class
qualifies. Simulating type filters took the campaigns' dormant triggers from 268 to 134.

## 6. Randomness and timing that affect determinism

| Source | Where | Note |
| --- | --- | --- |
| Random effect group | `FUN_005b93b0` | one `URandom` draw per firing of a trigger with OR-linked effects (37 triggers) **[sure]** |
| Random player spec 5/6 | `FUN_005a23f6` | a draw per evaluation; not used in campaign conditions **[sure]** |
| Random resource attribute 0 | `FUN_005aacc4` | a draw per evaluation **[sure]** |
| Random calamity type | category 5 kind 2 with type 0 | a draw **[sure]** |
| Game calamity or graphic at an area | category 5 kinds 2 and 3 with `+0x192` | a draw for each of the area's tiles after the first, but for a unit calamity, rain and snow **[sure]** |
| Created unit count / position | `FUN_005acd49`, `FUN_005b65a5` | a draw for the count, always **[sure]**; the class's draw; placement's shuffle (one draw per listed tile after the first) or 25 pairs of diamond draws **[sure]**; a test attribute's value |
| Object-to-area tile | `FUN_005b32cb` | one draw over the area's tiles per effect, none for an unset or negative anchor **[sure]**; placing units off the map draws more |
| New owner | `FUN_005acc11` | specs 1, 2, 5, 6 draw once per unit, in the sorted order **[sure]** |
| Renamed class | `FUN_005ac64e`, `FUN_005b636a` | an object with no units: the spec's draw, then one class draw per player for an object with no type **[sure]** |
| Message's object | media kind 2 | resolved for the local player, with its draws **[sure]** |
| Short-circuit order | §2.4 | skipped conditions draw nothing and lock nothing |
| 500 ms pass, tick-quantized | `FUN_005a1ed2` | the accumulator resets to 0, so the pass period depends on tick length |
| Rounding | `FUN_0053ba92` | `_ftol`: float to int truncated toward zero (round to nearest, then stepped back), used for timer starts, due times, a cinematic's length and the object attributes **[sure]** |
| Cinematic time | `FUN_005a1ed2` | clock advances at real rate during cinematics (divided by game speed) |
| Chat condition | kind 7 | depends on player input; UI only, not simulation in single player |

All draws are `URandom::Generate` via `FUN_005531c2`, the synchronized generator the rest of the
simulation uses, so the order of draws must match the original exactly.

## Implications for the port

1. Read chunk 6 into five pools plus the queue, inserting the built-in index-0 entries (and two
   built-in areas) before the file records, so stored indices work unchanged. Keep the pools as
   plain vectors indexed by `u32`; never reorder them.
2. Run a trigger pass from the simulation tick when an accumulator of `dt_ms` reaches 500, reset
   it to 0, and process the queue after all triggers. Keep the clock as `f32` milliseconds to
   reproduce rounding.
3. Implement condition combination exactly as §2.4 (AND binds tighter; short-circuit), and the
   random effect group with one draw of `0..=k`.
4. Start with the kinds the campaigns use most: object queries (kind 1, 2,020 references),
   trigger attribute (4), player resource (2), diplomacy (5); effects: media message, trigger
   activate/deactivate, player view, object create, object-to-object, set name, technology,
   attribute, resource, ownership, cinematic start/end, victory/defeat.
5. Object queries carry state (frozen membership). Model them as data with an explicit
   `frozen` flag and preserve when evaluation happens, since evaluation order changes results.
6. Presentation effects (camera, fades, sounds, texts, flares, weather, graphics) can be events
   to a view layer, but player view, cinematics and fades still change simulation timing
   (cinematic flag filtering, game speed), so the cinematic state belongs in the simulation.
7. Open questions: AI effect kinds, object kinds 3/4/5/7, player kinds 6..10, game kinds 0/1,
   attribute ids above 8, and the exact semantics of player specs 1/2 versus 3/4.

## Port status (`crates/game/src/triggers/`)

Ported exactly: the 500 ms pass on the tick, evaluation in list order, condition combination
(sum of products, short-circuited), hold timers, firing and looping, the delayed-effect queue
run after evaluation, cinematic filtering, the random effect group (one draw of `0..=k`),
player specs with their draws, frozen object memberships, and the built-in pool entries.
State joins the checksum through `Triggers::hash`.

Simulated kinds: conditions 0 to 7 (chat, `game::chat`; attribute ids 0 to 9, the scenario variables
11 to 20 and the tributes 21 to 30, against a constant or other players' attribute; the hour of
day, 4.8); objects with owner, unit type, type filter (5.1), parent, area, action, attribute (ids 0,
0..9, 14..16, 17..19, 20..27, 29, 33, 38, 49, 51..53, 60, 66..68), selection,
visibility and proximity tests; effects create, freeze and unfreeze, kill and remove, object to object, change owner,
victory, defeat, diplomacy, stockpile resources (attribute ids 2 to 6 are stone, gold, wood,
food, iron, read from `FUN_005ac7f5`) and the scenario variables, technology
grants, civilization points, object behaviours (the town patrol, 4, on the towns as the start left them), unit attributes 0 to 7,
9, 13 to 15 and 17 to 19, class attributes 20 to 30 and 32 to 41, whole-map sight (honoured by exploring and the computer's site
search; the port has no exploration test for gathering, no area conversion and no unit
visibility test yet), trigger switches and cinematic start and end.

Selection is simulation state, as in the original: a bit per player on each unit, set and
cleared by the `Select` and `Unselect` commands the interface sends as the person's selection
changes, saved and checksummed. The one unit of another player a player looks at (`+0x9d8`) is
kept apart, as in the original (`game::viewed`, `notes/players.md` 19), and the test takes it as
selected (`World::selects_or_views`). The bit goes as the unit dies, changes owner or leaves the
map. The stance setter `0055b8e1` drops the viewed unit when it belongs to the player war is
declared on from a peace both kept (`World::stop_viewing`). The original's selection messages
become these commands in `lockstep::original_orders`.

The proximity test resolves its other object in the middle of the query, as the original does,
into a second list (`Storage::nearby`), and that object's own proximity object into a third
(`Storage::deeper`): two levels deep, as deep as the campaigns go (7 objects name an object that
tests proximity itself; The Basics chains an object near one near a frozen one). A third level
is not simulated (`conditions::PROXIMITY_DEPTH`). The weapon mode asks
`World::unit_in_weapon_range` (005f0ce8, aim point, arc and line of fire) since 2026-12-20;
footprints are at most 16 tiles a side. A placement near
an object that tests proximity itself follows the same chain (2026-12-20), and only when that
object's `Resolve` holds (005b65a5). Both walks, 005b599a and 005b5af3, go over the other object's
list itself and skip only an id no longer in the world, so a frozen object's dead member still
counts as near until its body is deleted: The Battle of Hastings kills William, and a second later
makes the wounded William near the flare that stands near him.
Presentation (messages, camera, sounds, fades, flares, names, texts) is reported to the view.
The app (`crates/app/src/triggers.rs`, `presentation.rs`, `stage.rs`) shows messages, scenario
texts, camera moves (to the place, gliding over the effect's seconds; no zoom or look-at
object), fades, minimap flares, whole-map sight in the fog, the cinematic mode (interface hidden,
the letterbox of `FUN_0050130d`, input and camera held, subtitles) and a game-over screen with the
in-game label's words (`FUN_0064eb02`: `Language.dll` 0x76c1 and 0x76c2), and the voices: a
message's sound file (`+0xa0`, under `Sounds\`) plays as the message shows, which then lasts the
voice's length plus 300 ms (`FUN_0064e711`, `SESoundManager::GetTotalPlayTimeInMilli`), and media
kind 0 plays its file at once. A campaign's files come out of its archive with the archive's
prefix (`een1ve1s_british11_45.mp3` for `British11_45.mp3`) in the `sounds` folder beside the
scenarios; they are MP3s, decoded by the platform (`platform::decode_sound`, AudioToolbox) into
the speaker's bank (`crates/app/src/voices.rs`). Not shown yet: units renamed or turned, the
hour, day cycling, graphic effects and weather. `StopAllOneShotSounds` (1005cc9e) is called as a
cinematic starts and as it finishes (`Presentation::stop_one_shots`, `Speaker::stop_one_shots`,
`Mixer::stop_one_shots`: every non-looping voice stops, loops go on).

**The cinematic camera [ported: `crates/app/src/shots.rs`, `view::cinematic`; rendering.md 9.5.1].** Player kind 1 (`FUN_005b007c`) reads `+0x114` as
the move's seconds and `+0x118` as a zoom: when nonzero, zoom mode 3 at
`max(0, (+0x118 − 1) × 0.02 − 1)`. Waterloo's camera effects carry 51 (zoom 0), 41 (−0.2,
clamped to 0), 52 and 54 (0.02, 0.06). Mode 3 at zoom 0 adds no pitch (rendering.md 9.5.1); the opening's height and
tilt come from its camera objects, which the scenario places in three dimensions (Waterloo's
first key 5.2 above the ground, 13.3° down). Its look-at object is `+0x124`. With byte `+0x189` clear, an object
target and a look-at object, and every unit of the target object of class type 0x167, the effect
builds one camera key per unit, the first a cut and the rest over `+0x114` seconds each
(`1 / seconds` as the key's rate), and starts the camera's own cinematic
(`EECameraControl::StartCinematic_0051db3b`); otherwise one key (`BuildZoomKey_0051ddd7`) to the
place, looking toward the look-at object; a unit held by another (its body's `+0x1d8`: a
passenger, a garrison, a parked airplane) gives its holder, which the key then follows or is
attached to (`app::shots::stand_in`). The port does both in a cinematic; outside one it
glides the person's camera to the place.

A trigger that tests anything not simulated stays dormant instead of firing on a wrong
answer. Of the campaigns' 2,195 triggers, all 2,195 test only simulated kinds (2,194 before unit
attribute 13; 2,191 before chat;
2,176 before the death sequence; 2,174 before
proximity two levels deep; 2,171 before the hour of day; 2,159 before player attributes 21 to 30 and unit attributes 1, 14 and 15; 2,148 before unit
attributes 7, 20 to 27, 29, 33, 38, 67 and 68; 2,102 before unit attributes 8 and 53 and player
attribute 8; 1,927 before type filters (5.1) and unit attributes 49 and 51; 1,721 before the
scenario variables, the action and visibility tests and unit attributes 60 and 66; 1,531 before
the proximity and selection tests, 1,197 before the attribute test, the marks and player kinds 6,
9 and 10). Unit attribute 13, the last, is the body's own scale (`+0x174`, `Unit::scale`):
1.0 for a unit made in play, a scenario unit's stored float or its class's model scale for a 0;
read truncated, or as a percentage of the stats' model scale (`+0x98`; `FUN_005b6fa0` case 0xd,
read from the binary at 005b718e); the airplanes' change of it with their height is not ported
**[gap]**. Chat conditions read the triggers' chat
buffer, which the chat command fills (`game::chat`, `Action::Chat`): the person's line in the
app, the original's in-game chat (0x7d) through `lockstep::original_orders::chat` and
`original_encode`, the port's own wire as its own tag. A line is cut to 64 bytes and a
condition's text kept up to 32 **[port]**; the capture harness's replay does not feed chat
yet. Objects naming a dying action (6001 to 6004) list the bodies the death
sequence keeps (`game::death`, `notes/actions.md` 3.4): `EESMObject::Resolve` admits a dead
unit still in its player's list when the object's action is one of them, and a frozen object
keeps such members until they are deleted.

Unit attributes 8 and 53 (`FUN_005b6fa0` cases 8 and 0x35, read from the binary at 005b70a2
and 005b77af) **[sure]**: 8 is the count of the occupant vector at the body's `+0x70..+0x74`
(`FUN_0042e347`), the units aboard a transport, 0 for a simple unit; as a percentage it is of the
player's stats `+0x13c`, which with no room (always: below) reads 100 before the count is looked
at. 53 is stats `+0x13c` itself, or when that is 0 the class's garrison room (`class+0x550`),
100 as a percentage; a nonzero value's percentage is of `class+0x53c`, 100 when that is not
positive. Stats `+0x13c` is copied from `class+0x53c`, which `EEUnitClass::EEUnitClass` takes
from `dbobjects+0x314` (0061c6eb), 0 in every record, and only class attribute 31 changes it
(not simulated). Port: `game::triggers::stats::read_room`, `Class::occupant_room`.

The bonus attributes (`FUN_005b6fa0` cases 0x14 to 0x26, read from the binary at 005b7334 to
005b753f) **[sure]** read the player's stats for the class less the class's own value: 20 to 25
the armours (stats `+0xe0 + 4i` less `class+0x4ec + 4i`, slots 0, 1, 1, 3, 4, 5: the jump table
sends 22 to 21's code, so slot 2 is never read), 26 the reload, 27 the attack, 28 the build work
period, 29 the flight time (in seconds, `× DAT_00827ac4`), 30 hero morale, 31 the occupant room,
32 repair, 33 hit points, 34 carry, 35 healing, 36 range, 37 sight, 38 speed (`× 20`), 39 mana. A
float difference is truncated (`_ftol`); the percentage is the bonus × 100 over
the class's value, truncated, or 100 when that value is not above 0 (0.0001 for the speed; the
flight time divides by its base in seconds). Attribute 7 is an airplane's flight time left
(`u+0x28c × 0.001`, truncated), whose percentage divides those seconds by the stats' flight time in
milliseconds; 67 and 68 truncate the class's altitude threshold (`class+0x418`) and minimum range
(`+0x41c`), 100 as percentages. Port: `game::triggers::stats` (20 to 27, 29, 33, 38, 7, 67, 68).

Player attribute 8 (`GetPlayerAttribute_005aacc4`) is the player's slot 31 (`+0x7c`, 00556ebc for
`EEPlayer`, `GetPopulationCap`), asked through the vtable, so a computer player answers its
population target (004311b9, `notes/computer_players.md` 3.1.1) **[sure]**. Port:
`World::population_cap`, and the bonuses alone without a game limit.

Unit attributes 49 and 51 (`FUN_005b6fa0`; Ghidra lost their x87 operands, read from the
binary at 005b76f7 and 005b7768) **[sure]**: 49 is the player's attack for the class (stats
`+0xd8`) truncated, as a percentage `(int)(value × 100 / base)` of the class's integer
attack (`class+0x510`), 100 when that base is not above 0; 51 is the flight time, stats
`+0x130` milliseconds times `DAT_00827ac4` (0.001 as a float, a little above a thousandth, so
30,500 ms is just over 30.5 s) truncated, so 30, as a percentage `(int)(value × 100 / (base ×
0.001))` of
`class+0x534`. Port: `game::triggers::stats`.

Unit attributes 2 to 6 and 52 (`port/campaigns4`) **[sure]**. Cases 2 to 6 compare the unit's
resource type (`+0x38`) with 4, 5, 3, 2 and 6 (stone, gold, wood, food, iron, the order the
effect's `LOAD_TYPES` also uses) and on a match jump into case 1 (005b7038: the word `+0x40`, as a
percentage of the carry capacity stats `+0x14c`); on a mismatch they return 0 with no percentage.
The port keeps the type of a resource on its class (`Class::resource_type`) and of a load on the
load (`Unit::load_type`); an empty gatherer's word is 0, which reads 0 either way. Case 0x34
(52, 005b7773 read from the binary) is the hero morale: `fld [stats+0xdc]`, `_ftol`, and as a
percentage `fild value; fmul 100; fidiv [class+0x538]` truncated, 100 when the class's integer
morale is not above 0, as attribute 49. Port: `game::triggers::stats::{read_carried, read}`.
Before them, A Bad Case of Déjà Vu, A Change of Heart, Novaya Russia and The Somme reached
attribute 4 in objects, and William Duke of Normandy attribute 52.

Unit attributes whose values the decompiled switch shows whole (`port/sweep2`, `FUN_005b6fa0`)
**[sure, but for the bases marked]**: the integer bonus cases subtract the class's word from the
stats' — 31 the occupant room (`+0x13c` less `class+0x53c`), 34 the carry capacity (`+0x14c`
less `+0x570`), 35 the healing points (`+0x150` less `+0x574`), 39 the maximum mana (`+0x148`
less `+0x580`) — and 48, 55, 56, 57 and 61 read the stats word alone (the reload `+0x138`, the
hit points `+0x144`, the carry capacity, the healing points, the mana), each as a percentage of
the class's word when that is above 0 (61 tests it loaded as a float), else 100 (the shared tail
at 005b740e). Case 11 is the animation hold byte `+0x337` (0 with no body), 40 the stats byte
`+0x160` (the class's animals roam), 62 and 63 zero; these four ignore the percentage flag. The
pairing of `+0x570`, `+0x574` and `+0x580` with their stats fields follows the others' pattern
**[likely]**. Port: `game::triggers::class_stats`.

The remaining x87 cases (`port/sweep3`, read from the machine code: the jump table at 005b79d6,
75 entries, and the cases it sends to) **[sure]**: 28 the build work period less the class's
(stats `+0x134` less `class+0x514`, integer words; the class's is `_ftol` of `dbobjects+0x130`
in `EEUnitClass::EEUnitClass` at 0061c59b) and 50 the stats' alone; 32 the repair rate less the
class's (`+0x140` less `+0x554`) and 54 alone; 30 the hero morale bonus (`fild [class+0x538];
fsubr [stats+0xdc]`, `_ftol`); 42 to 47 an armour (`fld [stats+0xe0 + 4i]`, `_ftol`), slots 0, 1,
1, 3, 4, 5 (43 and 44 share 005b75d5), each as a percentage `fild value; fmul 100; fidiv base` of
the class's integer word, 100 when that is not above 0. 36 and 58 the range (stats `+0x9c`, 36
less `class+0x420`, `fld [class]; fsubr [stats]`) and 37 and 59 the line of sight (`+0xa4`, less
`class+0x460`) truncate the float, and as a percentage divide `value × 100` by the class's float
(`fdivp`) when it compares above 0.0 (005b74f6), else 100. 41 is the model-height share (stats
`+0xf8`) times 100.0 truncated, whatever the percentage flag (005b7586 returns from its
`_ftol`). Port: `game::triggers::x87_stats`. Still unread: 10 (ammunition `+0x2e4`, as a
percentage of `class+0x5a0` loaded as an unsigned `fild qword`, with the equal and zero tests of
005b72a8; the port keeps no ammunition) and 12 (the reload timer `+0x2a0` in milliseconds, as a
percentage of stats `+0x138` with the same tests at 005b6ff8; the port counts the reload in
ticks, `Unit::reload`, so the milliseconds left are not known for a reload that is not a whole
number of steps).

**State for a successor (2026-11-27, `port/triggers4`).** No campaign trigger is dormant (0 of
2,195; 19 on `port/triggers3`): the death sequence (`game::death`), chat (`game::chat`) and the
body's scale (unit attribute 13) are simulated. `cargo test -p game --test users_campaigns
every_campaign_starts_and_plays -- --nocapture` prints the counts: unsupported conditions 0,
effects 296, objects 15. Next steps, by value: the location goal's facing, which FaceObject's
turn in place needs (below; it also changes RunFromAttacker's and ReturnToInitialContactLocation's
goals, which set the facing, so check it against neoee-21 and neoee-22 with `cargo capture
replay`); then town areas once towns are kept as the original keeps them; then the ships' and
aircraft's sinking and crashing (`notes/actions.md` 3.4). `every_campaign_loads_into_the_world_it_left`
passes on main since the batch of 2026-11-27 (Windows and macOS), so the Sea Lion failure at
tick 92 is gone.

Effects left: FaceObject without `+0x190` empties goal queue 0, pushes a location goal at the
unit's own place requiring the facing (`FUN_00614d47(point, 1, 1, 1, yaw, 0, 0)`), and sets
PrepareToMove (8000); ported 2026-12-03 (`Triggers::face`), the location goal carrying its
facing as the group moves' do.

**An area's tile list (`EESMArea::GetTiles` 005aa1e1) [sure: the disassembly].** The area keeps
its list (`+0x44`) and the physics tick of its last use (`+0x60`, against
`DAT_00919774+0x80`). A list that is not empty and was used fewer than 3000 ticks ago (`0xbb8`,
compared unsigned) is copied out as it is; otherwise it is built again; either way the use is
stamped. Building **does not clear** the list: kind 0 appends the rectangle's map tiles again,
so a rectangle used again after 150 s of play lists every tile twice, then three times, which
widens every draw over the list (the tile `RandomIntInRange` picks, the shuffle's
`count − 1` draws); kind 1 rebuilds through `BuildAreaPointList_00425c0e`, whose
`U2DSparseArrayPointContainer::BuildPointList` clears first; kind 2 gathers every town holding
the anchor (`FUN_0040dda4` on the town's kept hull), players from the last down to 1 and each
one's towns from the last, then appends each gathered town's tiles from the last gathered back
to the first, and the anchor alone when the list is still empty. A town's tiles
(`EEAIArea::GetTiles` 004115eb) fill its hull by rows: the hull's slot 14
(`TraceEdges_00416530`) hands each edge (vertex to the next, the last back to the first) to slot
15 (0041660a), which walks the grid from the edge's start cell to its end cell (each
coordinate truncated, one less when not above 0), recording each cell in a `std::map` keyed by
row y holding the least and greatest x, stepping x by the sign of the edge's x (+1 for none)
while the edge crosses the vertical line `x + 1` (rightward) or `x` (leftward) within
−0.00001 to 1.0001 of the row (`GE3DLine::IntersectsIn2D` against the line along `(0, 1)`,
`DAT_00825e68` and `DAT_00825e64`), else y by the sign of its y; it stops once either
coordinate is further from the start than the end. Then each row, ascending, appends its run
of x, ascending. The lists are not saved with the game (`EESMArea::Save` 005aa4da writes
`+0x60` but not the list), so a loaded game builds each again at its first use. Ported in
`game::triggers::{placement, town_tiles}` (2026-12-03); the port's own saves keep the lists,
so a restored game runs on in step.

**An area's centre (`EESMArea::GetCenterTile` 005aa061) [sure: the disassembly].** Asked once,
the centre is kept for good (`+0x54`, `+0x58`, -10000 until then). `EESMArea::Save` (005aa4da)
does not write it, so a loaded game works it out again at its first use; the port's saves keep it. Kind
0 takes the rectangle's float centre (an import on the rectangle at `+0x34`), each coordinate
through `_ftol`; kind 1 the continent of the anchor's tile (`FUN_00412f4c` on the continent
manager `DAT_00917bc8`, 0 off the map) and that continent record's centre
(`EEAIContinentManager::GetContinentCenter` 00425be4: `+0x44`, `+0x48`, the origin with no
record); kind 2 and up the first town whose kept hull holds the anchor (players from the last
down to 1, towns from the last) and its centre (`+0x44`, `+0x48`), else the anchor. Only the flare
at an area (player effect 11) reads it in the simulation. Ported in `game::triggers::centre`
(2026-12-03).

Since the sweep (2026-11-26): the dialog queue and End Cinematic's wait (4.4.1); kill and
remove told apart; change owner's sort and per-unit draws; rename's resolution and draws (the
names are not kept **[gap]**); facing snapped (the turn in place without `+0x190` is not
ported **[gap]**); kind 6 as object to area for orders 0 and 2.

Since the placement port (2026-11-26): `PickTargetPoint` (created units, and units kind 6 brings
onto the map), `ContainsUnit` and region areas by land and water area, the created count's
draw, created units held by their object, and kind 6's patrols, unloading and taking units off
the map.

Approximations, each marked in the code: placement's test of what stands on a tile (above);
population counts every living unit; freezing
clears the deletable byte (+0x334) and thawing gives back the class's (`notes/calamities.md` 5.1).
Not simulated: most AI effects (category 6), and
the parts of object kinds 5, 7, 8 and 12 `notes/trigger_object_effects.md` lists as left.

A frozen unit (`FUN_005f01cf`, the flag at +0x33b) does nothing and is not a
target. The flag alone stops none of its player's commands; a computer player's groups pass it
over (`FUN_00442ad8`, 0045cbea). But a trigger's freeze clears "takes commands" (`+0x335`) with it
(`FreezeObject_005af0bb`, 005af247 to 005af257), and its thaw sets it, so orders to a group
(`DispatchGoal` 005dd463, `KeepMobileUnitsInGroup_005dee09`) pass over what a trigger froze, while
Stop (004bf2d7), which reads only hit points, does not. A calamity's freeze or thaw
(`SetUnitFrozen_005f01cf` alone) leaves `+0x335` as it was; the port keeps it as `Unit::deaf`. Units the scenario keeps off the map (garrisoned, carried,
in airports; position -10000) are held: they count for queries but stand nowhere.

Run for three minutes with nobody playing, one campaign still loses player 1: in The Return
of Young William, the hero sees an enemy, chases it some 35 tiles into its camp and dies.
Idle units chase whatever they see; the original limits pursuit by stance (+0x208), not read
yet.

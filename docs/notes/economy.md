# Empire Earth economy and technology: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) keeps resources, gathers them, builds and trains, and
how a researched technology changes the game, as input for the `economy` and `tech` milestones.
Addresses are in the base-game EXE; `FUN_x` names are unnamed functions in
`named/src/empire-earth/`. Constants were read from `binaries/Empire Earth.exe` (`.rdata`) and a
few code paths whose float operands Ghidra lost were read from the disassembly
(`objdump -D` of `.text`). Data examples come from `cargo db show`. Everything below describes
behavior; it is not code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed.

Three helpers recur and are worth naming first:

| Function | What it is | Evidence |
| --- | --- | --- |
| `FUN_0053ba92` | MSVC `_ftol`: float to int, **truncating toward zero** (rounds with `fistp`, then corrects by one when the rounding went away from zero) | disassembly 0053ba92 |
| `FUN_004019a1(id)` | tech tree lookup: ids 0..13 are epochs, otherwise epoch `id/1000 - 1` and index `id - first_tech_id` | `FUN_005bdc72`, schema |
| `DAT_009418a0[object]` | global array of `EEUnitClass*` indexed by dbobjects object id (0..0x2ff) | everywhere |

`DAT_00918374[i]` is the player array, `DAT_00918e84` the local player index, and
`FUN_004aa988(DAT_009187f8)` returns the active `EEGameVariant` (dbgamevariant). **[sure]**

---

## 1. Resources and population

### 1.1 The stockpile **[sure]**

A player's stockpile is an array of `i32` at `EEPlayer + 0xaf0`, indexed by **resource type**:

| Type | Resource | Player offset | Gather slot (§2.2) | Cost label (Language.dll) |
| --- | --- | --- | --- | --- |
| 2 | Food | 0xaf8 | 4/5/6 | 0x75a4 |
| 3 | Wood | 0xafc | 0 | 0x75a5 |
| 4 | Stone | 0xb00 | 1 | 0x75a6 |
| 5 | Gold | 0xb04 | 2 | 0x75a7 |
| 6 | Iron | 0xb08 | 3 | 0x75a8 |

Evidence: the five-resource loops all run type 2..6 over `this + 0x2be*4 = 0xaf8`
(`FUN_00556faa`, `EEPlayer::virtual_45`, `virtual_17`); the cost labels in `FUN_005be9f9`;
the gather slot map `FUN_00636c96`; the starting-resource copy (§1.3).

- **Add** is player vtable slot 18 (`004a0215`, not a Ghidra function): `stock[type] += n`, no
  clamp. **Subtract** is slot 46 (`EEPlayer::virtual_46`): `stock[type] -= n`, no clamp.
- **No stockpile cap** was found: neither path clamps, and nothing else writes the array except
  the scenario trigger (`FUN_005ac7f5`, set or add) and the starting copy. **[likely]**
- Type 1 means "any resource" for drop-off buildings (§2.4); type 0 means "none". Slots `0xaf0`
  and `0xaf4` (types 0 and 1) exist in the array but nothing stores into them. **[likely]**
- The player checksum (`EEPlayer::virtual_4`) adds the seven words `0xaf0..0xb08` and the
  population `0xb10`. **[sure]**
- Player vtable slot 27 (`004a0229`, used as `(*player+0x6c)(x)`) is the identity function; every
  cost passes through it. **[sure]** A computer player overrides it (`AdjustCost` 00430fbd): with
  its Cheat toggle on, as it starts, each amount is scaled by its unit cost reduction, a hundredth
  with the shipped tables (`notes/computer_players.md` 4.2.1, `World::adjust_cost`). **[sure]**

### 1.2 Population **[sure unless marked]**

| Field | Meaning | Evidence |
| --- | --- | --- |
| `EEUnitClass + 0x558` | population a unit takes (dbobjects `0x1ac`, not yet in the schema): 1 for Citizen, Clubman, Rock Thrower; 0 for buildings and resources | ctor `0061c35b`, data |
| `EEPlayer + 0xb10` | population used: sum over live units of the class's population (class vtable `+0x6c`), skipping units held by a class-`0x1d` container | `EEPlayer::virtual_2` |
| `EEPlayer + 0xb14` | count of live units with class flag `+0x60d` | `EEPlayer::virtual_2` |
| cap | `DAT_009183d4 + EEPlayer+0xb1c + EEPlayer+0xb20` | `EEPlayer::virtual_31` |

- `DAT_009183d4` is the world's `+0xd4`: the game's population limit (header word 7, options
  `+0x3f0`) divided by the number of players that are not nature, in integer division
  (`RTSWorld::virtual_1` 0053b728). It corrects an earlier reading of it as a block copy. See
  `notes/players.md` 6. **[sure]**
- `+0xb20` is raised by tech effect attribute 23 (§5.3; "add 5", effect 938). **[sure]**
- `+0xb1c` is raised by civilization bonus 0x15 (a fraction of the current cap, §6.1), by the
  scenario trigger "population" (resource index 8 of `FUN_005ac7f5`, where *set* stores
  `value - DAT_009183d4` so the total equals the value), and by `FUN_0052d3fe`, which adjusts it by
  `trunc(f · DAT_009183d4)` for some player grouping (team play) **[guess]**.
- Houses do not raise the cap: no house field feeds `+0xb1c`. **[likely]**

The port (`World::population_cap`, `population_used`) takes each player's share of the
scenario's limit, header word 7 divided by the players that are not nature. It counts the
population of living units on the map, which leaves out held units: an approximation of the
original's class-`0x1d` containers. The bonuses are kept apart, as the original keeps them,
since a change of the limit zeroes only the first (`World::population_bonus` for `+0xb1c`,
`World::population_tech_bonus` for `+0xb20`, both saved, version 202). A tech effect on
attribute 23 adds `trunc(add)` to `+0xb20` once per effect. Civilization slot 21 adds
`trunc(cap × value + 0.5)` to `+0xb1c` once per power, with the cap at the time it is applied,
so the app sets the limit before applying civilizations. A scenario trigger's population
resource (8) sets `+0xb1c` to the value less the even share (`-DAT_009183d4 + value`, part-037
7055, so the cap becomes the value plus the techs' bonus), or adds to or takes from it
(`World::change_population`). With no limit the cap is `+0xb20 + +0xb1c` alone.

The cap is checked twice: when an item is queued or started (`EEPlayer::virtual_21`, the
`(class pop + used) <= cap` test, message 0x274b) and again when a trained unit is about to
spawn (§4.3). It is not reserved at queue time.

### 1.3 Starting amounts **[sure]**

At game creation `EEGameState_cpp_0052599b` copies the chosen `EEStartingResources` preset
(`FUN_00526bc1(settings + 0x3ec)`), five words from `+0x4`, into `EEPlayer + 0xaf8..0xb08`.
The preset object is built by `FUN_004d4bc3` from dbstartingresources `0x70..0x80`:

| Preset | Food | Wood | Stone | Gold | Iron |
| --- | ---: | ---: | ---: | ---: | ---: |
| Tournament - Low | 200 | 175 | 210 | 0 | 0 |
| Tournament - Defensive | 200 | 175 | 500 | 0 | 0 |
| Standard - Low | 500 | 400 | 630 | 0 | 0 |
| Standard - High | 800 | 750 | 800 | 100 | 100 |
| Death Match | 15000 | 15000 | 5000 | 10000 | 10000 |

---

## 2. Gathering

### 2.1 Per-player, per-class stats **[sure]**

Every live number a unit uses (attack, gather times, carry capacity, build rate, HP maximum,
speed, costs and time multipliers) lives in an `EEUnitClassUpgrade` (size 0x164, vtable
00833a60), one per **player and unit class**, in the vector at `EEPlayer + 0x874` (begin pointer
`+0x878`) indexed by object id. A unit points at its own at unit `+0x34`. `FUN_00627942`
initialises it from the class:

| Stats offset | From class | Meaning |
| --- | --- | --- |
| 0x84 | 0x428 | float, 1.0 at load; raised by civ bonus 0x13 (meaning unknown) |
| 0x90 | 0x444 | **cost multiplier**, 1.0 at load |
| 0x94 | 0x44c | **build/train time multiplier**, 1.0 at load |
| 0x9c / 0xa0 / 0xa4 | 0x420 / 0x424 / 0x460 | range / area effect / line of sight |
| 0xac (+0xa8..0xd4) | 0x430.. | maximum speed and derived speeds |
| 0xd8 | 0x510 (int) | attack (float) |
| 0xe0..0xf4 | 0x4ec..0x500 (int) | armour against combat types 0..5 (float) |
| 0x110..0x128 | 0x518..0x530 | gather **times** in ms, slots 0..6 |
| 0x12c | 0x57c (dbobjects 0x38c) | unknown int, attribute 41 |
| 0x130 | 0x534 | flight time, ms |
| 0x134 | 0x514 | build work period, ms (`work_rate`) |
| 0x138 | 0x50c | reload time, ms |
| 0x140 | 0x554 | repair rate (percent of max HP per action, §3.3) |
| 0x144 | 0x55c | maximum hit points (int) |
| 0x14c | 0x570 | carry capacity |
| 0x150 | 0x574 | healing points |
| 0x15e / 0x15f | 0x60a / 0x60b | flags set by attributes 37 / 36 |

So upgrades are per player and per class, never per unit, except where noted in §5.4.

### 2.2 Gather slots and times **[sure]**

The dbobjects "gather rates" are **milliseconds per unit of resource**, not rates. Citizen
(object 32): wood 4400, stone 10500, gold 6000, iron 6000, food owned 3500, food unowned 5200,
food other 4600; work period 1000; carry 15. The class ctor rounds each into the class
(`0061c35b`), the stats copy them (§2.1).

`FUN_00636c96(resource unit)` picks the slot from the resource unit's type (unit `+0x38`):

| Resource type | Slot | Stats | Note |
| --- | --- | --- | --- |
| 3 wood | 0 | 0x110 | |
| 4 stone | 1 | 0x114 | |
| 5 gold | 2 | 0x118 | |
| 6 iron | 3 | 0x11c | |
| 2 food, unit `+8` set | 4 or 6 | 0x120 / 0x128 | 6 when the resource's class vtable `+0x54` says yes, else 4 |
| 2 food, unit `+8` clear | 5 | 0x124 | |

Unit `+8` is the node in the world's list of complex units, null for simple ones
(`notes/units.md` 1.2), and class slot `+0x54` (slot 21) is "is a building" **[sure]**. The
class factory (`EEUnitClass_cpp_0062188d`) builds ambient objects (`unit_class` 0) and
resources (1) with its first argument 0, which makes their units simple, and every other unit
class with 1; object 0xdf is complex whatever its class (`EEUnitClass::CreateUnit` 0061eb9d)
**[sure]**. So food from a simple unit (a forage bush) is slot 5, from a complex building (a
Farm) slot 6, and from any other complex unit (animals, fish) slot 4 **[likely: that every
shipped bush is unit class 1 was not counted]**. For a Citizen that is 5200, 4600 and 3500 ms.
The port (`units::gather_slot`) picks the slot this way; it used to take slot 5 for all food
(slot 4 for a gatherer without slot 5), so farms and hunting now run at their own rates.

### 2.3 The gather cycle

Unit timers count down in **game milliseconds**. `EEUCBasicCitizen::UpdateUnit` (005ffd95)
subtracts the tick's elapsed ms (`DAT_00919774 + 0xa4`, at least 1) from unit `+0x2b8`; when it
reaches 0 with goal 0xfa2 or 0xfa4 active, it calls the goal's slot 29, and if the goal re-armed
the timer, the overshoot of this tick is subtracted from the new period (minimum 1).
So periods carry their remainder and the long-run rate is exact. **[sure]**

`EEUGGather::virtual_29` (00611801), one gather action, with the resource at goal `+0x38`:

1. If the resource still has hit points (unit `+0x3c > 0`) and is not a Farm (object 42), the
   gatherer **attacks** it: the resource's slot 28, `EEUnit::TakeDamage` (006172bc), with the
   gatherer, `round(stats attack)` (no floor of 1), player 0 and kind 1. So a strike is a blow
   like any other (`notes/combat.md` 4.1): morale and calamities adjust it (kind 1 is not 2),
   the owner's hit hook and the kill statistic are told player 0 (the third argument), the
   attack event and the retaliation note see the gatherer, and at no hit points a tree or
   ambient object (unit classes 0, 1) is only felled while anything else is killed, counted and
   explodes. That is how animals are hunted; trees, mines and bushes have 1 HP, so the first
   action fells them. **[sure]** (`World::gather_once` through `World::wound_by`, since
   economy 12; before, the port lowered the hit points itself and counted no death.)
2. Otherwise one unit moves: `FUN_0061724d(resource, 1)` takes 1 from the resource's remaining
   amount (unit `+0x40`); at 0 a class-1 resource is removed from the map. `FUN_0061624b(unit, 1)`
   adds 1 to the gatherer's load (unit `+0x40`). **[sure]**
3. The next period is the slot's time; for every resource type **except stone (4)** it is
   multiplied by the game variant's gather-time factor (variant `+0x34`, dbgamevariant `0xc4`:
   Standard 1.66, Tournament and Scenarios 1.0) and rounded to nearest (`fistp`). Stone is
   exempt in the code (disassembly 006118ec). **[sure]**

Remaining amounts come from dbobjects `resource_amount` (class `+0x56c`): trees 500, forage
bush 2500, fish 450, deer 120, mines and farms 300000 (effectively endless). **[likely: copied
to unit +0x40 at creation; the copy was not read]**

The gatherer goes to drop off when its load reaches carry capacity (`EEUGGather::virtual_25`
condition 0xfa3: `stats+0x14c <= unit+0x40`). **[sure]**

### 2.4 Drop-off **[sure]**

A building accepts a load when its `resource_type` (unit `+0x38`) is 1 (any) or equals the load's
type (`FUN_005e911a`). Data: Town Center, Capitol, Settlement 1; Granary, Dock, Farm 2.
`FUN_0062f4d3(gatherer, building)` credits the player:

- `amount = round(load × variant+0x2c)` (dbgamevariant `0xbc`, 1.0 in all three variants).
  The scripted citizens' delivery (`behavior::citizens` `credit_load`, `deliver_to`) applies it
  since 2026-12-14; before, only the port's unscripted test gatherer did, so a variant with
  another factor would have credited the load unscaled.
- **Garrison bonus for mining.** For stone, gold and iron, when the gatherer's last resource is
  within 20 tiles (`DAT_00833ab4 = 20.0`, via `FUN_00489d06`), citizens garrisoned in the
  building (`+0x284`) add a fraction, filled in tiers: the first up to Settlement capacity (5) at
  Settlement's rate (dbobjects `0x360`, 0.05), the next up to Town Center capacity at Town
  Center's rate (0.025), the rest at Capitol's rate (0.015). The same for food delivered from a
  Farm to a Granary (object 52) or Improved Granary (698): the first up to the Granary's capacity
  (8) at its rate (0.03), the next up to the Improved Granary's capacity at that one's rate, any
  past it at none. The distance is between the two units' tiles' corners (00489d06). Then `amount = round((1 + bonus) × amount)`.
  The last resource is the one the gatherer last took a unit from (`u+0x1f4`, set in
  `EEUGGather::GatherOnce` 00611801 by `SetLastGatheredResource_005f0224`, let go in `Kill`), not
  its current goal's, and the farm branch measures its distance too **[sure]**. The port keeps it
  as `Unit::last_gathered`, saved and checksummed; the original's saves are not read for it
  **[gap]**.
- Add to the stockpile (§1.1), raise player statistic 7..11 by the amount, clear the load.

The garrisoned rates come from fixed global class pointers (`DAT_0094194c` = class 43, …), not
from the building delivered to. **[sure]**

### 2.5 Farms and fishing

A Farm is a building (object 42, `resource_type 2`, 300000 food) that citizens gather like any
resource; it is the only resource exempt from the "attack first" step. Its cost is paid when the
first builder works on it, not at placement (§3.1). It holds one farmer at a time (one worker
place), and a farmer that finds its farm taken looks for a free farm around the granary next to
it (`notes/citizens.md` §6.5) **[sure]**. A farm never empties in practice, so nothing replants
it by itself: `EEMReplantFarms` lays unpaid farms around a granary (`notes/command_panel.md`
§3.8), which waiting farmers or the granary's builder then build. `EEMSmartFarmers` shares the
free farms around a granary out among the selected citizens (`notes/citizens.md` §6.5). Fish
(object 315) are naval resources gathered by fishing boats through the owned-food slot.
**[likely]**

`EEUCMiningBuilding::UpdateUnit` (00605b6f) is a building that produces by itself: with goal
0xfa4 and a target, each time its timer expires it removes 1 from the target and adds 1 of that
type straight to the stockpile, re-arming with its own gold slot (`stats+0x118`). **[sure]**
A builder finishing one sends it into GatherResource (`BuildingRepaired` 0060bd19), and its
script (`mining building.tai`) leaves it there until ResourceDepleted (`EvaluateCondition`
00605b37: no mine, a dead one, or one with less than 1 left). Its mine (`+0x1fc`) is set only
by its CreateUnit (0060594f): over its footprint, x outer and y inner, the first object on a
tile's list that `CanGatherTarget_00616255` lets the building gather. That test answers only
for gatherers of unit class 6 or 0x16, so a mining building (class 24) never gets a mine
**[likely]**; and the only class of it, Steel Mill 4 (264), has `in_game` 0, so none is ever
built. The port has none (`coverage/empire-earth.tsv`).

---

### 2.6 A ship's ghost at sea level (`LocationToTile` 00606d58) **[sure for the code]**

The placement ghost (`FUN_005f4dda`, the editor's and the game's) asks its class's slot 2 for
the ghost's tile after the placeable test (`+0x284`, `+0x288` passed to be written); a tile off
the map then clears the placeable flag. Slot 2 does nothing (`ret 0xc`, 0060564f) for every
class but the naval ones: unit classes 4 (ships, vtable 008333e8), 18 (naval transports,
008328c8), 21 (naval buildings: carriers, 00832da8) and 22 (fishing boats, 00833228), as the
factory's jump table (`EEUnitClass_cpp_0062188d`, 00621f9f) stores them. Their slot,
`EEUCNavalCitizen::LocationToTile`, copies the static line at `0x0091835c` (point, then the
direction at `0x00918368`), puts the ghost's point in it, meets sea level with
`GE3DLine::SolveForZ(0)` (`lle` 10025c91: `t = (0 − z) / dz` on the stack, stored; `x + dx·t`
with the stack's `t`, `y + dy·t` with the stored one; a direction with no z fails and leaves the
zeros) and floors both (`fistp` to nearest, one less when above). `game::sea_tile` ports it.

The static line is the world's camera ray **[sure]**: the world is the static object at
`0x00918300` (`RTSWorld`; its methods are called with that `this`), so the line is its `+0x5c`,
and `RTSWorld::SetCamera` (0053b945) writes it through `this`: the camera's position at
`+0x5c..+0x64`, then its forward vector (the camera transformation applied to `(0, 1, 0)`),
from which it also derives the camera's yaw and pitch (`+0xc4`, `+0xc8`). Its readers are this
slot, `EEUCAmbient::GetTileOnRay_005fe9ee`, `EEUCSubmergedNaval::GetTileOnRay_0060864e`,
`UpdateCameraPan_005a4f23` and the overview picture (004ff8d4). So a naval ghost stands where
the line from its point along the camera's view meets sea level. That choice is the
interface's and travels in the command, so the simulation never sees it; the app's ghosts do
not call it yet **[gap: they need the camera's forward vector]**.

## 3. Construction

### 3.1 Placing a building **[sure unless marked]**

`EEMBuildUnit::Execute` (004b3d85):

1. Looks up the building's tech and checks it with `EEPlayer::virtual_21` (available, population
   rule, affordable when asked) and with the placement test `FUN_00638d2a` (see notes/world.md
   §3.5 for flatness).
2. `FUN_0062ef8a` creates the foundation through the class's create slot, **sets its hit points
   to 1**, and, unless it is a Farm, **pays the full cost** (`EEPlayer::virtual_45`, the building's
   tech with producer 32, the Citizen). Granaries also register with the minimap.
3. Every selected citizen gets a build goal (shift appends instead of replacing). For Granaries
   the citizens are then also told to farm nearby farms.

Ground under the footprint is flattened on placement (notes/world.md §5).

The placement test (`FUN_00638d96`) is ported whole in `game::placement_test`, with each
caller's arguments in its module comment: the Build command, the ghost, the computer players'
and triggers' rectangles (`CanPlaceBuildingOnRect_0062e940`) and the editor's scatter all use it.
A player's Build command is now refused, as the original's is, on a tile not explored, off the
area its selection stands on (for a class that cannot enter deep water), beside the map's edge,
sloped, or of a class the building cannot enter.

### 3.2 Build progress

Progress **is** hit points: a foundation is complete when its HP reaches the class maximum
(`stats+0x144`). Each builder's action period is its `work_rate` (`stats+0x134`, 1000 ms for
citizens; `EEUGBuildRepair::virtual_29` re-arms it). Per action, `FUN_0060bf56` adds

```
n       = builders on the site (site +0x274), at least 1
T(n)    = build_time_ms × time_multiplier(stats+0x94) × 3 / (n + 2)
per_hit = ceil(work_period × max_hp / T(n) / n), at least 1, at most the HP still missing
```

so one builder needs the full build time, two need 3/4 of it, four need 1/2. On completion
(`EEUGBuildRepair::virtual_29`): statistics, the class's "finished" slot (vtable `+100`), and the
same for attached sub-objects. The site's `+0x27c` is set to the remaining time for display.
**[sure]** (constants 3.0 and 2.0 at `DAT_00825ac4`, `DAT_00825784`). The first-hit smoothing
(`this+0x54`, `2a − a_first` on the second action) is `notes/citizens.md` 5.3's.

The x87 order (0060c00e to 0060c0a2, disassembled) **[sure]**: `n` and the maximum are stored
as `f32`; `fild` the node's build time (vtable `+0x10`), `fmul` the site's `stats+0x94`, then
`3 / (n + 2)` (`fadd` 2, `fdivr` 3) multiplied in, and the maximum divided by that (`fdivr`),
stored; `fild` the builder's period times it over `n`, stored, then rounded up by `fistp` and a
compare. A gain at or past the maximum is the maximum. The port (`World::build_step`) follows
it with `stats+0x94` as `1 − time_cut`, as production does; before, it left the multiplier out,
so a civilization's time cut did not speed its builders.

A Farm under construction is paid for on the builder's first action while it has 1 HP
(`EEUGBuildRepair::virtual_29`, flag `site+0x338`). **[sure]** The port does the same
(`units::FARM`, `pay_for_farm`). The builder's player pays, and
pays whether or not it still holds the price: `PayCost` (0055be2c) asks what is affordable only
to choose a tech's other payment, and `SubtractResource` (0055be18) has no floor, so the
stockpile can go below 0 **[sure]**. The condition 4030 (`notes/citizens.md`) sends a builder
whose player cannot pay away before that, on most ticks. Hit points rise above 1 with the first progress,
so a farm is never paid twice.

### 3.2.1 A granary's farms: the replant it sends **[sure unless marked]**

Laying a Granary (52) or an Improved Granary (698) lays no farm itself. At its end
`CreateBuildingFoundation_0062ef8a` builds an `EEMReplantFarms` naming the new site
(`EEMReplantFarms::EEMReplantFarms_005f355f`: type 0x81, the id at `+0x10`) and hands it to the
communications object's slot 6 with 0xff, `NESynchronousServer::ProcessLocalUserInput`, as
though the person had given it (`notes/network_messages.md` §1). `SetConstructionFinished_005eff65`
does the same when a granary's construction finishes for a player. Every peer runs the tick,
so every peer sends one; they ride the next communications tick like any order. Executed with
an id (`EEMReplantFarms::Execute` 004bb625), the granary replants for its owner (`+0x18`), not
the sender, with no test of its construction: the three by three of farm squares around it
(`EEUnitClass_cpp_0061efd9`, `notes/command_panel.md` §3.8), so a granary placed gets its eight
unpaid farm foundations a tick or so later, and the later copies find the squares taken.
They find them because each replant ends with the whole of a tick's end (004bb6c5 and 004bb70a
call `FlushPlacementsReplacementsAndDeletions_00545c8f`): the farms go on their tiles' lists
there, not at the tick's own end, and the placement test (00629759) reads those lists. The port
does so in `World::flush_additions` (2026-12-21).

A replanted farm is a site already begun: `ReplantFarm` (0061f097) passes 0 as the class's create
slot's fourth argument, which slot 25 stores in `+0x345` (0061ecef, 005ed766), where a person's
site is laid with 1 (0062efa7). It is unfinished and at 1 hit point like any site (0060135e). So
slot 48 (0055c34b) adds each farm to its owner's towns in that same flush, one by one in the order
laid, and the towns' patrol points, with their draws, follow at once; the port left them waiting,
so they joined only when built (2026-12-22, hunt seeds 10005 at tick 218 and 10002 at 170).
`EEMBuildUnit::Execute` (004b3d85) searches the squares for free farms right after laying the
site, before any replant ran, so a new granary's builder queues only farms already standing.

When it runs: `ProcessLocalUserInput` (lle:10054578) queues the message on the server, alone too
(a single-player game has its own `NESynchronousServer`), and the next communications tick the
server sends carries it (`SendCommunicationsTick` lle:10054ab8), to run before that tick's first
physics tick (`notes/parity.md` 5.1). So never in the tick that sent it, and at the soonest
before the next; how much later depends on the server's wall-clock send period and the physics
ticks each communications tick grants (`notes/network_messages.md` 4.2 to 4.4), which the port's
single game does not have: it takes the soonest, as it does for the person's own orders.

The port keeps the messages beside the world (`game::local_input`, never saved or hashed) and
every driver without a host submits them before another tick runs, however many ticks it runs at
a time: the app ends a frame's ticks after one that sent something (`World::awaits_sending`,
`sim::advance_within`) and sends it as the person's order (`Selection::send_local_inputs`);
`cargo randommap` and `cargo campaigns` send before each tick (`World::send_local_inputs`, or the
script's runner). Until 2026-12-15 the app sent them after all of a frame's ticks, up to four, so
a slow frame laid the farms later and the game went another way. Over a network each peer sends
its own to the host, as the original's do: the app, `cargo lan won-join` and `won-serve` (both
dropped them until 2026-12-15), and `cargo play`. A replay, a capture and the parity harness send
none, since the orders they play hold them; `cargo battle` has no citizens to lay a granary. Reported
in play (2026-11-28): granaries were built with no farms, since nothing sent the replant.
`cargo randommap` sends them too since 2026-12-12; before, its computer players never farmed.

### 3.3 Repair **[likely]**

For a finished building the per-action amount is `ceil(repair_rate × 0.01 × max_hp)` then scaled
by `3/(n+2)` and rounded up (`FUN_0060bf56`, `DAT_008265b4 = 0.01`). Read again in the
disassembly 2026-11-27 **[sure]**: the rate is the **builder's** (its stats `+0x140`, an integer
loaded with `fild`), not the building's; each product is stored as `f32` before it is rounded
up; and the amount is at least 1 (then held to what is missing). Every building's own rate in
the user's `dbobjects` is 0 and a citizen's 1, so reading the building's rate, as the port did
until then, repaired nothing, and a computer player's repairers stood at their building for good. When repairing, the player
pays `(amount / max_hp)` of the building's cost per action (`virtual_45` with that factor).

The port (`World::repair_step`, `pay_for_repair`) does this for a scripted citizen sent to
its player's damaged finished building, which the build goal now accepts. Read in the disassembly
2026-12-20 **[sure]** (0060d83e to 0060da04): only a goal made as a repair (`+0x5a`, a finished
building that is no Farm) asks and pays. The **builder's** player is asked first
(`CanAffordRepair_00556854`), and if it cannot pay the whole step is left out; then the hit points
are added and the **building's** player pays. Both take the Citizen's price already truncated,
times the share as a float, truncated: the test after adding 0.0001, the payment without, so a
share just under a whole amount (200 × 3/600) is asked for and not taken.

**A negative step [sure, read twice 2026-12-20].** A goal's second action is twice its share less
the first's (0060bf56), so on a lightly damaged building it is negative. `CanAffordRepair_00556854`
reads that amount as unsigned (00556881 clears the high word, 00556888 is `fild qword`), and
`CanAfford` (00556faa) compares the low 32 bits of each resource's sum. Any ordinary price is
refused, and the step does nothing; a building with no price, as every Gate in the data, passes and
loses the hit points. The site worked on is its chain's head (`DoWorkStep_0060d7a5` walks
`+0x1cc`), so a citizen sent to a post of an open gate restores the gate. The port:
`World::affords_repair`, the payment signed, and hit points below 0 as in the original (`notes/citizens.md` 5.3).

### 3.4 Cancelling a foundation **[sure for the refund]**

`RefundFoundation_0060c129` (a citizen entering ConvertToLocationGoal, action 4019, with a build
goal; `notes/citizens.md` 4) removes the site when its root is a living foundation nobody has
begun, and gives its owner the building's cost (types 2..6, producer 32); a site begun or finished
stays and gives nothing. The port: `World::refund_site`, which the computer's failed builds use
too.

Deleting a unit (`EEMKillUnit::Execute` 004b7ed0) is another path, on the selection. When
`FUN_004b7e84` holds, the price comes back at `dbworld` row 45 (0.85). It holds for a building
whose construction flag `+0x338` is set (the flag a farm sets once paid) and that is not a
Granary (52) or an Improved Granary (698). The unit is then killed. **[likely]** The port's
`Action::Delete` (wire and save tag 17, the Delete key on the selection) gives back 85% of the
recomputed price for a paid-for foundation that is not a granary, and nothing otherwise.

---

## 4. Production at buildings

### 4.1 Queueing **[sure]**

`EEMResearchTechnology::Execute` (004bbe02): for techs of kind 0, 2, 7 and 8 (research, epoch,
upgrade, other) the command goes to **one** of the selected buildings of that type, preferring
one that is not already researching; for units it goes to **every** selected building, five times
when the message's shift flag is set. `FUN_005e8908(building, tech, is_epoch)` queues it:

1. `EEPlayer::virtual_32` checks the stockpile can pay; the node's `+0x1d` "may be queued" flag
   must be set; a class of kind 0x1b (limited units, class `+0x4cc`) also needs
   `count < EEPlayer+0xae8`.
2. Push the tech id on the building's queue (vector at building `+0x4c`); epochs go in front.
3. **Pay now**: `EEPlayer::virtual_45(node, building object, 1.0)` subtracts the cost of every
   resource (§4.4).
4. A tech that makes no object clears its `+0x1d` flag, so it can be queued only once anywhere.
   The flag is not saved: a loaded game drops every research that waited behind the one in
   production and leaves its flag clear (`ResolveReferences` 005e6640 to 005e673e), so it cannot
   be queued again until the next save and load (`game::restore_production`). **[sure]**
   Nor is it set or read by the research itself: a tech researched without a queue (with the
   starting epochs, freed by another, a trigger's, any the save says is done) can be ordered,
   and paid for, once. Its turn drops it, with a refund only if something waits behind (4.2).
   NeoEE's panel offers no researched tech, but the port's did until ab24364f3, and refused the
   order: in the party's first game of 2026-12-23 that kept 25 wood and gold NeoEE had taken
   (tick 53,660), until a building only the port's player could pay for parted the games at
   58,813. **[sure: emulated NeoEE, every player's stockpile compared after every tick]**

The queue's insertion (`FUN_005e8908`, its third argument): an ordinary item is pushed at the
back (`FUN_0041e72b`), an epoch at the front of the waiting items (`FUN_00510596`); the item
in production is held apart, at `building+0x25c`, so it stays first **[sure for the branch;
likely for the front, from the helper's use]**. A class of unit kind 0x1b (limited) also bumps
`player+0xb28` when queued; the limit `player+0xae8` it is tested against was not traced
**[gap]**.

The port (`World::order_research`) ignores an order for a tech that waits in, or is made at,
any of the player's buildings, which is what the flag amounts to since every refund sets it
again; it puts an epoch behind the item in production and ahead of the rest. Limited units are
not ported.

The original's queue has no bound: neither `FUN_005e8908` nor its callers (the command,
`TrainRequest` 0049014f, `StartQueuedResearch` 004865d3) test its length **[sure]**. Nor does the
interface: the panel's click (`EEUIFMGStatusButton::ButtonUp` 006573d3) asks only
`CanBuildTech` (0055574d: availability, population, the limited-unit count, cost), with a count
of 5 under Shift, never the queue's length, so a person's queue is as unbounded as a computer's
**[sure]**. The user's 52 saved games show what real play keeps (`scenario::players::Unit`
reads the waiting vector, the first list of `EEComplexUnit::Restore`'s step 1, and `+0x25c`,
`crates/scenario/tests/users_original_saves.rs`): the longest queue is 139 items at a
computer's Barracks and 58 at a person's, 657 buildings held more than five, and one game held
1,187 items across 62 buildings, 98 buildings producing at most.

The port (`game::queues`) keeps every queue in one arena the world owns, out of the unit table
(a unit keeps its length and where its items start): up to 960 items a
building (`queues::QUEUE_MAX`, the one in production included) and 16,384 in all (`ITEMS_MAX`),
each refused past its bound **[port]**, a bound real games stay far below. Below them nothing the
original accepts is refused; past them NeoEE goes on taking the order and its price, where the
port takes neither, so the stockpiles would differ and the games part. A person needs 192 Shift
clicks, each paid for, to pass 960 at one building, and the pool is nearly fourteen times the
1,187 items above, so ordinary play does not reach either. Until 2026-12-22 the bounds were 255 and 4,096, and mixed game 5065
passed the first: a person whose population was full had 297 units queued at one Capitol by tick
8,554, each paid for in NeoEE, where the port refused three of the last five. A save writes each
queue's items (version 83, a length past 254 in two bytes more since 307) and a load refuses
more than the arena holds; where a queue lies in the arena is never saved, hashed or compared.
The original's checksum takes nothing from the queue (`notes/parity.md` 2.1); the port's hashes
its items, as before. Before 2026-11-27 the port kept five places and a sixth for the epoch,
and before that an epoch needed room too, so a computer player whose town center kept its queue
full of citizens never advanced (`notes/computer_players.md` 3.3.4).

### 4.2 Starting the next item **[sure]**

`FUN_005ef9ff`: takes the front of the queue, re-checks it with `virtual_21` (population mode 2,
no cost check), for units also checks the per-group unit limit (`EEPlayer+0x9c8` table against
the class population), then sets the current item (`building+0x25c`, 100000 = none) and the timer

```
building+0x27c = round(node_time(slot 4) × stats+0x94)        (1 under the instant-build cheat +0xb41)
```

`node_time` is `build_time_milliseconds` for techs (`005be76b`) and, for epochs,
`EETechTreeEpoch::GetBuildTime` (005bd685): the same value **halved** (a truncating signed
division) unless the tree's player answers yes to its slot 29 (`+0x74`, `IsHuman`), which only
`EEHumanPlayer` does, so computer players research every epoch in half the time
(`notes/computer_players.md` 4.2.1) **[sure]**. The port halves it in `World::produce`. A Citizen order becomes a Female Citizen half the
time, read from the disassembly at 005efb91..005efbe5 (2026-11-28) **[sure]**: for a Citizen
(the class's `+0x4b8` is 0x20) `URandom::Generate()` is drawn **every time**, whatever else
holds, and compared with 0.5 (`fcomp`, `jb` past the swap): a draw of **0.5 or above** makes
the Female Citizen, when its class (`DAT_00942020`) and its tech node are there and the tech
is available; below 0.5 the Citizen stays. The port (`units::CITIZEN`, `FEMALE_CITIZEN` = 480,
`World::citizen_or_female`) had drawn only with the class available and taken the Female
Citizen below 0.5.
Because the order may be either, taking one Citizen off the queue treats the two techs as the
same (`EEIsSameResearch` 0062c665: equal, or both of 1074 and 1451), and refunds the one that
was queued (`World::order_dequeue`).

### 4.3 Completing **[sure]**

`FUN_00624df8` (buildings without attack): the timer drops by the tick's ms; at 0:

- A tech without an object calls the player tech tree's slot 4 (`EETechTree::virtual_4`, §5.1).
- A unit is spawned only if `slot 30 + cap >= CountPopulation(1, 0) + pop` (the allowance, one
  for a person, and the units made this tick counted: `notes/players.md` 9.8); otherwise the
  timer is set to **5000 ms** and the check repeats. Failing to find a spawn spot also retries after 5000 ms. The unit appears beside
  the building (class create slot `+0x34`), where the free-spot search puts it (`notes/movement.md` 5.6.1), copies the building's rally waypoints, and a citizen
  rallied onto a resource is given a gather goal at once. **[likely for the rally details]**
- The next item starts in the same update (`StartNextProductionIfIdle_006055bb`, the tail of
  `FUN_00624df8`). Its population test reads `+0xb10`, which a new unit raises only as it joins
  its player's list at the tick's end (`EEPlayer::AddUnit` 005549d1, from `AddPendingUnits`): so with one place left over the cap a second unit
  starts behind the one that takes it, runs its whole time, and waits finished **[sure]**.
- The time set at a start is the queued item's, looked up before the Female Citizen's draw
  (005efb29 to 005efb4e), so a Female Citizen takes the Citizen's time **[sure]**.
- An airplane is made inside its airport instead (`notes/units.md` 5.1).
- `FUN_005f077c(100000)` clears the current item, the timer is left at 0, and the same update
  ends in `StartNextProductionIfIdle_006055bb`, which starts the next queued item (4.2, with a
  Citizen's draw) **[sure]**. The port started it a tick later until 2026-12-20, so each item of a
  queue came out a tick later than the one before it should have (the recording neoee-31, tick
  2170).
- An item with no build time is lost as it starts **[sure]**: 005ef9ff takes it off the waiting
  items and sets the timer to 0, by which 00624df8 (`+0x27c < 1`) counts nothing down and 006055bb
  starts the next item over it. In the shipped data these are the garrison upgrades' techs, 1307,
  1308 and 1309 (the others are foundations, scaffolding and the calamities, which no
  building queues). Only a computer player's random research queues them: they are never
  researched, so each new epoch's candidates hold them again. Seen in NeoEE for 1308
  (`World::lose_untimed`, 2026-12-23).

### 4.4 Costs **[sure]**

`EETechTreeNode::virtual_3(type, producer, factor)` is the price of one resource:

```
base   = per-producer override if the node has one, else tech record cost of that type
if the tech makes a unit or building:
    if kind 4 (wonder): factor ×= 1 + k × (current epoch − node epoch)       (k from FUN_0059e3c5(…,0x50))
    if the object is in the variant's bonus_unit_set: factor ×= bonus_unit_set_factor
    cost = trunc(base × factor × stats+0x90 + 0.0001)
else:
    cost = trunc(base × factor + 0.0001)
```

`0.0001` is `DAT_00827ac0`; the tail was read from the disassembly (005be9c3). Epochs go through
`EETechTreeEpoch::virtual_3` first: `factor ×= epoch_advance_factor` (variant `+0x30`), and also
`× same_epoch` factor when the player's current epoch (`tree+0x4e4`) equals its starting epoch
(`tree+0x4e8`), or `× one_epoch_apart` when it is one higher. Variant values: Standard 2.64,
0.5, 0.8, and Wonders (set 132) ×2; Tournament 1, 0.2, 0.5, and towers ×1.2; Scenarios all 1.
**The per-producer table** (`Build` 005bec77, read from the disassembly at 005bee28..005bef05)
**[sure]**: for the `i`-th object of the record's producer list, a 7-word price,
`entry[type] = _ftol(cost[type] × f_i)` (`fild`, `fmul`, `_ftol` 0053ba92, so truncated from
the extended product), keyed by the producer's object id. `f_0` and `f_i` for `i ≥ 5` are 1.0
(`fld1`); `f_1..f_4` are the record's floats at `0xe4`, `0xe8`, `0xec` and `0xf0`, undescribed
in `schemas/dbtechtree.tech.tsv`. `GetCost` takes `entry[type]` when its producer is in the
table, else the record's cost (`node data+0x1c+4·type`). In the user's data the factors are 1.0
or 0.0 (`schemas/dbtechtree.tech.tsv`, `second_producer_factor` to `fifth_producer_factor`): 0.0
for Irrigation, the Wheeled Drawn Plow, Enclosure, Chemical Pesticides and Hydroponics at object
698, the Wealthy Citizen at the Capitol (41) and the Sea King and its upgrade at the Airport (66).
**But no game reads the table** **[sure]**: each player's tree is copied from the one the file
made (`EETechTree::CopyFrom_005bc9b1`, a call a player), and a node's assignment (005bf6b3) takes
the source's record pointer, so that both nodes share it, then empties the record's table
(`ClearClassCosts` 005be841) and copies the prices from the source's, which is the one it has just
emptied. From the first copy on every lookup misses and `GetCost` takes the record's cost: nothing
is free anywhere. Seen in an emulated game of NeoEE (fleet game 1324): 530 lookups of 530 missed,
the table's head pointing at itself, and the players paid for Chemical Pesticides at object 698
and the Sea King at the Airport, where the port had made them free from 2026-11-28 to 2026-12-22.
The checksum does not hold the stockpiles, so the two parted only when a player could not pay for
something else, thousands of ticks later. **The port** (`Tech::costs_at`): the record's costs at
every producer.

**`SumCosts`** (005bbc04, `game::tech_costs`) **[sure]**: from a tech, while its id is below
100000, a node not available (slot 1) or researched (`+4`) ends the branch; otherwise resources
2 to 6 of `GetCost(type, producer, 1.0)` are added, and the walk goes on to the tech of the
node's first producer class (`FUN_0042e31f(0)`, `class+0x4e0`, when that object is not 0 and
the tech is not the node itself), the first three prerequisites, and last, in place, the
fourth. Nothing is marked visited. Its one caller is the computer's random research
(`AttemptRandomResearch` 004858d9), which passes the tech's first producer and queues the tech
only when every summed amount, through slot 27, is below the stock: so a research whose
building has never stood (its class's tech unresearched) also waits for the building's price.
The port used the tech's own costs before (2026-11-28).

Paying and refunding both **recompute** the price: `virtual_45` subtracts, and
`EEPlayer::virtual_17` adds back the full price for every resource. Refunds happen when the
current item is cancelled (`FUN_005ef6a7`, full price even if nearly finished), when a queued tech
is removed (`FUN_005ef738`), when the whole queue is cleared (`FUN_005e94c1`, e.g. on
destruction) and when the front item cannot start (`FUN_005ef9ff`). Each also sets the node's
`+0x1d` flag again. **[sure]**

`EEMRemoveTechnology::Execute` (004bbbb1) acts on every unit of the player's selection of the
named producer's object type. With its Shift flag it removes up to five queued copies of the
tech, each through `FUN_005ef738`. Otherwise it removes one, or with its current flag it
cancels the item in production (`FUN_005ef6a7`). **[sure]** Read off the wire it is
`Action::Unproduce { named, tech, five }` (`World::order_unproduce`), on the sender's selection,
or `Action::CancelProduction` with the current flag and no Shift. The port's own
`Action::Dequeue { building, tech }` (wire and save tag 16), one building's, drops the first copy
waiting (the front item too while its countdown has not begun), else the item in production,
refunding the price recomputed now at the building; it goes to an original peer as the building
selected and then the message. The command panel's right click on a tech's square sends it for
each selected building of the panel unit's type, five times with Shift.

### 4.5 Epoch advancement **[sure]**

Per player, `EETechTree` holds 14 epoch nodes (stride 0x54 from `+0x10`), the current epoch
`+0x4e4`, the starting epoch `+0x4e8`, and the highest epoch allowed `+0x4ec`.

- When a tech completes (`EETechTree::virtual_4`) and its record has `counts_toward_next_epoch`,
  `FUN_005bd9b8` adds one to the **next** epoch's counter (`epoch+0x48`); when the counter reaches
  `epoch_advance_count_required` (2 in every epoch) and the epoch is within the allowed range, the
  next epoch becomes available (`epoch+6`). E.g. the Barracks counts; the House does not.
  It counts for **every** such building finished, not the first of its class: `ResearchTech`
  (005bc4b6, disassembled) goes on to the count when the node answers 2, researched before
  (`cmp eax, 2; je` at 005bc4f4), as when it answers 0. Until 2026-12-12 the port counted a
  class once (`World::research_class_tech`, `World::count_researched_again`).
- Researching the epoch (`FUN_005bde0f`) marks it researched, satisfies the prerequisite bit of
  every tech in it, runs its `research_event`, sets the current epoch, obsoletes every tech whose
  `end_epoch` is now passed (`EETechTree_cpp_005bc417` → `FUN_005bf4c8`, which runs the node's
  obsolete event at sub-object `+0x54`), and refreshes the UI. That event comes from the tech
  record's word at `0x78` (beside `research_event` at `0x74`), which is 0 or −1 (none) in all
  4,412 shipped tech records and 0 in the epochs: obsoleting a tech runs nothing in the
  user's data, and only makes it unavailable, as the port does. **[sure for the data]**
- Events 0x7d1/0x7d2 that these paths fire are outside the 1,500-entry event table, so
  `FUN_005ba072` ignores them. **[sure]**

A node that makes nothing (record `+0x7c` clear: a research, and every epoch, 005bd994) is
never available once researched (`+4`), so a research queued twice (`notes/units.md` 5.3) is
dropped from its queue when its turn comes, refunded only with something waiting behind it.
A research dropped so keeps its `+0x1d` clear, since neither the drop nor `RefundCost` sets
it: it can never be queued again (a live NeoEE game, 2026-12-22). **[sure]**

Otherwise a node is available (`EETechTreeNode::virtual_1`) when all five prerequisite bits are set
(`FUN_005bf283`: bit 1 the epoch, bits 2..0x10 the four prerequisite techs), it is not obsolete
(node `+5`, or `end_epoch < current`: 005bdc1d obsoletes a node only once the current epoch
is past its end epoch, so the end epoch is the last one the tech is offered in), it is not editor-only, its epoch is reached, and wonders
(kind 4) also need the epoch gap rule (`tree+0x4ec`, `+0x4f0`). **[sure]**

### 4.6 A scenario's tech tree

A scenario or saved game stores each player's tree as the tree saves itself
(`EETechTree_cpp_005bc632`): for every tech and epoch it asks `FUN_005bb2b2` for three states,
**researched** (`node+4`), **obsolete** (node slot 2, `node+5`) and **disabled** (`node+0x1e`),
and writes the id with those three flags when any is set, except that a researched tech below
the starting epoch is left out (replaying the starting epoch researches it again). **[sure]**
The loader (`EETechTree_cpp_005bc1f2`) sorts the flags back into three id vectors and sets
`+0x4fc` (the player has a stored tree):

| Flag | Vector | Meaning | Applied by |
| --- | --- | --- | --- |
| 1 | `+0x4a0` (`FUN_005bc490`) | researched | `FUN_005bb8c5`: research it |
| 2 | `+0x4b0` (`FUN_005bc47d`) | obsolete | `FUN_005bb8c5`: `FUN_005bf4c8(1, 1)` |
| 3 | `+0x4c0` (`FUN_005bc4a3`, byte must be 1) | disabled | `FUN_005bb959` |

These three loops and the loader are the only readers of the vectors. **[sure]** After the list
the loader reads the current, starting and highest epochs (`+0x4e4`, `+0x4e8`, `+0x4ec`, as in
§4.5), then one word per epoch node (`FUN_005bda10`, node `i` at `tree+8+i×0x54`): the
node's **advancement counter** (`node+0x48`, §4.5), which it also queues as an (epoch id,
counter) pair in `+0x4d0`, clearing `node+0x50`. Last, it inserts the epoch ids 0..current at
the front of the researched vector, in ascending order. **[sure]**

`+0x4f0` is the **wonder epoch gap**: a wonder is available only at the highest epoch or once
`current − starting ≥ +0x4f0` (`EETechTreeNode::IsAvailable` 005bef72, §4.5); case 0x12 of the
tree-attribute effect (`FUN_005ba67e`) changes it. **[sure]** Saved with the tree as one word.

**At game start** each player's tree gets `FUN_005bc173(from_file, research)`. Setup calls it
from `FUN_0052f327` (players created) and `FUN_0052da13` with `from_file = DAT_00918e98`,
which is set while a scenario, campaign scenario or saved game is being set up
(`FUN_004ceb70` for game kinds 1, 2, 4 in `DAT_00918bf4`; `EESaveLoad_cpp_00540d3b`)
**[likely]**, and `research` = 1. A player without a stored tree first takes the starting and
highest epoch from the game settings (`FUN_005bc8f6`). The steps, in order: **[sure]**

1. With `from_file`, disabled techs (`FUN_005bb959`): every id in `+0x4c0` is disabled
   (`FUN_005bf3b3(1, 1)`), which also disables, recursively, every tech naming it as one of its
   four prerequisites; then every `editor_only` tech (disabled when its node is built,
   `FUN_005bec77`) **not** in the vector is enabled (`FUN_005bf3b3(0, 1)`), which also enables its prerequisites. So a stored
   tree is authoritative for the disabled bits; an empty vector enables all scenery.
2. `FUN_005bc8d9(start, highest)` and `FUN_005bc54d(start)`: research epochs below the start
   and every tech in them (node slot 6, no cost, effects run), research the starting epoch
   itself, then every kind-7 tech of the starting epoch. Each epoch is first reset by
   `ResetNodes` (005bdcaa), §4.7.
3. With `research`, `FUN_005bb8c5`: first every obsolete id is made obsolete (`FUN_005bf4c8`,
   which runs the node's obsolete event, nothing in the shipped data); then every id in the
   researched vector, epochs 0..current first, then the stored techs in file order, is marked
   available (`node+6`) and researched through node slot 6 (`EETechTreeNode::virtual_6`), so
   the research events and their effects run. Not through `EETechTree::virtual_4`: nothing
   counts toward the next epoch. Slot 6 (005bf335) does nothing for a researched, disabled,
   kind 3 or 5 tech.
4. The queued `+0x4d0` pairs overwrite each epoch's advancement counter (undoing anything the
   replays touched); every epoch node is refreshed (`FUN_005bdcfe`) and `node+0x50` set; the UI
   is refreshed (`FUN_005bc95a`).

Waterloo's 8, 8, 8 therefore means: in the Napoleonic epoch now, started there, may go no
further. The editor's reload (`FUN_0055a781`) saves and reloads the tree and calls
`FUN_005bc173(1, !flag)`. **[sure]**

**The user's data** (all 629 player slots of the 37 campaign scenarios, 17 each, carry a tree;
counted with a throwaway reader): every tree lists exactly one epoch as researched, the
starting epoch, and no epoch obsolete or disabled; 17,609 researched flags (in all 629 trees),
23,366 obsolete (229 trees), 59,050 disabled (455 trees); the gap word is 2 in 408 trees and 1 in
221; 153 trees store a non-zero advancement counter. The epochs are mostly 0/0/13 (390 slots,
the unused ones), else equal (e.g. 3/3/3 ×42, 8/8/8 ×15) or 9/9/13 (×13). **[sure]**

For the port: build the tree with the settings' epochs, apply the disabled vector, replay the
starting epoch, then the obsolete and researched vectors with effects, then the stored
counters. Bound the prerequisite propagation of step 1 with an explicit stack, not recursion.

---


The port (`World::apply_disabled_techs`, `tech_disabled`; `scenario::players::Player::tech_states`)
applies the disabled list in the live game. Each listed tech is disabled, and every tech that
needs one, until nothing changes. The player's editor-only techs are then open, and
availability respects both. The app now starts each scenario player from its file, as the
campaigns test always did: diplomacy (stance 1 is war), stockpile and epoch. It used to set
every player at war with every other and leave the stockpiles and epochs unset. The researched
list holds only the starting epoch in every campaign, which setting the epoch covers. The
obsolete list is applied after the disabled list (`World::apply_obsolete_techs`): each listed
tech becomes unavailable on its own, and what needs it is untouched. Disabled sets are saved and checksummed (save version 19).

**Disabling and enabling** (`EETechTreeNode::SetDisabled` 005bf3b3) **[sure]**. `SetDisabled(value,
propagate)` does nothing when `node+0x1e` already equals `value`. Otherwise, with `propagate`
and a node id other than 0, it collects every tech id above 14 (`CollectAllEpochTechIds`
005bbad8) and, disabling, calls itself with (1, 1) on every other node naming this id among its
four prerequisites (record `+0x5c..+0x68`); enabling, it calls itself with (0, 1) on every
other node this one names. It sets its own flag last. So enabling a tech enables what it
needs, stopping at a node already enabled. `ApplyStoredDisabled` (005bb959) disables each
stored id with propagation, then enables, with propagation, every editor-only tech (record
`+0x7f`) not in the stored list, walking that list backwards. A trigger's "enable tech"
(`EESMEffect::Execute` 005ad29b, kind 5 with `+0x191`) calls `SetDisabled(0, 0)` without
propagation after `ResetState` (005bf31e: clears `+5`, sets every prerequisite bit `+0x1c` to
0x1f, marks it available) and opening its epochs (start 0, end 14). The port holds the flag per
player (`World::set_tech_disabled`, `crate::tech_tree`), and editor-only techs keep it in their
flag alone until a stored tree is applied, which turns it into bits.

**Obsolete** is node slot 2 (005bf028, missed by the export; read from the bytes): `node+5`, or
the node's end epoch (`+0x18`) below the current one (`+0x4e4`). The port keeps `node+5` in its
own bit set (`World::obsolete`, save version 88), apart from the disabled bits it was folded into
before, and `World::tech_obsolete` answers slot 2.

### 4.6.1 The tree's walk, its save and its checksum entry **[sure unless marked]**

Both `SaveState` (005bc632) and `AddChecksum` (005bbb15) walk the same list:
`CollectAllEpochTechIds` (each epoch's node ids above 14, in the order its nodes were built,
which is the order of the tech records after the epoch record in `dbtechtree.dat`,
`FUN_005bd6a8` building them one by one with `Build` 005bec77 **[likely: that Build appends]**),
then the 14 epoch ids, read from each epoch node's data (`tree+0x10+i×0x54`, then `+0x4c`).
The port keeps each record's place in the file (`Tech::file_order`) for this walk
(`tech_tree::walk_order`).

**SaveState** writes: the word 14; the wonder gap (`+0x4f0`); the entry count; per entry the id
and the three `GetTechStates` bytes (researched, obsolete, disabled); the current, starting and
highest epochs; and each epoch's advancement counter (`FUN_005bdf13`, `node+0x48`). An entry
with no state set is dropped, and so is one that is researched but in an epoch below the start
and neither obsolete nor disabled, the epoch taken as the id itself for 0..13 and else
`id / 1000 − 1` (C division). The port writes the same bytes (`World::saved_tree`).

**AddChecksum** sums `id × (researched + 2 × obsolete) × weight` over the walk, the weight 14
for the first id and one more for each next, in 32-bit wrapping arithmetic, and adds the total
as the `ESChecksum` entry "EETechTree". `EEPlayer`'s checksum (005568b6) calls it before its own
"EEPlayer" entry (the seven words `+0xaf0..+0xb08` plus `+0xb10`). It feeds **only the saved
game's checksum**: `FUN_0054020b` computes the `ESChecksum` when a game is saved, and
`ReportChecksumComparison` (0053bb63) recomputes it when a game is loaded or set up ("Game
state checksum = %u", "wrong checksum") and compares it with the file's. It is not in the
lockstep sum (`notes/parity.md` 2), and the lobby compares only the content checksum of the
game's files (`notes/network_transport.md` 6). The port computes it
(`World::tech_tree_checksum`) for a saved game written in the original's format, and never adds
it to `World::original_checksum`.
### 4.6.2 A trigger's technology effect **[sure]**

Player effect kind 5 (`EESMEffect::Execute` 005ad29b) acts on the tech `+0x10c` for each player
by its mode byte `+0x191` (the editor's two radio buttons, `+0x88` for 1 and `+0x8c` for 0,
`FUN_0057b30c`; 1 by default, `FUN_005ad1b9`):

- **0, take it away.** When the tech makes an object (record `+0x7c`),
  `ReplaceProductionInPlayerBuildings` (0062f0e8, with 100000) walks the player's living units on
  its list (006363cd, so a building made anew earlier in the tick keeps its queue as it was copied)
  and has each drop the object's class's tech (`class+0x4e0`) from its production
  (`FUN_005f16fd`): the current item set to none with its progress `+0x27c` cleared, and every
  queued copy erased, back to front. Nothing is refunded. Then tree slot 2
  (`MakeObsolete` 005bc3de) obsoletes it: an epoch only while it is ahead of the current one
  (`EETechTreeEpoch::MakeObsolete` 005bdbac), a tech through `SetObsolete(1, 0)` (005bf4c8).
- **1 on an epoch** (id below 14): when the highest epoch is lower, `SetEpochsFromSettings`
  (005bc8f6) is called with the tree's own start and the epoch, which raises the highest and
  also sets the current epoch back to the start (and reports statistic 12). Then the epoch's
  node is reset (`ResetState` 005bf31e: `+5` cleared, `+6` set), so it is available
  (`EETechTreeEpoch::IsAvailable` 005bd994 asks only `+6`, slot 2 and `+4`) whatever its count.
  Nothing is researched.
- **1 on a tech**: `ResetState` (every prerequisite bit `+0x1c` = 0x1f, available), the node's
  epochs opened to 0 and 14 (`+0x14`, `+0x18`), `SetDisabled(0, 0)` (no propagation),
  `SetObsolete(0, 0)`, the class media referenced, the wonder gap `+0x4f0` set to 0 for a wonder,
  then tree slot 4 (`ResearchTech` 005bc4b6): the epoch's `Research` (005bde0f) hands a tech id
  to its node's slot 6 (`MarkResearched` 005bf335), and when that returns 0 (researched now) or 2
  (researched before) a counting tech counts toward the epoch after the current one
  (`CountTowardAdvance` 005bd9b8). Slot 6 refuses kinds 3 and 5, so a power is not granted.

The port: `World::trigger_tech` (`game::tech_triggers`), with a per-player "opened" bit for a
reset node (`World::opened`, saved and hashed, save version 119): an opened tech ignores its
epochs and prerequisites in `available` and is never obsolete by its end epoch; an opened epoch
is available above the current one within the highest. The port granted the tech in both modes
before. The stored tree does not save a node's epochs or reset (`SaveState` 005bc632 writes only
the three flags), so the original loses an opening across its own save **[sure for the format]**.

### 4.7 Late starts, the highest epoch and wonders

**Node lists.** An epoch's node list holds the techs by id, not by the record's epoch field:
`EETechTree::virtual_2` (005bc3de) and `SatisfyPrerequisite` (005bc440) send id `n` to epoch
`n / 1000 − 1` (an epoch's own id, below 14, to itself), and the epoch indexes its nodes by
`n − base` (`+0x44`). In the user's data 42 of the 666 techs carry a record epoch other than
their id range's (12030 is in epoch 11's list with record epoch 12). **[sure]** The node's own epoch (`+0x14`),
which availability compares, is made from the id too (`EETechTreeNode::Build` 005bec77), so such
a tech opens in its id's epoch, for people and computer players alike: the Hammer Drilling Rigs
(10066) in epoch 9, not their record's 10. **[sure]** (`game::techs::node_epoch`; the port
compared the record's field until 2026-12-20.)

**Replaying the start** (`ResearchStartingEpochs` 005bc54d, `this` lost in the decompilation
for the per-epoch calls): for a start of 0, epoch 0 is reset and researched itself; for a later
start, for each `e` from 1 to the start, epoch `e − 1` is reset and researched with all its
nodes (`ResearchAll` 005bdd8a: `ResearchSelf`, then node slot 6 on every node in id order), and
at `e` = start the starting epoch is reset and researched itself. Then `ResearchTechsOfKind(7)`
(005bddbd) researches every kind-7 node. **[likely: which epoch each call acts on is read from
the loop's shape and the notes' "below the start"; the kind-7 pass taken as the starting
epoch's]** Kind 7 is the upgrade lines in the user's data (145 techs: the Maceman, Phalanx and
Long Bow upgrades), so a late start fields the starting epoch's units. **[sure for the data]**

- `ResetNodes` (005bdcaa) clears the epoch's obsolete flag, sets its advancement counter
  (`+0x48`) to the requirement (`+0x40`), marks it available, and resets every node its slot 2
  does not call obsolete (`ResetState` 005bf31e: all five prerequisite bits, available).
  **[sure]**
- `ResearchSelf` (005bddf9) marks the epoch available and calls `Research` (005bde0f), which
  does nothing for a researched epoch or one past the highest (`+0x4ec`); otherwise it marks it
  researched, satisfies its nodes' epoch bit, runs its event, sets the current epoch, obsoletes
  passed nodes and refreshes. **[sure]**
- Node slot 6 (`MarkResearched` 005bf335) researches a node only if its id is in 1000..14999, its
  kind is not 3 or 5, it is not disabled, not researched and available; it runs the event and
  does not count toward the next epoch. **[sure]** Since every replayed node was just reset,
  prerequisites never stop it.

`AdvanceToEpoch` (005bc893) sets the current epoch to a later one and replays up to it the same
way; `AdvanceOneEpoch` (005bc15d) does so for the next epoch unless it passes the highest. The
first runs for the epoch cheat (00520f3e), the second for the `IncrementEpic` message
(004b7c49). `SetEpochsFromSettings` (005bc8f6) sets the starting, highest and current epochs
without researching anything. **[sure]**

**The highest epoch.** The tree's constructor (005bb2ed) sets highest 13, gap 1, current and
start 0. An epoch past the highest is never made available (`CountTowardAdvance` 005bd9b8 and
`RefreshAvailability` 005bdcfe both test `epoch id <= +0x4ec`) nor researched (005bde0f), and the
counter of an epoch past it is not advanced. **[sure]**

**Wonders.** `IsAvailable` (005bef72) adds for kind 4: the current epoch equals the highest, or
`current − starting ≥ gap` (`+0x4f0`), compared signed. **[sure]** `GetCost` (005be8b4)
multiplies a kind-4 node's factor by `1 + k × (current − node epoch)` when its epoch is not 0,
before the bonus-set factor; `k` is record 0x50 of a 28-byte table, `dbworld` row 80 (0.1 in
the user's install). **[likely: the table read as dbworld by its record size and value]** The
node's own cost comes from a per-producer table when the producer has one **[gap: that table
is not read]**.

**In the port** (`game::epochs`): `World::start_epochs` replays a start as above and stores the
starting and highest epochs; `mark_researched` is node slot 6; `available` refuses an epoch past
the highest and applies the wonder rule; `price` applies the wonder's growth
(`Tables::wonder_epoch_factor`). `game::original` sets a stored tree up in `SetUpAtGameStart`'s
order: disabled list, replay, obsolete list, epochs 0 to the stored current one, researched list
through slot 6, then the stored gap and counters, which `scenario::players::Tree` now reads.
Because the replay researches what the stored lists repeat, the campaigns' saved games now
grant 468 stored techs rather than every researched flag. The highest epochs and gaps are saved
(version 51) and checksummed. The app's starts call `set_epochs_from_settings`
and `start_epochs` (`crates/app/src/sim.rs`). **[gap: a replayed epoch's node prerequisite
resets are not modelled in `available`, which still tests a starting epoch's prerequisites; a
trigger's reset is (§4.6.2)]**

## 5. How a researched tech applies

### 5.1 Completion **[sure]**

`EETechTree::virtual_4(id)` → `FUN_005bde0f` → node slot 6 (`EETechTreeNode::virtual_6`): for
ids 1000..14999 of kind other than 3 and 5, set researched (`node+4`), run the tech's
`research_event` with `FUN_005ba072(event, player index, tech id, player)`, refresh the tree.
`FUN_005ba072` runs the event's effects **in list order** through `FUN_005ba0d2`.

### 5.2 Effect kinds **[sure unless marked]**

| Kind | Count | Does | Function |
| --- | ---: | --- | --- |
| 1 | 100 | install a new command button on a tech node and on the object's class | `FUN_005ba2b8` |
| 2 | 101 | change a stat (§5.3) | `FUN_005ba67e` |
| 4 | 1 | not handled (returns 3) | |
| 6 | 122 | replace the object's graphic for the player, and on existing units | `FUN_005ba3d6` |
| 7 | 0 | `FUN_004f43a5`, unused by the data | |
| 8 | 330 | mark tech `tech_id` as a satisfied prerequisite (`FUN_005bdc72` → `FUN_005bf283`), i.e. unlock it | `FUN_005baf56` |
| 9 | 163 | obsolete tech `tech_id` (runs its obsolete event once) | `FUN_005baf21` → `FUN_005bdbac` |
| 10 | 2 | research tech `tech_id` at once, free | `FUN_005baedd` |
| 11 | 0 | play a sound (`game::tech_sound`: the world records it, the interface plays it) | `FUN_005baebf` |
| 12..14 | 5 | set a graphic at player tech tree `+0x4f4` (UI) **[likely]** | `FUN_005ba383` |
| 15..18, 20, 21 | 70 | replace one of the object's sounds | `FUN_005ba4a8` |
| 19 | 157 | **convert** every unit of `object` to `target_object` and make new ones of the new kind (upgrade lines) | `FUN_005ba59d` |
| 22 | 3 | nothing | |

Kind 19 runs only in a live game (`DAT_008af394` set, not the editor). First the levels the player
bought of the old class are applied to the new one too, on top of its own
(`EEUnitClassUpgrade::Apply_00627855`, read in the disassembly: the old stats' levels at `+4`, the
new stats' record), so an upgraded Clubman's attack stays bought through its line **[sure]**
(`World::inherit_levels`). Then what the player's
buildings are making or have queued of the old object's tech becomes the new object's
(`ReplaceProductionInPlayerBuildings` 0062f0e8, over the living units of the classes the old tech
names as its producers; `FUN_005f16fd` changes the tech in production and each queued copy, keeping
the time left and what was paid), whether or not a unit of it stands **[sure]**
(`World::replace_in_production`). Then, when the player lists one, `FUN_00555e0b` redirects
the class, and `FUN_0062f192` replaces each live unit of the old class. Only units heading a chain or in none are
replaced; a gate's head rebuilds its other parts (`notes/actions.md` 7.1). The new unit's health is
the old share (`hp / max`, stored as `f32`) times the new maximum, rounded to the nearest, at
least 1 (not up, as attribute 6 rescales).

**Kind 8** passes the effect's `tech_id` and the researched tech's id to the tree
(`TechEffectSatisfyPrerequisite` 005baf56 → `EETechTreeEpoch::SatisfyPrerequisite_005bdc72` →
`EETechTreeNode::SatisfyPrerequisite` 005bf283), which sets the bit of whichever of the named
node's four prerequisites equals the researched id (bit 1 for an epoch id); all five bits make
the node available and fire event 0x7d1, which is no event **[sure]**. A pass over the user's
data (a throwaway reader): 312 kind 8 effects, every one naming a tech whose prerequisites
include the researching tech, and every prerequisite of every tech has its kind 8 **[sure for
the data]**. So testing the prerequisites as researched, as the port does, gives the same
availability. The port keeps the bits anyway, for the moment a node is made available, which
statistic 22 counts (`game::tech_nodes`, `notes/players.md` 8).

**Kind 9** (`TechEffectObsoleteTech` 005baf21 → `EETechTreeEpoch::MakeObsolete_005bdbac`):
for an epoch id, the epoch node is made obsolete once, only while it is above the current
epoch, running its obsolete event; for a tech, `EETechTreeNode::SetObsolete(1, 0)`: the node
`+5` flag and, the first time, its obsolete event (none in the data, §4.5). With the second
argument 0 it also tells the interface about the node's object when `FUN_005bf041` and node
`+0x1f` hold (`EETechTree_cpp_005bc148`, `FUN_0055c0a2`) **[gap: those two]**. The data's 156
kind 9 effects are upgrade lines retiring what they replace: tech 3080 obsoletes the Clubman's
1073, 4061 three techs at once **[sure]**. The port (`World::obsolete_tech`) marks the tech
obsolete for the player in the same set a scenario's obsolete list fills, so it is saved and
checksummed and nothing that needs it is touched; before, the old units stayed trainable.

### 5.3 Attribute changes (kind 2) **[sure]**

**Targets.** If `object` names an existing class, only that class; otherwise every class in
`unit_set` (`EEUnitClass_cpp_00620f1e`). Each target's per-player stats (§2.1) are changed.
Attributes 23, 38 and 39 act on the player instead and ignore the targets.

**Amounts.** Exactly one of the three values applies, in this order:

| Value set | Float stat (`FUN_005b9e98`) | Int stat (`FUN_005b9ee6`) |
| --- | --- | --- |
| `add` ≠ 0 | `current + add` | `current + trunc(add)` |
| else `multiply` ≠ 0 | `current + base × multiply` | `current + trunc(base × multiply + 0.0001)` |
| else `set` ≠ 0 | `set` | `trunc(set)` |
| none | 0 | 0 |

`base` is the **class's original value**, so multipliers are fractions of the base and stack
additively: two "+15% HP" techs give +30%, not +32.25%. `set` is 0 in every shipped effect.

| Attr | Stat | Kind | Note |
| ---: | --- | --- | --- |
| 1 | attack `0xd8` | float | |
| 2 | reload `0x138` | int | |
| 3 | range `0x9c` | float | `FUN_0062814d` also recomputes a derived value |
| 4 | line of sight `0xa4` | float | unstamps and restamps sight of every unit of the class |
| 5 | area effect `0xa0` | float | |
| 6 | max HP `0x144` | int | base is `trunc((1 + variant unit-set factor) × class HP)`; minimum 1; every live unit's HP is rescaled `ceil(hp × new / old)` (players' units and the global list) |
| 9 | speed `0xac` | float | `FUN_00628051` rescales the derived speeds |
| 10 | flight time `0x130` | int | live units' remaining flight time rescaled likewise |
| 11 | `0xdc` | float | base from dbobjects `0x1c0` (unnamed) |
| 16..21 | armour 0..5 `0xe0..0xf4` | float | |
| 23 | player pop cap `+0xb20` | int | `+= trunc(add)` |
| 26..29 | gather wood, stone, gold, iron `0x110..0x11c` | int | own helper `FUN_005baf8f`: `+ trunc(add)`, else `+ trunc(base × m)` with **no** 0.0001 (disassembly 005bafcf), else `= trunc(set)`; negative multipliers shorten the time |
| 31..33 | gather food owned, unowned, other `0x120..0x128` | int | as 26..29; 30 is not handled (returns 9) |
| 36 / 37 | flag `0x15f` / `0x15e` | | set to 1 |
| 38 | player `+0xa38` | | `= multiply` (0.25 in effect 937) |
| 39 | player flag `+0xb40` | | set to 1 |
| 40 | building's area effect id `0xfc` = effect `+0x38` | | for Temple, University, Hospital, Dock; tells live units to refresh **[likely]** |
| 41 | `0x12c` | int | base dbobjects `0x38c` |

Data check: the citizen gathering techs are `multiply` −0.15, −0.12, −0.09, −0.06, −0.05 on unit
set 92 (Citizens) for attributes 26..33; Human Anatomy-style HP techs are `multiply` 1.15 or 0.5
on sets; range techs `add` 1. Attributes in the shipped techs' events, by count: 1 ×9, 3 ×9, 4
×3, 6 ×25, 9 ×12, 23 ×4, 26..29 and 31..33 ×4 or 5 each, 36, 37, 38 and 41 once, 40 ×16; 5, 10
and 11 never **[sure for the data]**.

What the later attributes mean **[sure unless marked]**:

- **36 and 37** are read only by the priest's eligibility test (`EEUCBasicPriest::virtual_55`
  00600381): a target whose class has the priest class's own unit class (`class+0x4b4`, the
  other priests) needs the priest's stats `+0x15f`, and a target whose class answers slot 21
  (a building) needs `+0x15e`. Both start from class `+0x60a`/`+0x60b`, which the class
  constructor clears (part of `EEUnitClass::EEUnitClass`), so priests convert neither until the
  techs **[likely: no other writer of the class bytes was found]**.
- **40** (`FUN_005ba24b`) writes the effect's word `+0x38` (a `dbareaeffect` id, 17..32 in the
  data, now `area_effect` in `schemas/dbeffects.effect.tsv`) into stats `+0xfc`, the first of
  the four area effects `CreateUnitAreaEffects_005f17af` gives each unit (`+0xfc..+0x108`),
  and, outside a scenario's setup, rebuilds the area effects of the player's living units of
  that class: Temples, Universities and the like strengthen their auras.
- **41** changes stats `+0x12c` from class `+0x57c`, which is dbobjects `mana_regeneration`
  (`0x38c`), through the integer rule.
- **38** stores `multiply` at player `+0xa38` and **39** sets player `+0xb40`; both are reset at
  player creation (0055744b and 0055a779). `+0xa38` is the tribute tax, 0.4 until this
  (`DAT_0082d12c`), read only by the diplomacy form (`notes/players.md` 5); nothing reads
  `+0xb40` **[sure]**.
- **11** is hero morale (stats `+0xdc` from class `+0x538`, dbobjects `hero_morale` 0x1c0).

The port (`research::change_power`) applies 5, 10, 11, 36, 37, 40 and 41 to the per-player
class stats, which save version 38 keeps and the world checksum folds in. A change of
flight time rescales what each living unit has left, as hit points (005baa97 to 005babe5); hit
points skip a site still being built (`+0x340`, 005ba96d). The share `left / old × new` is
stored as a float before it is rounded up (005ba976 to 005ba99d). 38 is found from the
techs researched (`World::tribute_tax`); 39 is skipped.

### 5.4 What is per unit **[sure]**

Only current HP (unit `+0x3c`), remaining flight time (`unit+0x30 → +0x28c`), sight stamps and
the graphic of live units are touched directly. Everything else is the shared per-player class
stats, so a unit created later sees the upgrades with no extra work.

### 5.5 Graphics, sounds and buttons (kinds 6, 15 to 21, 1) **[sure unless marked]**

The per-player class stats start the class's media (`InitializeFromClass` 00627942): the button
`+0x64` (class `+0x3e0`, dbobjects `button`), the graphic `+0x68` (class `+0x3dc`), the made
sound `+0x6c` (`sound_0`), the two acknowledgements `+0x74` (`sound_1`, `sound_2`), the two
selections `+0x7c` (`sound_3`, `sound_4`) and death `+0x70` (`sound_5`). A unit's graphic is its
stats' (unit slot 21, 005ec8cb), so its animations, their frames, loop delays and release
frames, and its turrets follow the stats.

- **Kind 6** (`TechEffectReplaceGraphic` 005ba3d6): the effect's `+0x24` resolved
  (`FUN_00406a4f`) goes to the object's stats through `EEPlayer::ReplaceClassGraphic_00555b0d`
  (class below 0x300, `SetGraphic_00627fed`); then each unit of the class in the player's list
  is carried over (`FUN_005f1463`): its frame's share of the animation, `(float)(frame − start)
  / count` stored as a float and clamped to 0..1, times the new animation's count, rounded to
  nearest (ties to even), plus its start, at most its end; turret angles are kept by index
  (count from the loader: `end − start + 1`). The next frame and attached effects it rebuilds
  are presentation.
- **Kinds 15 to 18, 20, 21** (`TechEffectReplaceSound` 005ba4a8): the effect's `+0x30` resolved
  (`FUN_00405a58`) to 15 the first acknowledgement, 20 the second, 16 made, 17 death, 18 the
  first selection, 21 the second (`ReplaceClassSound` 00555a9d, 00555ac5, 00555ae9, 00555b55).
- **Kind 1** (`TechEffectInstallCommand` 005ba2b8): the button `+0x34` goes on the node of tech
  `+0x28` (`EETechTreeNode::SetButton` 005bf53b) and, through `InstallClassCommand_00555b31`, on
  the class the tech makes (`SetButton_006280e9`). In the user's data the epochs move the
  Citizen's (1074) and Female Citizen's (1451) training buttons, among others.

**The latest effect.** Kinds 6 and the sounds first ask `EETechTree::IsLatestEffect_005bc011`.
The tree's setup (005bb475) builds, per class and kind, the list of techs whose research event
carries such an effect on that class, epoch by epoch: each epoch's techs above id 14 in node
order (`CollectTechIds_005bd94c`), then the epoch itself. The test finds the researching tech
and returns false when any later one lies in an epoch below the tree's starting epoch
(`+0x4e8`) and is not disabled (`node+0x1e`), read from the disassembly at 005bc108. So a late
start's replay installs only the last graphic below the start: Waterloo's citizens (Citizen 32,
graphic 54) skip epochs 1 and 3's and take epoch 5's, 282 (the Medieval citizen); Female
Citizens (480) take 591. A start of 0 has no epoch below it.

In the user's data 119 kind 6 effects and 70 sound effects (15 ×17, 17 ×2, 18 ×17, 20 ×17, 21 ×17)
sit in research events, almost all on the epochs (3, 6, 8 and 12 for the Priest, 1, 3, 5 and 9 for
the citizens) **[sure for the data]**.

**The port** (`game::media`): the per-player stats keep the graphic with its animations, the
button and the six sounds; `World::apply_media` runs the three kinds from `research`'s effect
loop, with `latest_effect` scanning the techs in the list's order; the graphics' animations come
from the catalog (`effects::Catalog::graphics`, `animation::load_graphics`). The simulation
reads animations from the stats (`crate::animation`). Saved from version 81 (a flag and the
media when they differ from the class's, the animations restored from the catalog) and the
graphic checksummed. The node's own button is shown through its class (`World::tech_button`)
**[likely]**; the panel does not read it yet **[gap]**. Loading and releasing the media and the
button objects' reference counts (`FUN_00555a56`) are presentation.

---

## 6. Civilization bonuses and upgrades

### 6.1 Civilization bonuses (37 slots) **[likely]**

A civilization power is `(category << 6) | slot`. `FUN_00669ade` looks up the category's unit set
(dbcivilization `0x74`) and the slot's value (`0x78 + 8·(slot−1)`), then `FUN_0066ad2f` visits
every class in that unit set and calls `FUN_00669b64(stats, slot, object, value, player)`. Times
and costs shrink, other stats grow, by a fraction of the **class base**, rounding half up
(`trunc(base × value + 0.5)`, `DAT_00824ad0 = 0.5`, read from the disassembly):

| Slot | Effect |
| ---: | --- |
| 1 | attack += base × v (at least 1), and nothing for a class whose base attack is 0 (case 1 tests class `+0x510`) |
| 2 | hit points (`FUN_00638c1b`): the maximum grows by the stored `base × v`, `v` first multiplied by the game variant's factor for the class plus 1 (0066a078, `notes/players.md`), rounded to even; then, outside a load, each living unit of the class not waiting to begin (slot 22) has its hit points times `(base × v + old) / old` (stored as a float) rounded to even, at least 1, not held to the maximum (`EEHitPointUpgrader::Apply` 00638cbf, `World::upgrade_hit_points`) |
| 3 | reload −= |
| 4 | each of the six armours += `trunc(base × v + 0.5)`, at least 1 whatever the base (`0x0066a00d`: `cmp eax, 1`, `jge`) |
| 5 | range += and LOS += (each at least 1), restamping sight |
| 6 | speed += |
| 7 | flight time += (at least 1) |
| 8 | area effect += |
| 9 | food unowned and food owned times −= (not for class 0x16) |
| 10 / 11 / 12 / 13 / 14 | wood / gold / food other / stone / iron time −= |
| 15 | build/train time multiplier ×= (1 − v) |
| 16 | player `+0xa34` ×= v |
| 17 | food owned time −= (class 0x16 only: fishing boats) |
| 18 | repair rate += (at least 1) |
| 19 | stats `0x84` += base × v |
| 20 | player `+0xa3c` += v |
| 21 | population cap `+0xb1c` += trunc(slot 31 × v + 0.5): a person's cap, but a computer player's population target `+0xccc` (004311b9), which is 0 until its think computes it. The first think picks the nation (0043f9a4) before that (0043fa98), so the nations with this power (Assyrian Empire, Byzantine Rome, China, Ottoman Empire, Russia, United States) add nothing to a computer player's cap **[sure]** (`World::power_population_cap`) |
| 23 | cost multiplier ×= (1 − v) |

The switch has no case for the other slot numbers; the shipped categories may still name them.
When the bonuses are applied relative to game start (before or after starting units exist) was not
traced. **[gap]**

**A civilization's powers** **[sure for the format]**: each civilization is a file
(`Data\Civilizations\*.civ`, 21 in the user's install, one per premade civilization):
little-endian, a `u32` length and the name, a `u32` count and that many `u32` power codes, and
nothing after. `dbpremadecivs`' checksum sums the count, the codes and the name's characters
(`FUN_0066987e`). The port reads them and the categories (`game::civilization`) and applies a
player's powers to its
classes' stats (`World::apply_civilization`) for slots 1 to 6, 9 to 14, 15 (the time to make
the class) and 23 (its price), at game start. A
scenario keeps each player's civilization in its record (`FUN_00521b50`, notes on the players
format, item 15): the power codes, two words, two flags and the name. The port gives each
player the powers its record keeps, and a player whose record keeps none the civilization file
of its civilization's name (ignoring case). In Waterloo the two French players keep 21 powers
each. Every slot of the table is now ported, slot 9's fishing-boat exception and slot 17
included; slot 7 adds `max(trunc(base × v + 0.5), 1)` ms of flight time
(`civilization::flight_share`), to the stat alone (a tech's also rescales what is left).

**What a category number names** **[sure]**. The manager's loader (`FUN_00669292`) reads every
`dbcivilization` record and appends (`FUN_00669263`) only those whose `index` is positive, in
file order, into an array of 35 (count at `+0x3904`). A power's category is a position in that
array, not a record's `index`: the shipped table's empty records 0 and 13 are skipped, so
category 0 is "Civ - General" (index 1, slot 21 the population share 0.15, every premade
civilization's power 0x15) and category 24 is "Civ - Economy" (index 26, slot 12 other food
0.2, China's and Byzantine Rome's 0x60c). Before 2026-11-27 the port put each record at its
`index`, which shifted every category by one or two and left 0x15 on an empty record. Codes are
16-bit words: `SplitAttribute` (00669a6a) takes `(code & 0xffff) >> 6` and `code & 0x3f`.

**A player's civilization record** (`EECivilization`, at `EEPlayer+0x468`; ported as
`game::civilization_record`) **[sure]**: the bought codes (vector `+4`), the population codes
held back (vector `+0x10`), points available `+0x34` and earned `+0x38`, a flag `+0x3c` that
`AddPoints` (00521b3f, both counters) clears and a flag `+0x3d` that `Buy` and `SetName` clear;
the constructor (0052198c) sets both flags and zeroes the points.

- **Price** (`CanAfford` 005219f8): `round(cost × 100.0)` of the slot's second float (`fistp`,
  ties to even, 00521acb) plus the category's `+0x70` times the codes already in that category
  (00669557) in a given list or the civilization's own. Affordable when the price is at most the
  points available, compared **unsigned**, or whenever `DAT_00918c22` (set from the game
  settings) is clear. `CanAffordAll` (00521a57) checks a list pick by pick against the points
  available alone, each priced against the list's earlier codes, never subtracting.
- **Buy** (00521c4b): with the charge flag, an unaffordable code is refused, otherwise the price
  is subtracted and the code kept; then the power is applied (its result ignored). Without the
  flag the code is applied and not kept. `AddUpgrades` (00521c9c) buys a list until a refusal.
  A premade civilization is loaded (`FUN_00668465`) by setting both counters to 0,
  naming it, and for each code raising both counters by its price and buying it, then setting the
  points available to 0. Its `Buy` applies each power to the player's classes there and then (after
  `FUN_0042c5ca` and `+0x49c = +0x4a0`); the game setup applies them again through `Reapply`
  **[likely: the classes are rebuilt between]**. The port's app loads each player's powers this
  way (`Record::premade`) and applies them once, at setup (`World::set_up_civilization`:
  `Reapply`, then `ApplyDeferred` after the population limit).
- **At setup** `Reapply` (00521d1a) applies every code but the population share (slot 21),
  which it holds back; `EEWorld::SetUpGame` (0052e7c8) applies those (`ApplyDeferred` 00521da5)
  after the limit and the players exist. Either returns 13 at the first code that names no
  category held.
- **A later limit change** (`EEWorld::SetPopulationLimit` 005311af) zeroes every player's
  `+0xb1c` and calls 00521cd2 for each player's civilization, which applies its slot-21 codes
  to **player 0**, nature: the disassembly pushes 0 (00521d04), its `this` the player's
  civilization `player+0x468` (005311cf). So a limit set after the setup leaves the players
  without their population shares, though with their techs' `+0xb20`; the team bonus is then
  applied again (`ApplyTeamPopulationBonus_0052d3fe`) **[sure]**. The limit is only stored
  (`FUN_0053ba3c`): the even share `+0xd4` is recomputed only when the player count is set
  (`RTSWorld::SetPlayerCount` 0053ba28 → `virtual_1` 0053b728), so the original's share stays the
  old one until then, where the port derives it from the limit **[gap]**. The editor's only
  callers are its settings (`FUN_005688b9`, under `DAT_00918374`) and the default scenario's
  load (`LoadDefaultScenarioIntoWorld_0065f6cd`, which sets the player count, 005311f1, the same
  passes). The port: `World::change_population_limit` (the app's editor edits the file's bytes
  and builds each played world afresh, so nothing calls it in play); the app sets the limit
  before it applies the powers, as the setup does.
- **The manager's lists**: `ForEachAttributeLevel` (0066998e) visits slots 1..37 of a category
  below 35; `ForEachUpgrade` (0066996b) walks categories 0..34; `GetUpgrades` (00669a90)
  collects all 1295 codes.

### 6.2 Unit upgrades (dbupgrade) **[sure unless marked]**

Upgrades are **per player and per class**: the levels live in an `EEUnitClassImprovement`
(vtable 00833a54) embedded at `+0x4` of the player's `EEUnitClassUpgrade` for that class (§2.1),
so every unit of the class, living or future, shares them. Its 16 counters (`S+0x8 + 4·stat`)
start at **1** (= no upgrade); `S+0x48` counts **points used** (`FUN_00626676`, 00627765).

**Where the data comes from.** `FUN_004d67ce` loads each dbupgrade record whose `id` (`0xe0`) is
not negative into an `EEUpgrade` (0x88 bytes) at `DAT_008d202c[position]`; the class constructor
puts `DAT_008d202c[dbobjects 0x238]` at class `+0x410`. 400 of 724 classes use record 0, whose
fractions are all zero, so nothing about them is buyable; a class whose `+0x410` is null is
skipped everywhere. `EEUpgrade+4+8·stat` is the stat's cost fraction, `+8+8·stat` its increase
fraction, `+0x84` the per-stat maximum (record `0xd8`: 2 for nearly every record).

**Stats** (`FUN_00626834` base on the class, `FUN_00627078` target in the per-player stats,
dbupgrade increase/cost offsets). The message, the UI buttons (`+0x118`, assigned by the status
box `FUN_00654244` and its siblings from what the class has) and the levels all use this index:

| Stat | Base (class) | Changes (stats) | Increase / cost | Minimum step | Weight |
| ---: | --- | --- | --- | --- | ---: |
| 0 | area effect `+0x424` | `+0xa0` | `0x94` / `0xd0` | 0.1 | 2 |
| 1 | attack `+0x510` | `+0xd8` | `0x64` / `0x9c` | 1.0 | 2 |
| 2..7 | armour vs. arrow, gun, laser, missile, pierce, shock | `+0xe4`,`+0xec`,`+0xf0`,`+0xf4`,`+0xe8`,`+0xe0` | `0x78`,`0x80`,`0x84`,`0x88`,`0x7c`,`0x74` / `0xb0`,`0xb8`,`0xbc`,`0xc0`,`0xb4`,`0xac` | 1.0 | 1 |
| 8 | flight time `+0x534`, or mana max `+0x580` when no flight time | `+0x130` / `+0x148` (int) | `0x8c` / `0xc4` | 1 | 2 |
| 9 | maximum hit points `+0x55c` | `+0x144` (int, kept ≥ 1) | `0x68` / `0xa0` | 1 | 2 |
| 10 | hero morale `+0x538` | `+0xdc` | `0x90` / `0xc8` (all zero) | 1.0 | 2 |
| 11 | range `+0x420` | `+0x9c` and line of sight `+0xa4` | `0x70` / `0xa8` | 1.0 | 2 |
| 12 | repair rate | `+0x140` | never: its fraction reads as 0 | — | 2 |
| 14 | maximum speed `+0x430` | `+0xac` and derived speeds (`FUN_00628051`) | `0x6c` / `0xa4` | 0.05 | 2 |
| 15 | transport capacity `+0x54c` (dbobjects `0x1b0`; `notes/command_panel.md` 8) | `+0x14c` (int) | `0x98` / `0xd4` (all zero) | 1 | 2 |

The port raises stat 8's flight time when the class's base has one and its maximum mana
otherwise (`upgrades::raise_stat`), as the table says. Stat 13 does nothing. The record holds
the armours in another order than the stats: shock, arrow, pierce, gun, laser, missile (0x74 to
0x88, and 0xac to 0xc0), as `LoadUpgrades` copies them (004d6863 to 004d6936, the record at
`ebp-0xf8`). Until 2026-12-22 the port gave stats 3 to 6 each the field before its own, so a
tank whose gun armour can be raised offered none, and a computer player's group drew once less
for it (the emulator's hunt, seed 20005).

**The step** (`FUN_00626fb0`, `FUN_00627030`, `FUN_00626ff3`): `fraction` is the increase
fraction, or 0.1 when it is 0.0; `step = base × fraction`. Float stats add `max(step, minimum)`
per level (minimums from `.rdata`: `DAT_008254f0` 0.1, `DAT_00825508` 0.05, else 1.0); integer
stats add `max(trunc(step), 1)`. A removed level subtracts the same step (`DAT_00827b3c` = −1).
Steps come from the **class base**, not the current value, so levels add linearly and do not
compound with tech or civilization changes. Range also sets the derived value `+0xc0`
(`FUN_0062814d`); speed rescales the derived speeds by `new / base`.

**Buyable** (`FUN_00555575`, with the queue; `FUN_00555954` without it): the class has a tech
(`+0x4e0 != 100000`); `stat != 12` and its increase fraction `> 0` (a zero fraction means "not
offered", although the step would use 0.1); the class has the stat (`FUN_006266b5`: a flag byte
`+0x5ea..+0x5f1` for area effect and the armours, base `> 0` for the others); `points used + the
queued stats' weights + this stat's weight <= dbworld row 47 integer` (`DAT_00917bb8+0x534` =
10: **ten points per class**, an armour level costs 1, any other 2, `FUN_00626f9a`); and
`level + queued count of this stat <= maximum` (so with maximum 2, two purchases, to level 3);
finally the player can pay (`FUN_00555a06`). Failures post text 0x274c or 0x273a to the local
player. `ClassHasUpgradeStat` reads the base class: flag bytes `+0x5ea` (area effect), `+0x5eb`
(repair), `+0x5ec..+0x5f1` (armours 7, 6, 2, 4, 3, 5), attack `+0x510 > 0`, flight time
`+0x534` or mana `+0x580` above 0 for stat 8, hit points `+0x55c`, morale `+0x538`, range
`+0x420 > 1.0`, speed `+0x430 > 0`, transport room `+0x54c`; stat 13 never. `CanStartUpgrade`,
asked by `StartNextUpgrade` (0055a5cc) before it sets the head's timer, repeats the tests
against the points of the bought levels alone (`+0x48`) and the stat's current level
(`FUN_00626954`); when it fails the timer stays 0 and the head is asked again next tick. The
port: `upgrades::class_has_stat`, `World::improvable` and `start_upgrade` (2026-11-28). The queue
is a vector with no limit of its own, so only the ten points bound it: ten levels of weight 1 can
wait at once (the port's held four until 2026-12-12). The person's refused purchase plays 0x208
and shows 0x274c, or 0x273a when only the price stops it (`main.rs`, `buy_level`).

**Price** (`EEPlayer::virtual_44` 0055bf4a, from the disassembly): for each resource 2..6,
`trunc(tech_cost(resource) × cost_fraction × L + 0.0001)` (`DAT_00827ac0`), where the tech is the
class's own (`+0x4e0`, `vtable+0xc` with factor 1.0, so the player's own price for the unit:
the civilization's cut (`stats+0x90`), the wonder's and the variant's factors, truncated; the
port took the record's cost until 2026-12-20; `L × cost_fraction` is stored as a float) and `L = level + queued count` before this
purchase (`FUN_00556b41`): the first level costs `1 × fraction` of the unit, the second
`2 × fraction`. Each amount passes through player slot 27 (`+0x6c`) and is taken by slot 46.
**Refund** (`EEPlayer::RefundUpgrade` 0055473f, slot 16) gives back the same formula with `L`
computed after the entry was removed, so a cancel returns exactly what was paid.

**The commands.** `EEAUpgradeImprovement` (0x18 bytes, built by `FUN_00640b5d(unit, stat, buy,
send)`; left click on an `EEUIBUpgrade` buys, right click 006409bb sells) either sends a message
or, in the scenario editor (`send` false), changes the level directly with
`FUN_0055c0e0(class, stat, ±1)`: free, unqueued, and selling needs level ≥ 2. In play:

- **`EEMImproveUnit`, type 0x77** (vtable 00825120; Export 004bfcec, Import 004bfd7d): payload
  9 bytes, a header byte, the `u32` **unit id** (`+0x10`) and the `u32` **stat** (`+0x14`).
  Execute 004bfc0d finds the unit (`FUN_0053b889`); if it lives (`+0x3c > 0`) the **unit's
  owner** (`unit+0x18`, not the sender: no ownership check **[likely]**) tries
  `FUN_00555575(class, stat)`; on success `FUN_005544d8` pays (slot 44) and appends the stat to
  the class's **upgrade queue**. Only the local player hears the failure sound 0x208.
- **`EEMRemoveImprovement`, type 0x8b** (vtable 008250ec; Export 004bbab3): same payload.
  Execute 004bba03 walks the **sender's selection** (`player+0x9bc`) and, for each living,
  modelled (`+0x30`) selected unit of the message unit's class, cancels one queued level of the
  stat (`FUN_005596d5`): the **first** queued copy behind the head if any (`FUN_00556bb4` counts
  from the second), else the head itself; each cancel refunds in full. The queue's running time is
  cleared only when the class's entry is the **first of the player's map**, the lowest class with a
  queue (00559809..00559825 compares the entry with the map's begin, never with what was dropped):
  there the head starts again whatever level went, and in any other class the level behind a
  dropped head takes the time left **[sure, read from the disassembly, 2026-12-20]**. The port:
  `World::order_unimprove`. So selling only cancels queued levels; finished levels are never sold
  in play **[likely]**.

**The queue and the timer** (player map whose header node is `+0x920`, class → node: timer float `+0x10`, stat
vector `+0x18`). Every tick `EEPlayer::UpdateUpkeep` 0055c802 visits each node: a zero timer
asks slot 54 (`FUN_0055a5cc`) to start the head, which re-checks `FUN_00555954` and sets the
timer to dbworld row `57 + stat`: its integer when the stat is still at level 1, its second
integer otherwise (attack 40 000 / 50 000 ms, armours 24 000 / 30 000, range and speed 60 000 /
75 000, hit points 40 000 / 50 000, area effect 90 000 / 112 500); an empty queue erases the
node. Otherwise the timer loses the tick's milliseconds (`DAT_00919774+0x98`; the cheat flag
`+0xb41` makes it 1 ms) and at zero `FUN_0055c0e0(class, head, +1)` applies the level, pops the
head and starts the next in the same pass (the branch jumps back to slot 54). A head that is no
longer buyable waits with a zero timer **[likely]**. So a level bought in tick `T` (the command
runs before the upkeep; `FUN_005544d8` only appends, the map entry made with a zero timer) is
started by that tick's upkeep and lands on tick `T + time / 50 + 1`: an attack level 801 ticks
(40 s) after the purchase. The port: `World::start_upgrade`, `update_upgrades`; tests
`upgrades::tests::a_level_applies_when_its_time_runs_out` and
`hud::tests::a_waterloo_upgrade_takes_its_time` (fixed 2026-11-27: the port had set the timer
when queuing, landing a tick early, and started the next level a tick late).

**A load buys the queue again** (0055a091 at 0055a30e to 0055a3bc, each player's update after a
load, its civilization applied before): each class's stats are taken out and put back in order by
`FUN_005544d8(class, stat, 0, 1)`, which pays nothing but still asks `FUN_00555575`, the price
included. So a level already paid for is **lost** when the player doesn't hold its price once more;
the timer stays for whatever is kept, and an emptied queue is erased **[sure: a NeoEE save of a
rich game, seen at tick 424]**. The port: `World::rebuy_loaded_levels`.

**A level and the units already standing** (0055c0e0, read from the disassembly, 2026-12-20; on the
player's list `+0x450`): hit points (stat 9) of each unit of the class above 0, but not of an
unfinished building (`+0x340` not 1), become `left / old × new`, stored as a float and rounded up;
flight time left (`+0x28c`) or mana (`+0x2d0`) (stat 8) the same product truncated; and for range
(stat 11) every unit of the class stops seeing (slot 9) before the change and sees again (slot 3)
after it, since the line of sight rises with the range. A tech's effect (005ba67e) does the same for
hit points (attribute 6) and sight (4), and rounds a flier's time up (10). The port:
`World::apply_level`, `World::replace_class`, `upgrades::{share_kept, share_raised}`.

**Nothing makes an upgrade instant in play [sure]** (checked 2026-11-27 against a report that
upgrades in the Waterloo campaign scenario seemed instant). The only shortcuts are typed cheat
codes (message 0x85, `ApplyCheatCode_00520339`): code 0xd toggles `+0xb41`
(`CheatToggleInstantBuild` 00520f75; also part of code 0x15), and code 0x16 (and 0x15) raises
every stat to its maximum at once (`MaxOutAllUpgrades_00520e8a`). `+0xb41` is otherwise written
only by the player constructor (to 0). The Cheat toggle `+0xefb` (on for every Waterloo slot, as
in all 102 scenarios), the difficulty, the variant and civilization powers are not read by
`StartNextUpgrade` 0055a5cc or the countdown; no trigger effect touches the queue. The computer
player's own buyer (`FUN_0045720d`) pays and applies levels directly with `FUN_0055c0e0`, but
only for its own player. The port's Waterloo run takes 40 s for an attack level, as above.

**Applying a level** (`FUN_0055c0e0` → `FUN_0062792b` → `FUN_00627078`): add ±1 to the stat's
level and weight × ±1 to the points, change the stats as above, then fix existing units of the
class in the player's unit list (`+0x450`). Hit points: each living unit keeps its fraction,
`new hp = ceil(hp × new_max / old_max)` then `_ftol`, set through `FUN_00616f30` (units with a
model only when its `+0x340` flag is set). Flight time / mana: each unit's current value
(`+0x28c` / `+0x2d0`) is scaled too, but truncated (0055c27e to 0055c30c). Range: each unit's model is told before and after
(slots 9 and 3). The other stats are read from the shared per-class stats, so they need no fix.
`FUN_00520e8a` raises every buyable stat of every class of a player to `maximum + 1` at once
(a cheat or trigger **[guess]**); `EEUnitClassUpgrade::virtual_1` 00627855 replays a levels record
onto a stats object, `level − 1` steps per stat **[likely]**. `EEMCivUpgrades*` (004b51ac..) are
a different feature, not traced here **[gap]**.

---

## 7. Worked example: training a Clubman in Standard

Tech record 1073 "Inf01 - Clubman": kind 1, object 20, food 30, iron 30, 32000 ms,
prerequisite 0, producer last 530. Object 20 has population 1, 135 HP.

1. The player clicks the button: `EEMResearchTechnology` → `FUN_005e8908` on each selected
   Barracks. `virtual_32` checks food ≥ 30 and iron ≥ 30.
2. Price per resource: kind 1 (not a wonder); Clubman is not in set 132 (Wonders), so factor 1.0;
   stats `+0x90` is 1.0 → `trunc(30 × 1 × 1 + 0.0001) = 30`. 30 food and 30 iron are
   subtracted at once.
3. When it reaches the front: time `round(32000 × 1.0) = 32000` ms; with a civ bonus 15 of 0.1
   the multiplier would be 0.9 and the time 28800 ms.
4. Each tick subtracts the tick's ms. At 0, if `cap >= used + 1` the Clubman spawns; otherwise
   the building waits 5000 ms and checks again.
5. Cancelled at any point before spawning: 30 food and 30 iron back, recomputed at that moment.

For contrast, advancing to the Stone epoch (tech 1, 850 food, 125000 ms) from the starting epoch
in Standard costs `trunc(850 × 2.64 × 0.5 + 0.0001) = 1122` food, and in Tournament
`trunc(850 × 1 × 0.2 + 0.0001) = 170`.

A Citizen gathering wood in Standard: period `round(4400 × 1.66) = 7304` ms per unit, 15 units
per trip (≈ 110 s of chopping); stone is `10500` ms (no variant factor). With the first wood
tech (−0.15, stored as −0.14999999): `4400 + trunc(4400 × −0.14999999) = 4400 − 659 = 3741` ms
(the f32 product is −659.99996, and truncation toward zero gives −659, not −660).

---

## 8. Open questions

- Where `DAT_009183d4` (population limit) is filled, and `FUN_0052d3fe`'s use of it.
- The per-producer cost override map in `FUN_005bec77`, and the wonder factor `k` at
  `FUN_0059e3c5(…, 0x50)`.
- The limited-unit count `player+0xae8` (§4.1).
- Dbobjects `0x1ac` (population), `0x360` (garrison gather bonus), `0x1c0`, `0x38c` and
  `0x224` (class kind, 0x1b = limited) belong in `schemas/dbobjects.tsv`.

---

## Implications for the port

- **Stockpiles** are `[i32; 7]` per player indexed by resource type, with types 2..6 used; no cap.
  Population used is recomputed, the cap is `setting + bonus + tech`.
- **Stats are per player per class.** Model a `ClassStats` table per player, initialised from
  dbobjects, mutated only by effects, civ bonuses and upgrades; units hold a class index and
  their own HP and timers. HP and flight-time changes must also rescale live units, rounding up.
- **Effect arithmetic** must keep the original's order and rounding to stay faithful: add before
  multiply before set; multipliers are fractions of the **class base**, so they commute; integer
  stats add `trunc(base × m + 0.0001)` (gather times: `trunc(base × m)`, no epsilon); costs are `trunc(base × factor × mult + 0.0001)`; civ
  bonuses use `trunc(x + 0.5)`. All of these are `+ − × ÷` on `f32` plus truncation, which the
  restricted-`f32` rule allows. Evaluate products in the original order; the epsilon exists to
  absorb x87 error and is still needed with `f32`.
- **Timers** are game milliseconds with remainder carried into the next period. With fixed 50 ms
  ticks, keep timers in ms (not converted to ticks) and subtract 50 per tick, carrying the
  overshoot, so gather and build rates stay exact rather than rounding up to a tick each period.
- **Costs are charged at queue time** (buildings at placement, farms at first work) and refunds
  recompute the price; keep that, including the full refund on cancelling an almost finished
  item. Population is checked again at spawn with a 5000 ms retry.
- **Building speed** depends on the builder count through `3/(n+2)`; progress is HP.
- **Variant factors** (gather time 1.66 in Standard except stone, epoch cost factors, bonus unit
  set costs, HP factors by unit set) are data and belong in the simulation, not the UI.
- **Randomness** enters the economy in one place found so far: Citizen versus Female Citizen at
  production start, which must draw from the simulation's generator.
- Events 2001/2002 are no-ops; kind 7, 11 and the unhandled attributes (30) can be ignored or
  asserted absent from the data.

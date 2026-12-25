# Empire Earth calamities: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) runs prophet calamities and the mech heroes' and
battle-cry powers that share their machinery, as input for porting them. Addresses are in the
base-game EXE; `FUN_x` names are unnamed functions in `named/src/empire-earth/` (mostly
part-015 and part-016). Constants were read from `binaries/Empire Earth.exe` (`.rdata`), and the
vtables and a few functions Ghidra missed were read from the disassembly. Data values come from
`cargo db show dbcalamity 0 23`. Everything below describes behavior; it is not code.

Confidence tags: **[sure]** read directly and consistent; **[likely]** one clear reading;
**[guess]** plausible, not confirmed; **[gap]** not read.

Helpers used below: `FUN_004446a5` and `URandom::Generate` on `DAT_00919774 + 0x18` are the
world's synchronized generator (notes/computer_players.md); `FUN_0053ba92` is `_ftol`
(truncation); `ROUND` is x87 round-to-nearest; `DAT_009418a0[id]` is the unit class of a
dbobjects id; a player's `+0x9e4[slot]` is nonzero toward a hostile player (read from how the
hurricane and area-effect code filter victims) **[likely]**.

---

## 1. The pieces

| Object | What it is | Where |
| --- | --- | --- |
| `EECalamityManager` | singleton; a vector of classes indexed by dbcalamity position (`+0x18..+0x1c`) and a vector of live calamities (`+0x8..+0xc`) | `EECalamityManager_cpp_004a8b09` (load), `FUN_004a920d` (tick) |
| `EECalamityClass` and the `EECC*` subclasses | one per dbcalamity record: the rules, read once from data | vtables `00827f18`..`0082827c` |
| `EECalamity` (0x94 bytes) | one live calamity: position, caster, target, timers, stage flags | `FUN_004a7bba` (ctor), `FUN_004a7d2d` (reset) |
| `EEContagionManager` / `EEContagionHelper` | lingering effects on a list of units (fire, plague, famine, area damage, battle cries) | `FUN_004af420` (create), `FUN_004af208` (tick) |
| `EE*Functor` | per-kind rules of a contagion (damage per period, spread) | vtables `00827dd8`, `00827e10`, `0082831c`, `00828354`, `0082838c` |
| `EEUGCastCalamity` | unit goal type 11 that walks a caster into range and casts | `FUN_0060e2ff` (ctor), `FUN_0060e411` (cast) |
| `EEMCastCalamity` | the lockstep command | `EEMCastCalamity::Execute` 004b455d |

## 2. The calamities in data

### 2.1 dbcalamity and the class chosen **[sure]**

dbcalamity has 23 records of 0xec bytes (`schemas/dbcalamity.tsv`). The loader
(`EECalamityManager_cpp_004a8b09`) skips a record with a negative `index` and builds a class
from `kind` (0x84); every other kind leaves a null slot:

| kind | class | size | records (position: name) | targets |
| --- | --- | --- | --- | --- |
| 3 | `EECCEarthquake` | 0x6c | 3 Earthquake | point |
| 4 | `EECCHurricane` | 0x50 | 4 Hurricane, 18 Anti Matter Storm | point |
| 7 | `EECCPlague` | 0x3c | 7 Plague, 19 Mech Virus | unit |
| 8 | `EECCLeprosy` | 0x40 | 8 Leprosy (the tech tree's "Famine") | point |
| 9 | `EECCVolcano` | 0x54 | 9 Volcano | point |
| 10 | `EECCFire` | 0x48 | 10 Fire | unit |
| 13 | `EECCMorale` | 0x3c | 13 Shield Battery | unit |
| 14 | `EECCTimeWarp` | 0x4c | 15 Time Warp | unit |
| 15 | `EECCTeleport` | 0x44 | 16 Teleport | point |
| 16 | `EECCAreaEffect` | 0x48 | 17 Resonator (the tech tree's "Inferno") | point |
| 17 | `EECCAEExtraDamage` | 0x4c | 14 Ion Pulse Cannon, 20..22 Battlecry 7/8/9 | point |
| 0, 1, 2, 5, 6, 11, 12 | none | | Undefined, Global Warming, IceAge, Slave Revolt, Rebellion, Asteroid, Flood | |

"Targets" is class slot 5: 2 for a point (`004afb72`), 3 for a unit (`006285bf`). There is no
malaria in the base game. A player reaches a calamity through a tech of kind 5 whose
`calamity_index` names the record (`schemas/dbtechtree.tech.tsv`): prophet techs 1013 Fire,
1016 Famine (Leprosy), 1017 Volcano, 1018 Earthquake, 1019 Plague, 1022 Hurricane; mech techs
1913..1919; hero battle cries 1600..1912 use records 20..22.

### 2.2 Fields every class copies (`FUN_004a87b0`) **[sure]**

| Record | Class | Meaning |
| --- | --- | --- |
| 0x84 | +0x08 | kind |
| 0x8c | +0x04 (f32) | duration, ms (several classes replace it, §4) |
| 0xe0 | +0x10 | affected unit set (dbunitset position: 72 "Calamity - Plague 1", 73 "Calamity - Pestilence", 75 hurricane, 83 fire, 84 time warp, 85 positive morale, 86 negative morale, 87 anti-matter storm, 88 computer virus, 101 all buildings, 105 overthruster); class slot 7 returns it and `FUN_004a7618` tests a unit type against it |
| 0xdc | +0x20 | power cost (class slot 4): 50 earthquake, 100 hurricane, plague, famine and storm, 60 volcano, 75 fire |
| 0x78 (f32) | +0x1c | cast range in tiles, `ROUND`ed: 0 for prophet calamities, 6..9 for mech powers, 10000 teleport |
| 0xd1 (byte) | +0x25 | respects calamity immunity: 1 for the prophet calamities, 0 for mech powers and battle cries |
| 0x80 | +0x18 | index (position) |
| 0xe4 | +0x14 | the name's string id: every value is the calamity's name in the language DLL (9157 Firestorm, 9530 Time Warp, 9554 Battle Cry - 7 tile range) **[sure for the data; no reader of +0x14 found]** |
| 0xe8 (byte) | +0x24 | **[gap: unread]** |

Each class constructor also stores an affliction bit in `+0x0c` (fire 4, leprosy 2, plague 1 or
0x10 for kind 0x13, extra damage 0x40, others 0); a contagion ORs it into an infected body's
`+0x250` and clears it on release (`FUN_004aea34`, `FUN_004aee1a`) **[sure]**. The computer
players' attackers read it (`notes/computer_players.md` 5.2.31).

The per-class fields (0x64..0x70, 0x94..0x9c, 0xb0..0xc8, 0xcd, 0xd4, 0xd8) are listed with each
calamity in §4. Graphic-effect refs resolve through `FUN_00404c83`; a graphic's `+0x74` is its
length in ms and `+0x6c`, `+0x18` are other timings and sizes **[likely]**. Several stage times
below come from those graphics, so a port needs the dbgfxeffects fields too.

## 3. Casting

### 3.1 The command **[sure]** (`EEMCastCalamity::Execute` 004b455d)

Payload after the header: player byte, caster id (+0x10), target unit id (+0x14, -1 for none),
x (+0x18), y (+0x1c) as tile ints, tech id (+0x20). The caster id must name a living unit, but
the command acts on the issuing player's **current selection** (`player+0x9bc`), so the
selection is simulation state. The tech's `calamity_index` picks the class.

- Tech 1916 (Teleport): every selected living unit of a type `FUN_005befcb` accepts and for
  which the class's `CanCast` (slot 15) returns 0 gets its own goal. Power is not checked here.
- Any other tech: the first selected unit (selection order) for which `CanCast` returns 0, that
  lives, that `FUN_005befcb` accepts, and whose power `+0x2d0` is at least the cost, gets the
  goal; then the loop stops.

The goal is `EEUGCastCalamity(caster, target, x, y, tech, player-initiated)`, installed as the
unit's order with a timeout of 8000 ms (`FUN_005efcf0`), and the units join a new active group
(slot 18, 005db455; ported since 2026-12-22, `World::casters_join`: a caster ordered aboard a
transport next claims standing tiles in that group, oracle mixed seed 320).
(The 8000 is the action PrepareToMove, not a time.) The panel sends the target unit's own tile
with a target (`SendCastCalamity_00401b59`: its `+0x1c`, `+0x20`), and `CanCast` tests that tile.
Ported in `game::calamity` (`World::casters`, who casts) and `Action::CastOn`'s `tile`; before 2026-12-20 only
the named unit cast, and the port sent (0, 0) with a target, which an original peer refuses
wherever that corner is unexplored.

`CanCast` (`EECalamityClass::virtual_15` 004a8952, wrapped by `FUN_004afb76` for point classes
and `FUN_004afd31` for unit classes) returns 0 to allow, 1 to refuse, 2 for "blocked by calamity
immunity". Refused: a dead caster, a caster with power below the cost, a tile outside the map, a
tile the caster's player has not explored (`FUN_00404a8a` on the tile, whole-map sight
counting). 2: the class respects immunity and the tile's corner `(x, y)` lies inside a living
source's calamity-immunity area whose players refuse the caster's (`FUN_00663cba(3, x, y,
player)` → `FUN_00663bc8` with its flag, `FUN_00664af7`: players 1, the owner alone, refuse any
other caster; 2, allies, a caster the owner is at war with; 3, enemies, one it is not; 4 none).
Ported (`World::cast_allowed`, `World::immune_at`). Then the
point classes ask slot 19 whether the tile suits them (§4) and the unit classes require the
target unit to exist and pass slot 19.

`CanCast` is asked about the message's tile also when a unit is the target: the interface
(`SendCastCalamity_00401b59`) sends the target's own tile (`+0x1c`, `+0x20`) as the order is given,
and a message with a tile off the map, as (0, 0) is, does nothing in the original. The port's
`Action::CastOn` carries the tile for it. The casters are the selection whichever unit the message
names, which only has to live (`World::casters`), and nothing asks whether the tech is researched.

Slot 19 by class **[sure]** (`crate::calamity_sites`, `World::unit_power_fits`):

| Class | Slot 19 |
| --- | --- |
| Resonator, battle cries (004a9f0f), famine (004aba7a) | `FUN_0051871b` with `(amount_1 + 1) / 2` |
| Earthquake (004aa956) | a tile of the map's rows |
| Teleport (004ac6e9) | the tile's lowest corner not below 0, and a margin of 2 |
| Hurricane (004ab328), volcano (004adeea) | 4.3, 4.4 |
| Fire (004aac6d), plague (004ac0fc), Shield Battery (004abdf1) | the target in the class's set |
| Time Warp (004ad25c) | the same, and the target not the caster |

None reads the target's calamity immunity. The computer players' analyzers and their
`IsCurrentCastValid` (0040bf71) ask slot 15, so both tests, with the candidate as the target (the
volcano's choke point with none); the Shield Battery's asks it of the enemy (004088e4), which must
so be in the set too.

### 3.2 The goal **[sure]** (`EEUGCastCalamity`, goal type 11)

Fields: `+0x20` caster, `+0x24` target unit, `+0x28`/`+0x2c` tile x, y, `+0x30` tech
(defaults -10000, -10000, 100000). Conditions it answers (`EvaluateCondition` 0060ea58):

- 2003 target gone: the target has no HP or is off map (x = -10000).
- 2013 in range: squared distance (to the target unit, else to the tile) at most `range²`, where
  `range` is the class's `+0x1c` plus, for a caster in dbunitset 145 ("Prophet Unit Set"),
  `ROUND(stats+0x9c)` **[likely: the prophet's range stat]**. So prophet calamities reach as far
  as the prophet's own range.
  A target unit is measured on the ground (00489d06); a tile's centre in space, at the ground's
  height or a flying caster's cruise altitude (`GoalTargetPosition_0060e605`).
- 2027 facing: within 2.5° of the target unit (0061fc51) or of the tile's centre (0061fcaf), both
  asked with 0 (0060eadc, 0060eafb), so never by the firing arc. Teleport's caster, always in
  range, faces its tile too: the point is the goal's slot 10 (0060e80b), which has no case for it.
- 15007: `CanCast` still returns 0 (`FUN_0060e793`).

Action entries (`EnterAction` 0060e837): 2012 face (physics action 1, animation 0xd, which
`StartAnimation` does not restart while it plays, then `EEComplexUnit::StopMoving` 005e9770),
2017 cast (physics action 1, animation 0xb, then `FUN_0060e411`), 2030 calls class slot 12 (`FUN_0060e3c1`; only the volcano overrides it). The volcano's slot 12 (`EECCVolcano::Place` 004adde3) is
`MoveUnitsOffSite_0063892e(none, its object's class, the caster's player, the tile, forced)`:
with no site the tiles are the class's square footprint from the tile less half its side
(floored), and every complex unit listed there that is not a foundation waiting to begin nor a
flier in the air is asked off (unit slot 31) without the friendly and action tests. Ported
(`World::clear_footprint_at`).

`FUN_0060e411` first sets physics action 6 (held: so a caster in CastCalamity does not turn,
whatever the entry's 1) and stops moving (`World::set_physics`), then starts the calamity by
the class's target kind (slot 5: 3 for `EECCFire`, `EECCPlague`, `EECCMorale` and
`EECCTimeWarp` (006285bf), 2 for every other (004afb72), the base's slot pure, read from the
vtables): 1 on the caster itself (`EECalamityManager_cpp_004a8df4`, which no class answers), 2 at the tile
(`EECalamityManager_cpp_004a8e46`: the tile must exist; the position is the tile centre, x+0.5,
y+0.5, z the tile's `+0x10`), 3 on the target unit (`EECalamityManager_cpp_004a8f05`: the
position is the target's tile `+0x1c`, `+0x20`, z 0). It counts a statistic
(`FUN_0055dbcf(6, 1)`) and, when the start call returned success, subtracts the cost from the
caster's `+0x2d0`. The start call reports success even when `Begin` fails (below), and for a
target that died during the cast but is still in the players' tables (`FUN_0053b889` asks no hit
points; a fire or plague then starts with nobody ill, 004aea34), so power is spent then too
**[sure: seen in NeoEE, 2026-12-23, a prophet's next order refused for want of power]**. Power regeneration is **[gap]**.

### 3.3 Creating the instance **[sure]**

`FUN_004a7bba` builds the `EECalamity` with its class (`+0x4c`) and caster (`+0x48`, id
`+0x84`) and loads the class's resources. The point and unit paths set the position, the unit
path sets the target (`+0x44`, id `+0x80`, flag `+0x90`), `+0x88` gets the caster's player slot,
and class slot 9 prepares the instance. Then `EECalamityManager_cpp_004a9130` calls `Begin`
(slot 1); only if it returns true is the instance appended to the live list. The Begins that can fail: an
area effect's without a caster or a first graphic (004a98ed: class `+0x28`, the instance's
`+0x48`), Teleport's without a caster, Time Warp's for a unit off the map, and fire's and the
Shield Battery's when their target is gone (`FUN_004a8058`); every other returns true. The
port keeps nothing in each case (`World::cast_at`, `World::trigger_calamity`).

## 4. Life and effects per class

### 4.1 The tick **[sure]**

The world runs the calamity manager once per simulation tick, after units, area effects and the
effect manager and before the computer players (`FUN_004a920d`, from part-030 ~6809), with the
tick length from the world's `+0x98` (50 ms, notes/world.md) **[likely]**. It first clears every
player's earthquake-shake flag (`player+0xb48`), then calls `Update` (slot 14) on each live
calamity in list order (creation order). `Update` returns 7 when finished; the manager then
calls `End` (slot 2), deletes the instance and erases it (`EECalamityManager_cpp_004a9155`).

`AdvanceElapsedTime` (slot 17, 004a8815) adds `dt` to the instance's elapsed time `+0x68`
(f32 ms), ticks the instance's contagion (§5) when given one, and returns 7 once elapsed ≥ the
class duration. Classes that do not call it decide their own end.

### 4.2 Earthquake (kind 3) **[sure unless marked]**

Data: 0xb4 = 5 (shake falloff), 0xb8 = 30 (damage), 0xbc = 7 (shake size), 0xc0 = 20 (shakes per
second), 0xc4 = 700 (pulse ms), 0xc8 = 6 (cracks), 0x64/0x68/0x6c/0x70 = 0, 0.2, 0.05, 0.3
(shake strengths), 0x94/0x98 graphics. Init `EECCEarthquake::InitializeFromData` 004aa312.

- `Begin` (004a9f8e → `FUN_004a9fb6`): with a caster, sends a graphic from the caster to the
  point and sets a start delay `+0x60` = distance / (graphic 0x98's `+0x74` × 0.01) **[sure:
  seconds]**; without a caster the delay is 0. Begin always succeeds.
- `Update` (004aa638) keeps its own clock (`+0x68`, but compares in seconds, × 0.001). Once
  the delay has passed, it lays the cracks once (`FUN_004aa0af`: two synchronized draws per crack,
  count 6, stopping early if a crack graphic fails).
- The radius grows from 0 at the start delay to the maximum `R` (graphic 0x94's `+0x18`) over that
  graphic's length, clamped to `[0, R]`.
- Damage pulses: `+0x78 += ROUND(dt)`; when it exceeds 700, `n = +0x78 / 700` (integer), the
  remainder stays, and every unit in the circle (`FUN_00635f39`) whose class says yes to vtable
  `+0x54` **[sure: 004b129c, true only for `EEUCBuilding` and what derives from it]** and has HP
  takes `trunc(variant × 30 × n)` where `variant` is
  dbgamevariant 0xe0 (2.86 Standard and Scenarios, 1.0 Tournament; `EEGameVariant+0x44`, read
  from the disassembly at 004aa743): 85 per pulse in Standard. The attacker is the caster and
  the damage kind is 2 (see §6). The affected unit set is not consulted.
- Shielded units (§6) standing free take nothing and show the immunity graphic; a unit inside a
  container is reduced to its outermost container and each container is hit at most once per
  pulse (TakeDamage forwards to the container, notes/combat.md §4.1).
- Camera shake (`FUN_004aa409`, `FUN_004aa52e`) is view-only, but each time its accumulator
  passes 1/20 s it makes **one synchronized draw** (`FUN_004446a5`) on every peer.
- **Read in full (2026-11-28, `port/heroes11`) [sure, read from the code]:** `Update` runs
  every tick from the cast (`EECalamityManager::Update_004a920d` calls slot 14 on every
  calamity), so the shake's accumulator (`+0x5c`, 0 from `Reset` 004a7d2d) takes `ms × 0.001`
  stored each tick and draws when it is strictly past `+0x4c` (`1 / record 0xc0` stored), the
  period coming off once: at 50 ms ticks no draw on the first tick, one on every later tick,
  before the first shock as after it (the port drew only after the shock, on every tick). The
  shake comes after the blows in `Update`. The direction is `draw × 2π − π` stored. The
  reach the blows use is the one from the elapsed time **before** the tick (`+0x68 × 0.001`,
  read before `+0x68` takes the tick); the cracks test the elapsed time after it.
- **The clocks (2026-12-20) [sure, read from the disassembly]:** `Update` takes the step's `f32`
  milliseconds (`+0x98`, passed by `EECalamityManager::Update_004a920d`) and compares in
  seconds: the time before on the stack (`+0x68 · 0.001`), the tick's seconds stored, their sum
  stored; the cracks come at `sum >= +0x60`, the end once `+0x60 + +0x44` (on the stack) is under
  it, and the reach is `(before − +0x60) · +0x60 of the class` held from 0 to the radius. The
  pulse `+0x78` alone gains the step rounded (`fistp`, 004aa721). The delay is
  `GE3DPoint::DistanceTo` in space, from the caster's height to the point's lowest corner, over
  the class's `+0x64`. The hurricane (004ab020) holds its wait against the time **before** the
  tick (`AdvanceElapsedTime` runs last, 004ab310), so a 600 ms graphic brings the storm on the
  13th tick of 50 ms; its `+0x78` is `fistp`'d after each sum, and as many pulses fall as the
  stored quotient rounds to. Port: `Calamity::advance`, `Calamity::reached`, `storm_pulse`.
- **The cracks (LayCracks 004aa0af) [sure]:** a fresh transformation (the identity), the step
  `2π / count` stored; per crack a length draw `(d − 0.5) + R` and a turn draw `(d × 0.5 −
  0.25) × step + step` (0.5 `DAT_00824ad0`, 0.25 `DAT_00825450`), the transformation rotated by
  the turn (`GETransformation::Rotate`, composed before the earlier turns, so the cracks fan
  round the point), `(0, length, 0)` through it the crack's reach; `CreateCrack` (004aa2c9)
  sends the first graphic (record 0x94) from the point to the point plus the reach through
  `CreateGroundMarkingEffect_004fbc68`. That factory returns the effect's `Initialize` (slot
  12, `EEE3DEarthquake::Initialize` 004e4a9c: 0 once its model is made), so the loop goes on
  past every crack whose model loads. The port keeps the far ends (`game::calamity_quake`,
  saved, version 161). `Begin` sends the second graphic (0x98) the same way from the caster's
  transformation to the point; the port keeps where the caster stood (`Calamity::home`).
- **The ground marking (`EEE3DEarthquake`, effect type 26) [sure]:** constructor 004e3ef4 (the
  length, `_ftol` of it as the segments, a transformation at the start facing along), CreateModel
  004e4089 and PrepareDraw 004e4720 (five vertices a row at −2..2 across, a row a tile along cut
  at the reach `+0x7c`, on the ground plus 0.01, `v` a quarter a tile), DrawModel 004e4abb
  (blended, terrain lighting). Drawn by `view::crack` and `app::quake_view`. Its update (slot
  19, 004e4ca3, read from the disassembly) runs every tick in the effect manager's `Update`
  (004fc94e, before the calamities, so a strip made in tick `T` first grows in `T + 1`) with
  the tick's milliseconds (`DAT_00919774 + 0x98`): growing (`+0x90`, set by the constructor),
  the reach `+0x7c` gains `ms × +0x80`, the speed being the length over the graphic record's
  lifetime (`EEGraphicEffect +0x74`, `dbgfxeffects` 0x8c); once past the length (unclamped) it
  holds 15 000 ms (`+0x8c`, `0x466a6000`), then shrinks (`+0x91`) at the same speed and the
  effect ends (answers 7) when the reach is below 0. Both the caster's strip and the cracks
  grow so, from their making, and outlive the earthquake by the hold and the shrink **[sure]**
  (`view::crack::Growth`).
- **The shake's camera move (`ShakeCamera_004aa409`, `_004aa52e`) [sure]:** the strength is
  `+0x50` (0x68) before the cracks or `+0x54` (0x70) after, times `1 / (d × +0x68 + 1)` with
  `d` the point's distance from the middle of the view, its depth left out (4aa459 to 4aa45e), and `+0x68 = 1 / record 0xb4`, held at least `+0x58`
  (0x64) or `+0x5c` (0x6c); at least 0.11 (`DAT_0082801c`) and with the local player's
  `+0xb48` clear (cleared for every player at the top of `EECalamityManager::Update`), the
  camera's point moves by `strength × +0x3c (0xbc) × dt` along `(cos a, cos(π/2 − a))` and
  `EECameraControl::CenterOn` recentres it (`app::quake_view`).
- Ends when elapsed seconds exceed the start delay plus graphic 0x94's length; the record's
  60000 ms is unused.

### 4.3 Hurricane and anti-matter storm (kind 4) **[sure unless marked]**

Data (init at 004aae81, read from the disassembly): 0x64 = 5.0 damage radius (tiles), 0xb4 = 100
damage, 0xb8 = 1000 pulse ms, 0xb0 = storm object (182 hurricane, 660 storm), 0xc8 = 5 the map
margin (class `+0x40`, `mov [esi+0x40], [edi+0xc8]` at 004aaeeb), byte 0xcd = 1 for the hurricane
(water only, below).
Duration 80000 ms through `AdvanceElapsedTime`. 0xbc, 0xc0, 0xc4 are not read by this class.

- Slot 19 (004ab328, placement): with 0xcd set the tile's lowest corner (`RTSTile+0x10`) must
  be below 0; `FUN_0051871b(map, x, y, margin)` must hold; and no unit with hit points
  (`+0x3c > 0`) of object 182 or 660 (fixed ids, whatever the class spawns) may be listed by
  `FindUnitsInCircle_00635f39` around the tile's centre within 1.5 (`DAT_00827584`) × the
  spawned object's inner collision sphere (`class+0x474`). `FUN_0051871b` is a margin test,
  not passability: with `d = floor(sqrt(2 · margin²) + 0.5)` (the root in double, stored as
  float, the half added on the stack, rounded and stepped down), the tiles `(x ± d, y)` and
  `(x, y ± d)` must exist, that is lie in the map's diamond; `d` is 7 for the margin 5.
  Ported (`game::calamity_sites`).
- `Begin` (004aad1c) stores the storm's height, `+0x64`, its **second** graphic's radius (the
  graphic's `+0x18`, `dbgfxeffects` 0x7c: 8.0 for "Hurricane (unit)", 2.0 for the anti-matter
  storm's), and with a caster sends its first graphic from the caster to the point lifted by it
  (the point's z, the tile's lowest corner from `StartCalamityAtTile_004a8e46`, plus `+0x64`).
  The storm is made at that height (`SpawnStormUnit_004aad83` hands `+0x64` as the made unit's
  z) with the second graphic on it. The factory's last step, slot 30 (0061eccb), then lifts the
  anti-matter storm, a helicopter (unit class 7), to its cruise altitude
  (`EEUCHelicopter::InitializeUnit` 006047ce, `notes/movement.md` 6.3), never below that z, before
  it first moves; the hurricane, a ship, keeps the height (`World::make_calamity_object`). The
  storm starts level: `CreateUnit` (0061eb9d) keeps no tilt of the ground's in the unit's own
  pitch (`+0x18c`), as `CreateUnitAtTile` (0061ed60) does (NeoEE's first step from tick 22,617 of
  party game 7015 starts from a pitch of 0). The
  port keeps the calamity's height (`game::calamity_begin`, `Calamity::height`, saved). The
  hurricane's first graphic is "None" in the user's data, so it waits nothing: the storm comes on
  the first tick, and `StartSound` with it. `Update` (004ab020) waits
  graphic 0x94's length, then spawns the storm **unit** (`FUN_004aad83` → `FUN_004a9492`, the
  object's class creates it at the point for the caster's player and sets its physics action).
  The storm's movement is the storm unit's own (its actions), not calamity code **[gap: the storm
  unit's wandering]**. Each tick the calamity copies the storm unit's position.
  The calamity holds the storm by reference (004a8577) and makes one only while it has none
  (004ab08a): a storm that died or was deleted blows on from its last place, and no other is
  made. Right after the spawn its slot 11 clears the pulse accumulator (004ab099, 004aaf1b), so a
  storm made anew for a loaded game starts its pulses over (`World::blow_storm`).
- Pulses: an int accumulator `+0x78 = ROUND(+0x78 + dt)`; when ≥ 1000, `n = ROUND(acc / 1000)`,
  remainder `ROUND(acc − 1000 n)`. Each unit in the 5-tile circle except the storm, owned by a
  player hostile to the storm's owner, in the affected set, with HP, and within `5 + its radius`
  (so of every unit the 5-tile search lists, which reaches no farther for a wide one)
  gets the hit graphic; unless it belongs to player 0 (nature) or is shielded it takes
  `100 × n` (no game-variant factor), attacker the storm, kind 2 (hurricane) or 3 (storm).
- `End` (004aae31) kills and removes the storm unit.

### 4.4 Volcano (kind 9) **[sure unless marked]**

Data (`EECCVolcano::InitializeFromData` 004adc1e): 0xb0 = 366 the volcano object, 0xc0 = 2 and
0xc4 = 9 (inner and outer lava radius, tiles), three graphics. The duration is replaced by graphic
0x94's `+0x74 + +0x6c`.

- Slot 19 (004adeea): every tile of the object's square footprint (`class+0x58c`), x outer and
  y inner, must exist, lie on none of the diamond's edge lines (`x + y = +0x1816ec` or
  `+0x1816f0`, `y − x` or `x − y = +0x1816f4`), and pass `FUN_0063932e(player, object, tile)`
  for the caster's player (`DAT_00918374` without a caster): none of the tile's objects but
  trees (class `+0x619`) is classed 2, "stays in the way", by the placement classifier
  `FUN_0062e5d2` with its ordered flag set (`crate::sites`). Ported (`game::calamity_sites`).
- `Begin` (004ad79f) shows the rising graphic (the mountain, `notes/rendering.md` 10.11, drawn by
  `view::volcano`) half a tile left and a tile and a half below the point and records `+0x64`: the highest vertex around that graphic's point
  (`HighestTerrainHeight_004ad80e`: the floor of each coordinate, then the four corners of each
  tile three columns before to two after it and from three rows after down to two before, the
  greatest kept by `<=`; its reach is 4, or 3 when `DAT_008282cc` is below 4.0, and that constant
  is 3.5, so 3) plus the graphic's radius, in `f32`, then starts its sound. The volcano object is
  made at `+0x64 − 0.9` (`DAT_00825530`, `FUN_004ad9c5`), half a tile back on both axes from the
  point, unturned and finished at once, as the storm is at its `+0x64` (`SpawnStormUnit_004aad83`).
  Ported (`game::calamity_begin`, `game::calamity_object`).
- `Update` (004ade18): once elapsed passes graphic 0x94's `+0x6c` and no volcano exists yet, it
  spawns the volcano object (`FUN_004ad9c5`), moves units off its footprint (`MoveUnitsOffFootprint_004ad368`, read
  from the code: the square of the object's size `+0x58c` from `(⌊x − 0.5⌋, ⌊y − 0.5⌋) − size/2`
  of the calamity's point; every complex unit on it with hit points whose unit class may be moved
  (both asked by `CanBeMovedOffFootprint_0062a829`) goes as a gained building moves units off its footprint, `notes/players.md` 9.10:
  a walking one to its first waypoint off the square, a standing one to the last free ring tile
  it may stand on, nearest the square's corner `(x0 + size − 1, y0)` first, stopped and Idle;
  a flier, unlike under a building, at its cruise altitude toward the tile (`GetAltitudeAt`,
  class slot 9, at 004ad6ea) and not on the ground **[sure: a recorded game, tick 7,768]**;
  `game::eviction`), and plays two graphics on it. Ends at the duration; `End` kills and removes the volcano.
- The lava comes from the volcano object, not the calamity: its building code
  (`EEUCBuilding_cpp_00600c6c`) picks a point with `FUN_004adb20` (angle `u₁·2π − π`, radius
  `u₂·9 + (1 − u₂)·2` tiles, **two synchronized draws per try**, retrying while off the map) and
  orders an attack-ground there. Its projectile (object 367) is the volcano case of
  notes/combat.md §1.4.
- Graphic `+0x6c` is dbgfxeffects 0x84 (`EEGraphicEffect` constructor 004d11b5, now the schema's
  `delay`). The volcano's first graphic (35) has 10000 there and a lifetime of 300000, so the
  volcano rises 10 s after the cast and the calamity lasts 310 s. `Update` compares strictly
  (`delay < elapsed`, `duration < elapsed`).
- The cadence is the volcano object's own script (`volcano.tai`): Idle asks condition 2030
  (`ChooseRandomVolcanoTarget`), which `EEUCBuilding::EvaluateCondition` answers by
  `EEUCBuilding_cpp_00600c6c`: pick the point, push an `EEUGAttackGround` goal on it, return
  true. AttackLocation fires; its condition 2031 (`ReadyToFireAgain`), answered by
  `EEUGAttackGround::EvaluateCondition` (0060ac49) as "the unit's reload counter `+0x2a0` is
  0", leads back to Idle, which picks a new point. So one lava per reload (dbobjects 366: 2 s,
  attack 1001, splash radius 1, range 2..9) **[sure]**. The ring radii come from the volcano
  class's `+0x4c` = record 0xc4 and `+0x50` = record 0xc0 (004adc1e) **[sure]**.
- Landing **[sure]**: lava is an ordinary shot (direct hit, then splash, §1.4 and §1.6 of
  notes/combat.md) except that a victim under calamity immunity (`FUN_005ec289(3, &graphic)`
  true) takes nothing and only shows the graphic. On the direct target that check returns
  before the splash too (0061de61); in the splash it is per victim (0061dae6). The test is
  on the projectile's object id, so it applies whoever owns the volcano.
- The footprint (`CanPlaceAt`, `MoveUnitsOffFootprint_004ad368`) is the square of `size`
  tiles starting `size / 2` before the cast tile on each axis. A unit standing on it that
  `CanBeMovedOffFootprint_0062a829(0, u)` accepts (by unit class) with no waypoints is put on
  each free tile it may stand on of the ring round the footprint (`EEGetSquareBlockRing`
  00630de5, with its wall test) sorted nearest the corner `(x0 + size − 1, y0)` first
  (`StdSort_Stride8_004ae039`), so it ends on the last, stopped and set Idle; a walking one is
  moved to its first waypoint outside the footprint **[sure]**. Ported (2026-12-03,
  `World::clear_volcano_footprint`).

### 4.5 Fire (kind 10, unit target) **[sure unless marked]**

Data (`EECCFire::InitializeFromData` 004aab0e → `EEFireFunctor`): 0xb8 = 50, 0xbc = 65,
0xc0 = 4000, 0x64 = 4.3, 0x68 = 0.1; set 83. Duration 70000 ms.

- Slot 9 (004aabc0) creates a contagion with the target as its first unit; `Begin` (004aaa25)
  plays the fire graphic on the target.
- On infection (`EEFireFunctor::virtual_10` 004af994): an immediate hit of
  `amount 2 × 0.01f × stats+0x144` (fire's 50: half the maximum hit points), the products
  unrounded, stored once and rounded by `fistp` (004af9a3 to 004af9c5) **[sure]**.
- Every 4000 ms (`virtual_9`, `virtual_12`): `65 × periods` to each burning unit, unless it is
  inside a container.
- Spread every 4000 ms to units of the set within 4.3 tiles of a burning one, chance 0.1 per
  second elapsed, but never to a unit of a hostile player (slot 1 true) (§5).

### 4.6 Plague and mech virus (kind 7, unit target) **[sure unless marked]**

Data (`EECCPlague::InitializeFromData` 004abef9 → plague functor `0082838c`): 0xb4 = damage
(6 plague, 60 virus), 0xb8 = 3000 period ms, 0x64 = spread radius (0.9, 1.25 tiles), 0x68 = 0.1
spread chance per second; sets 72 and 88. Duration 300000 / 90000 ms.

- Slot 9 creates the contagion on the target; `Begin` (004abea0) only shows a graphic.
- Each 3000 ms: `damage × periods` to every infected unit (`004afc20`). No HP floor: plague
  kills.
- Spread checks every 1000 ms (slot 6), to any player (slot 1 false).
- When the calamity ends, its contagion is deleted and every infected unit is released.

### 4.7 Famine, the leprosy class (kind 8, point) **[sure unless marked]**

Data (`EECCLeprosy::InitializeFromData` 004ab6c4): 0xb4 = 2 radius (tiles), 0xb8 = 250 damage,
0xbc = 2000 period ms; set 73. Duration 7000 ms.

- `Begin` (004ab4a0) creates an empty contagion and draws a graphic on each tile that
  `CollectTilesAroundSource` (004ab5df) lists (`FUN_004ab812`): the square of half-side the
  class's `+0x3c` (record 0xb4 as an integer, 2) around the floored point, both ends included
  (`ListTilesInSquare_006355cc` with flag 1: x outer, y inner), keeping the tiles on the map
  (unsigned below the side, a map cell there, so none off the diamond, 004ab69d): 25 in the
  open. **Two synchronized draws per
  tile** (jitter), in that order (`World::lay_famine`; the port drew in a disc, rows first).
- After graphic 0x94's length, `EECCLeprosy::InfectUnitsInRadius_004ab91b` takes the units
  `QueryUnitsAroundPoint_00636262` lists around the point with the radius `+0x3c` (below) and
  visits them last to first. Each of set 73, whatever its owner (the caster's own too), joins
  the contagion (`ContagionAddInfected_004aea34`: not already listed, hit points above 0),
  unless the class respects immunity and the unit stands under a calamity immunity
  (`FindAreaEffectOfKind_005ec289(3)`), which only shows that effect's graphic. The tiles
  `CollectTilesAroundSource` lists first are never read (read from the disassembly,
  2026-11-28; `World::infect`).
- `QueryUnitsAroundPoint_00636262(point, radius, out)` **[sure]**: the point's tile `t` (each
  coordinate rounded to nearest, then stepped down when above it), `r` the radius rounded to
  nearest (`fistp`, ties to even); the tiles `t − r ..= t + r` on both axes when both of the
  point's fractions in its tile (stored as floats) lie strictly between `DAT_00825450` (0.25)
  and `DAT_008257b0` (0.75), else `t − r ..= t + r − 1`; nothing when `r < 0`. The units come
  from `QueryUnitsInSquare_0046996e` with its sort flag (the region table's order, sorted by
  address when a unit wider than a tile is among them; `World::units_around_point`). So a
  calamity cast on a tile (its centre, x + 0.5) reaches `2r + 1` tiles a side, a square: the
  famine's corners lie 2.8 tiles off.
- Every 2000 ms: `min(250 × periods, HP − 1)` when that exceeds 1 (`004afae7`): famine never
  kills. No spread.

### 4.8 Mech powers and battle cries **[likely]** unless marked

- Shield Battery (`EECCMorale`, unit) **[sure]**: `InitializeFromData` (004abc07, read from the
  disassembly) keeps graphic 0x94's lifetime in `+0x34` (graphic 152: 600 ms in the user's
  data, not 0) and byte 0xcd in `+0x38`. `Update` (004abc90) advances the elapsed time with no
  contagion; the first time it reaches `+0x34` it sets stage flag `+0x8c` and raises the
  target's counter by one: `body+0x2c4` when byte 0xcd is set (the battery's 1), else
  `+0x2c8`. `End` (004abba1) lowers the same counter when the target can still be found
  (`FUN_004a8058`). It ends at the record's 45000 ms and not earlier when the target dies. The
  counters cut damage taken by 80% or raise it by 60% (notes/combat.md §1.7).
- Ion Pulse Cannon and battle cries (`EECCAEExtraDamage`, point, set 86) **[sure]** unless
  marked:
  - `InitializeFromData` (004a9691) keeps 0xb4 as a radius in tiles (`+0x44`, 1 for all four
    records), graphic 0x94's lifetime in `+0x40` and, only when the record names a second
    graphic, `+0x48` = the two lifetimes added (the constructor's 0 otherwise). That gives
    1850 ms for the cannon and 0 for the cries, which have no graphics. Its functor
    (`EEAEExtraDamageFunctor`) does no damage and never spreads.
  - `Begin` (004a950a) makes an empty contagion. `Update` (004a9754) ticks it through
    `AdvanceElapsedTime`, which lets dead units go, and ends at the record's 90000 ms. At
    `+0x40` it shows the second graphic (flag `+0x8c`). At `+0x48`, once (flag `+0x8d`), it
    calls `FUN_004a9db7`.
  - `SelectUnitsInCalamitySquare_004a9db7` takes the units `QueryUnitsAroundPoint_00636262`
    lists around the point with the radius `+0x44` (4.7: 3 × 3 tiles from a tile's centre)
    and visits them last to first **[sure]**. Each one of the set, whose player is not the
    caster's and toward which the caster's player is hostile (`+0x9e4`), is infected
    (`ContagionAddInfected_004aea34`). Without a caster the player is `DAT_00918374`.
    `DropImmuneTiles_004a9aa2` first lists the tiles of the square of half-side `+0x44`
    (`FUN_006355cc`) not under a calamity immunity when the class respects immunity, but that
    list is never read: immune units are taken too (read from the disassembly, 2026-11-28;
    `World::shake_morale`).
  - The functor's infection (004a73b3, missed by Ghidra, read from the disassembly)
    re-checks that hostility when there is a caster. It plays the unit class's graphic
    `+0x3d0` (byte 0xcd set) or `+0x3d8`, then raises `body+0x2c8`. Its release (004a7418)
    lowers it. So for 90 s every hostile unit caught takes 60% more damage, wherever it goes
    afterwards.
- Who may cast **[sure]**: `UnitMayCast_005befcb`, called on the power's tech node with the
  unit's object id (`class+0x4b8`) by the cast commands (part-017, `FUN_004019a1` for the
  node), finds the id in the node's producer list (`node+8`, the list at `+0xc`); there is
  no prophet exception. Heroes' classes list their battle cry (Rommel 203: tech 1902,
  notes/command_panel.md 2.1). Only a prophet (set 145) adds its own range to the record's
  cast range (§3.2), so a battle cry reaches the record's 7, 8 or 9 tiles.
- Resonator / "Inferno" (`EECCAreaEffect`, point, set 105): after graphic 0x94's length
  (600 ms without one) it infects hostile units within 0xb4 = 1 tile (the tiles under a
  calamity immunity it lists are never read, 4.8 above); each 700 ms (0xbc) it deals
  `ROUND(stats+0xd8 × 7 × periods)`, only when that is above 1. 2000 ms.
  Read further **[sure]** unless marked:
  - `InitializeFromData` (004a9bb2) keeps 0xb4 (half-side, 1), 0xb8 (factor, 7) and 0xbc
    (period, 700) and builds `EEAreaEffectFunctor` (004a742f) with the factor, the period, the
    set and damage kind `3 − respects immunity` (3 here).
  - `Begin` (004a98ed) succeeds only when the class has a first graphic and the instance has a
    caster: a trigger's Resonator (no caster) never starts.
  - `Update` (004a9cfa) advances time with the contagion only once it exists (flag `+0x8c`),
    then at the wait makes the contagion and calls `FUN_004a9db7`, the same selection as the
    cries' (the square around the point, units visited last to first, of the set, not the
    caster's player's, hostile to it, immune ones too). Infection (004a7486) only plays a
    graphic.
  - `ApplyDamage` (004a7578): the `stats` are the **infected unit's own** (`unit+0x34`), so
    `+0xd8` is the victim's attack: a unit is hurt by 7 times its own attack each period, through
    `TakeDamage` with the caster as attacker (kind 3: morale applies). In the base data the
    graphic lasts 1000 ms, so with the round-to-nearest clock (§5) one blow lands at 1400 ms and
    the calamity ends at 2000 ms before a second.
- Teleport (`EECCTeleport`, point) and Time Warp (`EECCTimeWarp`, unit): see 4.9.

### 4.9 Teleport and Time Warp **[sure unless marked]**

Both initializers were missed by Ghidra and read from the disassembly:

- Teleport's (004ac22b, slot 8 of vtable 008281d0) keeps record 0x64 as the share of hit points
  the caster keeps (`+0x38`, 0.5 in the data), 0xb4 as the radius it comes down within
  (`+0x3c`, 5), and `+0x40` = 2000 ms, replaced by the first graphic's (0x94) lifetime when the
  reference is above 0 (graphic 149: 6000 ms).
- Time Warp's (004aca28, slot 8 of vtable 00828224) keeps 0xb4 as the radius (`+0x40`, 5),
  `+0x44` = the first graphic's lifetime (an effect's timing only), and `+0x48` = the second
  graphic's (0x98) lifetime when the reference is not 0, else 3000 ms. It first copies 0xb8 into
  `+0x48`, but both branches overwrite it, so 0xb8 (10000 in the data) is never used. Graphic
  195 lasts 3000 ms.

Teleport (14000 ms in the data, cast range 10000):

- `Begin` (004ac171) fails without a living caster; otherwise it freezes the caster
  (`SetUnitFrozen_005f01cf(1)`) and plays the first graphic and sound.
- `Update` (004ac60d) advances the elapsed time and ends (returns 7) when the caster's hit points
  (`+0x3c`) are below 1. At `+0x40`, once (flag `+0x8c`), `TakeCasterOffMap_004ac57d` freezes
  the caster again, records its position in its body's `+0xdc`, `+0xe0`, and takes it off the
  map (off-map kind 4). At `duration − +0x40`, once (flag `+0x8d`),
  `PlaceCasterNearPoint_004ac2d8` asks `FUN_0062e201` for room within `+0x3c` of the point's
  tile (both coordinates `ROUND`ed and stepped down, a floor), then of the recorded position.
  With no room at either, it calls the caster's slot 0x60 with (1, 0, 0): Kill, animated
  (`notes/units.md`). Otherwise the caster is placed there, its hit points set to
  `max(1, ROUND(HP × +0x38))`, and it is thawed. With the data: off at 6000 ms, back at 8000 ms.
- `End` (004ac207) thaws the caster.
- The caster's player may order it while it is frozen: the player's commands never read `+0x33b`,
  so a Stop (004bf2d7) sends it to Idle and drops its cast goal, and the Teleport runs on
  (`World::owned`; found in mixed game 5053). Only the computer player's `OrderUnit` (0045cbea,
  00442ad8, 0049de9d) refuses the frozen.

Time Warp (90000 ms in the data, cast range 8, set 84):

- `PrepareInstance` (004acae2) finds the target; one off the map (`+0x1c` = −10000) or dead
  marks the instance targetless (`+0x7c` = −1) with both flags set; otherwise it records the
  target's tile (`+0x1c`, `+0x20`) in the instance's `+0x3c`, `+0x40`.
- `Begin` (004ac886) fails without a target, or with a dead one (marking it targetless);
  otherwise it freezes the target and resets it to idle (`ResetToIdle_005f0c73`), and plays a
  graphic over it.
- `Update` (004ad00d) ends when the target's hit points are below 1. At `+0x44` it plays the
  vortex (presentation). At `+0x48`, once (flag `+0x8c`), `TimeWarpLiftOut_004ace89` stores the
  target's position, height above the ground and orientation in the instance and takes it off
  the map (off-map kind 3). At `duration − +0x48`, once (flag `+0x8d`),
  `TimeWarpPutBack_004acc75` asks `FUN_0062e201` for room within `+0x40` (Ghidra lost the class
  pointer, `local_10`) of the recorded tile, kills the target (slot 0x60) without room, or puts it
  there with its orientation and height. From then until the end the target blinks: `+0x5c`
  counts down and swaps the unit's colour (`+0x1ac`) between two constants (presentation).
  The orientation is its yaw alone (`+0x60`), as `ConvertToOrientation` reads it back from the
  transformation's first column: a unit tilted by a slope comes back turned a little
  (deathmatch 1154, 2026-12-23). A flier steers on by the orientation it keeps (`+0x188`).
- `End` (004ac93d), with a living target: clears its blink, its build targets and every goal
  queue, advances the goal queue, thaws it, and sets action 1008 (Circle) for an airplane
  (`class+0x4b4` = 3) or 5000 (Idle) for any other. With the data: away from 3000 ms to
  87000 ms, free at 90000 ms.

Who may cast Teleport and the command's loop over the selection are in 3.1; the start reports
success even when `Begin` fails, so the power is spent then **[likely]**.

## 5. Contagions **[sure unless marked]**

A contagion (`EEContagionHelper`, 0x38 bytes) holds its functor (`+0x14`), its calamity
(`+0x18`), a handle `+0x1c` (the manager's counter, stored in the calamity's `+0x78`), a spread
accumulator `+0x20` (f32 ms), the time since the last spread `+0x24`, and a **vector** of
infected units in insertion order. It is ticked from its calamity's `AdvanceElapsedTime`, so it
runs at the calamity's place in the list (`FUN_004af208`):

1. `+0x20 += dt`. If the spread period (functor slot 6; 0 for famine, area effects and battle
   cries) is nonzero and not exceeded, `+0x24 += dt`. Otherwise `+0x20 −=` the period and, for
   a functor whose slot 7 is false (fire, plague), spread with the elapsed `+0x24`, then
   `+0x24 = 0`.
2. The functor's slot 9 advances the damage clock on the calamity: `+0x6c` = period,
   `+0x70 += dt`, `periods = ROUND(+0x70 / period)`, `+0x70 −= periods × period`
   (`FUN_004a8017`). With round-to-nearest a period fires half a period early and the
   accumulator can go negative.
3. Each infected unit in order: if dead, it is released (slot 11, affliction bit cleared);
   otherwise slot 12 applies that tick's damage.

Spread (`FUN_004aef93`): `chance = elapsed × 0.001 × slot5`, `r = slot4`. For each infected unit
in order that has a body not marked `+0x1d8` **[likely: not garrisoned]**, take the units in the
square of half-side `r` around it (`FUN_004aeba5`, `FUN_0046996e`), in that query's order; for
each in the functor's set (and, when slot 1 is true, not hostile), make **one synchronized
draw** `u`; if `u ≤ chance` and the 3D squared distance is at most `r²`, collect it. Then infect
each collected unit not yet infected, unless the class respects immunity and the unit is
shielded (then only the immunity graphic).

Read from the disassembly (004aefbd..004af0bc): the chance is `fld` the elapsed f32, `fmul`
0.001f, `fmul` slot 5, stored as f32; `r` is stored and `r²` stored. The square
(`UnitsInSquareAroundUnit_004aeba5`) is the tiles `floor(x − r) ..= floor(x + r)` by
`floor(y − r) ..= floor(y + r)` (each bound rounded to nearest and stepped **down** when above,
so the high side is a floor too, unlike the circle search's ceiling), and
`QueryUnitsInSquare_0046996e` walks the region cells as the circle search does (x outer, y
inner, each cell last to first, a unit kept when its anchor tile lies in the tiles), with no
distance test; when any listed unit is wider than a tile it then sorts the list by unit id and
drops duplicates (`VectorSortUniqueErase_00411bd1`). The infected unit itself is listed and
costs a draw. The hostility test (slot 1 true, fire) skips a candidate of another player whose
stance toward the burning unit's player (`candidate player+0x9e4[source player+0x45c]`) is
nonzero. The distance is `GE3DPoint::DistanceToSquared` (import `0x823420`) between the two
units' transformations (`+0x130`), compared unrounded with the stored `r²`.

### 5.1 The affliction bits and the deletable byte **[sure]**

Infecting (`FUN_004aea34`) ORs the class's bit into the body's `+0x250` and releasing
(`ContagionReleaseInfected_004aee1a`, from the update for a unit with no hit points and from
`~EEContagionHelper` 004ae9e7 for every unit left) clears it. It is one field and not a count: of
two plagues that hold one unit, the first to end clears the mark (004aee38) while the other still
holds the unit, which a computer player's sick fighters then take for healthy and go to infect
(00461ec5). A
unit made from another takes its marks (`EEComplexUnit::CopyFrom`, 005e9e88): when a sick unit is
converted, the plague lets the dead old one go and never lists the new one, which keeps the mark
for good without being ill (fleet game 516, tick 22,695: its computer player sends it to infect).
The port keeps the field (`Unit::afflictions`). The original's saves do not: neither the unit's
`Save` (005e6c29) nor its `Restore` (005e191d) touches `+0x250`, which `Reset` clears (005ed214),
and each contagion marks its own units again (`FUN_004aee76`), so a unit marked without being ill
loses its mark on a load. Releasing also calls the functor's slot 11 when asked: for fire and the
plague 004afa3a, which sets the body's byte `+0x334` back to the class's `+0x613`.

`+0x334` is whether the player may delete the unit: `FUN_005ec2c3`, which `EEMKillUnit::Execute`
asks, returns it (then refuses the last citizen trainer). Its class gives it (`dbobjects` 0x248,
which the schema calls `default_stance`: 0 for the volcano, the ambient props, flares and path
points). Fire's `Infect` (004af994) and `ApplyDamage` (004af915) and the plague's (004afc69,
004afc20) clear it, so a burning or sick unit cannot be deleted; the hurricane clears its
storm's every tick (004ab020); a trigger's freezing clears it and thawing, ordering to an
object and moving to an area give back the class's (`FreezeObject_005af0bb`,
`OrderObjectToObject_005b1f5b`, `ObjectToObject_005b32cb`; `notes/trigger_object_effects.md`
called it the stance byte). The port keeps it as `Unit::undeletable` (`game::deletion`, saved,
read back from the original's saves: step 6's second flag).

Fire's `Infect` also spares a contained unit (the `+0x1cc` chain, as `ApplyDamage` does) from
its blow of half its hit points; the port does so (`World::catch`).

The functors' damage clocks (`AccumulateDamageTime_004a7547` for the plague and the area
effects, 004af8e4 for fire, 004afab6 for the famine) set the period, add the tick to the `f32`
clock and take off `ROUND(clock / period)` periods (`FUN_004a8017`), none when the period is 0,
the clock then running on.

### 5.2 Unit swaps **[sure]**

A unit replaced by a new one is queued with it (`EEPhysics::QueueUnitSwap` 0054770c, a reference
on each, the physics' vector `+0xe8`): by a conversion (`ChangeUnitOwner_00638670`, when the new
unit was made) and by `ReplaceUnitWithClass_0062f192` (a gate's part over its wall piece, a full
garrison's upgrade). The old unit is then killed (slot 0x60), and `EEUnit::Kill` (00616c31)
zeroes its hit points (`this[0xf] = 0`) whenever it had any. At the tick's end, after every
player has added its pending units and before the deletion lists (`EEPhysics_cpp_00545c8f`),
`ApplyUnitReplacements_00547025` hands the list to every player from slot 1
(`EEPlayer::ReplaceUnitsInGroups` 00558fa5), whose `FUN_005ee5b3` asks every goal of each of its
units (goal slot 27, `ReplaceUnit`) about each pair in order; the cast goal's (0060ec0a) takes
the new unit as its target when its target is the old one, and so do the attack goal's
(0060b931, `goal+0x30`) and the heal goal's (00612f97, whose gathered second starts again). The
gather goal's (006117d2) takes a new storage of the old one's owner, else has none; the build
goal's (0060d759) takes a new site of its player's or of a player its player is not at war with
(`+0x9e4`), else has none. A unit whose turn comes between the replacement and the tick's end
finds the old unit dead and drops it as before. Then for each pair
`ReplaceUnitEverywhere_00546f84` calls `EEContagionManager::SwapUnit` (004af7da), which asks every
helper in order (`EEContagionHelper::SwapUnit` 004af19e): a helper holding the old unit erases it
(`RemoveUnit` 004aeda3 → `ContagionReleaseInfected_004aee1a` with 0: the bit cleared, no release
call, so a plague's or fire's old unit keeps its deletable byte cleared and a cry's keeps its
lowered morale) and appends the new one unless it is listed or has no hit points
(`ContagionAddInfected_004aea34` with 0: the bit set, no infection call, so no blow and no
morale lowered; the next damage clears its deletable byte). A contagion that ticks between the
replacement and the tick's end has let the dead old unit go already (its update releases units
with no hit points, with the release), so the swap matters for replacements made after the
calamities: by computer players and triggers. The port: `game::unit_swaps`.

## 6. Calamity immunity (area-effect kind 3) **[sure]**

Temples carry dbareaeffect kind 3 (notes/combat.md §4.5), which marks covered units as shielded
on the 2000 ms area-effect beat. Calamities honour it only when the class's `+0x25` (record byte
0xd1) is set, which in the base data is every prophet calamity and no mech power or battle cry:

- At cast: `CanCast` returns 2 when the tile is under an immunity area (`FUN_00663cba(3, …)`).
- At each hit or infection: `FUN_005ec289(3, &graphic)` on the unit; shielded units are skipped
  and show the returned graphic (earthquake, hurricane, famine, spread).
- Area-effect tiles: `FUN_00663ca0(3, x, y, player)` per tile.

The damage kind passed to `TakeDamage` is `3 − (respects immunity)`: 2 for prophet calamities,
which skips the morale adjustments of notes/combat.md §1.7, and 3 for mech powers.

## 7. Checksum and save **[sure]**

`EECalamityManager::GetChecksum` (004a9085) sums `EECalamity::GetChecksum` (004a7f6b) over the
live list. Each instance adds, as 32-bit integers: `+0x14`, `+0x18`, `+0x1c` (the position's
float bits), `+0x3c`, `+0x40`, `+0x5c`, `+0x60`, `+0x64`, `+0x6c`, `+0x70` (float bits),
`+0x78`, `+0x7c`, `+0x80` (target id), `+0x84` (caster id), `+0x88` (player slot), and 1 for
each of the flags `+0x8c..+0x90` that equals 1. The elapsed time `+0x68` is **not** included.
`EEContagionManager::GetChecksum` (004af573) adds its handle counter and each contagion's
`GetChecksum` (004aeb5c): the ids of its units, its calamity's checksum again, the handle, and
the spread accumulator's bits. The lockstep checksum does not call these two; only the
out-of-sync dump does (`notes/parity.md`, the checksum table's row 9).

`EECalamity::Save` (004a82ba) writes, in order: a rectangle, the point `+0x14`, the point
`+0x20`, the list `+0x2c`, the target id, the class index, the floats `+0x58..+0x64`, the ints
`+0x78`, `+0x7c`, the float `+0x68`, the caster id, `+0x88`, the floats `+0x6c`, `+0x70`, the
ints `+0x3c`, `+0x40`, `+0x74`, then the five flag bytes. `Restore` (004a8074) reads the same
and turns the class index back into the class. Contagions save their unit ids, handle and
both timers (004aeedf) and re-apply the affliction bit on restore (004aee76). The goal saves
caster id, target id, x, y, tech (0060e9be).

What a load rebuilds **[sure for the code; the consequences are not yet traced]**:
`EEPCalamityHelper::Restore` (0053d1b0) clears its list, then for each saved calamity builds a
plain `EECalamity` (0x94 bytes, `EECalamity_004a7c73`, which runs `Reset_004a7d2d`: `+0x58` 1.0,
the ids `+0x80` and `+0x84` -1, every other field 0) and restores it; the class comes back from
its index (`GetClassByIndex_004a900e`). Every class's state lives in these base fields, so
nothing of a class's own is lost. `EECalamity`'s own slot 2 (`RepairPointers`) is the library's
default, but the helper's is not: `EEPCalamityHelper::RepairPointers` (0053d255) looks up each
calamity's caster by `+0x84` and, where the flag `+0x90` is set, its target by `+0x80`, and puts
them back (`FUN_004a850f`, `SetTargetUnit_004a8577`). A caster id of -1 is a trigger's. A
calamity whose caster or target is gone is deleted and its place cleared. So a loaded hurricane or
volcano goes on with the storm or the volcano it raised, a blow has its attacker, a Shield Battery
lets its unit go at its end, and Teleport and Time Warp have their units. Watched in NeoEE loading
a save of the user's with a volcano under way (2026-12-23): 004a8577 is called from 0053d2fb with
the volcano, and no other is raised. Before that date this section, from the class's slot 2
alone, said that both stay null.

`EEWorld::SetUpGame` (0052e7c8) then hands the restored list to the manager through
`FUN_004a90dd(major, minor, list)`, which clears the manager and appends each calamity, except a
plague, famine or fire (kinds 7, 8, 10) of a file whose version is 0.29 or older. The contagion
manager relinks each helper to the calamity at the index it saved (`FUN_004af54e`; the save writes
the calamity's position in the list, `FUN_004a8fe3`) and drops the helpers whose calamity is gone
(`RestorePointers` 004af67a); each calamity finds its helper by the handle `+0x78`
(`FUN_004af5a8`), and each helper re-marks its units afflicted (004aee76, the unit's `+0x250`
bit; the functors' infection is not run again, so no morale counter is raised twice).

What each saved field is, by class, read from the users' saves and the updates above: `+0x14`
the place (a target unit's tile for the unit calamities, the storm's last position for the
hurricane), `+0x60` the earthquake's start delay in **seconds**, `+0x68` the elapsed `f32`
milliseconds (not whole: the step is `+0x98`), `+0x6c`, `+0x70` the damage period and clock,
`+0x78` the earthquake's and hurricane's pulse accumulator or every other class's contagion
handle, `+0x7c` -1 for a Time Warp with no unit, `+0x3c`, `+0x40` Time Warp's recorded tile,
`+0x8c`/`+0x8d` the stage flags of 4.2 to 4.9, `+0x90` set while it holds a target (the unit
it was cast on, or its storm or volcano). The list `+0x2c` holds graphic handles (six zeros in every save), and the contagion's `+0x20`,
`+0x24` are its spread clocks.

The port restores them (`game::calamity_restore`, `World::restore_calamities`, called by the
app's saved-game start): each record becomes a `game::calamity::Calamity` with its caster
(`u32::MAX` for a trigger's), its `f32` clocks as saved, its contagion's units in order, and the
storm or the volcano it had raised; one whose caster or target is gone is dropped. Teleport's
departure point comes from its caster's record (`game::stood`). A plague in the user's saves
holds 110 units, so a calamity holds up to 2,048 (`INFECTED_MAX`) **[port-only]**, 255 before 2026-12-20, and 64 run at
once. `ContagionAddInfected` (004aea34) appends without a bound and without asking whether the unit
is listed; the spread skips the repeats when it infects (004aef93). The morale
counters (`+0x2c4`, `+0x2c8`) are kept with each unit: `EEComplexUnit::Restore` (005e191d, at
005e5d8c in the current branch) reads them as two `i32`s of step 12, just before the mana, and
the port restores them (`World::restore_morale`). Every complex unit of the user's saves holds 0
in both (none was saved under a battery or a cry). A battery restored after its graphic lowers
no counter at its end, so a unit saved under one would keep its raised morale.

## 8. Random draws, in order **[sure unless marked]**

All are on the world's synchronized `URandom` (checked in the disassembly for every call in
004a7000..004b0000). Within a tick they occur in calamity list order, then within each:

1. Earthquake: at its start, 2 draws per crack (up to 6); then one draw each time its shake
   accumulator passes 50 ms, independent of which player is watching.
2. Famine `Begin`: 2 draws per tile within 2 tiles of the point (at cast time, inside the cast
   action, not the calamity tick).
3. Fire and plague spread: one draw per candidate per spread check (§5).
4. Volcano object: 2 draws per lava target try (in its building's tick, not the calamity's).

Elsewhere: scenario triggers can start a random calamity 1..22 with one draw
(notes/triggers.md), and the computer prophets' analyzers draw for their scores
(notes/computer_players.md §5.6). Damage itself has no randomness.

## The port so far

`game::calamity` runs the earthquake. A cast is the ordered `Action::Cast { unit, tech, tile }`
(wire and save tag 11). The port refuses it unless:

- the caster is the player's own living unit;
- the caster is in the prophets' set (145);
- the caster holds at least the cost;
- the tech names a power the port runs and the caster's class is among its producers. Whether
  the player has it is not asked: `EEMCastCalamity::Execute` (004b455d) has no such test, and a
  power is never researched (`MarkResearched` 005bf335 refuses kind 5). The port asked until
  2026-12-20, which refused every cast a person ordered; the panel offers a power while it is
  available (005bef72);
- the tile is on the map; an unscripted caster must also be within the class's range plus the
  prophet's, both rounded (a scripted one walks there through the cast goal, below).

When it is cast, the cost comes out of the caster's power (`Unit::mana`).

Each tick the earthquake runs in the order described in 4.2:

1. It waits for the first shock to arrive.
2. It lays the cracks, with two draws each.
3. It makes one shake draw every 50 ms.
4. It grows to its radius over the first graphic's lifetime.
5. It strikes every standing building inside that radius, by `trunc(factor × 30 × pulses)` each
   time the 700 ms pulse passes, in `FindUnitsInCircle`'s order from the back. A building an area
   effect makes immune to calamities is spared when it stands alone; the parts of a gate or an
   airport are struck once between them. (Before 2026-12-12 the port struck a gate once for each
   part in reach, five times a pulse, and walked the units by index.)
6. It ends when its growth is over.

The famine runs as 4.7 describes:

1. When it is cast, it makes two draws for each tile within its 2 tiles, row by row. The order
   is **[guess]**.
2. At its first graphic's lifetime (5000 ms), it infects the living units of set 73 on the
   5 × 5 tiles around the cast tile, whoever owns them, sparing immune ones, in the region
   table's order from the back.
3. Its damage clock adds 50 ms a tick and takes off whole periods rounded to nearest, so blows
   land at 1050, 3050, 5050 ms. The first one after infection strikes at 5050 ms, for
   `min(250 × periods, hit points − 1)` when that is more than 1.
4. It ends at 7000 ms.

The plague, and the mech virus, which is the same class, run as 4.6 and 5 describe:

1. The cast is a separate ordered command, `Action::CastOn { unit, tech, target }` (wire and
   save tag 12). The target must be alive, of the class's set, within reach, and not immune.
   The target is the first unit infected.
2. A spread clock adds each tick and tries a spread every 1000 ms. The chance is
   `since × 0.001 × 0.1`, with `since` the milliseconds of the ticks between tries.
3. Each try takes, for every infected unit not held, one draw for every unit of the set in the
   square of tiles around it (`floor(x ± r)`, `World::units_in_square`, the region table's
   order), the infected unit included. A unit is caught when the draw is at most the chance
   (`since × 0.001 × chance` on the x87 stack) and its 3D squared distance is within `r²`.
   Those caught are infected afterwards, in that order, unless already ill or immune.
4. The damage clock works as the famine's, and each blow takes `damage × periods` (6 for the
   plague, 60 for the virus) from every living infected unit. Plague kills. The dead are let go.
5. It ends at the record's duration.

When a unit wider than a tile is listed, the original orders the list by unit id, lowest first
(`VectorSortUniqueErase_00411bd1`: every comparison of its sort reads `+0x24`, 0047f666,
00613f77 and 0047f772) **[sure]**, and so does the port (`game::regions::sort_by_id`). Until
2026-12-20 the port took it for a sort by address. Only which unit takes which draw depends on
it: the number of draws does not.

Fire runs through the same contagion code, cast with `Action::CastOn`, with three differences:

- Each unit it catches, the target included, at once loses `ROUND(0.5 × its maximum hit
  points)`. The share is the record's 0xb8 (50) × 0.01. That reading of the field is
  **[likely]**.
- It tries to spread on its damage period (4000 ms) rather than every second.
- It does not spread to a unit of another player whose stance toward the burning unit's owner
  is war.

Fire does 65 every 4000 ms and lasts 70 s. A burning unit held inside a container takes no
blow (`EEFireFunctor::ApplyDamage` 004af915 returns when the unit's outermost container,
`+0x1cc` followed to its end, is not itself, which holds whenever the link is set, so a gate's
doors and posts are spared too; `World::contagion`); it stays infected and burns again once
free. The
same function clears the unit's byte `+0x334` when set, which `notes/trigger_object_effects.md`
calls its stance byte (reset there to the class's `+0x613`) **[gap: its meaning; not ported]**.

The hurricane and the anti-matter storm run as 4.3 describes:

1. The cast is `Action::Cast` on a tile, and the hurricane's tile must be water, height below 0.
2. After its first graphic it spawns its storm unit (182 or 660) at the place for the caster's
   player. The hurricane's first graphic reference is 0, the "None" record, which the port
   reads as no graphic, so the storm comes at once **[guess]**.
3. The storm moves by its own behavior ("Sea"), and the calamity follows its position.
4. Every 1000 ms each unit of set 75 within 5 tiles plus its own collision radius takes
   `100 × pulses`, when its owner is one the caster is at war with, not nature, and not immune.
   The attacker is the storm.
5. At 80 s the storm is killed outright.

The check that no other storm stands near the place is not ported.

The Shield Battery and the battle cries, with the Ion Pulse Cannon, run as 4.8 describes:

1. A unit may cast a power when its class produces the power's tech, as a prophet its
   calamities and a hero its battle cry (`UnitMayCast_005befcb`). Only a prophet adds its own
   range.
2. The battery is cast with `Action::CastOn` on a unit of set 85. Its graphic's 600 ms later
   the unit's raised counter (`Unit::heartened`) goes up by one. When the battery ends at
   45 s, the counter goes down again.
3. A cry is cast with `Action::Cast` on a tile. Once its graphics have played (at once for
   the cries, 1850 ms for the cannon), every living unit of set 86 that stands within one tile
   of the place's tile (a 3 × 3 square, by the unit's centre **[guess]**) and whose owner the
   caster's player is at war with has its lowered counter (`Unit::shaken`) raised. A unit
   that dies is let go, and the rest are let go at 90 s.
4. Damage from an attack passes area morale first, then the counters: raised takes away
   `round(0.8 n)`, lowered adds `round(0.6 n)`, both from the same `n`.

Prophet calamities' damage skips morale, as kind 2 does. The mech powers' damage is kind 3,
which goes through morale and the counters; for now that covers the mech virus and the
anti-matter storm.

Both counters are checksummed and saved with each unit (save version 34).

The volcano runs as 4.4 describes:

1. The cast is `Action::Cast` on a tile. It is refused unless the volcano object's footprint
   (`size` tiles from `size / 2` before the tile) lies in the map's diamond, off its edge
   lines, with nothing on it that would stay in the way (`game::calamity_sites`). A hurricane
   is refused on a tile whose lowest corner is not below 0, within 7 tiles of the diamond's
   edge along either axis, or within 1.5 × the storm's inner sphere of a living storm.
2. Once its first graphic's delay (10 s) has passed, the volcano object (366) rises at the
   place for the caster's player, kept in the calamity's `storm`. Mobile units on its footprint
   go to the first tile, ring by ring around it, they may stand on; walking ones too (the
   original sends those to their first waypoint off it).
3. The volcano object throws its lava by its script. Condition 2030 picks the point, with two
   16-bit draws a try (**[guess: the generator's scale]**), at most 64 tries, and makes it the
   volcano's ground goal at the exact point, at its tile's lowest height
   (`PickLavaTarget_004adb20`). Until 2026-12-12 it aimed at the tile's centre, and until
   2026-12-21 the launch took the ground's height at the point instead of the goal's.
   Condition 2031 holds for a ground goal once reloaded. An unscripted volcano (no scripts
   loaded) throws on its own each time it is reloaded and seeks no enemy.
4. Lava is an ordinary shot, but spares units immune to calamities, on the target and in the
   splash.
5. Past its duration (310 s) the volcano is killed.

The Resonator runs as 4.8 describes. A hero casts it on a place with `Action::Cast`. After its
graphic, the units of its set in its square that the caster's player is at war with are
afflicted, as the cries take theirs. Its damage clock is the contagions' (§5), and each
period every living afflicted unit loses `round(its own attack × 7 × periods)` from the caster,
through morale. A trigger cannot start it.

Neither needs new state: the volcano is the calamity's `storm`, and the Resonator uses the
afflicted list, flag and clock that the other calamities save and checksum.

Live calamities, with their clocks and afflicted units, are checksummed and saved (save
version 13, with the plague's spread clocks and the hurricane's storm).

Simplifications:

- A scripted caster walks into range through the cast goal (below); an unscripted one casts at
  once when in reach and is refused otherwise. The cast does not come from the player's
  selection.
- A garrison's container is not singled out.
- The damage factor is the Standard variant's until the scenario's variant is read.
- The simulation makes the cracks' and the shake's draws (`URandom::Generate`) to stay in step;
  the view draws both (`crates/app/src/quake_view.rs`), and the cannon's and the battery's
  graphics on the units they catch (`crates/app/src/unit_effects.rs`).

Teleport and Time Warp run as 4.9 describes (`game::displace`):

1. Teleport is cast with `Action::Cast` on a tile; it freezes its caster. Time Warp is cast with
   `Action::CastOn` on a unit of its set; it records the unit's tile and freezes it. A trigger's
   Teleport never starts (no caster); a Time Warp on a unit off the map spends the power and
   does nothing **[likely]**.
2. At the wait (Teleport's first graphic, Time Warp's second) the unit leaves the map: held,
   blind, off the active list from the next tick, and still frozen. Its speed, kept while it
   stood frozen, is set to 0 (`TakeUnitOffMap_005ef8a8`, 005ef9c9) **[sure: late games 92049
   and 92063]**.
3. At the duration less the wait it comes back on the centre of the first tile, ring by ring
   within the radius, its class may stand on: around the place, then where it left, for
   Teleport; around its recorded tile for Time Warp. With no such tile it dies, leaving no body.
   Teleport's caster keeps `max(1, round(hit points × share))` and is thawed.
4. Either ends early when its unit dies. At its end Teleport thaws its caster; Time Warp thaws
   its unit, drops its goals and build queue, and sends it to Idle, or to Circle alone if it is
   an airplane. A second Time Warp whose lift comes while the first has the unit away ends at once
   (004ace89, `+0x7c` −1), and its end thaws and idles the unit off the map (004ac93d) **[sure]**.

The unit comes back through the free-spot search (`FUN_0062e201`, `game::free_spot`,
`notes/movement.md` 5.6) with both callers' flags (unchecked, from the tile itself), round its
footprint's side, at the point the search finds with room among the units there **[sure]**; a
unit whose class has no radius finds none and dies. The new state (where the unit left or the recorded tile, and the returned
and ended flags) is saved and checksummed with each calamity (save version 54).

The cast goal (`game::behavior::casts`, 3.2) drives the prophets' scripts, which the port now
runs (CastCalamity 2017, PrepareToCastCalamity 2028, PostCalamityFlee 2029 and CalamityPreCast
2030 are ported actions):

1. A cast command to a scripted caster whose script has CastCalamity replaces its goals with the
   cast goal (player-initiated) and enters PrepareToMove, as `EEMCastCalamity::Execute` does. The
   command's own checks (the caster, its power, the tile or the target's set and immunity) are
   made first; reach is not.
2. The goal leads to its target unit's tile, or its tile; Teleport's leads nowhere, since it
   measures from the caster (`GoalTargetPosition_0060e605`: the goal's slot 2 and the range
   test). UnitInWeaponRange holds within `round(class range) + round(prophet range)` of the target
   unit on the ground (`DistanceToUnit_00489d06`), or of the tile's centre in space
   (`GE3DPoint::DistanceToSquared`; the caster's cruise altitude `+0x210` for the height when
   above 0). FacingEnemyUnit holds within 2.5° of the target unit or the tile's centre (both
   asked with mode 0, 0060eadc and 0060eafb; slot 10, 0060e80b, is the tile's centre for Teleport
   too, so its caster turns first). EnemyUnitDestroyed holds for a
   target unit dead or off the map. CalamityTargetStillValid holds while the caster has the cost
   and the tile is on the map.
3. CastCalamity's entry stops the caster and casts: on the target unit for a unit power, at the
   tile for a place power, paying the cost; its clock restarts, and OneSecondElapsed and
   OneAndAHalfSecondsElapsed read it. The scripts then go Idle, which drops the goal.

The goal is saved as goal tag 11 (save version 54). Gaps: CanCast's immunity-area and player
tests, CalamityPreCast's class slot 12 (the volcano's), and the elapsed conditions under other
goals.

Scenario triggers start calamities too (game kind 2, `notes/triggers.md` 4.5). The effect's
calamity, or with 0 a random one of 1..22 from one draw, starts with no caster and no cost.
It goes at the centre of the effect's object's area, or else on the object's first living unit,
which plague and fire strike. The calamity belongs to slot 0, because the trigger's player is
not read **[guess]**.

## 10. What the player sees and hears

The view's part (`app::calamity_view`, fed from `app::effects` and `app::game_sounds`; the
world is only read):

- A calamity is in the manager's list from the tick its `Begin` succeeds
  (`EECalamityManager_cpp_004a9130`), so one a frame has not seen before has just begun. Its
  record's sound (0xd4, a `dbsounds` position) sounds at its point, placed by the calamity's
  position (`EECalamityClass::UpdateSoundParameters` 004a8874). The area effect's `Begin`
  (004a98ed) plays its class's `+0x34`, which `EECCAreaEffect::InitializeFromData` (004a9bb2)
  fills from 0xd4 **[sure]**; the other kinds' start sounds are taken as the same record field
  **[likely]**.
- The area effect places its first graphic (0x94, class `+0x28`) at the source point, at the
  terrain height there, 0 over tile classes 1 and 10, through `FUN_004fb6d4`, keeping its id at
  `+0x74` **[sure]**; the hurricane's casting graphic and the volcano's rising graphic are shown
  at the point the same way **[likely]**.
- Its functor (`FUN_004a742f`, given the class's `+0x2c`, record 0x98, and `+0x30`, 0x9c)
  shows the 0x98 graphic on each unit it infects, at that unit's terrain height
  (`EEAreaEffectFunctor::Infect` 004a7486) **[sure]**.
- The earthquake's, the hurricane's and the volcano's `StartSound` (004aa201, 004aaf7c,
  004add37) start the class's sound (the earthquake's `+0x30`, record 0xd4) at volume 0 and pitch
  1, looping by the sound record's own byte (`+0x2c`), and keep it in the instance (`SetSound`
  004a8543, `+0x50`); its volume and pan follow the position (004a8874). The earthquake's volume
  is `EECCEarthquake::UpdateQuakeSound` (004aa4e7): the class's `+0x50` before the cracks and
  `+0x54` after (instance `+0x8c`), held to 0..1; `InitializeFromData` (004aa312, read from the
  disassembly) fills `+0x58`, `+0x50`, `+0x5c`, `+0x54` from record 0x64, 0x68, 0x6c, 0x70
  (0, 0.2, 0.05, 0.3), and `+0x30` from 0xd4 **[sure]**. The port loops them while the
  calamity lives.
- Each class's start of its sound, read from the code (2026-11-28): the earthquake
  (`Begin` 004a9f8e, after 004a9fb6), the volcano (`Begin` 004ad79f) and the hurricane through
  `StartSound` (slot 11), the hurricane's only as its storm rises (`Update` 004ab020); the
  famine (004ab4a0), the Shield Battery (004abaf2) and fire (004aaa25, when it has one) play
  theirs in `Begin` at volume 0 and pitch 1 and set it each tick through
  `UpdateSoundParameters` (004a8874, called by every `Update`); the cries and the Ion Pulse
  Cannon (004a950a) and the Resonator place theirs at the point. The app starts every kind's at
  the cast but the hurricane's, which starts as the app first sees its storm; calamities are
  told apart by their serial (`game::calamity::Calamity::serial`, saved), which a moving storm
  keeps, so its loop follows it. `Begin` shows the first graphic at the point for the
  area effect, the cries and the hurricane only when a unit cast them (`+0x48`, the unit
  `FUN_004fb6d4` sends it from), the volcano's half a tile left and a tile and a half below
  the point (`DAT_00824ad0`, `DAT_00827584`, through `CreateEffectAtPoint_004fb842`), the
  battery's between the caster and its unit (`CreateEffectBetweenUnits_004fb4df`), fire's on
  its unit (`CreateEffect_004fae07`, shown), and fire's functor its second graphic on each unit
  it catches (`EEFireFunctor::Infect` 004af994, shown). The plague's spread effect
  (`EECCPlague::CreateSpreadEffect` 004ac025, given the class's `+0x2c`, record 0x94 for this
  class), only with a caster, sends the first graphic from the caster to its unit as a beam for
  type 64 (the Mech Virus's, shown), and hands type 35 (the Plague's) from the caster's position
  to the unit's to `CreateGroundMarkingEffect_004fbc68`, whose factory builds only types 0x1a
  (the earthquake's strip), 0x25 and 0x2d and returns nothing for any other: the Plague shows no
  spread effect. Time Warp's `PlayEffect` (004acb8a) makes its second graphic ("out") or its
  third ("in") at the point its callers hand it (the unit's position lifted by its height,
  `FUN_005ec90c` with 1: its model's box top at its frame, turned, times its scale, times its
  share of hit points while unfinished; and 0.2, `DAT_008254ec`), keeps it at `+0x74`, and plays
  the class's `+0x3c`: record 0xd8, the second sound (`InitializeFromData` 004aca28, read from
  the disassembly: `+0x38` 0xd4, `+0x3c` 0xd8, `+0x40` 0xb4, `+0x28`..`+0x34` the graphics 0x94,
  0x98, 0x9c, 0xa0); the app does so (`app::warp_view`). The Resonator's `Begin` keeps its first
  graphic at `+0x74` and its sound (`SetSound`), and its `End` (004a9a35) takes the graphic away
  (`FUN_004fbeb2`) and stops the sounds; the app drops its kept beam and stops its sound as the
  calamity leaves the list. Its `Begin` tests the tile under its source for water
  (`EECCLeprosy::GetSourceLocation` 004ab59a: the caster's position, else the calamity's point;
  `World::calamity_source`) and stands the graphic at the ground's height under the point.
- A calamity cast on a unit stands on the unit's tile (`EEUnitCalamityClass::CreateCalamity`
  004afca6: `+0x1c`, `+0x20` as whole floats, z 0), not its centre; the port places it so
  (`World::unit_calamity_point`). Only the view and the saved point read it.
- Not shown yet **[gap]**: the earthquake's graphic sent from the caster, its cracks and its
  camera shake (004aa409, 004aa52e: the shake's angle is the simulation's draw, which the view
  does not see); the plague's tile graphics; the plague's graphic on each unit it infects (the
  unit class's `+0x3cc`, 004afc69); the immunity graphic.

## 9. Open questions

- How a prophet's power `+0x2d0` regenerates, and its maximum.
- The storm unit's movement (its unit actions). The volcano's firing rate is now read (4.4).
- `FUN_004a9fb6`'s units for the earthquake start delay, and the graphic fields `+0x18`,
  `+0x6c`, `+0x74` per graphic in dbgfxeffects.
- What the volcano's class slot 12 (called on CalamityPreCast's entry, 0060e3c1) does.
- dbcalamity 0xe8, 0xa0, and the hurricane's 0xbc..0xc4.
- `EECalamityManager_cpp_004a90dd`, which removes every calamity except plague, famine and fire
  unless a flag or a count above 29 is given **[gap: when it runs]**.
- Whether the world checksum includes the calamity and contagion managers.

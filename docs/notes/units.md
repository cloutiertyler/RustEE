# Empire Earth units: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) represents units and advances them each physics tick,
as input for the `units` milestone. Companion to `notes/world.md`, which covers the map, the
coordinates, passability, visibility and the tick's timing; this note does not repeat those.
Addresses are in the base-game EXE. `FUN_x` names are unnamed functions in
`named/src/empire-earth/`; `URandom::*` is the engine export from `Low-Level Engine.dll`. A few
facts were checked against the binary itself (`binaries/Empire Earth.exe`: vtable slots,
call-site registers, short strings below the export's string threshold) and against the user's
install (`game/data/unit ai scripts/*.tai`, `game/data/db/dbobjects.dat`). Everything below
describes behavior; it is not code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed.

Two corrections to the brief, up front:

- **`EEA*` classes are not unit actions.** They derive from `EEAction` and are UI and session
  operations (`EEACenterCamera`, `EEASaveGame`, `EEALasso`). Unit behavior is
  `EEUnitAction`, a node of a data-driven state machine loaded from text scripts (section 3.3).
- **`EECPBehavior` / `dbcpbehavior` is the computer player's attribute table**, and
  `dbunitbehavior` is the unit *stance* (Scout, Stand Ground, Guard, Aggressive...). Neither is
  the unit state machine.

---

## 1. Class hierarchy and fields

### 1.1 Two kinds of unit, one class object per type **[sure]**

```
RTSUnit (vtable 00833a78)            refcounted base: id, tile, list links
  └ EEUnit (00831fd8, 0x48 bytes)    "simple unit": owner, unit class, stats, HP, resource
      └ EEComplexUnit (00831494)     everything that moves, fights or acts (~0x348 bytes)
```

Every unit type in `dbobjects` becomes one `EEUnitClass` object (ctor `EEUnitClass::EEUnitClass`
0061c35b, built by the factory `EEUnitClass_cpp_0062188d`, which switches on `dbobjects.unit_class`
to pick a subclass: `EEUCLand`, `EEUCBuilding`, `EEUCProjectile`, `EEUCAirplane`, `EEUCNaval`,
`EEUCResource`, `EEUCAmbient`, `EEUCLandCitizen`, `EEUCGate`, `EEUCMissile`, ... 30 in all). The
unit class is the strategy object: almost all per-type behavior is a virtual on the class, called
with the unit as argument. Buildings, projectiles, resources and animals are not separate unit
classes in the C++ sense; they are `EEComplexUnit` (or `EEUnit`) instances whose class object is
an `EEUCBuilding`, `EEUCProjectile`, and so on.

The constructor's derived fields **[sure]** (`port/units20`): it cuts the line of sight at 32
(`DAT_00832074`, logging the record; no shipped class sees farther); `+0x61f` is set when one of
the first `buildable_tech_count` techs of the record's buildable list (`dbobjects+0x47c`, looked
up by `FUN_004019a1`) is of kind 5, a power: the 24 prophet classes in the data, read by the
computer players' personality draws and armed tests; `+0x621` when one of the first eight of
the nine command buttons is Set Unit Behavior (29), which `EEMSetUnitBehavior::Execute`
(004bff1a) requires of each selected unit it sets the stance of; `+0x623` when one of them is
Patrol (18) and the class's script has GetNextPatrolPoint (8020, `GetActionEntry_00622017`),
read by `EEActiveGroup::DispatchGoal` (005dd463). The 25 graphic effect handles
(`FUN_00404c83` on `dbobjects+0x24c..+0x2b0`, each reference counted) are presentation. Port:
`game::classes` (`Class::{casts_powers, sets_behavior, patrol_button}`, `mark_powers`,
`LINE_OF_SIGHT_MAX`); the stance order's test in `game::panel_orders`.

Which C++ class an instance gets is decided per unit type: `EEUnitClass::CreateUnit` (slot 13,
0061eb9d) and `CreateUnitAtTile` (slot 12, 0061ed60) build an `EEComplexUnit` (`FUN_005ea105` →
`FUN_005ed24b`) when class `+0x4b0` is 1 (the first ctor argument) or the object id is 0xdf, and a
bare 0x48-byte `EEUnit` (`FUN_00616776`) otherwise. A simple unit has no actions, goals, physics
or world-list node; it is a passive object with an owner, tile, HP and resource amount.

| Class layer | Key virtuals (slot: meaning) |
| --- | --- |
| `RTSUnit` | 4 `GetShortDebugString`, 7 `Restore`, 11 `Save`, 17 OOS dump, 19 checksum |
| `EEUnit` / `EEComplexUnit` | 24 kill (`EEComplexUnit::virtual_24` 005ed43f), 25 set-owner-ish (called with a flag after creation), 29 tile changed (LOS, see world.md §4.2) |
| `EEUnitClass` | 12/13 create unit, 29 **enter action** (`virtual_29` 0061ad41, a switch on action id), 30 `InitializeUnit` 0062113b, 39 **evaluate condition** (`virtual_39` 0061b677), 45 **`UpdateUnit`** (per-tick work), 48 entered Dying, 54 "I was attacked" (assist logic) |

### 1.2 `RTSUnit` fields **[sure]**

From the reset `FUN_00628cdd`, `RTSUnit::Save` 00628e8e / `Restore` 00628d9e, the bucket insert
`FUN_0055fb66`, and the save labels `RTSUnit-UnitID`, `RTSUnit-TileX`, `RTSUnit-TileY`.

| Offset | Width | Meaning | Evidence |
| --- | --- | --- | --- |
| 0x00 | 4 | vtable | |
| 0x04 | 4 | reference count (`UReferenceCounter`; release is `FUN_004fcad3`) | ctor sets 1; every list that holds a unit increments it |
| 0x08 | 4 | node in the world's list of complex units (`{next unit, ...}`, 8 bytes); null for simple units | `FUN_00628ca3(1)` allocates it only for complex units; checksum walk in `EEPhysics_cpp_00545ebf` |
| 0x0c / 0x10 | 4+4 | next / previous in the owner's unit list | `FUN_0055fb66`, `FUN_00628d0a`, every `player+0x450` walk |
| 0x18 | 4 | owning player (`EEPlayer*`) | `FUN_0055fb66`; OOS dump prints `player+0x45c` as Owner |
| 0x1c / 0x20 | i32 | tile x / y; −10000 (`0xffffd8f0`) means "not on the map" (garrisoned, carried, not yet placed) | reset; `GetShortDebugString` "uid %d at %d,%d" |
| 0x24 | u32 | unit id (section 2); −1 until registered | reset; Save/Restore |
| 0x28 | u8 | queued for delete | OOS "Queued for delete"; set by `FUN_0055fd76` |
| 0x29–0x2b | u8 ×3 | flags (0x2b saved; 0x29 cleared on restore) | Save/Restore |

### 1.3 `EEUnit` fields **[sure unless marked]**

From `FUN_00616bdd` (reset), `FUN_00616b33` / `FUN_00616b8a` (init), `EEUnit::Save` 00616ebf,
`EEUnit::GetShortDebugString` 006168cd ("res %d / %d", "obj %d"), `FUN_00616f30` (set HP).

| Offset | Width | Meaning |
| --- | --- | --- |
| 0x2c | 4 | `EEUnitClass*` (object type at class `+0x4b8`) |
| 0x30 | 4 | `EEComplexUnit*` to itself for complex units, null for simple ones. A downcast shortcut: the OOS dump and the checksum read every complex field through it, so `unit->[0x30] + X` in the decompilation is just `unit + X`. |
| 0x34 | 4 | per-player stats record for this object type: `player+0x878[object_id]`. Holds the *upgraded* values: `+0x144` max HP, `+0xa4` LOS, `+0xac` max velocity, `+0xb0` angular acceleration, `+0xb4` max angular velocity, `+0x8c` conversion %/s, `+0x138` reload ms, `+0x12c`, `+0x70` sound |
| 0x38 | u32 | resource type |
| 0x3c | i32 | hit points (integer). Save writes `hp / max_hp` as an f32 ratio; restore reads the ratio back **[likely]** |
| 0x40 | i32 | resource amount |
| 0x44 | u8 | flag |

### 1.4 `EEComplexUnit` fields

From the full reset `FUN_005ecd26` (called by the ctor `FUN_005e8394` and on re-init), the
labelled out-of-sync dump `EEComplexUnit::virtual_17` 005eb579, the checksum
`EEComplexUnit::virtual_19` 005ec507, `EEComplexUnit::Save` 005e6c29, and the callers named below.
Offsets are bytes from the unit.

| Offset | Width | Meaning | Tag / evidence |
| --- | --- | --- | --- |
| 0x58..0x6c | | small containers (one is the "Cit Build Que", size at 0x68) | [likely] OOS dump |
| 0x7c | 0x14 | **waypoint deque**: 12-byte `{x, y, z}` points; start at 0x88, count at 0x8c | [sure] OOS "Waypoint Size / Waypoint[%d]" |
| 0x94 / 0x98 | 4+4 | **goal queues**: a vector of 0x28-byte deques (queue 0 is the unit's own orders; 1–3 used by airplanes, transports, rally) | [sure] `FUN_005f05bd`, OOS "GOAL Queue(%d)" |
| 0xec..0x104 | | area effects generated by / affecting this unit | [sure] OOS, checksum |
| 0x10c..0x114 | f32 ×3 | projectile start point | [sure] OOS |
| 0x130..0x16c | 64 | `GETransformation`: 4×4 matrix, translation at 0x13c/0x14c/0x15c = model x/y/z in tile units | [sure] OOS "Trans (r,c)", "Model Location" |
| 0x174 | f32 | body scale: 1 from Reset, then class `+0x42c` (`Initialize_005ed24b`); a carrier airplane shrinks it while low (`notes/combat.md` 2.5.3) | [sure] |
| 0x17c / 0x180 / 0x184 | f32 | yaw / pitch / roll velocity | [sure] OOS |
| 0x1a4 / 0x1a8 | i32 | collision tile x / y (−10000 = none) | [sure] OOS |
| 0x1c8 | 4 | active group (`EEActiveGroup*`) the unit belongs to | [sure] OOS "has an active group", `EEGroup::RemoveUnit` |
| 0x1cc | 4 | container this unit is inside (transport, garrison), else 0 | [likely] activation callers |
| 0x1d0 | 4 | next unit in the same container chain | [likely] Dead action loop |
| 0x1d8 | 4 | home airport (airplanes) | [likely] |
| 0x1e8 | 4 | **current action** (`EEUnitAction*`; its `+0x24` is the action id) | [sure] OOS "Action", `FUN_005efcf0` |
| 0x1ec | 4 | last player-visible goal (not an auto-waypoint) | [likely] `FUN_005f05bd` |
| 0x1f0 | 4 | **current goal** (`EEUnitGoal*`, head of queue 0) | [sure] OOS "Current Goal" |
| 0x204 | 4 | turret angles, radians, one per turret of the graphic (`notes/combat.md` 2.8); count at `+0x2f4` | [sure] `ResizeTurretAngles` 005ea12d, `FUN_0062428c`, Restore |
| 0x208 | i32 | stance: `dbunitbehavior` index | [sure] `InitializeUnit`, `EEMSetUnitBehavior` |
| 0x210 | f32 | cruise altitude | [sure] OOS |
| 0x220 | f32 | **bob phase, radians** (ships' and helicopters' bob, `notes/movement.md` 6.1, 6.3; not the facing); default 2π, or `2π·random` from the synchronized generator when the reset is asked to, which `Initialize_005ed24b` always does | [sure] `FUN_005ecd26` |
| 0x22c | f32 | class value copied at init (class `+0x4a4`) | [guess: speed scale] |
| 0x230 / 0x234 | f32 | 2D velocity components used by the physics models | [likely] `EEPMHelicopter::virtual_3` |
| 0x238 | f32 | scalar velocity | [sure] OOS "Velocity" |
| 0x248 | f32 | collision-resolution count | [sure] OOS |
| 0x254 | u32 | game time (ms) of the next idle re-evaluation | [sure] `FUN_005f0f7e` |
| 0x25c | i32 | item in production (tech id; 100000 = none) | [likely] `FUN_00624df8` |
| 0x260 | i32 | animation | [sure] OOS |
| 0x264 | i32 | current physics action (0 follow waypoints, 1 turn to target, 3 stand, 4 stop, 5 turn to facing, 6 dead: `notes/actions.md` 1.3 corrects "3 dying") | [likely] OOS "CurrentPhysicsAction", writers in slot 29 |
| 0x268 | i32 | current physics order (default 5) | [sure] OOS |
| 0x278 | i32 | crew hit points | [sure] OOS |
| 0x27c | i32 | production countdown, ms | [likely] `FUN_00624df8` |
| 0x28c | i32 | flight time | [sure] OOS |
| 0x29c | i32 | last-seen HP (for damage-taken conditions) | [likely] `EEUCLand::UpdateUnit` |
| 0x2a8 | i32 | rot timer, ms (set on entering UnitRotting, decremented by UpdateUnit) | [likely] |
| 0x2e4 | i32 | ammunition (class `+0x5a0`) | [sure] OOS, `InitializeUnit` |
| 0x304 | u32 | "times updated" counter | [sure] OOS, checksum |
| 0x335 | u8 | accepts player commands (default 1) | [sure] `FUN_005dd463` skips units without it; cleared by a trigger's freeze (005af257), death (006201ee) and a landing or bombing airplane (005fbba0) |
| 0x336 | u8 | clearance granted (air traffic) | [sure] OOS |
| 0x33b | u8 | skip the state machine in the tick (default 0) | [sure] `FUN_00547e0e`; meaning [gap] |
| 0x340 | u8 | construction finished (`AssignFarmGoal_00629ce5` builds a farm without it; the smart-farmers sort puts finished farms last; `notes/citizens.md` §6.5) | [likely: was read as "area effects enabled"] |
| 0x347 | u8 | class `unit_class` is 6 or 0x16 (special transport/fortress handling) | [likely] `FUN_005ed24b` |

The unit's stats come from three places, and the port needs all three: the class object
(`dbobjects` values, shared by every player), the per-player stats record at `+0x34` (upgraded
values, one per player per object type), and the unit's own mutable state above.

---

## 2. Identity, registration and lookup

### 2.1 Ids **[sure]**

`RTSPlayer::virtual_10` 0055f8fb (add unit to player) assigns
`id = player_index << 24 | counter`, where the counter is `player+0x458`, incremented and masked
to 24 bits per unit. Ids are therefore unique per player, monotonic, and never reused until the
24-bit counter wraps (16.7 million units per player). `player+0x45c` is the player index and
`player+0x460` the number of units added. The top byte is used directly for lookup.

### 2.2 Lookup **[sure]**

`FUN_0053b889` (on the world, 0x918300) rejects ids whose top byte is not below the player count
(`world+0xcc`) and passes the rest to `FUN_0055fafb` on that player. The player keeps **128 hash
buckets** at `player+0x38 + 8·(id & 0x7f)`, each `{first unit, count}`. All of a player's units
are in one doubly linked list (`player+0x450` head, `+0x454` tail, linked through unit
`+0x0c/+0x10`), and `FUN_0055fb66` inserts each new unit right after the first member of its
bucket, so a bucket's units are contiguous in the list. Lookup walks `count` units from the bucket
head comparing ids. `EEPlayer::DeleteQueuedUnits` (0055f947) unlinks a unit: the head and tail
step past it, and a bucket whose first it was takes the next unit in the list as its first. So
a bucket reads its first unit, then the rest newest first; an emptied bucket refilled goes to the
tail. A unit made during a tick joins at the tick's end (`RTSPlayer::AddPendingUnits`
0055f8bb). The port keeps the list as the original does (`game::owner_lists`) and walks it
wherever the original walks `player+0x450`. The list holds the PathPoint units too (patrol and
town points, object 0xdf): `AddUnit` lists them as any unit, though `ActivateUnit` refuses them,
so a point holds its id's bucket and the player's count (`+0x460`, trigger attribute 9) includes
it. The port keeps points outside its unit table, so each is a node of the list of its own
(`game::owner_lists`, 2026-11-28): listed when its id is taken (`World::take_id`), at the tick's
end when made in one, and unlinked at the tick's deletions when a town's merge or resync deletes
it (`game::town_patrols`). So is a projectile, listed at its launch and unlinked at the deletions
of the tick it goes in (until 2026-12-22 the port never unlinked one: its bucket stayed filled, so
later units joined it out of place, and the player's count kept growing). Goals and other objects store unit ids and resolve them through this path
when restoring (`EEUnitGoal::RepairPointers`).
A unit rebuilt in a tick (0062f192, 0062f2e5) stays listed until the deletions at the tick's end
(0055f947), which come after the tick's new units have joined (0055f8bb), so a new unit whose id
falls in an old one's bucket takes its place rather than the tail (NeoEE's game 319, tick 9,309).

### 2.3 The world's unit collections **[sure unless marked]**

The world is a static object at **0x918300** (call sites load `ecx = 0x918300`); the globals in
`notes/world.md` are its fields (`DAT_00918374` players = `world+0x74`, `DAT_009183cc` player
count = `world+0xcc`, `DAT_009183bc` map = `world+0xbc`).

| Where | What | Order |
| --- | --- | --- |
| `world+0x18` (`DAT_00918318`) | singly linked list of every complex unit, through each unit's `+0x08` node | the order used for the checksum and the OOS dump |
| player `+0x450` | the player's units (simple and complex), with the 128 buckets | insertion order within each bucket |
| `world+0xad0` | map from unit id to entry, for the active set | by id |
| `world+0xadc` | **active-unit deque** (start `+0xae8`, size `+0xaec` = `DAT_00918dec`) | activation order |
| `world+0xaf0` / `+0xb04` | pending activations / pending deactivations (deques of unit pointers) | request order |

**Only active units are ticked.** `FUN_00530896` (activate) and `FUN_00530913` (deactivate)
append a unit to the pending queue if it is not already there (and never for object 0xdf).
`FUN_0053066a`, the first thing a physics tick does, drains both queues: a pending activation
whose id is not in the map is pushed on the deque's back and entered in the map; a pending
deactivation whose id is in the map is erased from both. So membership changes made during a
tick take effect at the start of the next one, and the deque never changes while it is being
iterated.

There is one more caller **[sure]**: a trigger's object to area effect
(`ObjectToObject_005b32cb`, `notes/triggers.md` 4.1) drains both queues as its last step. A
unit's leaving and joining asked for in one tick would otherwise cancel badly: the joining is
passed over, since the unit is still in the map, and then the leaving erases it. The Trojan
War's trigger 29 takes the Horse off the map and puts it back with its next effect, so this
flush is what keeps the Horse, and the kings in it, alive to orders inside Troy.

Who is active **[likely]**: a unit is activated when it is placed on a tile and is not inside a
container (`FUN_00616f9d`, `FUN_005eed30`, `EEPlayer::virtual_10`), unless its class is *inert*
(class `+0x614`, from `dbobjects` byte 0x36c). Inert classes, 126 of 724 records in the data
(houses, walls, scaffolding, ambient props, waypoint and path markers, runways), are activated
only when their HP falls to zero (`FUN_00616f30`) or they are killed
(`EEComplexUnit::virtual_24`), so that they can play out their death. Units that leave the map
(boarding a transport, garrisoning) are deactivated (`FUN_005eed30`, `FUN_005f1182` callers).

The rules, read 2026-11-28 **[sure for the code]**: `ActivateUnit` (00530896) refuses a unit
with no id yet and object 0xdf (PathPoint), and `DeactivateUnit` (00530913) object 0xdf too.
`EEPlayer::AddUnit` (005549d1) and a unit's first tile (`FUN_00616f9d`) activate a unit on the
map, in no holder, unless its class is inert with hit points left; `FUN_00616f30` (setting hit
points) activates an inert unit once they are below 1, and `EEComplexUnit::Kill` (005ed43f) an
inert unit at once. A unit set down from a transformation (`FUN_005ef8a8`'s caller at
005ef8f0) is activated with no inert test. The start's rebuild (`FUN_00530989`) lists the same
units: in no holder, on the map, not object 0xdf, and not inert with hit points. "In no
holder" is `+0x1cc` clear, which is also a chain's link: a gate's doors and posts are never
updated, and the doors take the head's action as it enters one (`notes/actions.md` 7.1).
Nothing takes an inert unit off when its hit points rise again. The port: `World::joins_when_placed`
(`crate::active`), with `World::order_start_list` and the kill.

---

## 3. The tick

### 3.1 Where units run in the physics tick **[sure]**

`EEPhysics::virtual_8` 00546c63 (world.md §6.3) calls, in this order: `FUN_0053066a` (apply
pending activations/deactivations), then several managers, then **`FUN_00547aad`**, which:

1. sets `DAT_008abc84 = max(1, ceil(active_count / 2000))` (a multiplier the physics models apply
   to velocity components, `EEPMHelicopter::virtual_3` and part-030 ~9217) **[likely: a
   load-shedding scale; constant at 1 below 2,000 active units]**;
2. calls every player's `virtual_37` (slot 37, `EEPlayer::virtual_37` 0055c802) in player-index
   order: group upkeep (the selected group `+0x9bc`, `+0x9c0`, 20 saved groups, active groups),
   the player's timed events, and the healing aura tick;
3. walks the **active deque from the back to the front** (index `size−1` down to 0; read from
   the binary at 00547b2f) and calls `FUN_00547e0e(unit)` for each.

The area effects (`FUN_00547742` → `FUN_00663dbd` on a fixed period) run just before this
function, not after it (`notes/parity.md` 5.2). Then the effect manager (`FUN_004fc94e`,
`EEEffectManager`), calamities (`FUN_004a920d`), computer players
(`FUN_0042f395`, round-robin, one per interval) and the scenario/trigger manager
(`FUN_005a1ed2`) run after the units.

### 3.2 One unit's tick: `FUN_00547e0e` **[sure]**

1. Unless `unit+0x33b` is set, run the **action state machine** (`FUN_005f0f7e`, below).
2. Call the class's **`UpdateUnit`** (slot 45). The base is empty (006048ab); the overrides do the
   continuous work. `EEUCLand::UpdateUnit` 00605347: refresh the last-seen HP, run the physics
   model step and the class's movement and weapon sub-steps (slots 46/47 and helpers), count
   down the rot timer while rotting (`+0x2a8 -= ms_per_tick`, floored at 0), and the
   attack/convert follow-up for actions 2001–2002, 2021, 2027. `EEUCBuilding::UpdateUnit`
   00601c1f: either the construction step or production (`FUN_00624df8`, section 5.1).

A **building site** takes its turn as any unit does: only `+0x33b` is asked, which nothing sets
as it is laid. Its script runs, so one struck enters UnderAttack and is Idle again at its next
turn (NeoEE, seed 50001, tick 3793); but EnemyUnitSpotted is false until it is finished
(`EEUCBuilding::EvaluateCondition` 00601a4b reads `+0x340`), so a tower half built seeks no
enemy. Its armed update (00601c74) counts its target scan down from the moment it is begun
(`World::act_site`).

So a frozen unit (`+0x33b`) takes no transitions but still runs its class's update: a frozen
building goes on producing (neither 00601c1f nor 00624df8 reads the flag), and a frozen land
unit takes its physics step and collisions. A freeze (`FreezeObject_005af0bb`) first puts the
unit in Idle (or 0x3f0, 0x3a9b for two classes) with its entry, after goal queue 0 advances with
its activation: the action is read after that, and an airplane in Idle enters Idle again (005af1a1
to 005af20f, `World::freeze_action`); a calamity's caster is frozen
by the flag alone (`FUN_005f01cf(1)`, 004ac171, 004ac57d) and keeps its action.

The port's turn in the same order (`crate::tick`: `World::unit_turn`, `World::update_unit`, `World::act`,
2026-12-14): the transitions (`World::behave`, skipped while frozen); the countdowns, a
flier's flight and steering, a gate's opening (`World::behave_work`); the physics action; a
building's production (`EEUCBuilding::UpdateUnit` 00601c1f, so a Town Center's Idle draws for
its target scan before a trained unit's bob phase); the collisions; the turrets; the reload; the cloak; the animation and the shot's
release; a citizen's action timer (`World::citizen_work`, 005ffd95, the citizens' updates'
last step); a healer's search and heal (`World::healer_work`); the regeneration; then the
port's own errands. Before, the gate's, healer's and citizen's work and a flier's flight ran
before the transitions: what the transitions saw was the same, but each landed a tick late at
the tick's end, where the checksum and the units after it in the walk see it.

Checked against the class updates (2026-12-14, audit9): the order above is the original's for the
land classes (00605347), the land citizen (006054d6) and the gate (00603790, its opening then
`EEUCBuilding::UpdateUnit`). Since 2026-12-14 the port also counts neither the
target scan nor the reload down in an unarmed building (00601c1f: the physics step in state 2,
then production; an armed one, 00601c74, counts both) or a fishing boat
(`EEUCNavalCitizen::UpdateUnit` 00606ff3), `crate::tick::counts_down_attack`; and a land
citizen starts its next production when its timer is 0 (`StartNextProductionIfIdle_006055bb`,
before 005ffd95) and never counts it down, `World::start_next_production_if_idle`. One
difference remains, seen in no recording **[gap]**:
- A frozen unit (`World::act_frozen`) produces before its countdowns and physics step, where the
  unfrozen one (`World::act`) produces after them, as the class's update does for both. Only a
  frozen building in physics state 2 could tell.

`EEUCLand::UpdateUnit` first asks whether the unit is in a herd (`+0x200`), its owner is the
world (the player's `+0x45c`) or it is a herd animal (`IsHerdAnimal_0049e237`); if so it runs
`FUN_006256fb` instead: the physics step, slot 0xb8, the reload and scan countdowns, the
animation, the shot and the rot, but no turret, no cloak, no healing and no regeneration. Port:
`World::gaia_update` (`crate::death`), which `unit_turn` asks before the turrets, the healer's
work and the regeneration (before 2026-12-14 a world's hero regenerated).

**What a class's update leaves alone** **[sure: slot 45 of every class read in the disassembly,
and NeoEE's saves of neoee-29 and neoee-30 (2026-12-20)]**. An update steps only what it calls, and
these call less than the land classes' 00605347:

| Update | Classes | Not done |
| --- | --- | --- |
| `FUN_006067a4`, from `EEUCNaval` 0060686f | a living fish (object 0x13b) | all but its turrets and rot: no bob, no physics step, no reload, so it stays at height 0 and the phase its `Reset` drew |
| `EEUCBuilding` 00601c1f | a building with no attack (a fortress apart), an aircraft carrier | the animation (it stands on the frame it started), the reload, the target scan |
| 00601c1f, 00601c74, 005fe6aa, 005fb0fd | every building, airplanes, birds | the hit points seen (`+0x29c`), which stay as the unit was made |
| `EEUCTransport` 0060a322 | transports, siege towers, carrying helicopters and ships, fortresses | the reload and the target scan |
| `EEUCAirAnimal` 005fb0fd | birds | the same |

A citizen's and a fishing boat's update counts `+0x2b8` down whatever the citizen does (005ffd95),
at least a millisecond a tick and never under 0, and calls its goal's action when it is out. A bird
is made with a flight time (`+0x28c`) of 0, which its entry of Takeoff alone fills, and holds no
resource: `InitializeUnit` (slot 30) of classes 0060135e, 006064c7 and 0060a1c9 gives a unit its
class's, a bird's own 005fae30 does not. The ships' classes (4, 14, 18, 21, 22) make their
units at height 0, whatever the ground (slots 12 and 13, 00607173 and 006063a5), so a fish's is
0 for good. The land priests and heroes (13) are land units here too (006055e5, vtable 00831698:
0061ed60 and 0061eb9d). Port: `crate::tick`, `crate::units::made_holding`, `crate::units::AFLOAT`.

Every countdown in a unit uses the integer milliseconds per tick at `EEPhysics+0xa4`
(`EEPhysics::virtual_3` 005476c1: `round(1000 · speed / rate)`), and every "time since" uses the
integer game clock at `EEPhysics+0xd0` (the float clock `+0x94` truncated each tick). **[sure]**

### 3.3 Actions: a scripted state machine **[sure]**

A unit's behavior is a finite state machine whose states are **actions** (`EEUnitAction`, ctor
0061ab8b: id at `+0x24`, name string, a list of transitions at `+0x08..+0x0c`). The transitions
are not in code: they are read at load time from **`Data\Unit AI Scripts\<name>.tai`**, where
`<name>` is the unit type's `behavior_group_name` (`dbobjects+0xec`: Citizen, Land, Simple
Building, Projectile, Generic Death...). The loader (`FUN_00619b9d`, with the normalizer
`FUN_00617b42`) caches one action table per group name (`FUN_00619ac0`), always adds an Idle
(5000) action, and stores the table in the class at `+0x370`. The install has 59 scripts.

Script format, in words: comments with `//`; `#include("file.tai")` pulls in shared
behavior (most scripts include Generic Death and Generic Movement); a script is a list of
blocks, each an action name followed by braces holding transition lines. A transition line is
a condition expression and one or two targets: a single condition name, or `allof(c1,c2,..)`, or
`anyof(c1,c2,..)`, followed by `true(Action)` and/or `false(Action)`. `remove()` drops an
inherited transition. Once the script is read, `EELinkScript` (00619a84) goes through every
transition, and a target no block defines gets an empty action of its own in the table
(`EEUnitTrigger::Link` 00618be0): a unit entering it runs its entry code and then stays there,
with no transitions, until something else sets its action (Dead, Kill, EmergencyTakeoff,
FleeDanger and the military prophets' PostCalamityFlee in the install's scripts) **[sure]**. Action and condition names map to fixed integer ids through two
registration tables: actions in `FUN_00619030` (151 names, ids grouped by family), conditions in
`FUN_00617cfc` (`AlwaysTrue` 5018, `UnitHasGoal` 5022, `EnemyUnitSpotted` 5004,
`OneSecondElapsed` 5024, `DyingAnimationFinished` 6000, `ResourcesRottedAway` 6001,
`UnitRottedAway` 6002, ...).

Action id families (from `FUN_00619030`; short names read from the binary):

| Range | Family | Examples |
| --- | --- | --- |
| 1000–1022 | flight | Takeoff 1000, Taxi 1002, Fly 1006, Land 1011, HoldingPattern 1010 |
| 2000–2031 | combat | AttackEnemyBuilding 2000, AttackEnemyUnit 2001, AttackLocation 2002, Convert 2003/2004, Guard/Defend 2005–2009, LookForEnemies 2015, WaitForReload 2021 |
| 4000–4031 | economy | BuildBuilding 4000, Repair 4002/4003, GatherResource 4004, DropoffResource 4011, FindNewResource 4006 |
| 5000–5003 | idle | **Idle 5000**, ReacquireGoal 5001, ReacquireEnemyUnit 5002, CheckOwner 5003 |
| 6000–6005 | death | **Dying 6000**, ResourcesRotting 6001, UnitRotting 6002, **Dead 6003**, ResourcesDepleting 6004, Kill 6005 |
| 7000–7001 | group | Engage, Disband |
| 8000–8022 | movement goals | PrepareToMove 8000, MoveToLocation 8001, ... GetNextAutoWaypoint 8021 |
| 9000–9006 | path following | GetNextMoveWaypoint 9000, RepathAroundObstacle 9002, TurnToUnitFacing 9006 |
| 10000–10006 | locomotion | Accelerate, Advance 10003, Turn 10004, Decelerate, Stop 10006 |
| 11001–11002 | explore | FindSafeLocation, FindUnexploredArea |
| 12000–12012 | containers | LoadIntoContainer, UnloadTransport, GarrisonUpgrade |
| 13000–13002 | airport | AirportOpen, LaunchNextAirplane |
| 14000, 15000–15003, 16000–16002 | target select, gates (Open/Closed), healing | |

**Evaluation (`FUN_005f0f7e`)** **[sure]**:

- It runs only if the unit has an action and either the action is not Idle or the game clock has
  reached `unit+0x254`. After evaluating Idle, `+0x254` is set to `clock + 350` ms. (Correction,
  `notes/actions.md` 4: the gate skips Idle only when `+0x254` is *below* the clock, so Idle runs
  every tick; the real throttle on looking for enemies is the scan countdown `u+0x2ac`.)
- The current action's transitions are tried in script order (`FUN_00619ff5` → `FUN_00618ccb`);
  the first that fires wins and at most one transition happens per unit per tick. `allof` fires
  `true` when every condition holds, else `false`; a single condition or `anyof` fires `true` on
  the first that holds, else `false`. A transition without the needed target does nothing.
- Each condition is the class's slot 39 (`EEUnitClass::virtual_39`): it first asks the unit's goal
  (goal slot 25) and then falls back to a switch on the condition id. A condition can answer
  "satisfied by a queued goal" (2), which makes the unit advance its goal queue
  (`FUN_005ee965`) and go Idle if no goal remains **[likely]**.
- On a transition the unit's `+0x1e8` is set to the target action and the class's slot 29
  (`EEUnitClass::virtual_29` and overrides) runs the action's **entry code** once: set the
  physics action and animation, start timers, pick targets, request paths. The continuous part of
  an action happens in `UpdateUnit`, and its completion is observed by a condition on a later tick.
- Setting an action goes through `FUN_005efcf0`, which refuses to leave the death family: once a
  unit's action is 6000–6005 only another death action can replace it **[sure]**.

### 3.4 Goals: what the unit is trying to do **[sure]**

Goals (`EEUnitGoal`, 0x14+ bytes; type byte at `+5`) carry the order's parameters: target unit
(by pointer, saved as id), location, auto-waypoint flag (`+0x32`), player-initiated flag.
Subclasses: `EEUGLocation` (move, type 1), `EEUGAttackUnit`, `EEUGAttackGround`,
`EEUGBuildRepair`, `EEUGGather`, `EEUGExplore`, `EEUGHealUnit`, `EEUGPatrol`,
`EEUGCastCalamity`, `EEUGLoadContainer` / `LoadGarrison` / `LoadTransport`,
`EEUGUnloadTransport`. Each has `Clone` (slot 4), `GetChecksum` (slot 6), `Save` / `Restore` /
`RepairPointers`, a destination (slot 2), and a condition hook (slot 25) the state machine asks
first. Conditions such as `GoalIsResource` and `UnitHasGoal` read the current goal.

`FUN_005f05bd(goal, keep, queue)` **replaces** a queue's contents: it drops leading auto-waypoint
goals, pops the current goal, pushes the new one and makes it current (`+0x1f0`). With `keep`
set it instead records the current action id in the interrupted goal so it can be resumed.
`FUN_004412d4(goal, queue)` **appends** (shift-queued orders) and refreshes the current goal.

---

## 4. Orders

### 4.1 From a command message to unit state **[sure]**

Player commands are `EEMessage` subclasses executed in lockstep order (world.md §6.2) by their
`Execute` (slot 10). The ones that order units (`EEMPathTo::Execute` 004b9d7b,
`EEMAttackUnit::Execute` 004b3958, `EEMGatherResource`, `EEMBuildUnit` 004b3d85, `EEMPatrol`,
`EEMExplore`, `EEMHealUnit`, `EEMLoadTransport`, ...) all follow one pattern:

1. Take the issuing player's **selected group** (`player+0x9bc`); the message does not carry unit
   ids, so the selection itself is synchronized state (the `EEMSelectUnits` family of messages
   changes it, and the OOS dump prints it).
2. Split the selection into up to four `EEActiveGroup`s by unit category (`FUN_005dd18b`, loop
   1..4), each with a group goal (`FUN_005dd436`), a group action id at `group+0x6c` (8000 move,
   2001 attack unit, 2002 attack ground, 4004 gather, 4011 drop off, 11002 explore, 12001 unload,
   16001 heal, 8013 patrol, 7001 disband), and the "queue" flag `group+0xb5` (shift).
3. `FUN_005dd463` dispatches per unit that accepts commands (`+0x335`): clone the group goal,
   then either replace the unit's goal queue and **set the action** (`FUN_005efcf0` + class
   slot 29, typically PrepareToMove 8000, InitialAttackState 2016 for attacks (`notes/actions.md`
   5.1), ConvertEnemyUnit 2004,
   FindUnexploredArea 11002...), or, when queuing and the unit already has a goal, append the
   goal without touching the action. Airplanes (unit class 3 with a home airport) get their
   orders in goal queues 0 and 1 and go through the airport.
4. Pick a random unit of the group for the acknowledgment (`FUN_005531c2` with the simulation
   generator, then player slot 35) **[sure: this draw happens during command execution, so it
   is part of the synchronized random sequence]**.

### 4.2 Idle units and automatic behavior **[sure]**

There is no separate "idle unit picks work" routine. The Idle action's transitions in each
script do it: they test conditions like `EnemyUnitSpotted`, `UnitHasGoal`,
`SmartTaskNotAssigned` every 350 ms and move to `LookForEnemies`, `TaskSmartCitizen`,
`ReacquireGoal` and so on. The stance (`unit+0x208`, `dbunitbehavior`) answers conditions such
as pursuit and retaliation, and `EEUnitClass::virtual_54` 00623450 makes nearby same-player units
whose stance has `assists_attacked_allies` attack the attacker (see `schemas/dbunitbehavior.tsv`).

---

## 5. Creation and death

### 5.1 Creation **[sure unless marked]**

`EEUnitClass::CreateUnit` (slot 13) / `CreateUnitAtTile` (slot 12):

1. Construct the unit (complex or simple, §1.1). For complex units, flatten the ground under
   buildings first (`EEUnitClass_cpp_0061d80b`, world.md §5) and run the full reset
   `FUN_005ecd26`, which draws the bob phase (one synchronized draw, `notes/movement.md` 6.3).
2. Initialize from the class (`EEUnitClass::InitializeUnit` 0062113b, slot 30): HP = per-player
   max HP, ammunition, stance from the class, then **action Idle (5000)** and its entry code.
3. Register: the unit's slot 25, a push onto a pending vector (`FUN_0055ff2e`) **[guess:
   per-player new-unit list]**, the world's pending-add list (`FUN_0053b8e7` → `FUN_0053ba49`),
   and the owner (`RTSPlayer::virtual_10` assigns the id and inserts it into the buckets, then
   activates it). Class `+0x5a4` counts units created; when class `+0x374` is set, an effect is
   attached to the new unit (`FUN_004fae07`) **[guess: a spawn graphic effect]**.

Training (`EEUCBuilding::UpdateUnit` → `FUN_00624df8`) **[likely]**: the building holds the item
in production at `+0x25c` and a countdown at `+0x27c` decremented by the tick's milliseconds.
At zero it looks up the tech's unit type, checks the population cap (current plus pending
against the cap; over the cap it retries in 5,000 ms), checks airport capacity for airplanes,
creates the unit at the building through class slot 13, finds a free spot nearby
(`FUN_0062e1cf`), and sends it toward the rally goal (goal queue 1 or 2). With nothing queued
the item is reset to 100000. A finished airplane (unit class 3) does none of that **[sure]**
(0062518c to 006251f5): after the population check it needs air traffic room (over it, it asks
again in **1,000 ms**), is made at the unset tile (−10000) and loaded into its airport
(`LoadOccupant_005e8715(unit, 1)`, the flag skipping the room test) behind the occupants already
in, with no goal and none of the rally goals (`World::make_inside`).

#### 5.1.1 What a made unit gets, against the port (read 2026-11-27)

Read at `CreateUnitAtTile` (0061ed60, 0061e7ba), `CreateUnit` (0061eb9d), `CreateUnitAtPoint`
(0061e99b), `NewComplexUnit_005ea105`, `EEComplexUnit::Initialize_005ed24b`, `Reset` (005ecd26)
and `InitializeUnit` (0062113b). Ported in `game::factory` (`World::spawn_made`), which
training, foundations, a trigger's create-unit effect and a calamity's object go through; a
file's units are restored, not made (`World::spawn_with_id`), and get none of this.

- **The draw [sure for the code; likely for the generator].** `Initialize_005ed24b` calls
  `Reset` with its randomize flag, which sets `+0x220 = URandom::Generate() × 2π` (005ece5a); without
  the flag it is 2π. It is a bob phase, not the facing: the naval hull's bob (0054ecf5), the
  helicopter's hover bob and the airplane's crash read it. Every complex unit made draws once;
  simple ones (`unit_class` 0 and 1 but object 0xdf, `NewSimpleUnit_00616776`) never do. The port
  draws and drops it (`World::reset_drawn`) **[port: none of its readers is modelled]**.
- **Hit points [sure].** `InitializeUnit` takes them from the owner's stats for the class
  (`+0x144`), so upgrades count; the port now does for made units (`World::made_hit_points`).
- **The facing [sure], not ported.** `CreateUnitAtTile` turns a complex unit whose `unit_class`
  is not 2, 0x18, 0x19 or 0x1d to yaw π (`_DAT_00828020`), tilted to the ground when the class
  asks (`+0x5f3`, `+0x5f4`), and writes π and the tilts to `+0x188..+0x190`; buildings
  (`EEUCBuilding::CreateUnitAtTile` 00600d6c) take yaw 0. A trained unit's transformation
  (`FUN_0062e201`) is π plus tilt, or toward a point when its sorted-rings flag is set, which
  training's argument was not read for **[gap]**. The port turns made complex units but
  buildings to π (`World::made_fresh`, 2026-12-03) and reads the tilts from the ground when it
  needs them; a trained unit then faces where it comes out (`crate::exit_spot`).
- **The attack timer and the rounds [sure], ported** (`game::ammunition`, 2026-12-03): the
  timer `+0x2a0` starts full (the owner's stats `+0x138`, as `Initialize_005ed24b` sets the
  class and owner before `Reset`), so a made unit waits out one reload before its first shot,
  and the rounds `+0x2e4` at the class's (`+0x5a0`), for every unit placed, a file's then
  taking their record's (`notes/combat.md` 2.9).
- **Other fields not ported [sure for the code].** A building's regeneration countdown `+0x290` at 1000; the four area effects
  (`CreateUnitAreaEffect_00663a5f`). Each would change the checksum when ported.
- **Mana and the last-seen hit points [sure], ported.** `Reset` leaves every made unit with no
  mana, and `InitializeUnit` sets the last-seen hit points `+0x29c` with the hit points. A unit
  placed in the editor gets its full mana.
- **Idle's entry [sure], ported** for every complex unit made in play, a foundation included:
  every class's `InitializeUnit` calls the base one, whose `SetAction(5000)` and `EnterAction` draw
  twice (the pick of the idle pair and where in its loop delay to start), but for a building with
  no attack. A unit rebuilt as a new one (`ReplaceUnitForNewOwner_0062f2e5`) spends them too, and
  `CopyFrom` (005e979b) then starts the old unit's animation over the pick.
- **Not lockstep state.** The class's live count (`+0x5a4`, the wall-clock stamp at 0 in
  `FUN_00622501`) and the creation effect (`+0x374`, `CreateEffect_004fae07`, a graphic on its own
  generator).

### 5.2 Death **[sure unless marked]**

- **Damage** lowers `+0x3c` through `FUN_00616f30`. Reaching zero does not by itself remove the
  unit; the kill path does.
- **Kill** is unit slot 24 (`EEComplexUnit::virtual_24` 005ed43f, argument "animated"): notify
  the owner (player slot 49), update statistics and score, release targets and references,
  empty containers, spawn the class's explosion object (class `+0x408`), clear the active group,
  then set the action to **Dying (6000)** when animated or **Dead (6003)** at once, clear every
  goal queue and the current goal, and chain to `EEUnit::virtual_24`. Inert classes are activated
  here so they get ticks while dying.
- **The explosion object** (`FUN_006238f3`, called when Kill's second and third flags are clear,
  outside the scenario editor) **[sure for the code]**: the class `+0x408` (`dbobjects` 0x384;
  only the Mech Furies, whose object 662 "Bomb for Explosive unit" is a projectile, unit class
  11, attack 1000, area effect 2) is created at the dying unit's tile (its container's when it is
  held) for the dying unit's player, stopped, given an attack-ground goal on the unit's point and
  set to Advance (10003); the class's creation effect (`+0x38c`) is shown there. With nowhere to
  fly, it blasts on its first turn **[likely: its flight not traced]**, so everything of another
  player within 2 tiles takes the bomb's damage. Ported as `World::explode`: a ground shot of the
  bomb's class from where the unit stood (its holder's place when held), landing on the next
  tick, after every kill whose second and third flags are clear: damage, a crash, a
  self-destruct, a disbanding, a stranding, a sinking transport's passengers.
- **Afterwards the script drives it** (Generic Death): Dying → (`DyingAnimationFinished`) →
  ResourcesRotting (the corpse is a food source for some animals) → (`ResourcesRottedAway`) →
  UnitRotting (entry starts the rot timer `+0x2a8` from class `+0x548`; `UpdateUnit` counts it
  down) → (`UnitRottedAway`) → Dead. So **corpses are the same unit object**, still on its
  tile, still active, in the death action family. Timing, the building's sinking (two
  synchronized draws a tick) and the rotting of a carcass's food: `notes/actions.md` 3.4; the
  port: `game::death`.
- **Dead (6003)** entry (`EEUnitClass::virtual_29`): set the physics action to 6 and mark the
  unit, and every unit chained in it through `+0x1d0`, **queued for delete**
  (`FUN_0055fd76`: sets `+0x28`, pushes onto a deletion list). Kill (6005) entry calls slot 24
  with "animated".
- **Dead before its turn** **[sure]**: a unit killed with no body (converted, gone, disbanded)
  stays on the active list until the tick's end, so when the walk comes to it later in the tick
  `TickUnit_00547e0e` still runs its class's update, animation included (slot 47, 0062462b). Dead
  changed no animation, so a held idle whose loop delay ends in that step draws for its next one:
  a citizen a priest converted, waiting 8,925 ms of 9,000, in NeoEE's game 451 at tick 23184
  (0062462b under 006054d6). It is one step however the unit went, and it follows the unit's own
  transitions: a citizen gone into a garrison in its own turn takes it then (game 30004, tick
  9086), and the port's second one there parted mixed game 1120 after tick 3044. A unit rebuilt in
  place steps as its old self alone (5.3), a body has its own update, and an unarmed building's
  steps nothing. In NeoEE a probe of a battle of priests (seed 120020) shows it at tick 1039: the
  old 01000036, converted before its turn, reached 00549fa4 and then 0062462b once. The port:
  `World::gone_animation`, and for a unit replaced in its own slot `World::old_unit_turn`; a shot
  whose turn comes later meets the old model one step on (0061f6a4).
  Read 2026-12-23, the rest of the update leaves no trace: Dead's entry set physics
  action 6, which runs nothing without hit points (00549f82); regeneration (00625b47), healing
  what is held (00625a31), production (00624df8) and the cloak's search (006240d8) ask for hit
  points; the shot (0062405b), the conversion (005fff1b), the gather step (005ffd95), the mine
  (00605b6f) and the gate's leaves (00603790) ask for an action it has left; the kill emptied its
  goals, queue and path, so a healer's goal, `StartNextProductionIfIdle` (006055bb) and an
  airplane's steering (005fd12f, which answers 5) find none, and no death script moves on from
  Dead. What does change is its own alone, and gone with it at the tick's end: the reload and
  scan countdowns, a priest's mana, an airplane's flight time, its turrets returning to rest and
  the turning parts of its model.
- **Removal timing** **[likely]**: deactivation and deletion are deferred; the unit leaves the
  active deque at the start of the next tick, and its memory is freed when the last reference is
  released. The deletion lists are drained at the end of every physics tick, player by player,
  after the triggers and the victory check (`FUN_0055f947` from `EEPhysics_cpp_00545c8f`,
  `notes/parity.md` 5.2) **[sure]** (what a deletion does: `notes/players.md` 8; the port: `World::delete_queued`); when the unit leaves the checksum list is still a **[gap]**.

---
- **Who passes which flags** **[sure]**. `Kill(animated, replaced, converted)`: (1, 0, 0) is
  damage, the owner's delete and self-destruct orders, a crash, and a scenario's kill (object
  effect kind 3); (0, 0, 0) disbanding, a refunded or failed foundation, a stranded unit, an
  occupant of a dying holder, one garrisoned, a storm's or volcano's end, a scenario's removal
  (kind 4); (0, 1, 0) `ReplaceUnitWithClass_0062f192`; (0, 0, 1) `ChangeUnitOwner_00638670`.
  Only the first counts a loss in the statistics, plays the death and leaves a body or debris;
  the owner's `OnUnitKilled` hears of all four, told when the second or third is set
  (`units::Killed`).
- **A chain dies whole** **[sure]**: after its own action's entry, Kill calls the Kill of the
  unit at `+0x1d0` with its own first flag and two clear (005ed61d), so a gate's five parts and
  an airport's runway pieces are bodies at once (`World::kill_as`, `notes/actions.md` 7.1). A
  part, whose container (`+0x1cc`) is set, counts no loss.
- **Simple objects** (`EEUnit`, unit classes 0 and 1) **[sure]**: `EEUnit::TakeDamage`
  (006172bc) only empties their hit points and never kills. A felled tree looks as it did
  (`FillTileObjectRenderRecord_00501dff` reads neither its hit points nor an action) until
  `TakeResourceAmount` (0061724d) finds its amount at 0 and queues it for delete, whatever its
  hit points: a mine goes the same way (`World::resource_used_up`). They are never active.

### 5.3 A unit rebuilt as a new one **[sure for the steps, likely for the turn]**

An upgrade by tech (`TechEffectConvertUnits` 005ba59d), a full garrison's upgrade, a gate's
parts and an owner change (`ChangeUnitOwner_00638670`) all go through
`ReplaceUnitForNewOwner_0062f2e5`: the class's `CreateUnitAtTile` (0061ed60) makes a new unit
(the factory's bob draw, the owner's pending vector), its slot 2 copies the old unit into it,
and `ReplaceUnitWithClass_0062f192` kills the old one silently (`Kill(0, 1, 0)`: action Dead
6003, not Dying, which queues it for delete). So the new unit has no id until the tick's end,
when `AddPendingUnits` (0055f8bb) gives it its owner's next serial (`FUN_0055f8fb`), lists it in
that id's bucket and asks to activate it: it joins the back of the active list at the next
flush, while the old one leaves its list at the tick's deletions and the active list at that
flush. Until then the walk meets only the old, dead unit. The new one takes no turn; the old one,
when the walk comes to it after its kill, still runs its class's update (`TickUnit_00547e0e`,
00605347), whose animation step (0062462b) draws for the next idle when a held idle's loop delay
runs out in that very tick: the kill changed its action and not its animation. NeoEE made that
draw for an idle unit (object 10, made 15) in fair game 98010 at tick 11620, and nothing else came apart (the
port: `World::old_unit_turn`). A probe of that game (547e0e, 0062f192, 0062462b, 2026-12-23) shows the turn
and its one step for every active unit whose turn was still to come: 01000016, 01000027, 01000036, 0100003d,
01000041 and 01000043 at tick 9372, 0100001c, 01000032 and 01000038 at 10647, 03000019 and 03000029 at
11620; 01000056, which had had its turn at 10647, took no other. A unit off the active list (a wall's part, a passenger)
has no turn before the upgrade or after it. A building upgraded by its full garrison
is made anew inside its own turn, by its goal's last transition, and it is the old one, dead, that
the update after it runs for: the citizen in training, copied with its time to go, counts nothing
down in that tick **[sure: hunt game 40005, upgraded at 38555 with 17 400 ms to go, the citizen
out at 38729]**. A peer's later messages name the unit by its new id.
What slot 2 carries of a plain unit (`EEUnit::CopyFrom` 006163f3) is its load with the type and
amount and its health: the new maximum times (hit points over the old maximum), the quotient
kept at the x87's width, the product stored and rounded to nearest (`game::unit_copy`). There is
no least: a unit at 1 of 100 given to a player with a maximum of 50 is left at 0 **[sure]**, and
nothing after it kills the new unit (`ChangeUnitOwner_00638670`). Building or not, it stands: it
takes its turns, but no group or order takes it (005de44a, 005dee09, 0045cbea), nothing heals it
(00625b47) or aims at it, `Kill` passes over it (005ed46b), and as a passenger it is not taken
aboard the new holder (`LoadOccupant_005e8715`) and stays off the map in nobody.

The classes themselves (`CreateUnitClassesFromDatabase_0062188d`) are made only for records with
an id, `in_game` (`0xe4`) set and a unit class of 0 to 0x1d; the table keeps null for the rest
(the "ME" units, the unused mines, trees and Steel Mill 4), as `game::classes::load` does.

The port keeps one unit in its slot and plays the new one's part on it (`game::rebuilt`,
2026-11-28): the new id at once, out of every selection, its new bucket, no turn for the rest
of the tick, and the back of the active list at the tick's end. The old one's kill reaches its
owner's `OnUnitKilled` (slot 49 from `EEComplexUnit::Kill` 005ed43f, which needs only hit
points), which takes it out of its towns after the new one joined them (`notes/players.md`
9.11): the port plays that loss on the unit as it was (`World::rebuilt_old_leaves_towns`).
Its path request, graph search and contacts go at once, and the new unit is on no tile's list
until the tick's end (`World::rebuilt_afresh`, 2026-12-20). Before, it kept its old id and
place, so after any upgrade the original's messages naming the new unit found nothing. Only in
play: the techs a file's set-up applies to the units it made keep their ids, as the original
restores those units as saved **[port]**.

**What the copy keeps** **[sure]** (`EEComplexUnit::CopyFrom` 005e979b, the port
`game::transfer`). As they are: the place, facing, attitude and speed, the contact point, the
turrets, the marks, the goal queues, the crowding count (`+0x318`), the kills, the clocks, and the
frozen, hidden, locked and finished bytes. As shares of the new maxima: the last-seen hit points,
mana, flight time and reload. Not at all: the group, the attacker, the last resource gathered, the
worker place, high mode, the weapon mount, the body's scale (`+0x174`) and the collision radius
(`+0x244`), which are the new class's (`Initialize_005ed24b`; the port kept the old scale until
2026-12-22, so an upgraded unit was shot at the wrong height: NeoEE, work games 87009 and 88001).
The place includes the height, since the whole transformation is copied (005e97fe): a Settlement
made a Town Center keeps the hundredth it stands above its ground
(`FlattenGroundUnderBuilding_0061d80b`), which the port lost until 2026-12-22 (NeoEE, computer
game 50004, tick 6974).
The stance is kept, but a unit passing to a person
with `dbunitbehavior` position 3 or 4 takes its class's own again, or 5 if the class has none.
Nor (2026-12-20, `World::rebuilt_afresh`) the formation lane and slot, the blocked times, the push,
the tiles avoided, the targets given up on, the area effects received, the citizen's build queue or
the frame of its animation, which starts again; its goals are clones, whose attempts and route
marks start from nothing. A location goal's clone (00614df4) is an auto waypoint if the old one was
(`+0x32`), which the port forgot until 2026-12-22, so that a ship with old walks waiting in its queue
routed a waypoint a second time (NeoEE, LAN game 491, tick 36,304). A patrol's clone (00615588) has the point before its own as its current
one, so the new unit goes to the same point once more (NeoEE, work game 97006, tick 6552); an
explorer's (0060ed7f) has no place, window or mode; a healer's (00612b14) its patient's place now.

**A building's production** **[sure]**. The copy takes the waiting items (`+0x48`), the one in
production (`+0x25c`) and its timer (`+0x27c`), and the old unit's kill still clears its own
(`ClearProductionQueue` 005e94c1). So a Town Center that becomes a Capitol with citizens queued
makes them all *and* refunds its owner those that waited, at the old class's prices, and a computer
player asks for every one again (`RequeueDeadUnit` 00490866): `World::rebuilt_old_refunds`. The kill
also marks what was being researched as open again (the node's `+0x1d`) and lowers the count of
heroes in production (`player+0xb28`), so either may be ordered a second time while the new
building works on it (`World::research_reopened`, `World::uncount_production`). The second
research, or epoch, is paid for, and dropped when the first is done (`notes/economy.md` 4.5).
Until 2026-12-21 the port refused it.

The occupants pass to the new unit, the last aboard first, so their order is reversed, and go to
its new owner too (`FUN_00638b72`), each counted as converted and as lost. Each is let
out off the map (005eed30) and taken in again (005e8715), and enters Idle both times, so it loses
the goal at its head twice; a citizen or a fishing boat with two goals or more keeps them while its
holder has it, and a computer player's is let go before the first Idle **[sure: NeoEE, mixed game
5070, tick 7,421: a load and a gather, both gone]** (`World::passengers_handed`). That citizen or
fishing boat is in nobody as its head goes, so when the head is its clone of the ship's own load,
slot 19 (00613992) takes it out of the set of the old ship's load. The goals are cloned only after
the occupants have passed (005e9eac, then 005e9ec1), so a new ship does not wait for a citizen that
was in the set though aboard. Every other occupant stays in the set **[sure, disassembled; fleet
game 515, tick 24,078]**.

**Changing hands** **[sure]** (`ChangeUnitOwner_00638670`): after the copy the unit's goal queue 0,
build queue and production are emptied (the old one's kill refunds its old owner what was waiting),
and it enters Circle (an airplane), its old action (a finished gate) or Idle, with that entry's
draws; a wall enters nothing. Only a conversion, and an occupant handed over with its holder,
count statistics: one converted, the kind's rows, and a unit or building lost by the old owner.

### 5.4 The debris a building leaves **[sure]**

`EEUnitClass::PlayDeathEffects_00620122`, the entry of Dying (6000), begins by making the
class's debris (`class+0x404`, `dbobjects` 0x328) when the class names one and the unit is on
the map: `CreateUnitAtTile` (0061ed60) at the dying unit's tile (`+0x1c`, `+0x20`), for player 0.
Only then come the death effect (`class+0x378`), the sound, physics action 2, the animation and
the stop.

- **Which.** 64 building classes: 30 leave object 361 ("Debris 1x", one tile), 26 object 362
  ("Debris 2x") and 8 object 364 ("Debris 3x"). One each. No class of a gate's parts or a runway
  piece has one; the Airport does.
- **Where.** The unit's tile is its footprint's low corner, so the debris covers the corner of
  the building's ground, not its middle.
- **What it is.** An ambient object (unit class 0), so a simple unit: its making draws nothing
  (the factory's bob draw is the complex units'), it is not on the world's list of complex units,
  so no checksum term counts it, it never joins the active list, and it has no population and no
  statistic. It waits in player 0's pending vector and takes player 0's next serial at the
  tick's end (`AddPendingUnits` 0055f8bb), which is how it bears on the checksum at all: every
  unit the world makes afterwards has an id one higher. It is on its tiles' lists, but its class
  is never in the way, so a new building may stand on it.
- **How it goes.** Nothing times it out, and a blow only empties its one hit point: it stands.
  A new building placed over it takes it away, as it does all scenery (5.5), and so does a
  scenario's kill or removal, or the cheat that clears a player's units.

The port: `game::debris`. A building killed without its animation (disbanded, replaced,
converted, removed) leaves none, and neither does one off the map.

### 5.5 The scenery a building clears **[sure]**

As a building (class slot 32, `AddUnitToGridCells_006368f4`, in all five building classes) is set
on the map outside a load (`DAT_00918e98` clear), it and each unit chained after it run
`DeleteFlaggedUnitsInRect_0062f363` over their footprints: every ambient object (a cast to
`EEUCAmbient`) whose class may be deleted (`class+0x613`, `dbobjects` 0x248) and which is not the
path point (object 0xdf) has its amount set to 0, is killed `(0, 0, 0)`, so with no effect, and
is queued for delete. Objects 0x7e and 0x7f, the aircraft carriers, are passed by. So a
foundation deletes the bushes, logs, flowers and rocks under it the tick it is laid, and the
debris of 5.4; the Guyots, shipwrecks, hot springs and lamps stay. The port:
`game::cleared_ground`, at the tick's end with the rest of the placement.

## 6. Randomness **[sure unless marked]**

- **Generator**: `URandom` (engine): the MSVC-style LCG `state = (214013·state + 2531011) mod
  2^31`, returning `state / 2^31` as a float in [0, 1). Seed 1 by default.
  `URandom::Generate(lo, hi)` scales it; `FUN_005531c2(lo, hi)` turns it into an integer in
  [lo, hi] (round to nearest, clamped).
- **The simulation's generator is `EEPhysics+0x18`.** Of the 71 calls to `URandom::Generate` in
  the EXE, about 47 load `ecx = [0x919774] + 0x18` (checked in the binary); the others are the
  map's own LCG (`EEMap+0x18170c`, random map generation), a global at `0x8d2638`, and per-object
  generators **[likely: presentation-only]**.
- **Seeding**: `EEMStartLoading::Execute` 004bee57 copies a 32-bit seed from the message into
  `EEPhysics+0x18` (and into another generator at `[0x91977c]+0x54`) when a game starts, so every
  peer starts from the host's seed **[sure]**; how the host chooses the seed was not traced.
- **Draws per tick**: one unconditional draw in `EEPhysics::virtual_8` (stored at `+0xb0`), one
  in `FUN_00547b6b` (a random walk of a global yaw, likely wind) **[likely]**, then whatever units
  draw: random facing at creation, death-animation choice (`< 0.5`), random index among
  animations, random acknowledgment unit in command execution, random target selection in
  conditions and actions, and the computer players' choices (`FUN_00426168(..., physics+0x18)`).
  Because all of these share one stream, **the order units are updated in is part of the
  random sequence**.

---

## 7. Checksum and out-of-sync dump **[sure]**

`EEPhysics_cpp_00545ebf` walks the world's complex-unit list (`world+0x18`) and sums each unit's
slot 19. `EEComplexUnit::virtual_19` adds, by flag bits: HP + tile x + tile y; action id +
times updated + "has a group" + the three position floats **as their integer bit patterns** +
cruise altitude bits; goal checksums; area-effect checksums. Floats are summed as raw bits, so a
one-ulp position difference is an out-of-sync.

---

## 8. Implications for the port

**Unit storage.** A fixed-capacity unit table with a generation-free id of the original's shape:
`owner << 24 | per-player counter`, never reused within a game. Keep three orders explicitly,
because the original's behavior depends on them: the per-player list (insertion order, used by
player-level scans), the global checksum order, and the **active list**. A simple
`[Option<Unit>; N]` plus per-player sorted vectors of ids reproduces lookup without the 128
buckets; the buckets are only a speedup.

**Minimal per-unit state** (everything the tick reads or the checksum covers):

| Group | Fields |
| --- | --- |
| identity | id, owner, unit type (index into the class table), simple/complex, queued-for-delete |
| place | tile (with "off map"), position x/y/z (f32), facing yaw, yaw/pitch/roll rates, scalar and 2D velocity, collision tile, cruise altitude |
| health | HP (i32), last-seen HP, crew HP, ammunition |
| behavior | current action id, next idle-check time, stance, goal queues (queue 0..3 of goals), current goal index, active group, waypoints |
| timers | rot timer, production item + countdown, reload/flight timers, times-updated counter |
| relations | container, carried units, home airport, targets by id |

Per-player per-type stats (upgraded values) are a separate table indexed by (player, type), and
unit types are immutable after load. The action graphs are data: parse the 59 `.tai` scripts at
load into `(action id → ordered transitions)`, each transition a small list of condition ids,
an all/any mode, and optional true/false targets. The port then writes the engine side by hand:
one function per action entry, one per condition id, and `UpdateUnit` per class family.

**Tick order a deterministic reimplementation needs** (matching the original's structure):

1. Apply pending activations, then pending deactivations, from the previous tick.
2. Draw the tick's random number(s) in the original's fixed places.
3. Update players in index order (groups, timed events).
4. Update active units **back to front in activation order**; for each: if not idle, or idle and
   its 350 ms re-check is due, evaluate its current action's transitions in script order and take
   at most one, running the new action's entry; then the class's continuous update with the
   tick's integer milliseconds.
5. Effects, area effects, calamities, computer players, triggers, victory.
6. Anything that creates, kills, activates or deactivates units during 3–5 only queues the
   change; removals and joins apply at step 1 of the next tick.

Simplifications that stay deterministic: activation order can be a monotonic sequence number
per activation, and "back to front" is a descending sort on it; ids replace pointers
everywhere; the deletion list can free a dead unit at the start of the next tick. Two things
to keep: the single shared random stream (and its draw sites, including command execution),
and the rule that death actions are sticky.

**Gaps to read next.** The per-tick `UpdateUnit` sub-steps (slots 46–47 and the physics models
`EEPM*`), the entry code of the common actions (8000 family, 2001, 4004) and the condition
switch, the goal classes' fields, where the deletion list is drained, how the host picks the
seed, and the meaning of `+0x33b`.

## A unit replaced this tick, for whoever reads the lists after it

`ReplaceUnitWithClass_0062f192` (a tech's conversion, a garrison's upgrade, a gate's parts) kills
the old unit and queues the new one. Until the tick's end the old one is still on its tile's list
and in its region cells, and answers to its id (`DeleteQueuedUnits` 0055f947), while the new one
is on none. So a reader that asks hit points finds nobody there, and one that does not finds the
old unit, dead. The port rebuilds the unit in its slot, and gives the second kind of reader the old
one through `World::replaced_on` (a tile) and `World::replaced_still_filed` (the region cells).
Those that ask no hit points, read in the disassembly: the free tile beside a resource or a site
(`TileHasBlockingUnit` 005ffd43), a woodcutter's drop site (00610858), a melee sidestep's count
(00622bca), the last object a collision names (0054e275, 00550300, 00620c31), the waiters'
scramble (0063646b), the ring a gained building puts units on, a Dock on a ship's way out
(0062d91e), a ship's open water (its region cells), a computer player's wall line (004978ee) and
center (0048844c), and the wall or gate of a sub-sector (0042e814). So do the goals, which hold the
unit and ask at most `+0x2b`, never its life: where a builder, a carrier or a healer walks
(0060bec0, 0060f76d, 00612c20, 0060d4fd), the tile of a rally's or a shot's attack goal and its
war count (0060ad45). An airplane turns
toward it where it lies (0054ae53), and a passenger keeps its point by a transport (006132b4). It bars
a landing on its tile, and an old wall still walls one (0044a9c5, 0044b87d). A contagion's spread
(004aef93) starts from an infected one and draws for each in its square, and infects none
(004aea34 asks hit points): `World::filed_in_square`. A hand-to-hand attacker gives it up by the id
its goal holds (0062275b). Where a building was upgraded, the old one makes the units over its
footprint be moved by id and not by tile, being wider than a tile (0063617e, 0063964f).

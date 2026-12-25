# Empire Earth movement and pathfinding: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) moves units, finds paths, resolves collisions, moves
groups in formation, and loads transports, as input for the `movement` milestone. Companion to
`notes/world.md` (map, tile classes, passability, the tick). Addresses are in the base-game EXE;
`FUN_x` are unnamed functions in `named/src/empire-earth/`. Engine functions (`UMArcCos`,
`GETransformation::*`) are real exports of `Low-Level Engine.dll`. Constants were read from
`binaries/Empire Earth.exe` and `binaries/Low-Level Engine.dll`. This describes behavior, not
code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed.

---

## 0. Where things live

| Thing | Where | Evidence |
| --- | --- | --- |
| Unit (`EEComplexUnit`) float position | transformation at unit `+0x130` (3×4 row-major); translation x/y/z at `+0x13c`, `+0x14c`, `+0x15c` | OOS dump `EEComplexUnit::virtual_17` 005eb579 prints them as "Model Location" and "Trans" |
| Integer tile | `+0x1c` / `+0x20` | same dump, "Tile (x)/(y)" |
| Unit class / stats | `+0x2c` class (`EEUnitClass`), `+0x34` per-unit stats (upgradable copy) | everywhere |
| Speed (scalar, tiles/s) | `+0x238` "Velocity" | dump; `FUN_0054a55b` writes it |
| Yaw / pitch / roll velocity (rad/s) | `+0x17c` / `+0x180` / `+0x184` | dump |
| Waypoint stack | deque at `+0x7c..+0x8c`; count `+0x8c`; 20-byte entries (x, y, z, cumulative length, spare), 204 per block | `FUN_005e8bac` (push), `FUN_005e805c` (pop), `FUN_005e80be` (index) |
| Group (active selection moved together) | `+0x1c8` → `EEActiveGroup` | `EEActiveGroup::RemoveUnit` clears it |
| Current goal / unit action | `+0x1f0` (goal), `+0x1e8` (behavior state with id at `+0x24`) | dump "Current Goal", `FUN_005ee3d2` |
| Physics action (which mover runs) | `+0x264` "CurrentPhysicsAction"; `+0x268` "CurrentPhysicsOrder" | dump; `FUN_00549f82` |
| Collision | `+0x244` current collision radius, `+0x248` "Coll Resolut Cnt" (ms blocked), `+0x1a4/+0x1a8` "Collision Tile", `+0x230/+0x234` push velocity, `+0xc4` contact list, `+0x2d8` collisions on | dump; §3 |
| Arrived-at-waypoint flag | `+0x33f` | `EEPMLand::UpdateMovement`, condition 9004 in `EEUnitClass::virtual_39` 0061b677 |

Movement stats (stats object at unit `+0x34`, filled by `FUN_00627942` from the class, which
`EEUnitClass::EEUnitClass` fills from dbobjects) **[sure for the labelled ones]**:

| Stats offset | Meaning | Source |
| --- | --- | --- |
| `+0xa8` | acceleration (tiles/s²) | dbobjects `0x98` `acceleration` (class `+0x438`); OOS "Base Accel" |
| `+0xac` | maximum velocity (tiles/s) | dbobjects `0x94` (class `+0x430`); OOS "Max Vel" |
| `+0xb0` | angular acceleration (rad/s²) | dbobjects `0x9c`; OOS "Ang Accel" |
| `+0xb4` | maximum angular velocity (rad/s) | dbobjects `0xa0`; OOS "Max Ang Vel" |
| `+0xbc` | min(max velocity, acceleration): floor for the animation speed at unit `+0x21c` **[likely]** | `FUN_00627942`, `FUN_0054a55b` |
| `+0xc4`, `+0xc8`, `+0xcc`, `+0xd0`, `+0xd4` | reciprocals of `+0xa8`, `+0xb0`, `+0xb4`, `+0xac`, `+0xb8` | `FUN_00627942` |

All five getters (`FUN_0046123f` max speed, `FUN_0054a4ca` accel, `FUN_0054a504` ang accel,
`FUN_0054a4e7` max ang vel, `FUN_0054a521` 1/accel) return the **group's** value instead when
the unit is in a group whose speed is synchronized (§4.2) **[sure]**.

---

## 1. Movement per tick

### 1.1 Units and step **[sure]**

`EEPhysics::virtual_3` 005476c1 sets `+0x88` = ticks per game second (`rate / speed`), `+0x8c` =
game seconds per tick (its reciprocal), `+0x98` = game milliseconds per tick. Every mover reads
`+0x8c` as `dt`. Positions are in tiles, so **speeds are tiles per second, accelerations tiles
per second², angles radians, angular speeds radians per second**, all integrated with explicit
Euler at `dt`.

### 1.2 Dispatch **[sure]**

The per-tick unit loop `FUN_00547aad` (called from `EEPhysics::virtual_8`) visits every unit
(`FUN_00547e0e`), which calls the class's `UpdateUnit` (slot 45). `EEUCLand::UpdateUnit`
00605347 calls `FUN_00549f82`, which switches on the physics action `+0x264`:

| Action | Physics-model slot | Land meaning |
| --- | --- | --- |
| 0 | 1 `UpdateMovement` | follow the waypoint stack |
| 1 | 4 | turning in place **[likely]** (`EEPMLand::virtual_4` 0054da82) |
| 2 | 12 | (no-op in base) |
| 3 | 13 | stop/idle: if speed and yaw rate are both zero, settle, else slot 19 **[likely]** |
| 4 | 19 | `EEPMLand::UpdateStop` 0054de35: the yaw rate decays (`DecayAngularVelocity_00548920`), the speed falls by `accel·dt` to 0 (held to the top speed), and the unit coasts along its facing with the static collision test, unless both are 0 **[sure; ported for land units in Idle and in PrepareToMove without waypoints, `World::coast`]** |
| 5 | 20 | `EEPMLand::virtual_20` 0054e0f1 **[unread]**; state 5 is referred to as the collision-turn state in `EEPhysicsModel::virtual_3` |

The word is state: an action keeps the last one unless its entry (`EEUnitClass::EnterAction`
0061ad41, or its goal's hook) writes it. ReacquireEnemyUnit (5002), ReacquireGoal, RunFromAttacker,
RetaliateAgainstAttacker, ReturnToInitialContactLocation, ChangeTargetForSpecialEnemy,
GetNextPatrolPoint and FindUnexploredArea write none (the attack goal's hook 0060b26f does nothing
for 5002), so a unit walks on through them. It matters on the last leg to an enemy, where a unit
cycles Advance, ReacquireEnemyUnit, CheckRange, ShouldIFollowEnemyUnit: the port stopped it in
ReacquireEnemyUnit until 2026-12-12, and horsemen took 25 seconds for four tiles.

After the action, slot 18 (`EEPhysicsModel::virtual_18` 00549e61) runs collision resolution
(§3) when collisions are on. The physics model object is per class family (vtable
`EEPhysicsModel` 0082d010, overridden by `EEPMLand`, `EEPMNaval`, `EEPMSubmergedNaval`,
`EEPMAirplane`, `EEPMHelicopter`, `EEPMAirAnimal`, `EEPMSeaAnimal`, `EEPMMissile`,
`EEPMProjectile`, `EEPMBuilding`).

### 1.3 One movement step (land) **[sure]** — `EEPMLand::UpdateMovement` 0054d7ae

1. If the waypoint stack is empty (`FUN_005ec69d`), do nothing.
2. Distance `d` in 2D from the unit to the top waypoint (`sqrt`); distances under `0.05` count
   as zero (`DAT_00825508`).
3. Turn (slot 7, `EEPhysicsModel::virtual_7` 005484d9 → `FUN_00548266`): desired yaw is
   `UMArcTan2(-dx, dy)` (yaw 0 faces +y; positive yaw turns toward −x); current yaw is
   recovered from the transformation's forward axis with `UMArcTan2` too. The heading error is
   wrapped into [−π, π] by adding or subtracting 2π once. The yaw rate then follows a
   three-state controller (§1.5), the per-tick turn is `yaw_rate·dt` but never more than the
   remaining error, and the new yaw is written with `SetOrientationYPR(yaw, 0, 0)`. Pitch and
   roll velocities are zeroed.
   A unit exactly on the point has no direction to it: `UMArcTan2(-0, 0)` (`lle` 1007debb)
   answers π/2 for x = 0 and y not below 0, so it turns to a quarter turn (until 2026-12-21 the
   port held its yaw).
4. Speed (slot 8, `EEPhysicsModel::virtual_8` 0054858e): choose a speed state (slot 9, §1.4) and
   update `+0x238`: hold; accelerate by `accel·dt` up to max speed (and, on the last
   waypoint, not above `d`); or decelerate by `accel·dt`, snapping to zero under `0.005`.
   The sum `yaw'` goes to `SetOrientationYPR` as stored, not wrapped, even past ±π
   (005484cd, 00548a30, 0054b24c), and about 6 in 10,000 such sums pick another entry of the
   sine table than the wrapped angle would, so the port keeps the sum too (`Unit::yaw` may be a little past
   ±π until the next read back) **[sure]**.
5. Translate by `speed·dt` along the new forward axis.
6. Collision/terrain check of the proposed point (slot 21, §3.1); on success the new position is
   kept.
7. Height: `z` from `GETerrainMesh::GetMeshZ` at the new point (`FUN_004c0201`). Classes with
   terrain-following flags (`+0x5f3` pitch, `+0x5f4` roll) also tilt: pitch and roll are
   `UMArcCos` of the height difference between samples ±0.65 tiles fore/aft or left/right,
   minus π/2 (`FUN_0051216a`, `FUN_00512257`). A sample under which the map's diamond has no
   tile keeps the height of the point it was made for (`FUN_004c0201` asks the tile's row,
   `+0x17b598`, before the mesh, whose corners go past the edge) **[sure: the emulator's own
   samples, seed 70015]**. Both are sampled along a fresh level
   transformation, `SetOrientationYPR(yaw', 0, 0)` at the new ground point (0054d8ea, 0054d9ea,
   0054da05), not along the tilted one the unit held, and the unit's own transformation is then
   set to `SetOrientationYPR(yaw', pitch, roll)`; the stop (`UpdateStop` 0054e07f) and the turn
   to a facing (`TurnToFacing` 0054e227) do the same, so the tilt is a function of the point
   and the yaw alone, which the port derives when it needs it (`World::placement`)
   **[sure: the disassembly]**. What the tilt changes in the simulation is the yaw read back
   (`UpdateYaw` 005484d9 and `DecayAngularVelocity_00548920` transform `(0, 1, 0)` through
   `+0x130`): `UMArcTan2(cos p·sin y, cos p·cos y)`, each product stored in the matrix (through
   the engine's tables it gave the level read-back to the bit for every yaw tried, so the pitch
   rarely if ever shows); the port reads it so (`World::held_heading`), for a ship through its hull
   bob's pitch, in the walk, the stop, the turn in place and the turn to a facing.
8. Arrival: class slot 34 (`EEUnitClass::virtual_34` 006213d8) decides whether the top waypoint
   is reached and stores the answer in `+0x33f` (§1.6).
9. `FUN_005f043b` commits the transformation (tile change, region tables, line of sight).

Waypoints are **not popped inside the mover**. The behavior state machine sees condition 9004
`ArrivedAtMoveWaypoint` (flag `+0x33f`) and runs the `GetNextMoveWaypoint` action, which pops
(`FUN_005e805c`) **[likely: wiring through dbunitbehavior not traced]**.

### 1.4 Speed controller **[sure for structure, likely for meaning]**

`EEPhysicsModel::virtual_9` 00548645 returns 2 (hold), 3 (accelerate) or 4 (decelerate):

- Stopping distance: with `k = speed · (1/accel) · ticks_per_second` (ticks needed to stop),
  `stop = dt² · accel · k(k+1)/2` (the discrete sum of the decelerating steps); below `1e-4` it
  is zero.
- Its inputs **[sure]**: the heading error from `Turn_00548266` before the tick's turn step
  (005484bf), and the yaw rate `+0x17c` **after** it: `UpdateMovement` stores the new rate
  before calling slot 8 (0054d863). So a unit starting a sharp turn from rest accelerates in its
  first tick (neoee-14, `notes/parity.md` 7.13).
- If the heading error lies outside ±π/4, the unit slows for the turn: decelerate if the
  turning displacement (`min(d, 0.5)·0.5·yaw_rate·dt`, magnitude) is within `speed·dt`, hold if
  within `(accel·dt + speed)·dt`, else accelerate. Inside ±π/4 it accelerates.
- Remaining path length (last waypoint: `d`; otherwise `GetRemainingPathLength_005ec655`) at
  or below `stop` forces deceleration. It is the deque's back's `+0xc` less its front's `+0x10`
  (read in the disassembly, 2026-11-28): `PushWaypoint` (005e8bac) gives the first entry pushed
  onto an empty deque its 3D distance from the unit as `+0xc` and 0 as `+0x10`, and each later
  one the back's `+0xc` as `+0x10` and that plus the segment as `+0xc`; the nearest is pushed
  first (§1.7). So the value is the path from the waypoint before the front (or where the unit
  stood when the path was laid) to the end, and no distance from where the unit now stands
  **[sure]**. An earlier reading took the back for the nearest and summed the lengths from the
  far end, which counted the straight line from the unit to the end as well; it agreed with the
  captures because `stop` is short beside any of those values (`Unit::remaining_path_length`).
- Slope **[sure]**: classes with slope sensitivity `class+0x488 < 1` (dbobjects `0x354`; 0.5
  for 414 classes in the user's data, 0 for 118, 1 for 192) take the climb along the unit's
  facing, `TerrainTiltAngleAlongY_0051216a`: the ground heights 0.65 tiles ahead and behind,
  `UMArcCos((ahead − behind)·DAT_0082c560) − π/2` with `DAT_0082c560 = −1/1.3`, which is
  `asin((ahead − behind)/1.3)`, positive uphill. The factor is that angle times `6/π`
  (`DAT_0082d008`), held to [0, 1] (0 downhill; 1 from 30° up); a speed above
  `max · (1 − factor·sens)` decelerates. Ported for land units (`game::motion`); the shown
  pitch and roll (§1.3 step 7) are not, as the port keeps no unit height.

Every change of a class's top speed (upgrades, tech effects, civilization bonuses, the
trigger attribute) goes through `EEUnitClassUpgrade::SetSpeed` (00628051), which rescales the
per-player acceleration (`stats+0xa8`), angular acceleration (`+0xb0`), maximum angular
velocity (`+0xb4`; the two were swapped here before: `GetAngularAcceleration_0054a504` reads
`+0xb0`, `GetMaxAngularVelocity_0054a4e7` `+0xb4`) and turret speed (`+0xb8`) to the base
class's times new over base, the ratio held unrounded on the x87 stack and each product stored
once, and refreshes their reciprocals (`+0xc4..+0xd4`). The port does all four
(`classes::set_speed`), also on load from the saved top speed **[sure]**; the turret speed turns
the turrets (`notes/combat.md` 2.8). The reciprocals' one reader (`GetInverseMaxVelocity`
00626391) is not ported **[gap]**.

**Who slows on a climb, and the helicopter's own controller** **[sure]** (ported, `game::motion`,
2026-12-12). The slope test of `GetSpeedChange_00548645` runs for every model that keeps the base
slot 9, ships and tilted classes included. `EEPMHelicopter::GetSpeedChange` 0054cb74 has neither
that test nor the sharp-turn hold: it brakes by the step count it has not stored, against the
whole displacement to the waypoint.

### 1.5 Turn controller **[sure]**

`FUN_00548266` with slot 11 (`EEPhysicsModel::virtual_10` 0054880e): same shape as speed. The
angular stopping angle is `dt² · ang_accel · k(k+1)/2` with `k = |yaw_rate| · (1/ang_accel) ·
ticks_per_second`; if it is smaller than the remaining error, keep accelerating the turn (rate
`± ang_accel·dt`, clamped to ±max angular velocity), otherwise decelerate it toward zero. When
called with the facing flag set, the class offset `+0x458` is added to the target yaw, and a
class with `+0x5f5` may also take the yaw rotated by π (face backward) when that error is smaller
**[likely: units with reversed models or that back up]**. Pitch uses the same controller
(`EEPhysicsModel::virtual_6` 005480a2) for aircraft.

### 1.6 Arrival tolerance **[sure]**

`EEUnitClass::virtual_34` 006213d8 (land default):

- order code `+0x330 == 8` → arrived. The code is the one the step's own static collision left
  (slot 21 runs before slot 34 in 0054d7ae, 0054eb00 and 005513bf): a unit stopped on its last
  waypoint by a neighbour (8) whose next step runs into the object there has 2 by then, has not
  arrived, and repaths (traced on NeoEE: 00549314, 005eff37, no 00621402);
- several waypoints left: arrived when `d ≤ inner collision sphere` (class `+0x474`, dbobjects
  `0x204`) **and** the unit's integer tile equals the waypoint's tile; else fall through;
- last waypoint: arrived when `d < 0.05`, **unless** goal queue 0 (`GetGoalQueue_005f3473(0)`,
  the count `+0x10`; the earlier reading took it for a group) holds two goals or more and the
  head goal (`+0x1f0`, type byte `+5`) is a location (1), or the head is an exploration (10):
  then the rule of several waypoints applies (read 2026-11-28, `port/units13`). The queue holds
  the auto waypoints' location goals in front of the goal they lead to, so a unit walking to an
  auto waypoint takes its last tile waypoint as an earlier one. The port: `motion::leads_on`.

`d` is the distance measured **before** the step (stored, 0 under 0.05), and the tile is the one
the unit stood on before it: the step's tile is committed only afterwards (`FUN_005f043b`)
**[sure: 0054da4c]**.

`EEUCNaval::virtual_34` 00606578: arrived when `d ≤ 0.05`, or when on the waypoint's tile and
`d ≤` current collision radius `+0x244` (with extra conditions when the radius is below 2).
`EEUCAirplane::IsAtWaypoint` 005fd338: squared flat distance `< 0.25` (0.5 tiles), or `d < 0.05`
in Brake (`0x3f6`) on the last waypoint (§6.2).

### 1.7 Path waypoints on the unit **[sure]**

A path arrives as a list of tile centers. `FUN_005ee4e6` pushes them onto the unit's deque,
nearest first, so the unit walks from the front and the path's end is the back (§1.7, "Which
end is which"), skipping the first entry (the unit's own tile) and also the
second when it equals the unit's tile. Each pushed entry stores the cumulative 3D length from
the previous one (`FUN_005e8bac`, `sqrt`). Waypoints on the map edge lines are refused unless
forced: unforced, a tile `(x, y)` with `x + y` equal to `+0x1816ec` or `+0x1816f0`, or `y − x`
or `x − y` equal to `+0x1816f4`, is dropped; forced, an off-map point is snapped to a tile
(`RTSMap::TileAtPosition_005185ca`) **[sure]**. Every path push is unforced, as are the repath and
snap pushes; only `AddFlightWaypoint_0061d72c` passes its caller's flag. **The port**
(`World::push_path`): path tiles on an edge line (`Map::edge_line`) are left out. Every tile on the A* path becomes a waypoint; there is **no string-pulling** in the
tile path itself, but the early-switch rule (§1.6) and turning make units cut corners.

**The goal's exact point: `EEComplexUnit::SnapLastWaypoint` (005ee3d2)** **[sure: read in the
disassembly, which Ghidra's listing garbles]**. Paths are planned between tiles
(`RequestUnitPath_004a1aff` copies the goal as integers), so every pushed waypoint is a tile's
centre. Both deliveries end with the snap (`InstallDeliveredPath_004a2b29` at its common exit
004a3100, and `FUN_004a32c0`): when the unit has waypoints (`+0x8c`) and a head goal (`+0x1f0`)
whose type (`+5`) is 1, 2, 4, 6, 7 or 12, the goal's raw point comes from goal slot 10
(`+0x28`; for `EEUGLocation` 0060aaf0, the point `+0x20..+0x28` itself, where slot 2,
GetDestination, adds a formation's offset through `+0x1c8`). The **last** waypoint (the deque's
back, `FUN_0059842d`: the path's end, since the unit walks from the front) is floored on x and on
y (`fistp`, then one less when above) and compared with the point's floor; on the same tile it
is popped (`FUN_005e805c`, the back) and the point pushed in its place (`FUN_005e8bac`
unforced), its length measured again from the entry before it or, with none, from the unit. The
point comes with its own height (an attack's lead point, a gather's waiting spot, a move's lowest
corner), which that length measures in three dimensions and the braking reads (§1.4); every other
waypoint is at 0 **[sure: neoee-29-end.ees; `World::snapped_point` since 2026-12-20]**. An auto
waypoint's goal is snapped to like any other: a group's lies off its tile's centre by the unit's
slot (NeoEE, fleet game 207, tick 7912). So every path that ends on the goal's tile ends on the exact point, however long. The arrival tests
(§1.6) are unchanged: the last waypoint's 0.05 is then measured to the point, and the tile tests
compare the point's tile.

**Which end is which** **[sure: read in the disassembly, 2026-11-28]**. The unit walks to the
deque's **front** and pops it there: the arrival test reads the waypoint at the start index
(`FUN_005ec69d`, `[deque+0xc]`), `GetNextWaypoint_005eddf2` the one after it, and
`PopReachedWaypoint` (005edcf4, the 9000 action) pops the front (`FUN_005f3751`: start index up,
count down). `PushPathWaypoints` (005ee4e6) pushes to the back (`FUN_0059844c`) from the path
vector's start side down to index 0, the goal, so the goal is the back. `FUN_0059842d` (the back)
is therefore the path's end in the snap, in `CheckPathReachesTarget_00611065` and in
`FUN_005edf6b`'s test of whether a path still ends on its goal's tile. An earlier reading took the
back for the nearest waypoint and had a longer path end on the goal tile's centre; that made a
builder from afar stop on a ring corner's centre, out of a 2-tile building's site reach, and go
Idle (economy 5's open question). The remaining length (`FUN_005ec655`: the back's `+0xc` less
the front's `+0x10`) is the path from the waypoint before the front to the end (§1.4), and
`GetPathStart` (005ec49b), which the lead point (`notes/combat.md` 2.1.3), the overlap push and
the footprint eviction read, answers the front with that length. A saved game lists the deque
from its front (`EEComplexUnit::Save` 005e6c29 walks it from the start index), each entry with
its `+0xc` and `+0x10`, and the loader pushes the entries to the back in file order, so the
file's first waypoint is the next (`game::restore_path`) **[sure]**.

Every reader of the ends, checked against the disassembly (2026-11-28): the front
(`FUN_005ec69d`) in the movement updates, the static collisions, `MoveToPoint`, `MoveToVector`,
`CommitTransformation` and every class's `IsAtWaypoint`; the back (`FUN_0059842d`) in
`AppendWaypoints` (004a239f: the path's start compared with the back, which is dropped when
they share a tile, then the rest pushed onto the path from the back down, so the old waypoints
come first), the snap, `ShouldMoveToNextAutoWaypoint` (005f0844: the path's end against the
auto waypoint's sector), `CheckPathReachesTarget_00611065`, the computer's
`MoveToUnit` (00463eac) and `IsTargetFartherThan` (0046438b) (the target's path end), and
`FUN_005edf6b` (not ported). The port had the remaining length, the lead point and the saved
path's order the wrong way round; the rest read the right end.

The port: a location goal holds its point (`behavior::Point`: the tile's centre, or an exact
point as the bits of its floats), and `World::snap_last_waypoint` (`crate::paths`) runs at the
end of both deliveries; a snapped waypoint keeps its point on the unit (`Unit::snapped`,
`Unit::waypoint_point`), which the steering (`World::steer`), the airplanes' flight, the
last-waypoint yield and the waypoint lengths read. Only the herds' wander points and the wolves'
circle positions are exact (`notes/herds.md`); every other location goal points at its tile's
centre, for which the snap gives back the same waypoint.

**Slot 10 by goal type** **[sure: read in the disassembly; vtables 00831e64, 00831968,
008319f0, 00831b80, 00831c80..00831dc0]**. Location (1), attack (2) and build (4) share
`0060aaf0`, the goal's `+0x20..+0x28`. A build goal's `+0x20` is the standing point its
GetDestination (0060bec0) found, stored through `FUN_0060e268` at height 0; an attack goal's is
the approach point its GetDestination (0060af05) stores through slot 31 (`0060b9e8`). The
gather goal (6) has its own (`00610545`): the point its GetDestination stored at `+0x2c..+0x34`,
except a waiting goal whose resource (with `+0x40`) or storage (without) is gone, which answers
its waiting spot `+0x20`. The container goals (7, 12) answer their rendezvous point
(`006136e4`, `+0x44..+0x4c`). A location goal's slot 2 (`006283f8`) is slot 10 itself, then
records the point as the unit's claim in its active group (`FUN_005df33d`, a map by unit id);
no formation offset is added there.

**The claims** (read 2026-11-28 in the disassembly of 005df33d, 005df185, 005df0fc and the
gather and build goals' GetDestination) **[sure]**: the group's map (`+0x3c`, header `+0x40`)
holds each member's last claimed point, three floats, under its id; `RemoveUnit` erases the
id's entries (`FUN_005df46c`). The gather goal (0060f76d) claims its point in every mode, the
build goal (0060bec0) with a site, the location goal's slot 2 (006283f8) its point. The room
test (`FUN_0062bfca`) asks `FUN_005df185` once every object on the tile leaves room at a point,
for a mover in a group: a claim of the same three floats, or within `(r · 0.5)²` of the point by
`GE3DPoint::DistanceToSquared` (`r` the claimant's `+0x474`, the product on the stack, the
claimant found in the world), refuses the point, the mover's own claim included. Ported for
the gather and build goals, the location and attack goals, and the room test in
`game::group_claims` (saved since version 146), whose module comment lists who claims what.

The port (`behavior::points::raw_point`) snaps build and gather goals to their standing point
(`Unit::approach`, `crate::behavior::approach`), as well as location goals' exact points, and
attack goals to their point: the lead point on a moving target (`FUN_0062c963`), else the
approach point (`FUN_0062cf6a`), both read in `notes/combat.md` 2.1.3 and ported in
`crate::behavior::ranged`. Not ported **[gap]**: the container goals' rendezvous points.

**PrepareToMove's exact test** (006222a8) compares the unit's three floats with slot 2's point.
The player's move (`EEMPathTo::Execute` 004b9d7b) gives its point the height of the tile's
lowest corner (`RTSTile+0x10`), held at 0 from below; the restart's goals (`FUN_00614c86`) and
the computer's attack sub-group goals (`FUN_00614ce6` from `FUN_0045d55b`, whose point is the
tile's corner as floats, not its centre) are at height 0. The port
(`World::on_destination_point`) compares a centre location goal's point with that height, a
build or gather goal's standing point with height 0 (the buffer 006222a8 passes starts as
zeros, and the room test `FUN_0062bfca` writes x and y only, so a worker standing on its point
on ground above 0 plans again; until 2026-12-21 the port compared x and y alone and asked for
no path), an attack's point with the height its branch wrote (`Unit::lead_height`), a ground
attack's with the unit's own or the point's (0060a8eb), an exact point with its own height
(the herds' 0, the wolves' their circle's, a group move's the move's; 4.1), and every other
goal's tile centre; the computer players' moves take the
player's height **[simplified]**.

---

## 2. Pathfinding

### 2.1 Three layers **[likely]**

| Layer | What | Search | Evidence |
| --- | --- | --- | --- |
| Areas / continents | per-tile `u16` area id (continent manager `+0xf4`, `FUN_00412f4c`); area records carry a land continent and a water body id | (`EEAIAStarContinent*`, `EEAIAStarPathArea*` exist; used by AI) | `FUN_0041c537`, `FUN_00425f9f` |
| Path subsectors | per-tile `u16` subsector id (`+0xf8`, `FUN_0042c557`); each `EEAIPathSubSector` is a tile point set with a center (`+0x3c/+0x40`) and id `+0x50` | A* over the subsector graph (`EEAIAStarGraphMachine<EEAIAStarGraphStorage, EEAIAStarPathGraphGoal, EEAIPathSubSector>`) | `FUN_004a1681`, `FUN_004a26e3`, OOS "PathSubSector[%d] with center point" |
| Tiles | the map grid | A* (`EEAIAStarMachine<EEAIAStarStorage, EEAIAStarPathfindingGoal, EEMap>`), plus a bounded variant | §2.2 |

A unit move (`FUN_004a1aff`) runs, in order: (a) optionally a subsector-graph path
(`FUN_004a164f`); its result becomes a chain of "auto waypoint" move goals at subsector centers
(`FUN_004a26e3`, behavior actions `GetNextAutoWaypoint`/`ShouldMoveToNextAutoWaypoint`); (b) a
**bounded local tile search** (`FUN_004a24e1`) in a box around the start, radius
`min(paths_in_progress + 4, 11)` plus the Manhattan distance (if ≤ 20) or a twentieth of it,
run to completion immediately; if it reaches the goal, done; (c) otherwise a full tile A*
request, which runs its first slice immediately and is queued if unfinished. The continent
manager is part of the checksum, so it is deterministic state.

#### 2.1.1 The land and water areas (ported, `game::continents`)

Read again 2026-11-26 from the code: `FUN_00426a47`, `FUN_00423452`, `FUN_00419b8a`,
`EEAIAStarContinentGoal::CollectTiles` 00419a35, `FUN_00419ae0`, `FUN_004235f0`, the continent
machine (`RunSearch_004299e4`, `AStarSeedStartNode_00429eb0`, its loop `FUN_00429f27`, its
cached tile test `FUN_0042b5f3`), `GetTileAreaId_00412f4c` and its callers.

- **When** **[sure]**: the map analysis has two halves. `FUN_00426a47` (on making or loading a
  map: `EESEACreateBlankMap`, the scenario and saved-game loads, `FUN_00530659`) resets the
  manager (`FUN_004230c6`) and labels the areas (`FUN_00423452`), then the hills
  (`FUN_00423c9d`). `FUN_00427d42` (later, once units stand: `EEWorld::SetUpGame` before
  `EEPathManager::Reset`) builds the path areas (`FUN_004240d3`), the sectors and sub-sectors
  (`SetAutoWaypointLookahead_0042434f`), `FUN_0042340f`, and the kind 1 and 2 path areas
  (`FUN_00423e3f`), and frees the area grid on small maps (`+0x1816f4 < 75` with few players
  and units: `GetTileAreaId` then finds the continent by sector, `FUN_00425c31`, the same
  answer). The areas use only the tiles' classes and the map's shape, so play never changes
  them.
- **The labelling** (`FUN_00423452`) **[sure]**: the scan runs `x` from `N − 1` down, and for each
  `y` from `N − 1` down; an on-map tile with no label seeds a flood, a search with an
  unreachable goal `(N, N)` and no cap, which ends when its open list empties. The seed's test
  (`FUN_00419b8a` with kind 0) picks the kind: on one of the four edge lines 4 (edge), else class
  1 (deep water) 2 (water), class 9 (cliff) 3, anything else 1 (land; shallow water, class 10,
  is land). Each tile is then accepted by kind: land, any class but 1 and 9; water, class 1;
  cliff, class 9; all three only off the edge lines; edge, only edge-line tiles. The machine's
  flag `+0x1c` is cleared for a seed of class 9 or on an edge line, set otherwise: set, a
  diagonal step is tried only when one of its two side tiles is accepted (NW past N or W, NE
  past N or E, SE past E or S, SW past S or W); clear, every diagonal is tried. Each flood's
  tiles get the goal's id (from 1, one more per flood) and kind (`CollectTiles`), and
  `FUN_00419ae0` makes its `EEAIContinent` (id `+0xda`, kind `+0xd8`, tiles, bounds). Last, in
  id order, each area's tiles go to the manager's totals (water `+0x11c`, others `+0x120`), its
  serial `+0x60` (the same as its id) and its slot in `+0x40`.
- **The grid and adjacency** (`FUN_004235f0`) **[sure]**: the ids go to the manager's grid
  `+0xf4` (`x`-major, `GetTileAreaId_00412f4c`); the matrix `+0xfc`, ids × ids, marks each
  labelled tile's area with itself and, when the tile is not an edge area's, with the
  different, labelled, non-edge areas of its neighbours at `x − 1` and at `y − 1`. Water tiles
  beside land are listed (`FUN_004282b8`) and each water area's points around those tiles are
  gathered and sorted; each area's point list is sorted (`FUN_0042217c`) **[not ported: their
  readers are not]**.
- **As ported**: `Continents::build` labels in the same order with a queue flood (the set a
  flood reaches does not depend on its order, and the cache answers as the test does), keeps
  the label in each tile (`Tile::area`) and the records and touching pairs beside the world.
  Both are derived and rebuilt on load, not saved or hashed. `World::analyze_map` runs it again
  after classes are repainted. Port-only bounds: 1024 areas (past them a flood's tiles read as
  no area, the most in the campaigns being 121) and 2048 touching pairs.
- **The hills** (`FUN_00423c9d`, the hill goal `EEAIAStarHillGoal`: `FUN_0041aeac`,
  `CollectTiles` 0041ad4a, `CreateHill` 0041adf8) **[sure]**: read 2026-11-26. Right after the
  areas, the same scan (`x` from `N − 1` down, then `y`) seeds a flood from each tile with an
  area record that is not water, no hill yet, and that the hill test takes: on the map, not a
  cliff (class 9), and above elevation level 3, the level being the tile's lowest corner
  (`+0x10`) over half the map's height scale (`+0x1816d8 · 0.5`, `_DAT_00824ad0`) plus `1e-5`
  (`_DAT_00825f50`), floored (`ROUND`, one less when that rounded up). The flood takes the
  tiles of the seed's area that pass the test, all eight neighbours (the hill machine's corner
  flag stays clear); each flood is an `EEAIHill` (kind 7) with the next id from 1. Afterwards,
  in id order, each hill takes the next serial of `+0x104` and joins its continent's hill
  list **[not kept: no reader is ported]**. Ported in `Continents::build_hills`, labels in
  `Tile::hill`; port-only bound 256 hills. Only the computer players read hills.

#### 2.1.2 The sub-sector graph (ported, `game::subsectors`, `game::routes`)

Read again 2026-11-26 from the code: the builder `FUN_00427d42`, the path areas `FUN_004240d3`
with their tile test `FUN_0041b9c9` and kind table `FUN_0041b627`, the sector builder
`SetAutoWaypointLookahead_0042434f` (misnamed: it builds the sectors too), the sub-sector goal
(`AcceptTile` 0041eae7, `CollectTiles` 0041e8ec, `CreateSubSector` 0041e990, `FUN_0041ec45` for
the upkeep), `UpdateCenterPoint_0042c2d5` and the engine's `ComputeCenterPoint` 1005fd31, the
linking `FUN_004246e8` and `LinkSubSectors` 00423255, the sub-sector class (0042e757..0042ecc6),
the upkeep (`FUN_004288a7`, `FUN_00422db6`, `FUN_004a36f3`, `UpdateRegions` 004a3641,
`FUN_004278c3`, `FUN_0042809d`, `FUN_00425e8d`), and the graph search (`EEAIAStarGraphMachine`,
its storage 0041a204..0041aca8, its goal 0041e29c..0041e704, `FUN_004a5807`, `FUN_004a5fd0`).

- **Path kinds** **[sure as read]**: every tile of an area gets a kind (`FUN_0041b9c9`): in a
  land area 1, or 7 on shallow water (class 10; 8 or 9 by the tile's signed byte `+0x14`); then
  4 when a tree stands on it (`FUN_0042ca21`: an object of resource kind 3, asked first), else
  the first blocking object on its list (class `+0x600`, or a gate, unit class 25; no foundation
  still to begin, unit slot 22; with hit points, or of unit class 1 without them,
  0041baa3..0041bac2) makes 12 keyed by the object, 13 for a wall (`+0x612`) keyed by its owner, 14 for a
  gate keyed by the gate. A water area's tiles are 2 (10 and 11 by the byte), a cliff area's 3
  and an edge area's 6. Tiles of one area, kind and key flood into a path area. By the byte:
  zero 7 or 2, negative 8 or 10, positive 9 or 11. A tree or an object replaces 8 and 9 as it does 1
  and 7 (0041c00f follows all four **[sure]**); the port left those two as open ground until
  2026-12-22, so a walker's route went through a Dock on the shore (hunt seed 50005, tick 1251). The port takes the object with the highest
  slot when two stand on a tile (the tile's list holds the newest first, `notes/world.md` 3.3.1 **[sure]**). The path
  area records are 2.1.5.
  A mine has one hit point, and the first citizen working it takes
  it, yet the mine keeps its own sub-sector. The port cut it as land, which put the row of its
  waiting tiles in the next sector beside its own, so `FindWaitingSpot` (0060fe7e) tried them
  first: a citizen of recorded game Night002 (Large Islands, seed 266649083) set off for tile
  (59, 41) where NeoEE's went to (61, 42), and parted at tick 1274. The upkeep (`FUN_004288a7`)
  queues nothing for a foundation still to begin.
- **The tile byte `+0x14`** (`FUN_00426577`, read 2026-11-26) **[sure]**: `FUN_00427d42`
  writes it twice, water first (argument 1, before the path areas, which read it through the
  manager's grid `+0xf0`, `DAT_00917cb8`, or the tile, `TileSignedByte_00425632`) and land after
  them (argument 0). It reads the shore list (`+0x1c`), which `FUN_004235f0` fills: each deep or
  shallow water tile outside edge areas with a neighbour of another class (`FUN_004282b8`); then,
  walking those entries from the last, beside each one of a water area, the land area's tiles
  that are not shallow water (`FUN_00422fa3`); sorted (`y`, then `x`) and made unique. A deep or
  shallow tile's value is ten for each of its eight neighbours on the list, and a tile on the
  list takes minus ten minus that; plus ten for each neighbour on a second list at `+0x2c`, which
  nothing in this game fills **[likely]**. A tile of any other class takes ten for each object
  of resource kind 3 (`+0x568`, trees) on it and its eight neighbours (`FUN_00423203`). Only
  values other than zero are written, held to ±120 (a loaded map's tiles start at zero). So the
  byte is negative on shore water, positive one tile out, and on land counts the forest around.
  When a blocking tree dies, `FUN_004285c6` lowers the positive bytes around it by ten
  (behind an unidentified flag, `DAT_00918e97`) **[gap: not ported; the land values have no
  reader in the port]**. Ported in `World::write_water_values` (`mark_shores`) and
  `World::write_land_values`, derived like the labels (`Tile::value`). Its other readers, the
  passability modes (`notes/world.md` 3.3, unit `+0x2e0`), are not ported **[gap]**; the sea
  modifiers' costs read it (2.4, `game::move_costs`).
- **The allowance by movement kind** (`BuildTileAllowanceTable` 0061e60c) **[sure]**: a class
  passing deep water takes 2, and 10 and 8 unless its movement kind (`class+0x4e8`, `dbobjects`
  0x7c) is 1 or 2, 11 and 9 unless it is 2 (8 and 9 only when it also passes shallow water); the
  user's data gives kind 2 to the battleships, carriers and submarines of epochs 11 to 14 and
  kind 1 to 29 classes, so big ships keep off the shore. The gate kind (14) is allowed to the
  classes in `dbunitset` 98 (`FamilySetContains_0052bfa4` on the class's id).
- **Path-area groups** (`FUN_00423e3f` with 1 then 2, `FUN_0041b8a6`) **[sure]**: a corner is tried
  only past a side the flood takes, unless the seed is of tile class 3 or on the edge lines (the
  machine's `+0x1c`, 00423fe0 to 00424013, asked at 0042a78b; the port tried every corner until
  2026-12-22, which joined land the original parts and moved a Dock in the hunted game of seed
  20001). For each mode the scan from the last column seeds a
  flood from each tile whose path area has no group of the mode: mode 1 (ships, `+0x84`) needs a
  deep or shallow tile whose path area is 2, 7 to 11, or 12 with a dock or navy yard (object
  ids 36, 65) alive and still; mode 2 (land, `+0x86`) any tile but deep water; neither on a
  forest path area. The flood is the continent test (`FUN_0041b627` with shallow water counted
  as water, `ClassifyTile_0041c26d`): land takes tiles but deep water and cliffs with no tree,
  water takes deep tiles and shallow ones whose path area ships may cross, off the edge lines;
  an edge seed takes edge lines, a cliff seed (kind 9) only itself. Every path area it touches
  takes the group number (the last flood wins), and the continent lists the group; the last
  numbers go to `+0x118` and `+0x114`. Ported in `World::build_groups`, on the path area
  records (2.1.5), which `FUN_0041b8a6` numbers through the tile's path area (`FUN_0041c55f`);
  a path area the upkeep makes takes its groups from its neighbours (`FUN_00425219`, 2.1.5). The
  zones (2.1.4), the approach's tile ordering and the computer players read them.
- **Sectors and sub-sectors** **[sure]**: the sector side and the auto-waypoint lookahead
  (`DAT_00917dc8`: 8, 10, 12, 14, 16, 18, and 14 again from 221) by the map's height
  (`+0x1816f4`, read at 0042439a), not the grid's side `N`, which is the width and the height
  together. The port asked by `N` until 2026-12-20, so it cut most maps into sectors about twice
  too wide: in neoee-29 a citizen sent to a stone mine took a waiting tile farther round it than
  NeoEE's, since the nearest lay over a border only the port had. `ceil(N / side)` sectors each way, numbered column-major from 1. Every tile from the last column down and each
  column from the last row down, labelled and in an area, seeds a flood over its sector's tiles
  of its classification, with the corner rule except for kinds 3, 5, 6 and 12..14; its tiles
  take the next serial (the last freed one first, else the counter `+0x10e`). The centre is the
  tiles' mean, truncated, when it is one of them, else the tile nearest it, the earliest among
  equals in the point container's order **[likely: column then row]**.
- **Links** **[sure]**: for each tile, `x` then `y` rising, its sub-sector is linked with the
  different sub-sectors at `(x − 1, y)` and `(x, y − 1)`, and at `(x − 1, y − 1)` and
  `(x + 1, y − 1)`, where the two corner tiles beside the diagonal are passed along when both
  belong to third sub-sectors. A link adds each to the other's neighbours (pointer vectors, in
  link order); a diagonal one past corners also records them (a multimap keyed by the
  neighbour's serial) unless the two were linked already; a side link drops any corner records
  between them. Ported as read; port-only bounds 16 384 serials, 128 neighbours and 32 corner
  records a sub-sector (`overflowed` notes a drop). The bounds were 24 and 8 until
  `port/pathareas8` (2026-12-02): a town's land sub-sector touches each house of its sector,
  and Priests and Prophets' city holds one with 90 neighbours and 23 corner records. A drop is
  one-sided (the far sub-sector still lists the link), and the search walks the list of the
  node it pops, so the city's land could be entered only from the east: the Prophet's route
  from the west failed after 39 pops (`notes/private/campaigns.md` 5.1). Test `subsectors::tests::a_sub_sector_keeps_every_neighbour_of_a_crowded_sector`.
- **Upkeep** **[sure for the flow, likely for the delay]**: `EEPlayer::OnUnitGained` (00555ce7,
  at once for a gate), `OnBuildingCompleted` (0055c315) and `OnUnitKilled` (0055c397, at once)
  call `FUN_004288a7`: a standing unit whose class blocks or a gate queues the sectors under its
  footprint (every tile `ListFootprintTiles_00635629` lists, so an Airport's runway and all of a
  gate's chain too; a set in sector order), and the path manager's flag `+0xd8` is raised with
  its time `+0xd4` the next millisecond or `ROUND(speed × 10 000.0)` ms later (`FUN_004a36f3`;
  `_DAT_00827c60` is 10 000.0 in the binary, the speed `DAT_009183c0`) **[sure]**: the port's world
  runs the original's speed 1.0 (setting 0, whose 50 ms tick is the port's), so 10 s.
  The first request sets the time and later ones only add sectors, so their order counts: a unit
  made anew (converted, given away, or made another class by a tech or a full garrison) is gained
  before the old one is killed (`ReplaceUnitForNewOwner_0062f2e5`, `ReplaceUnitWithClass_0062f192`),
  and a finished one is cut again after the delay, a gate or a begun site at once **[sure: hunt
  game 40005, a building converted at tick 11233, cut at 11433]**
  (`World::gain_queues_sectors`). Each tick, after the graph and tile queues, `UpdateRegions` runs
  once due and while no graph search waits: the lowest queued sector is cut again
  (`FUN_004278c3`: its sub-sectors unlinked and freed in serial order, its tiles flooded as they
  now stand, relinked), and the next 100 ms later until none is left. The relink
  (`FUN_00424ddd`, read 2026-12-02) walks the sector's tiles and the ring round it, from one
  column and row before the box to one past it, clamped to the map, `x` outer, each tile looking
  west, north and up both diagonals as the first build does **[sure]**. The port walked from the
  box's own first column and row until `port/pathareas8`, which lost the up-right diagonal
  from the column before the box into it (test
  `subsectors::tests::a_recut_sector_is_linked_from_the_column_before_it`). A recut drops the
  corner records naming the box's old sub-sectors (`RemoveNeighbor` 0042eb94 drops a record
  keyed by the neighbour or holding it as a side) and a link between two sub-sectors already
  linked records none, so a diagonal outside the box whose corner lay inside it is open after a
  recut, in the original as in the port. The graph is derived: neither saved nor hashed, built before the first tick or path
  request, and built afresh after a load, as `EEWorld::SetUpGame` builds it: cut whole from what
  stands at the load, before the waiting units ask again (`game::save::rebuild_derived`). Play's
  upkeep reuses freed serials, relinks one sector at a time and leaves queued sectors uncut until
  their turn, so the fresh graph may number, link and group the sub-sectors otherwise and route
  differently from then on, in the original as in the port. The save tests rebuild the unbroken
  game's graph at the save the same way, and then compare every other field exactly
  (`game::save::compare`) **[port: the test only]**.
  What `rebuild_derived` rebuilds is all that sets a loaded game apart from one that was not interrupted, checked
  2026-12-20 on an eight-seat battle with 149 airplanes in the air, saved at tick 24,901 and
  loaded beside itself, every field of `game::save::compare` compared. With `rebuild_derived` run
  on the uninterrupted world too, no field differs in 600 ticks. Without it eight differ at the
  load (`graph`, `path_areas`, `choke_points`, `forests`, the map's tile labels, the group route
  requests, `gatherers`, `computer_state`), and play itself parts 8 ticks later, the generator
  among the first. The original makes the same afresh **[sure, read 2026-12-20]**: `SetUpGame`
  (0052e7c8) cuts the graph and the areas (00427d42), resets the path manager (004a332b) and asks
  the waiting paths again (004a3136), the repair 0043d8ed marks the centers (`+0xf04`) and 0048c977
  the forests (`+0x187`); `notes/computer_players.md` 1.6 has the rest of a load's first think.
  A resumed LAN game also makes the set-up draw (`notes/parity.md` 7.10).
- **The search** **[sure]**: `RequestUnitPath` with the graph flag (PrepareToMove's, when the
  head goal's `+0x1d` is clear and it is not an auto waypoint) runs
  `SubsectorGraphRouteQuery_004a1681`: the unit's waiting query dropped, a node per sub-sector
  at its sector's column and row, cost 1 within a sector, 10 straight, 14 diagonal
  (`GetEdgeCost` 0041e584), estimate ten times the Manhattan distance in sectors; a neighbour is
  entered when the class's allowance table (`BuildTileAllowanceTable` 0061e60c) takes its kind or
  it is a gate the unit passes (`FUN_0042e9de`), and past corner records only when a corner's
  kind is allowed. The goal is the goal's sub-sector or, when its kind is not allowed, a
  neighbour of it within a sector. The open list is the graph storage's: a sorted part plus 27
  buckets (`x · 16 + y`), refilled fifteen at a time as the tile storage's (2.3). A search
  that fails ends at the node nearest the goal rather than with no route **[sure, read
  2026-12-03 from the disassembly of 004a5807, 0041e318, 004a5f68 and 004a6380; ported in
  `routes::Lists::search_done`]**: `SearchDone` (the goal's slot 6, its `+0x30` the machine's
  `+0x94`) fails with no current node (`+0x4c`, the storage's `+0x24`: the open list empty, or
  the cap reached, which clears it) or when the node the goal test took is not the target's
  sub-sector (a neighbour, for a goal of a kind not allowed) and the pops `+0x10` have reached
  the cap. Failed, the node is closed and `AStarGraphTakeOrSeedStart_004a5f68` ends the search
  at the nearest open node (`RemoveNearestOpen` 0041a8be: the sorted part, the unfilled list
  `+0x10`, the buckets from 26 down, each from its head) or nearest closed one
  (`RemoveNearestClosed` 0041a7ac: the closed list; `AddClosed` 0041a28c never fills the
  closed buckets), Manhattan in sectors from the machine's `+4`/`+8` (the target's sector),
  the first strictly nearer kept; the closed one when its total is strictly lower
  (`AStarGraphTakeCheapestNode_004a6380`), the other put back; with neither, a fresh node at
  the start. That node's parents are the route, so a unit sent where its class cannot reach
  gets auto waypoints toward the nearest sub-sector. The machine's goal point and target serial
  (`+0x1c`) are moved to the node, which nothing reads after. A slice of 15
  pops (16 expansions) runs now; finished, the route's sub-sectors but the start and the next
  become location goals at their centres in front of the goal (auto waypoints, `+0x32`), the
  goal is marked `+0x1d`, and the unit prepares to move to the first; unfinished, it waits in
  the graph queue (`ProcessGraphQueue_004a399b`, before the tile queue, the same 32-pop budget
  and growing slice caps) and the request makes only the bounded tile search. When the route
  finished at once and the nested request to the first auto waypoint left the unit no waypoints
  (a bounded search that found nothing, its full search waiting), the outer request goes on,
  re-aimed at the head auto waypoint's point truncated (004a1bc2..004a1bdb), and makes its
  own bounded and full searches there; its history entry keeps the goal it was asked for
  (`AddHistory` 004a0b53 is given the caller's point) **[sure]**. The nested PrepareToMove
  asks the auto waypoint's goal for its destination first (006283f8), so in a group the
  waypoint takes the place of the point the order had just claimed (005df33d); without that,
  the unit's own old claim refused it its standing point later **[sure: probed in NeoEE,
  citizen 03000003 of NightThree1, tick 1036; `World::request_path` since 2026-12-22]**. The
  waypoints enter 8000 whatever action the request was made in (004a2914): a hand-to-hand
  attacker whose destination gave its target up is in CheckRange by then (0062cd12), and goes on
  along them at once **[sure: probed in NeoEE, live game q1, tick 8005]**. A queued route
  delivered sends the unit to its first auto waypoint and asks for a path there again
  (`ReissueTilePathToAutoWaypoint_004a2a4c`). The head goal is marked routed whatever it is.
  The mark is the goal object's: its constructor clears it (006283ca), only the route and the
  moves' fresh goals set it, and nothing clears it, so a goal that changes in place asks for one
  route in its life. A gather goal goes between its resource and its storage, and on to the next
  tree, by writing its own `+0x40`, `+0x41` and pointers (00610a1e, 00610b94, 00610ce3,
  `SetResource` 0061133c, `SetStorage` 0061135d), so only a citizen's first leg is routed; the
  same holds for an explorer's next place, a patrol's next point and an attack whose target was
  given up (slot 27, 0060b931) **[sure]**. The port keeps it in the goal (`Goal::routed`).
  An attack goal (`EEUGAttackUnit`) whose `+0x1c` (player-ordered) is clear takes its auto
  waypoints behind it, inserted at queue place 1 (`InsertGoal_005f5b65`), and only when the
  queue holds two goals; the attack stays the head and nothing starts (`SetAction(8000)` only
  follows waypoints pushed in front) **[sure]**. A player's attack takes them in front like any
  other goal. Any goal refuses them only when the queue's *last* goal is an auto waypoint
  (`FUN_0055f56e` at 004a27be, the deque's back), so a route that was still being searched when
  its unit set off along other waypoints goes in front of those **[sure; work seeds 404 and
  83001, 2026-12-22]**. A route too short to give any leaves the queue as it is: a unit
  remade by a tech has clones of its goals, the attack's not routed yet (006283ab) and the
  waypoints' still waypoints (00614df4), so the attack asks for a route a second time with a walk
  waiting behind it. The port emptied its `Chain` then **[sure: NeoEE's dumps of sea game 849,
  ship 0x06000029, remade as 0x060000aa at tick 5134]**.
  The queue has no bound (a deque), so a walk interrupted again and again gathers waypoints: a
  waypoint that comes up has a fresh goal, not routed yet, and the way back to it goes in front of
  all that wait. The port kept 64 and dropped the route past them **[sure: NeoEE's dump of party
  game 7019, tick 14,633, where a computer player's explorer 0x0800001f holds 80 and the port's
  64 are the last 64 of them]**. Since 2026-12-23 the farthest lie in `crate::far_waypoints`, 448
  in all for one unit until the same day, 768 since; past that the game stops
  (`port_bounds.md`) **[port]**.
  In the port the waypoints then wait (`Chain::behind`) between the attack and the
  goal kept behind it (`Unit::kept`); when the attack is done (Idle's goal advance) the first
  comes to the head and the kept goal becomes their order. An attack that interrupts a walk
  along auto waypoints leaves them in the queue, its own in front of them, so the walk goes on to
  its order once the fight is over (`World::interrupted_waits_behind`). Any number of walks may
  wait so: an order that replaces the attack at the head alone (`PushUnitGoal_005f05bd` without
  keep, as a computer's group gives every order) leaves the interrupted walk behind it, waypoints
  and all, and the unit takes it up again once the new order is done, even back from the same
  place **[sure: NeoEE's 0x0500001f in hunt seed 10004, which walks to (78, 91) and then twice
  back round by (64, 64)]**. The port has one `Chain` a unit, so when another route needs it, or
  the attack it waits behind is replaced, or a new goal at the head is at the first waypoint's own
  place (an attack's firing spot, 00459dc6), or attacks the unit the attack before them does, the
  waiting waypoints are laid down in the port's queue
  as marked goals (`Goal::auto`) and taken up into the chain when the first comes to the head
  (`game::laid_waypoints`). Until 2026-12-22 they were lost. The goal such a walk leads to keeps
  its points while it waits, as any goal of the queue: a gather's `+0x20` and `+0x2c`, which
  `EEUGGather::Restore` (00610679) reads whatever the goal's place; the port keeps them beside the
  walk's first waypoint. Completing a path
  (`CompletePath` 004a1015, from FinishPendingPathRequest) first finishes the unit's graph search
  with no slice limit and delivers it (`CancelAutoPath` 004a0f1b) **[sure]**.
  Emptying the queue (`ClearGoalQueue_005e9664`: a stop, a unit that gives up, a computer's
  fresh order) destroys the auto waypoints with every other goal. Until 2026-12-22 the port kept
  them in its `Chain`, where a later order to the last one's own tile was taken for that waypoint
  and never routed **[sure: hunt seed 10010, ship 0x030000d7 at tick 7753]**
  (`World::waypoints_emptied`).
- **Walking it** **[sure for the conditions, likely for one distance]**: the port's unit keeps
  the chain (`Unit::chain`) and, as the original's head goal, a location goal at the first auto
  waypoint, the order waiting in the chain (`Unit::order_goal`, `u+0x1ec`); reaching one, Idle's
  goal advance pops it for the next or the order. ShouldMoveToNextAutoWaypoint (9016) holds with
  an auto waypoint at the head, no tile or graph search waiting and at most `L` waypoints left,
  or at most `2L` with the path's end within a sector of the waypoint's **[likely: the second
  point of that distance is not certain]**; GetNextAutoWaypoint (8021) pops it. Saved and
  hashed with the unit (save version 72; the `behind` flag since 73).
- **Enemy avoidance** **[sure]** (`crate::enemy_avoidance`): PrepareToMove asks the unit's
  player (slot 0xd0) for a modifier and the path request hands it to the graph query only. The
  base player says no (0060565f); `EEComputerPlayer`'s (0043fee3, missing from the export, found
  through its vtable 008264c0) says yes for a citizen or a fishing boat (unit class 6 or 22) and
  for a transport (16, 17, 18, 29) carrying at least one unit, every one a citizen or a fishing
  boat (`u+0x70`). Its step cost (`EEAIGPModifierEnemyAvoidance` 004140bf) is the plain one
  plus 350 when the players the unit's player is hostile to hold influence in the three cells
  by three round the entered sub-sector's centre cell (`FUN_004a0651(player, cells, 1)`); its
  acceptance (00414a3d) is the plain one's with the gate asked for the same player. The goal
  holds a reference (slot 7, `FUN_0041e6e8`) until it is reset (slot 5, 00464072), so a waiting
  search keeps avoiding.
- **Finishing a member's group request** **[sure]**: `FinishPendingPathRequest` (005eb119)
  first asks the unit's group (`u+0x1c8`) for its first request, by number, whose members hold
  the unit (`EEGroup::FindPathRequest` 005f6627, its wrapper's `+0x2c` the query); a query not
  done (`+0x4c`) is finished now (`CompleteAutoPath` 004a0f98: its search found in the graph
  queue by the query, run with no slice limit, delivered to the query and dropped,
  `CancelAutoPathRequest` 004a351e), to be handed on in the owner's upkeep. Then, with at most
  two waypoints, the unit's own searches (`CompletePath`). NextWaypointRetrieved (with at most
  one waypoint) asks it always; NoMoreWaypoints (with none) unless a graph search of the unit
  waits and no tile search does (`HasAutoPath` 004a14ce, `IsUnitPathQueued_004a151c`).
- **The computer players' reads**: `GetSubsectorAtTile_0042c52f` returns this graph's sub-sector
  at a tile, so `computer::sectors::sub_sector` now reads `Tile::sub_sector` (conditions 1018,
  1003 and slot 113 compare them) **[sure]**; the floods standing for the sub-group route query
  stay in the start's labelled area rather than a class's passable tiles: the original plans a
  crossing only between areas (slot 97), and for land classes the two sets agree **[likely]**.
- **The edge-area pruning** `FUN_00427dff` (with `RemoveArea` 0042823e) prunes choke points,
  not path areas: it is ported in `game::choke_points` (`prune_choke_points`), run by
  `World::build_sub_sectors` after the forests, as `FUN_00427d42` runs it **[sure]**. No path
  search reads the choke points.
- **Not ported** **[gap]**: the
  computer players' own route queries where `computer::sectors::flood` still floods;
  the port's own goal hooks still answer for the order behind auto waypoints (the original's
  ask the head goal), and other modules read `Unit::goal` where the original may read the
  order.

#### 2.1.3 The forests (ported, `game::forest_areas`)

Read 2026-11-28 from the code and the disassembly: the path areas' scan `FUN_004240d3`, its
goal (`AcceptTile_0041b9c9`, `CreatePathArea_0041b470`, the forest record's constructor
0042c901 and kind count `FUN_0042ca9d`), the lookups (`FindLinkedAreaContainingPoint_00425cc3`,
`FindLinkedAreaAtUnit_0042c4d5`, `GetLinkedAreaIdAtPoint_006129b1`), the upkeep `FUN_004285c6`
with its caller `EEPlayer::OnUnitKilled` (0055c397) and theirs (`FUN_0061724d`, `EEUnit::Kill`
00616c31), and the regrowth (`TreeGatherRegrowth_00617841`, `SpawnAmbientObjectsNearTile_0042c935`,
`InflateRect_0041da0d`) from `EEUGGather::GatherOnce` (00611801).

- **Made** **[sure]**: the path area scan runs `x` from `N − 1` down and `y` from `N − 1` down,
  seeding a flood from each tile with an area and no path area. A forest path area (kind 4: a
  land tile with an object of resource kind 3 in its list, `FUN_0042ca21`, which does not ask
  its wood or hit points) floods every diagonal (the corner flag cleared) over the forest tiles
  of its area; `CreatePathArea` makes an `EEAIForest` (0x84 bytes) with the next forest id (goal
  `+0x8e`, from 1), its area `+0x80`, its tiles (a point set, count `+0x1c`), the regrowth time
  `+0x7c` at 0, and its tree kinds counted (`+0x6c..+0x74` by `FUN_0042ca4f`'s object ids: 1 for
  0xee, 0xef and 0x151..0x158, 3 for 0x159, 0x15a and 0x15e..0x161, else 2; `+0x68` the kind
  with the most, the higher on a tie). `FUN_004240d3` then files each forest in the table
  `+0x70` and on its continent's list (`FUN_0042c361`). Forest ids follow the order the scan
  first meets each forest, and forests never share a tile.
- **Found** **[sure]**: `FindLinkedAreaContainingPoint` walks the tile's continent's forest
  list from the last and returns the first whose point set holds the tile. As forests are
  disjoint and stay in their area, the port keeps the id on the tile (`Tile::forest`).
- **Kept** **[sure]**: a simple resource whose wood word falls to 0 (`FUN_0061724d`, unit class
  1) calls its player's slot 0xc4, `OnUnitKilled` (vtables 00827b44 and 0082d13c), and is
  queued for delete; `EEUnit::Kill` calls the same slot for a unit with no complex part. For a
  tree (`class+0x619`) in play (`DAT_00918e97`, raised by the game's start and load, cleared by
  the editor) `OnUnitKilled` empties the wood word and calls `FUN_004285c6`: when no other tree
  with wood (`+0x40 > 0`) stands on its tile, the forest holding the tile loses it (slot 0x28),
  the positive signed bytes (`+0x14`) of the tile and its eight neighbours fall by ten (held at
  0; water's shore values too), and a forest with no tile left leaves its continent's list and
  the table and is freed. The sector upkeep does not touch the forests, and nothing adds a tile
  in play, so a forest whose middle is cut stays one. A tree's felling never reaches
  `OnUnitKilled` **[sure, read 2026-11-28]**: the gather's strike is the tree's slot 28,
  `EEUnit::TakeDamage` (006172bc), whose branch at no hit points (00617598..006175a8) only
  empties the hit points of an object of unit class 0 or 1 and calls `Kill` (slot 0x60) and
  the death statistic for every other class. So the felled tree's sectors are queued
  (`FUN_004288a7(tree, 1)`, the first thing `OnUnitKilled` does for a blocking class) and its
  tile leaves the forest only when its wood runs out. Ported: `World::fell` (the port still
  marks the tree dead) from the strike and from `World::harm`, and `World::resource_used_up`
  (the sectors for every simple resource, the forest for a tree).
- **Regrowth** **[sure]**: every gather action at a tree (after the strike or the take) runs
  `TreeGatherRegrowth` with the gatherer: the forest holding the tree's tile, when it has more
  than one tile and its time (`+0x7c`, unsigned) is not past the clock (`EEPhysics+0xd0`):
  for a citizen or fishing boat (`class+0x4b4` 6 or 0x16) a margin `U(0, 2)` and a count
  `U(1, 2)` (`RandomIntInRange_005531c2`, in that order), for any other gatherer 3 and 3; then,
  while the tree's tile is in the forest, for each of the count up to eleven tries of a point
  in the square `x ± margin`, `y ± margin` (the low sides held at 0, the high ones not to the
  map), `y` drawn first, stopping at the first point of the forest (else the tree's tile), and an
  eagle made there; last the time becomes `now + U(125000, 275000)` ms.
- **The eagles** **[sure]**: the maker `DAT_00941dbc` is no object of its own but entry 327 of
  the class table `DAT_009418a0`, which holds each object's `EEUnitClass` by its id (as
  `DAT_00941c60` is entry 240, the runway piece, and `DAT_00941b2c` entry 163, the Cruiser);
  nothing in `.text` writes those entries by name, which is why the pointer looked unwritten.
  Object 327 is "Res - Eagle" (unit class 28, an air animal, `dbanimals` record 12). Its slot
  12 (`CreateUnitAtTile`, `(x, y, 0, 0, 0)`) makes an eagle for the world's player, finished,
  at the tile's centre: the next serial of player 0 and the factory's draws (the bob phase,
  `EEComplexUnit::Reset`), before the next eagle's points are drawn. Its complex part's `+0x344`
  is then raised: added by its owner at the tick's end, the eagle joins or founds a
  herd (`FUN_0049c882`), which a member with `+0x344` turns to state 10, leaving the map
  (`notes/herds.md` 5.1). Ported in `World::place_around_tree` (`Unit::startled`, saved since
  version 157) and `game::herd_leaving`.
- **The port** keeps the forests with the sub-sectors (`World::build_forests` from the
  sub-sector classification, before the sectors are cut), derived like them: rebuilt from the
  trees standing at a load, as `EEWorld::SetUpGame` does. The tree kinds are counted as a forest is
  made and its kind (`+0x68`) read by the ambient sounds' census (`FUN_0051a5d5`); the counts'
  upkeep as a tile leaves (`RemovePoint` 0042cb4b) has no reader and is not kept. The forests' path
  areas are records like the others' (2.1.5).

#### 2.1.4 The connectivity zones (ported, `game::zones`)

Read 2026-11-28: `IsTileInUnitZone_004256be`, `InSameZone_005ecad0`, `FUN_0042c49a`,
`FUN_00425f9f`, `FUN_005ecb38`, and their callers.

- **A tile in a unit's zone** **[sure]**: both the unit's tile and the tile on the grid; the same
  area (`FUN_0042c49a` and `GetTileAreaId_00412f4c`; two tiles of no area count as one) says
  yes. Otherwise a simple unit (no complex part `+0x30`) says no, and a complex one asks its
  class's movement bits (`class+0x5d4`): on water (bit 2), yes when its own water group (the
  first of its footprint's tiles, `FUN_00635629`, whose path area has one, `FUN_005ecb38`) is
  the tile's (`FUN_00425f9f` with 1, the region's `+0x84`) and not 0; flying (bit 0), yes; else
  no. The list runs x outer, y inner from the anchor (`ListFootprintTiles_00635629`) **[sure]**,
  as the port takes it; the regions'
  water groups from the sub-sectors (2.1.2).
- **Two units in one zone** **[sure]**: the other's tile in this one's zone, else, both in areas,
  whether the two areas touch (the matrix `DAT_00917cc4`, 2.1.1).
- **Asked by** **[sure]**: `FindNearestResource_005fef27`, every candidate on the searcher's
  zone (citizens and fishing boats alike); `FindNewResource_005ff50c`, which centres on the old
  resource only when the citizen's tile is in the resource's zone; `FindHealee_00620a68`, a
  candidate in the healer's zone or a touching area; `EnemyUnitReachable_0060b1ea`, a
  hand-to-hand class's target in its own zone, not the target's (0060b20e; the port asked it the
  wrong way round until 2026-12-22, so a walker went on after an eagle over the edge: mixed 5001,
  tick 5,390; before the path test `CanPathToUnit_0062d696`,
  ported in `game::can_path`); and `EEActiveGroup::DispatchGoal` (005dd463, group action 4004, the gather
  order's: `EEMGatherResource::Execute` 004b6cbe sets `+0x6c` to 0xfa4), which gives a
  scripted member (`+0x335`) whose zone does not hold the resource's anchor tile (`+0x1c`,
  `+0x20`) a location goal at that tile's corner (the integers as floats, no half added)
  instead of the gather goal: pushed with PrepareToMove (8000), or appended behind its goal
  when shift-queued (`+0xb5`); in its zone, the gather goal and MoveToWaitingArea (4023).
  Ported in `World::gather_outside_zone`, for the player's gather orders (the computer
  players' own orders do not pass through `DispatchGoal`). Correction (2026-12-03,
  `port/campaignbugs1`): this was read as the construct order's branch and ported there, so a
  site whose anchor lies outside the builder's zone (a Dock's corner in deep water) sent its
  builders to walk to that corner and stand idle on the shore. A build or repair order never
  reaches `DispatchGoal`'s branches: `EEMRepairUnit::Execute` (004bb27c) puts the site first
  in each member's build queue (`FUN_005e8a3b`) and sets Idle, with no zone test.

#### 2.1.5 The path areas (ported, `game::path_areas`)

Read 2026-11-28 from the code and the disassembly: the builder `FUN_004240d3` with
`CreatePathArea_0041b470` and the goal's constructor `FUN_0041b32c`, the record's constructor
`FUN_0041c4c4`, the lookup `GetRegionAtPoint_00425f16` with its fallbacks (`FUN_0042186b`,
`FUN_0042e63f`, `FUN_00425fd4`), the recut `FUN_004278c3` with the sub-sector goal's upkeep test
`FUN_0041ec45` (0041f35f..0041f3eb), the tile upkeep `FUN_00426abd` (00426abd..004278c2), the
kind standing on a tile `FUN_00422934` and its key `FUN_00422a8b`, the id counter
`FUN_00425ece`, the groups' neighbour search `FUN_00425219`, and the container helpers
(`FUN_004294cd` push, `FUN_00429c92` sort by `+0x7a` through `FUN_0042bc1d`, `FUN_00429d4d`
unique by `+0x7a` through `FUN_0042af49`, `FUN_00637ab9` the direction ring).

- **The record** **[sure]** (`EEAIPathArea`, 0x88 bytes): a point set (its count `+0x1c`), the
  serial `+0x60`, the sectors it spans (`+0x6c`, sorted ids), the area `+0x78`, the id `+0x7a`,
  the kind `+0x7c`, the key `+0x80` (the unit for kind 12, else -1, even for walls and gates,
  whose floods are still told apart by owner and gate), the water group `+0x84` and the land
  group `+0x86`. The manager files it by id (`+0x80`), on its continent's list (`+0x9c`), on its
  sectors' lists (`+0x24`) and in a map by serial. Ids start at 1 (the goal's `+0x90`); the
  next is kept at `+0x10c`, and a freed id goes on the list `+0xd0`, from whose end
  `FUN_00425ece` takes it back first.
- **Made** **[sure]**: `FUN_004240d3`'s scan (`x` from `N − 1` down, then `y`) seeds a flood from
  each tile with an area and no path area; the flood takes the tiles of the seed's area, kind and
  key (the same test as the sub-sector flood's recut test, below), with the corner rule (a
  diagonal only past an accepted side) for every kind but 3, 4, 6 and 12 to 14. A sub-sector
  made with the graph takes the path area at its seed (`+0xac`, `CreateSubSector` writing
  `+0x4e`); its flood then accepts only tiles of that path area.
- **Asked** **[sure]**: `GetRegionAtPoint_00425f16` gives, for a tile on the map, its
  sub-sector's path area (by `+0x4e`) unless the sub-sector is missing, flagged (`+0x5c`) or
  points to a freed id; then the path area whose point set holds the tile, searched on the
  continent's list while the manager's `+0x100` is 2 and on the sector's list otherwise, both
  from the highest id. Every path area is on its continent's list and on the lists of the
  sectors it has tiles in, and a tile lies in exactly one point set, so the port labels each tile
  with its point set (`Tile::path_area`) and reads the label for both fallbacks. A tile's region
  is thus its sub-sector's path area, which after the upkeep need not be the one holding the
  tile: the building's tiles below each lie in their own.
- **The recut** **[sure for the flow]**: `FUN_004278c3` removes the sector's sub-sectors, floods
  its tiles again by what stands (`FUN_0041ec45`), and for each tile a flood accepts whose path
  area (looked up as above; the sub-sectors are gone, so by point set) is missing or of another
  kind than the flood's, lists the tile. The new sub-sectors are filed flagged, linked
  (`FUN_00424ddd`), `+0x100` set to 2, and `FUN_00426abd` runs for each listed tile from the
  last; then each new sub-sector takes the path area at its centre (by point set) as `+0x4e`,
  is filed on that sector, and loses its flag. **The order** **[sure, read 2026-11-28]**: the
  flood machine (`FUN_00429b6d`, its seed `FUN_0042a999`, its loop `FUN_0042aa10`) keeps its
  open nodes on a stack, not the search storage's buckets: the storage class of
  `FUN_0042042e` pushes on `+0x20` (`FUN_0042047c`) and pops the head (`FUN_004204cd`), and a
  node is pushed (`FUN_0042b907`, f = depth + 1) only when neither open nor closed. Expanding
  a tile tests N, W, E, S, then pushes those accepted, then tests and pushes NW, NE, SE, SW
  (each only past an accepted side under the corner rule). The test is cached per run
  (`FUN_0042baf4`, bits 1 and 2 of the storage's grid), so the goal sees each tile once, when
  first tested, and that is when the recut lists it (`FUN_0041ec45`): the seed first. The port
  floods the same way (`subsectors::World::cut`), pinned by
  `the_recut_lists_tiles_in_the_flood_machines_order`.
- **`FUN_00426abd`, one tile** **[sure]**: with no path area, or one of the kind standing now
  (`FUN_00422934`: as the flood's classification, but forest only while a tree on the tile has
  wood, and a blocking object counts only with hit points), nothing. Otherwise the eight
  neighbours' path areas are listed, column by column from `(x − 1, y − 1)` to `(x + 1, y + 1)`,
  those with none left out. One listed alone joins when it has the new kind and the tile's
  area. With more, each from the last is a candidate when it has the new kind and the old path
  area's area; for kind 12 a flag is set to whether the **old** path area's key is the tile's
  unit (so a land tile under a new building never joins its neighbours'); a diagonal one of any
  kind but 3, 5, 6 and 12 to 14 needs both corner tiles in path areas of the new kind, and when
  they are not the flag is cleared, which for any kind but 12 turns away every candidate after
  it. The candidates are sorted by id and made unique. None and no lone match: a new path area
  (`operator_new(0x88)`): the next id, the serial counter `+0x104`, the tile's area, the kind,
  the key for kind 12, and groups: on deep water a water group only; else, but for forest, a
  land group, and on shallow water of kind 2 or 7 to 12 a water group too, each from
  `FUN_00425219` or, when that gives 0, the counter (`+0x114` land, `+0x118` water) taken and
  then raised; since the build left the counters at the last number given, the first new group
  repeats it. It is filed by id, in the serial map and on its continent's list. Candidates: the
  one with the most tiles (from the highest id, a later one only when strictly larger) takes the
  tile and every other candidate's tiles and sectors, and the others are freed, from the lowest
  id: off their continent's lists and their sectors' (which take the kept one), every sub-sector
  pointing to them pointed to the kept one, their ids freed. Then the tile leaves its old path
  area, which, emptied, is freed the same way, its sub-sectors pointed to where the tile went;
  last the tile's sector and the kept path area list each other.
- **`FUN_00425219`, a new path area's group** **[sure]**: land (mode 2): the neighbours listed as
  above, from the last, on the map with a path area whose kind is not 2 and is 1, 5, 7 or above
  but not 6, or the new kind itself (so not water, and cliffs, forest and the edge only for
  their own kind): its `+0x86`. Water (mode 1), only on a deep or shallow tile: the first deep
  or shallow neighbour from the last with a path area: its `+0x84`. Else 0.
- **Ported** in `World::build_path_areas`, `World::path_area_at`, `World::retile_path_area`,
  `World::neighbour_group` and `subsectors::World::retile_changed`; the sub-sector's `+0x4e` is
  `SubSector::path_area`. Not kept, their readers being the lookups the tile labels answer: the
  serials and their map, the continents' and sectors' lists. The diagonal's corners are the two
  tiles beside both, which the direction ring's two neighbours of a diagonal give
  **[likely: `FUN_00632e7c`'s offsets not read]**. Port-only bound: 8192 path areas. The
  readers: `World::region_at` (the region, compared by id), `World::body_at` and the zones
  (the groups).

### 2.2 Tile A* **[sure]** — `FUN_004a5428` (search loop), helpers below

- **Nodes**: 32-byte records (parent, open-list links, `f`, `g`, `h`, x, y) from a free list
  (`FUN_0041fa30`). A per-tile flag byte grid tracks open (bit 4) and closed (bit 8); a second
  grid caches passability per search (bit 1 passable, bit 2 blocked) (`FUN_004a5ef5`).
- **Costs are integers**: 10 orthogonal, 14 diagonal, plus modifiers (§2.4).
- **Heuristic**: Manhattan distance × 10 (`FUN_004a648d`; also inline in `FUN_004a5e13`). It
  overestimates diagonal moves, so the search is greedy-leaning and paths are not guaranteed
  shortest.
- **Neighbors, in this order**: N `(x, y−1)`, W `(x−1, y)`, E `(x+1, y)`, S `(x, y+1)`, then NW,
  NE, SE, SW. The parent tile is skipped. With the corner rule on (flag `+0x1c`, set for unit
  paths), a diagonal is tried only if at least one of its two orthogonal neighbors is passable
  (so a unit may squeeze past one corner but not between two blocked tiles).
- **Relaxation** (`FUN_004a5e13`): a neighbor already open with no better `g` is ignored; one
  already open with a better new `g` gets new parent and `g` and is repositioned; one closed with
  a better new `g` is **reopened** (removed from closed, reinserted) **[sure]**.
- **Goal test** (`PathGoalReached_0041cca8`): the goal tile itself, or, when the goal tile is
  impassable for this unit, a tile within one step of it (Chebyshev ≤ 1). With the corner rule
  a diagonal neighbour of the goal at offset `d` also needs the tiles `node + d` and `node − d`
  passable (disassembly 0041cd40..0041cd69, flag 0); `node − d` is the goal itself, impassable
  here (the flag is not read by `DefaultIsTilePassable_0041d36a` or the sea modifier), so only
  a straight neighbour ends the search **[sure; ported 2026-11-28, the port had tested the two
  corners]**. So paths to buildings end straight beside them.
- **Parent skip**: a neighbour is skipped when it is the parent's tile; the start has no parent
  and the loop then compares with `(0, 0)` (`TileAStarSearch_004a5428`'s `local_10/14`)
  **[sure; ported]**.
- **Limits**: `+0x8c` per slice (15 for queued requests; −1, none, for synchronous ones),
  `+0x90` total ("Tile Cap"). The slice's count `+0x18` starts at 0 and is compared with
  `+0x8c` after each expansion before it is incremented, so a slice of cap 15 expands 16 nodes
  and leaves `+0x18` at 15, which is what the path manager adds to its budget of 32
  (`ProcessPathQueue_004a3f1a` adds `piVar4[6]`); `+0x10` counts every node taken off the open
  list (incremented at the slice's start and before each later pop) and is compared with
  `+0x90` after each expansion **[sure, disassembly 004a5432..004a5718; ported 2026-11-28, the
  port had expanded 15 and counted 15]**.
- **Done** (`EEAIAStarPathfindingGoal::SearchDone` 0041cc0f, the goal's slot 2, called when the
  search did not suspend): the goal's `+0x28` (the machine's `+0x94`, "failed") is set when no
  node came off at the goal (the open list empty, or the tile cap reached, which clears `+0x54`
  first), when the node that did stands on an impassable tile, or when `+0x10` has reached the
  tile cap. A search that did not fail ends on its node; one that failed puts the node on the
  closed list and picks its end as below **[sure; ported]**.
- **Tile cap** (`FUN_004a0e2f`): `floor(euclid(start, goal)) × k`, `k` = 375 under 16 tiles, 140
  up to 80, 145 beyond; 40 when the unit's class may not enter both class 0 and class 1 (its
  bytes `+0x5d6` and `+0x5d7`) and start and goal have different area records (2.1.1; the goal
  is out of reach anyway) **[sure; ported]**. A group's graph searches
  use 250 / 75 / 90 / 110 and a unit's 40 (`FUN_004a0ce8`, 2.1.2).
- **Failure** (`SelectPartialPathEnd_004a5d16` via `AStarTakeLowestNode_004a6339`): repeatedly
  take the open node nearest the goal (`RemoveNearestOpen` 0041fe7e: Manhattan distance, not
  times 10; the fast list from its head, the storage's `+0x20` list, which nothing fills, then
  the buckets from 52 down to 0, each from its head; strictly nearer replaces, so the first
  found wins a tie) and the closed node nearest (`RemoveNearestClosed` 0041fd53: the `+0x1c`
  list, empty, then the closed buckets 52 down to 0); keep the one of lower `f`, the open one on
  a tie, putting the other back (the open one through `InsertOpenNode_0041f876`, the closed one
  at its bucket's head); end on the first kept node whose tile is passable
  (`FUN_0041d4a0(x, y, 1)`), freeing the others. The bounded goal (`+0x96`, the goal's `+0x2a`,
  set by `EEAIAStarBoundedPathGoal::Prepare` 00412948) takes the first node, passable or not.
  With no node left the end is a new node on the start (`g` 0, `f` 1): the path is the start
  alone **[sure; ported 2026-11-28 in `rts_engine::path`, the port had taken the lowest
  `g + h`]**.
- **Reconstruction** (`FUN_0041ce5f`): walk parents from the end node, emitting tile + an offset
  stored in the goal (tile centers) **[likely: offset value not read, 0.5 expected]**.

### 2.3 Open list and tie-breaking **[sure]** — important for determinism

The open set is a two-level structure inside `EEAIAStarStorage` (ctor `FUN_0041f77f`):

1. a **hash table of 53 buckets** (`+0x44 = 0x35`), bucket = `(x·16 + y)` with the top nibble
   folded down (`h ^= (h & 0xf0000000) >> 24`), modulo 53; new nodes go to the **head** of their
   bucket list;
2. a **sorted "fast list"** of at most 15 nodes (`+0x24` head, `+0x28` tail). Insert
   (`FUN_0041f876`): if the fast list is non-empty and the new `f` is ≤ the tail's `f`, the node
   goes into the fast list **before the first node whose `f` ≥ its `f`** (so among equal `f`, the
   newest is popped first, LIFO); otherwise it goes to a bucket.
3. Pop (`FUN_00420030`): take the fast-list head. When the fast list is empty, scan buckets from
   52 down to 0, each list head to tail, into an array of 15: the first 15 seen are kept as
   found, the mark on the highest `f` moving to each new node of no lower `f` (the latest on a
   tie); after that a node of lower `f` than the mark's replaces the marked one and the mark
   moves to the highest `f`, the earliest index on a tie (disassembly 0042007a..004200bb). Then
   the kept nodes move into the fast list from the last kept to the first, each by sorted insert
   (`InsertSorted` 00420385: before the first node of no lower `f`, else at the tail), so among
   equal `f` they come off in the scan's order.
4. Closed nodes go to the head of their bucket in a second table of 53 (`AddClosed` 0041f80b);
   a reopened node is taken off it (`RemoveClosed` 004201e8) and released, and the allocation
   that follows takes the same record back off the free list, so the node keeps its identity
   and its children their parent. A cheaper open node is unlinked and reinserted as a new one
   (`UpdateOpen` 0041fc4e).
5. **Ported exactly** (2026-11-28): `rts_engine::path` keeps the fast list, both bucket tables
   and the node records of each search (in its segment of the caller's storage, linked by
   indices within the segment), so the order nodes come off in, and the partial end, are the
   original's.

6. **The bounded machine keeps its closed nodes on one list** **[sure; ported 2026-12-22]**. Its
   search (`RunSearch_004a50b4`, `FUN_004a59c4`) runs on an `EEAIAStarFastStorage`, which finds a
   tile's node through a table by tile (`+0x4c`) and whose `AddClosed` (0041a092) links every closed
   node at the head of one list (`+0x1c`), not of 53 buckets. Its partial end (`FUN_004a60ca`,
   `AStarTakeCheapestNode_004a63c7`) uses the same `RemoveNearestClosed` 0041fd53, which walks that
   list first, so of closed nodes equally near the goal it takes the one **closed last**, where the
   tile machine takes the one in the last bucket. The open nodes are kept alike. The port used the
   buckets for both until 2026-12-22: in a recorded game (epoch 0, no resources) a citizen's bounded
   path from (93, 54) to (83, 64) ended at (88, 61) and NeoEE's at (89, 62), both 8 tiles away. From
   there NeoEE's full search ended in its first slice and the port's a tick later, from another tile;
   the game parted by six draws at ticks 153 to 155.

So the order in which equal-cost nodes are expanded depends on the bucket hash, list order and
the 15-entry refill. Reproducing paths tile-for-tile means reproducing this structure exactly;
otherwise any deterministic rule suffices for lockstep (§7).

#### 2.3.1 Standing ships block a ship's search **[sure; ported, `game::ship_blockers`, 2026-12-12]**

As a search starts, its goal's `Prepare` (0041d3e5; the bounded goal's 00412948) has slot 5
(0041d73a) list the tiles to mark blocked: the unit's avoided tiles (`u+0x194`) and, for a class on
water, the tiles under ships in contact with it (`u+0xc4`). Such a ship blocks (0041d8a7) when its
speed is exactly 0, it is on water, submerged exactly when the unit is, and not of the unit's own
group unless a carrier (objects 0x7e, 0x7f); and only if (0041d920) its class's sphere is at least
the unit's or it still waits out a head-on meeting (`+0x320` past the clock). Its tiles are its
footprint's (0063305a) widened by 1, or by 2 in the local search (the goal's `+0xa2`), less the
search's goal tile. A search resumed from a slice keeps the list it began with. The goal also
lists the unit's own footprint at its `+0x14` (0041d5ba) and a box three tiles round the start
(0041d710); no reader of either was found **[gap]**.

### 2.4 Cost functions **[sure; ported, `game::move_costs`]**

Every step's cost comes from `FUN_004a64b5(from, to)`: the goal modifier's `GetMoveCost` (slot 1)
when the search carries one (`+0x90`), else `DefaultUnitMoveCost_0041cfff`. Which searches carry
one is the request's mode: 2 when the class may enter deep water (`class+0x5d7`), else 1
(`RequestUnitPath_004a1aff`). A mode 2 full search gets `EEAIPathGoalModifierSea` (vtable
00827c54, `FUN_004a13ee`); a mode 2 bounded search, and the re-plan of `InstallDeliveredPath`,
get `EEAIBPGModifierSea` (00825c40, `FUN_004136a1`). Mode 1 searches have no modifier. The
modifiers reach the goal through its sub-object at `+0x30`, so their `+0x5c` is the goal's unit
`+0x8c`, their `+0x70` its area `+0xa0`, and so on.

Default unit cost `FUN_0041cfff`, for a step into tile `(x, y)`:

- base 10 when the step keeps a coordinate, else 14;
- unless the tile is the search's goal: for each object listed on the tile with a complex part
  (object `+0x30`; simple objects such as trees have none) that is not the mover, has class flag
  `+0x606` (path obstacle), is not a foundation still to begin (vtable `+0x58`, unit slot
  22; the port left out every unfinished one until 2026-12-21), and is not in the
  mover's group unless its collision radius `+0x244` is at least 1: if its action is Idle (5000)
  or AttackEnemyUnit (2001), add **50**, or **150** when its radius is at least 1 and the mover's
  inner sphere (`class+0x474`) under 1 (`DAT_00825ffc` = 1.0). Every such unit adds; no break;
- a mover whose inner sphere is at least 1, with a footprint radius `u+0x2dc` and no `class+0x617`:
  the tiles that radius away in octants 4, 3, 1 and 6 of `OffsetTileInDirection_00632e7c`
  (below, above, left, right) must each be off the grid, or have signed byte 0, a class the mover
  passes (`class+0x5d6 + tile+4`), and then the tile stepped onto, not the one at the radius, must
  be of the area the goal took from the unit (`+0xa0`; 0041d1cb pushes the step's own x and y);
  otherwise the cost doubles. (An earlier reading here said an off-map tile doubles it; the code accepts it.)

`u+0x2dc` is 0 after `EEComplexUnit::Reset` and set only by `EEActiveGroup::IssueMoveGoals`
(005db641) and a computer-player routine (0045379a). The group move gives the member in slot `i`
of `n` the lane `_ftol(i / n · 4)`, 0 to 3 (005dc748: `i` loaded as a 64-bit integer, `n` the
slot count stored as an `f32` at 005dbd42, `DAT_00825988` 4.0) **[sure]**; the computer's value
is not read **[gap]**. Ported: `Unit::lane` (saved), read here as the footprint radius. The
other reader, `ShouldMoveToNextAutoWaypoint` (005f0844), allows a class on water (`class+0x5d4`
bit 2) only the lookahead, or `ceil`-like `l/5` of it with a lane (`DAT_00831484` 5.0), where
a land class has twice the lookahead: so a ship never moves on early (`routes::water_waypoint_limit`).


The sea modifiers' `GetMoveCost` (00412fe7, and 004136b9 for the bounded search, which differs only
by tests of the goal's `+0xa2`, set by `FindLocalPath_004a1e11` alone, 3.3.1):

- base 10 / 14;
- a *resting ship* is a listed complex unit with speed `+0x238` exactly 0, not the mover, on water
  (`class+0x5d4` bit 2), a path obstacle, not in the mover's group (or of object type 0x7e or 0x7f),
  and submerged (unit class 10 or 27) exactly when the mover is. Its life is not asked, so a ship
  going down counts until it is deleted (2026-12-22, the emulator's game 30002: a frigate's local
  path went round the tile of a rotting one, where the port's went over it). So does a ship
  replaced this tick (`ReplaceUnitWithClass_0062f192`, `ReplaceUnitForNewOwner_0062f2e5`): its kill
  (005ed43f) leaves its speed and its group, and it stays on its tile until the tick's deletions
  (0055f947), while the new one is on no tile until the tick's end (2026-12-23, mixed game 1120,
  tick 15,765: a ship asking its way beside one upgraded that tick paid 20 and 28 where the port's
  paid 10 and 14; `UnitSwaps::remaining`). One on the step's tile: ×5;
- when the goal's `+0xa3` is set (`SetUnit_0041d67e`: set unless the owner has a computer AI
  object, `+0x9b4`, which a loaded computer player has before the waiting paths are asked again,
  004a3136; and the unit is not a transport, `IsTransportContainerKind_00404b37`), each
  tile of the ring of radius 1, or 2 when the owner's epoch (`tree+0x4e4`) is above 9, round the
  step's tile, the step's tile included and the tile stepped from excluded, that lists a resting
  ship multiplies the cost: ×3 when it is more than one tile off on both axes, else ×2. Before
  scanning, the original looks at five cells of the influence grid (`+0x181724`) under the ring's
  corners and centre and skips the scan when all are empty; the grid lists every unit but objects
  223 and 260, so this only saves work **[likely]**;
- the tile's signed byte `b` (`+0x14`): with no footprint radius (or `+0xa2`), when `b ≠ 0`, the
  mover is in no group of two or more, and the tile lies outside the goal's box (the goal tile
  grown by 3 each way, low sides held at 0: `SetGoalBounds_0041d6e6`, `FUN_0041da0d`), add `|b|`.
  With a radius: when `b = 0` and the four tiles at the radius (as above) are each off the grid or
  of byte 0 and path class 1 or 10, the cost stands; otherwise `|b|` is added and the cost doubles.

The port prices sliced searches through a callback (`rts_engine::path::Search::slice`, at least
`step_cost`), reading the world as each slice runs. It keeps no groups and no footprint radius
(both take their empty values), takes ambient objects and resources (unit classes 0 and 1) as the
simple objects **[likely: `class+0x4b0`, which decides it, is not read from the data]**, treats an
unscripted unit with an Idle order as resting **[port]**, and holds a step under 2^20 where the
original's `int` would wrap past some two dozen ships round one tile **[port]**.

`EEAIGraphPathGoalModifierBase::GetEdgeCost` (`EEAIGPModifierEnemyAvoidance` 004140bf,
`EEAIGPGModifierLandWallAvoider` 0044695d): 1 same node, 10 orthogonal, 14 diagonal, plus enemy
or wall penalties (readings). Passability is `IsTilePassable` from `notes/world.md` §3.3 (default
`FUN_0041d36a`).

### 2.5 When paths are computed **[sure]**

Inside the simulation tick, by `EEPathManager` (`DAT` at path manager `+0x6c` paths queue,
`+0x80` graph queue; OOS dump `FUN_004a1065`). `FUN_004a396b` (in `EEPhysics::virtual_8`'s
subsystem list) per tick:

- graph queue (`FUN_004a399b`) then path queue (`FUN_004a3f1a`): repeatedly take the front
  request, run one slice, add its expansions to a running total, and stop once the total
  reaches **32**; a finished request is delivered and freed; an unfinished one gets its slice cap
  raised by one (up to 32) and is pushed to the back (round-robin);
- every 10 s (`+0xc0`) `FUN_004a3a54` scans for duplicate requests ("has been queued %d time");
  every 30 s (`+0xc4`) `FUN_004a3e19` **[unread]**.

Delivery (`DeliverPath_004a327e`): the plain branch (`FUN_004a32c0`: push the path in place of
the waypoints) when the machine's partial flag (goal `+0x2a`) is set and its reached flag
(`+0x2d`) clear, else `InstallDeliveredPath_004a2b29`. The bounded search's `Prepare` (00412948)
sets `+0x2a`; the unit tile machine never does, so every full search is installed **[sure]**.
Paths are part of the out-of-sync dump, so all of this is lockstep state.

The original keeps a found path goal first (its back is the search's start). Start first,
with `n` tiles and `w` waypoints left, `InstallDeliveredPath` does **[sure unless marked]**:

1. Sets "path received" `+0x33e`. When `0 < w < n` and tile `w − 1` of the path lies within a
   squared distance of 2 of the unit's tile **[likely: the second point of the distance is
   the unit's tile, set just before]**, `TrimPath` (004a2214), which **never cuts anything**
   **[sure: the disassembly, 2026-12-21]**: at 004a230d it loads the path point's y as it is
   (a tile's centre: the goal's offset `+0x68`/`+0x6c` is 0.5, `ResetState_0041d60c`), compares
   it with the unit's floored y as an integer, and floors the comparison's 0. The port cut the
   path until 2026-12-21, so a path passing back over the unit was laid otherwise. Meant: the path's tiles from index 1
   up to `n − 2 − min(w, n)` are searched for the unit's own tile; at the first, the path is
   cut after it and the unit stops.
2. With no waypoints left, `AppendWaypoints` (004a239f): `TrimPath` again; untrimmed, the
   unit's waypoints left come first, the last dropped when the path starts on it, then the
   path; the unit stops and `PushPathWaypoints` lays it all (the start skipped when it is the
   unit's tile and there is more than one tile).
3. A path under five tiles whose unit stands within one tile (each way) of its next waypoint is
   appended so too.
4. Otherwise the re-plan: `k = min(n, 10)`; a bounded search from the unit's tile to path tile
   `k − 1`, inside 26 tiles of the unit (clipped to the map), stopping after 50 expansions
   (`RunBoundedPath` 004a3757, `+0xa4 = 0x32`), with the sea modifier for mode 2 machines.
   Reached, `JoinPaths` (004a37a7) puts the bounded path before the path's tiles from `k` on;
   the unit stops and takes it. Otherwise, when the bounded search's last tile is one of the
   path's last ten tiles (the first found from the start side), it is joined there; failing
   that, the path is appended (step 2). A search that ended beside a target it may not stand on
   counts as reached (`+0xa8`, its failure flag, clear) but fails the first join, whose copy of
   the bounded path (004a2f55) the second (004a2fa9) is added to: it is joined **twice**, and the
   unit walks to its end, back to its start and there again **[sure: emulated NeoEE, game 30004,
   tick 6519: 14 points became 28]**.
5. `SnapLastWaypoint`, and the head goal's slot 18 (`+0x48`).

Both ways the unit is stopped first (`StopMoving` 005e9770, called at 004a30da before the joined
path and at 004a24d6 at `AppendWaypoints`' end), which zeroes the blocked time `+0x248` too: a unit
shoved along in a crowd while it waits for its path starts its count to `ObstacleDetected` again.
The port kept the count until 2026-12-22 **[sure: NeoEE's lab game 929, Clubman 0700000f, 375 ms
kept at tick 3799 and a repath from it at 3892]**.

So a long path delivered ticks after the request reaches a moving unit by a fresh short
search from where the unit has got to, not by being stacked behind the bounded path.

#### 2.5.1 The request and its schedule, as ported (`game::paths`)

- **The request** (`RequestUnitPath_004a1aff`, from `EEUnitClass::PrepareToMove` 006222a8 with no
  "skip the bounded search" flag and a computed cap) **[sure]**: the request is remembered
  (`AddHistory` 004a0b53: unit id, goal, game milliseconds, newest first; only for units of a
  player without a computer AI object, without `+0x341` and `+0x1cc` **[sure]**; the port asks
  `World::held_by_computer`, whose hold it keeps for the island expansion's transports only
  **[port]**); the unit's waiting search is dropped (`RemoveUnitRequests`
  004a35aa); then the bounded search runs to completion and its path is delivered at once. Its
  radius `r` is the tile queue's length plus 4 up to ten searches waiting (14), 11 past ten
  (004a25ce; the port held it to 11 throughout until 2026-12-21), plus the Manhattan distance to the
  goal, or a twentieth of it past 20; its box reaches `r + 1` tiles each way from the start,
  clipped to the map; its expansion cap is `r` (`+0x24` on the bounded machine, the same slot
  that sets the tile machine's "Tile Cap") **[likely]**. When it ends beside the goal or runs out
  of open nodes (`+0xad`, below) the request is done, its path installed. Otherwise a full tile search starts **where the bounded one ended**
  (`+4/+8` after the search) with the tile cap of 2.2, runs a first slice of 15 expansions now,
  and if unfinished joins the back of the queue with its turn counter (`+0x30`) at 1 **[sure]**.
- **The tick** (`Update_004a396b`, in `EEPhysics::Update` after the wind and before the area
  effects and the units) **[sure]**: with a search waiting, `ProcessPathQueue_004a3f1a` takes the
  front, runs a slice of its slice cap, counts its expansions (`+0x18`) and its turn; a finished
  one is delivered and freed, an unfinished one gets its slice cap raised by one while under 32
  and goes to the back; it stops once 32 expansions are spent. Then the two timers, which only
  run while a search waits: at `+0xc0` (every 10 s) the duplicate scan, at `+0xc4` (every 30 s)
  the sweep.
- **When a unit receives its path** **[sure]**: the bounded path at once; the full one when the
  queue finishes it, ticks later, appended to the bounded path (`AppendWaypoints` 004a239f); or
  sooner, when the unit runs short: NextWaypointRetrieved (9005) with 0 or 1 waypoint left and
  NoMoreWaypoints (9006) with none call `EEComplexUnit::FinishPendingPathRequest` 005eb119,
  which with fewer than 3 waypoints finishes the search now (`CompletePath` 004a1015: no slice
  limit, deliver, drop). OneWaypointRemaining (9017) needs no search waiting
  (`IsUnitPathQueued_004a151c`, which answers 0 when one is). Neither 9005 nor 9006 plans
  anything else, so a path that runs out short of its goal ends the move. The port plans the next
  part there only after a path cut short, which only a save before version 267 holds **[port]**.
  **The path is kept whole** **[sure]**: `PushPathWaypoints` (005ee4e6) pushes every tile
  through `PushWaypoint` (005e8bac), and the deque (`+0x7c`, count `+0x8c`) has no bound. The
  port kept the first sixteen until 2026-12-20 and searched again at their end, which cost
  searches and draws the original does not make (neoee-29, tick 224). It now keeps the next
  `WAYPOINTS_MAX` in the unit and the rest in `game::unit_paths`, up to 2,048 tiles a path
  (the longest measured is 369, a flight 444) and 65,536 for all units; past that the game
  stops, where until 2026-12-23 a path was cut short (`port_bounds.md`). Planning after any path once trapped units at a wood's edge:
  on Waterloo, 11 of 17 riders ordered into the woods stood for 3,000 ticks with their walk
  playing (seen in play 2026-11-26, since fixed).
- **Dying** drops the unit's requests (`EEComplexUnit::Kill` 005ed43f); so does entering Idle
  with no goal (`EEUnitClass::EnterAction` 0061ad41, 5000) **[sure]**.
- **The history** feeds the graph search's cap (`ComputeGraphSearchCap_004a0ce8`): 250/75/90/110
  a tile by distance, 40 when the goal subsector's kind is not in the machine's allowance
  (`+0xc0`; the goal's, read 2026-11-28 from 004a0ce8: its last argument, which its history
  test compares too, and not the start's as the port first had it). A unit's query has that table
  cleared (0041e6b0 at 004a16e7) and fills it only as the search begins, after the cap, where a
  group's request copies its own before (004a6426 at 004a179c): so every unit's graph search gets
  40 a tile (live game 928, 2026-12-22: two citizens' searches ended at 120 pops for 3 tiles, at
  the nearest node, and walked the long way round). And 3 when
  the unit's player has `+0x9b4` and the unit `+0x347` and its newest request of the last 4 s was
  to this same goal **[sure]**. Only a player that is not human adds to it: `RequestUnitPath_004a1aff`
  remembers a request (`FUN_004a0b53`) unless the owner answers `IsHuman` (slot 0x74) with a
  slot `+0x45c` other than 0, or the unit is busy for its computer (`+0x341`) or chained
  (`+0x1cc`) (004a1c19..004a1c48, read 2026-11-28) **[sure]**; so a human's units are never
  counted or swept. `cargo battle`'s checksum moved with it (`port/sectors4`), from
  `e99e287435a4f089` to `b0445bc8e7344845`: its armies' players are not seated computers, so
  their requests no longer count; the alive counts are unchanged. The 10 s scan (`ScanDuplicateRequests_004a3a54`) drops requests
  older than 5.5 s (every one before 5.5 s of play: its cutoff is then the time itself), counts
  the rest and then empties the whole history (004a3e05, which every way through it reaches)
  **[sure]**: a worker that asked just before a scan and asks again just after it gets the
  search's full cap, not 3 a tile (hunt game 20001, ticks 4,900 and 4,936; the port kept the
  last 5.5 s until then). It counts, over the requests it keeps, each (unit, goal) pair asked more than
  once into the map at `+0x40` (unit, then goal, to a count): a new pair at its count in the
  window, a known one one more per scan **[sure]**. The 30 s sweep
  (`EveryThirtySeconds_004a3e19`) lists, in unit id order, the units with a pair counted past
  7, clears the map, and, last listed first, drops the requests of each unit its id still finds
  (0053b889) and hands it to its player's slot 43 (`+0xac`): `ret 4` in `EEPlayer` and
  `EEHumanPlayer`; `EEComputerPlayer`'s 0043f4ed (not in the export; disassembled 2026-11-26) takes a
  counted reference, pushes the unit onto the vector at `+0xb7c`, and for a unit with `+0x347` calls its combat manager
  (`+0xb8c`, `RecordAttackOnUnit_0046fd28`) with 1 **[sure]**. No step asks for hit points: a
  unit that died since the scans counted it is handed over again while its body is on the world,
  and counts one at its own tile, its orders gone (sea game 810, tick 13,161: one hit short, the
  port answered an attack late at 33,347). The think kills every unit on
  that list at its end (`notes/computer_players.md` 1.4, ported in `computer::swept`); drafting
  (`FUN_00430d40`) passes over them meanwhile, a citizen still using its place in the quota
  **[sure]** (`computer::defense` `let_units_go`). Both skip their work while
  `DAT_00918e98`, the loading flag, is set (the scan still empties the history). Ported
  (`Manager::scan`, `World::sweep_repeats`), saved and checksummed; the units handed over in a
  tick (`Manager::handed`) are listed by their computer players in the same
  tick's hook (`Computers::take_swept`) into the computer players' lists (`+0xb7c`, a vector each;
  the port keeps them as one list in the order handed, `computer::swept::Listed`, room for every
  unit a world holds, saved with the path manager and hashed once any unit is listed); the
  `+0x347` branch never fires, the port keeping no `+0x347` **[gap]**.
- **Loading** (`ReissuePendingPaths_004a3136`, from `EEWorld::SetUpGame` 0052e7c8) **[sure]**:
  `EEComplexUnit::Save` 005e6c29 keeps each unit's waiting goal (`GetPathGoal` 004a156e), not its
  search; after a load each such unit, last saved first, stops moving and makes a fresh request
  from its tile. Units are saved player by player and bucket by bucket (`RTSPlayer::SaveUnits`
  0055fe79), a bucket's first unit and then the others from its last back to its second
  (`World::pending_paths`). The port's save keeps the history, the timers and the waiting goals, and does
  the same, so a save taken while a search waits does not continue exactly as the unsaved game.

The port keeps each search's node records and lists (the original's storage, 2.3) in caller
storage between slices (`rts_engine::path::Sliced`, `Parked`) and puts the open and closed
tiles back into the shared grids for its next slice, so a sliced search runs as the
original's machine does. The bounded machine's searches (`FindBoundedPath`, `FindLocalPath`,
`BoundedLocalPathSearch`, `RunBoundedPath`) carry the bounded goal's flag
(`Sliced::bounded`). The queue (`+0x5c`) and the history (`+0x48`) are deques with no limit
(`std::deque`: `RequestUnitPath_004a1aff` and `ProcessPathQueue_004a3f1a` push a request onto
the queue's back with `FUN_00402314` and take the front with `FUN_00662a5f`). A unit has one
request at most, since every request first drops the unit's waiting one and so does its death
(`RemoveUnitRequests_004a35aa`, from `EEComplexUnit::Kill` 005ed43f, which takes the first
request of the unit). Its second argument, when set, drops the unit's graph search as well
(`CancelAutoPaths` 004a3492): so ask Idle with no goal left (0061ad41), PrepareToMove on the
goal's very point (006222a8), the kill, `CompletePath` (004a1015) and the thirty-second sweep;
`RequestUnitPath` alone passes 0. Until 2026-12-21 the port dropped only the tile search from Idle
and the sweep, and nothing from PrepareToMove, so a graph search left behind went on spending
the queue's 32 pops a tick and could send a unit that had arrived off along its route. The port's
queue holds `UNIT_COUNT_MAX` and is never full (read
2026-12-14). Until then the port held 256 and ran a request that found the queue full to its
end at once, and its dying units' requests waited until their turn came; `cargo battle`'s 500
attack orders a tick fill the queue to 665 in its first ticks, so a large order played
otherwise than the original. Only a request reaching the queue's front spends the tick's 32
expansions; the rest wait, whatever their number. The port keeps the queue as a ring (the front taken by
moving its head) and answers `IsUnitPathQueued_004a151c` from an index of the units waiting,
by unit slot, rebuilt with the queue and never saved; the original walks the deque
(`FindPath_004a1db8`), which the port still does for a unit no longer alive. The history holds every computer player's
request since the last scan, ten seconds at most (the scan empties it); the port keeps 65,536,
oldest first, where `cargo battle` asks 755 at most (it kept 256 before, which the battle
filled by its tenth tick, so the scan counted fewer repeats than the original). Port-only
bound left: `PARKED_TILES` (2^20) node records. The original keeps each machine's nodes in its
own storage; the port parks every waiting search's in one table, packed when a slice finds no
room; a search that still cannot add a node stops the game (until 2026-12-23 it ended where it
got, failed). A search holds at most
two records a tile it visits, so several searches over most of a large map, waiting at once,
could fill it; measured 2026-12-14 (lane pathq), the live records of the waiting searches
peaked at 14,048 on a 3-player Small Islands game of 144,000 ticks and 29,701 on an 8-player
size-4 Continental of 72,000 (the table's high-water mark, before packing, reached its end there,
which packing is for), and `cargo battle`'s 665 waiting searches used at most 124,064. The partial end is the original's (2.2). Delivery is ported as read in 2.5 (`World::install`,
`trim_path`, `append_and_push`, `replan`); the port keeps a path's first 64 tiles (and its
length), so a trim or join point beyond them is not seen **[port]**. The graph queue and auto-paths are ported
(2.1.2, `game::routes`). `MergeWaypoints` 004a2034 (read 2026-11-26) is ported as
`paths::merge_waypoints`: from the unit's farthest waypoint toward its nearest, those whose
tile is not on a local path are gathered until one is; then they follow the path, the one
beside the meeting first; with none meeting, nothing **[sure; the order settled 2026-12-03 from
the disassembly: the waypoints are indexed from the deque's front (`FUN_005f193f`, start `+0xc`
plus the index), gathered from the last down, and pushed onto the path's vector (004a21f7)
from the gathered vector's back]**. Its only caller, `RepathAroundObstacle`'s local merge
(006225e7), is ported (3.3.1). Not ported: the history's computer-player
condition. The 40 cap across areas is ported (2.2), and the step costs (2.4).

**The passability cache** (read 2026-11-28, `port/sectors6`) **[sure]**: the machine's flag
grid is its storage's (machine `+0x20`, grid `+0x58` with stride `+0x5c`, the same bytes as the
open and closed bits), and bits 1 (passable) and 2 (blocked) cache passability for the life of
one search. `EEAIAStarStorage::Resize` (00420259), the storage's slot 3, clears the grid (within
the bounds `ExtendBounds` 004203df has grown) when `RunSearch` (004a4fe1 for the tile machine,
004a50b4 for the bounded one) starts a new search, and nothing else clears it, so a search
waiting in the queue keeps what it read in its earlier slices. Only the expansion's neighbour
tests read through it (`GetCachedTilePassability_004a5ef5`, the bounded machine's `FUN_004a62c3`),
and the seed asks it once of the start and drops the answer (`AStarSeedStartNodeManhattan_004a53b0`,
`FUN_004a5936`); the goal test (`PathGoalReached_0041cca8`, `IsGoalNode` 0041230d), `SearchDone`
and the partial end ask the goal's passability afresh (`FUN_0041d4a0`, `FUN_00412eb3`). Before
the seed the goal's slot 4 (`UnmarkStoredTiles_0041d412`) marks the unit's avoided tiles blocked
in it (`MarkTile` 0042034e with 0), so only neighbour tests see them. So a building placed, a
tree felled or a gate opened while a search waits is seen only on tiles the search has not yet
tested. Ported (`rts_engine::path::Search::cached`, `Search::blocking`): the answers live in the
tile state's low bits, and in a record of the search's segment each, so a suspended search
keeps them.

**The bounded search's reached flag** (`+0xad`; read 2026-11-28, `port/sectors6`) **[sure]**:
the bounded machine (`EEAIAStarMachine<>` 004a44e0, 0x148 bytes) holds its storage at `+0x20`
and its goal at `+0x80`, so `+0xaa` and `+0xad` are the goal's `+0x2a` and `+0x2d`
(`DeliverPath_004a327e` reads them for a machine of kind 4, `+0x96` and `+0x99` for the tile
machine, whose goal is at `+0x6c`). `+0x2d` is cleared by the goal's `Reset` (0041221f through
`FUN_00429561`), which the machine's slot 1 runs after each search, and set from `+0x2a` by
`SearchDone` (00412274; 0041cc0f is the same) when the search ended on a node within a tile of
the goal each way, or with no node and nothing open (the fast list `+0x24`, the unused list
`+0x20` and every open bucket empty); a search the cap ends with nodes still open leaves it
clear, while one whose goal node comes off as the cap's last fails and still sets it.
`BoundedLocalPathSearch_004a24e1` returns it, and the request then ends without a full search;
and `DeliverPath` installs the bounded path (`InstallDeliveredPath_004a2b29`) when it is set,
taking the plain branch only when it is clear. So a unit penned in a box its area does not leave
asks for no full search. Ported (`Progress::Done::settled`, `World::finish_now`).

#### 2.5.2 The class path hook (ported, `game::path_hooks`)

`PushPathWaypoints` (005ee4e6) decides whether to skip the path's start (the vector is goal
first, so the start is its last element) and then, before pushing, calls the unit's class
slot 3 (`+0xc`) with the unit, the path and a flag **[sure, disassembly]**: 1 from
`InstallDeliveredPath_004a2b29` (both its pushes, after `AppendWaypoints` or `JoinPaths`), 0
from the bounded delivery `FUN_004a32c0`. The slot, read from each class's vtable:

| Unit classes | Slot 3 | What it does |
| --- | --- | --- |
| all but these | 0060564f | nothing (`ret 0xc`) |
| 10 submarines, 14 naval priests | 006070b8 | with the flag, keeps index 0 (the goal), the last (the start) and every index that is a multiple of `k = fistp(class+0x474)`, the inner collision sphere; `k = 0` would divide by zero (no class has it) |
| 22 fishing boats | 00606e01 | the same, `k` held at 1 and above: every fishing boat (0.1 to 0.9) keeps its path whole |
| 27 sea animals | 006083b2 | whatever the flag: swimming heights, below |
| 4 ships, 18 naval transports | 006072cc → `FUN_006291a0` | with the flag, the open-water smoothing (below; `game::smoothing`) |

Sea animals (`SetPathHeights_006083b2`, disassembled; the Shark 314 and the Dolphin 661 =
0x295) walk the path from the start to the goal with `h` = the unit's height `+0x15c`. Each
point: `g = GetMeshZ` of the point; for the Dolphin, on a point that is neither the goal nor the
first visited, `URandom::Generate < 0.35` dives with aim `c = f32(U(0.45, 0.85) × g)`;
otherwise `c = f32(U(0.1, 0.81) × g)`, no higher than −0.6. Then `r = U(0.2, 1.2)` for the
Dolphin (cap −0.1) or `U(0.2, 0.48)` (cap −0.6), `h = f32(r + h)` when `h < c` else
`f32(h − r)`, no higher than the cap, and at least `g + 0.09` (compared unrounded, stored as
`f32`). The third float of the point holds `h`. Every draw is the synchronized generator's
(`DAT_00919774`), so each point takes two draws and a Dolphin's inner points one more. The port
makes the draws in this order and keeps each height as its waypoint's (`Unit::waypoint_heights`,
written for every pushed path by `World::push_path`, 0 for every other class), which the swim
follows (§6.5).

Ships' smoothing (`FUN_006291a0`, read from the disassembly) **[sure]**: with the flag, the
path is rebuilt from its first point (the goal) toward its last (the start), both kept. Point
`c` between is kept outright when `c ≤ 4`, when more than three in a row were dropped before
it, or when the ship's head goal (`u+0x1f0`) is type 2 (attack a unit) and `n − range > c` (the
point count less stats `+0x9c`, in the FPU). Otherwise its floored tile `(x, y)` must lie in an
empty or missing cell of the unit region table (world.md 3.3.2: cell `(x/3, y/3)`,
`ceil(side/3)` a side, `GridCellAt_Stride16_00414c3e`), and the cells of `(x∓2, y∓2)` and
`(x±2, y∓2)` must exist and be empty, or the point is kept. A point that passes is dropped
outright when nothing was dropped since the last kept point and it shares that point's x or y.
Else, if points were dropped since, the thin line without its ends from the last kept point
to it (`RasterizeTileLine` flags 0 and 1) is walked from its second tile: each tile must be
passable to the ship (`IsTilePassableForUnit_0062c7c8`), and the two tiles beside the last kept
point one octant either side of the direction to that tile (`AngleToOctant_0062f451`,
`EETurnDirection` 00637ab9 with one step either way, `OffsetPointInDirection_00632f42` one
tile; the step distance is the argument the turn's call left on the stack) passable too; then
the same pair toward the point itself. Any failure keeps the point. A kept point resets the
dropped count and becomes the last kept point, except that one kept outright takes the tile
the cell test last looked at, which is `(0, 0)` before any: so the fifth point is always kept,
the corner having no water beside it. The cells hold every unit on the map but patrol points,
the ship itself among them.

#### 2.5.3 `CanPathToUnit_0062d696` (read 2026-11-28, `port/sectors4` to `port/sectors6`; ported, `game::can_path`)

Read from the decompilation and the disassembly (0062d696..0062d91d, `IsGoalNode` 0041230d,
`EEAIBPGModifierEnemyIsAttackableByUnit` 00413d6a with `CheckNode` 00413df4 and
`IsTilePassable` 00413e6b) **[sure unless marked]**. Ported in `game::can_path` (the search's
moving goal is `rts_engine::path::Reach`) and asked by EnemyUnitReachable (5005), by
`EEUnitClass::RetaliateAgainstAttacker` (00623450, `World::retaliate`), by the target scan for
each candidate that would replace the best so far (`GetTargetWeight_006399ca`'s last test, a
failure marking the candidate unreachable for 30 s; the port's scan ranks by distance where the
original weighs, so the candidates asked are the nearer ones, `game::behavior::conditions`), and
by `EECPAttackSubGroupUnit::FindBestTarget` (004620df) for a chosen wall (`+0x612`, at 004625ff:
a failure marks it and the next candidate is chosen, `game::computer::reach`, which has the
other tests of the choice: `notes/computer_players.md` 5.3).

- **Answers** for unit `u` and target `t`: false when `t`'s x (`+0x1c`) is −10000; true when
  `u`'s class has speed `+0x430` equal to `_DAT_00824e64` **[constant not read]**, or neither
  movement bit (`class+0x5d4 & 6`), or the squared distance of the two positions (`FUN_00406d5e`,
  x87) is at most `R`, `R` the square of `u`'s range (`stats+0x9c`) held to at least
  `_DAT_00825784` **[constant not read]**; false when either has a container (`+0x1d8`).
  Otherwise the bounded search runs.
- **The search**: the target's tile (`+0x1c`, `+0x20`), moved for a footprint above one tile
  by `FUN_0061680d`; `r` the ceiling of the larger of `R` and `stats+0xa4` (the line of sight;
  `fistp`, then one more when below); a box holding both the unit's tile and the target's
  (`FUN_004164ef`, read 2026-11-28 in the disassembly at 0062d7d7: the sectors4 reading had the
  unit's alone), widened by `2r` each way, low sides held at 0 and high ones at `side − 1`; a cap of twice the larger of `2r` and
  the tiles' integer squared distance (`FUN_00409914`), at most 35; `FindBoundedPath_004a189c`
  with mode 11 and the modifier `EEAIBPGModifierEnemyIsAttackableByUnit(u, t)`, whose `+0x28`
  is the square of `u`'s range (not held to the floor).
- **The modifier**: `IsGoalNode` calls its `CheckNode` (slot 3) after it has decided, and
  drops the answer (0041230d at 004123e7..004123fe): a node within `+0x28` of the target
  (`FUN_0041210d`) becomes the goal's point (`+0xc`, `+0x10`) and its `+0x84`, so the search
  steers toward a tile in range and a later node can reach it. Its `IsTilePassable` is the
  common rule (the four edge lines, the class's tile-class table `+0x5d6`, each object's slot
  0x48 veto, and for a class on water `+0x5d4 & 4` the tile byte's sign against the unit's
  water mode `+0x2e0`: 2 wants it not negative, 3 refuses a nonzero byte).
- **The result**: with a path, its first point (the end) is written out and the answer is
  whether its integer squared distance to the target's tile is at most `R` (0062d8dc..0062d8f5,
  `fild` then `fcomp`). With no path, false.
- **What a port needs**: the bounded search with a goal that moves when a node in range is
  expanded, on the original's open list, since which node first comes in range decides the end.
  The tile search now keeps the original's lists (2.3), so the order is the original's.

- **Read further (2026-11-28, `port/sectors5`)** **[sure unless marked]**: the two constants are
  `f32`s, `_DAT_00824e64` 0.0 (a class of speed exactly 0 always answers true) and
  `_DAT_00825784` 2.0 (`R` is held to at least 2). The modifier's vtable (00825c54) is slot 1
  `GetMoveCost` 00413e65, which returns 10 for every step, diagonals included; slot 2
  `IsTilePassable` 00413e6b; slot 3 `CheckNode` 00413df4. `CheckNode` compares the node with
  the point at the bounded goal's `+0x84` (`FUN_0041210d`, two `int` squares summed in the x87,
  against the modifier's `+0x28`, the range squared unheld) and, within it, moves both that
  point and the goal (`+0xc`) to the node, so later nodes are measured from the last node in
  range. That point is zeroed by `FUN_0041d60c` on the goal's sub-object at `+0x30` (its
  `+0x54`), from the goal's constructor (0041219a through 0041d502) and from its `Reset`
  (0041221f: `lea ecx, [esi+0x30]; call 00412e80`, which calls 0041d60c with that `ecx`), which
  the machine's slot 1 (004a452d) runs after every `FindBoundedPath`; the machine's setters
  (slot `0x28` 004a45c7 the goal, `+0x8c`, and slot `0x38` 004a4601 the start, `+0x84`) never
  touch the goal's `+0x84` (the machine's `+0x104`), so each search starts it at (0, 0)
  **[sure, settled 2026-11-28]**: in practice only nodes within range of the map's corner move
  the goal. The heuristic and a failed search's nearest node keep the machine's `+4`/`+8`, the
  first goal. `FindBoundedPath` (004a189c) is called with the unit, the world, the unit's tile,
  the target's, the box `(y_max, x_min, x_max, y_min)` order of its locals, mode 11, the cap
  and the modifier; a box with equal sides is rebuilt round the start at the cap plus one. The
  answer compares the integer squared distance of the path's first point (its end) with the
  target's tile against `R`. `FUN_0061680d` moves the target's tile, for a footprint above
  one, to the footprint's ring tile nearest the unit (`FUN_00545a2a`, squared tile distance,
  strictly nearer). The `+0x5d4` bits (`EEUnitClass::EEUnitClass` 0061c35b): bit 1 for unit
  classes 5, 6, 13, 16 and 23, and class 2 for the guard towers and object 67; bit 2 for the
  ships' classes; bit 0 for the fliers. The squared range is stored (`fstp dword`) before it is
  held to 2, and a NaN range would be held to 2; a NaN distance counts as in range.

---

## 3. Collision and avoidance

### 3.1 Static obstacles: tile blocking with sliding **[sure]** — `EEPMLand::virtual_21` 0054e275

The proposed point is accepted when its tile exists, the class may enter its tile class, it is
not an edge line, every object on the tile lets the unit pass (object vtable `+0x48`) — except
that a building still to be finished (class slot 21 true and `+0x340` clear) never blocks — and a
diagonal tile change has at least one passable orthogonal corner (`FUN_0062c7c8`). Otherwise:

1. if the blocking object stands on the unit's **next waypoint tile**, that waypoint is
   abandoned (`FUN_005eff37`, order `+0x330 = 2`) and the step undone;
2. else **slide**: retry with only the y component of the step, then with only the x component,
   else stay;
3. any slide adds the tick's milliseconds to `+0x248` ("Coll Resolut Cnt").

**A site lets a walker onto its ground** (2026-12-20, `World::may_step_by_land`) **[sure]**. The
exception is the land step's alone: a push, a path, a corner (0062c7c8) and a ship (00550300) are
refused by a site as by a finished building. Until then the port's walkers slid along foundations
the original's walk over (neoee-31, seen at tick 6188).

Then the base `EEPhysicsModel::virtual_21` 00549ff3 clips the point to the diamond's four edge
planes (inset by 0.001), on a point the tiles let in only (§3.1.1).

Condition 9000 `ObstacleDetected` fires when `+0x248` exceeds a **random** threshold of
`uniform(0.75, 1.25) × 4000 ms` (×0.5 or ×1.5 for some classes and goals), drawn from the
synchronized `URandom` (`FUN_005531a8`) **[sure]**. Behaviors then repath (`RepathAroundObstacle`,
`RepathCompleted`) or wait (`WaitForObstacleToClear`, `ObstacleClearedPath`) **[likely: by name]**.
`EEComplexUnit::StopMoving` 005e9770 clears the waypoints and zeroes `+0x248`, so every stop
(the Idle and facing entries among them) starts the blocked time again **[sure]**; the port's
`World::stop` does the same. Its other branch, under the flag `DAT_00941440`, pops reached
waypoints instead **[likely: an editor or debug mode, off in play]**.

**A new tile clears it too (2026-12-03, `port/transports3`)** **[sure, read in the code]**.
`EEUnit::SetTile` (00616f9d), with its fourth argument 1, keeps `+0x248` in `+0x24c` and zeroes
`+0x248` whenever the tile changes. Every physics model's move passes 1: the transform setter
`FUN_005f043b(transform, 1)` that ends each `UpdateMovement`, `UpdateStop` and `TurnTowardTarget`
(the land step 0054d7ae calls it after `ResolveStaticCollision`, slot 21), and `MoveToPoint_005f0252
(x, y, 1)` in the four `ApplyPush` overrides; only the units' creation (`Initialize` 005ed24b,
00616b33) passes 0. So a slide that ends on another tile leaves no blocked time, and
ObstacleDetected counts only the time blocked on the tile the unit stands on. The base
`ApplyPush` (00549a08) and the ship's (`EEPMNaval::ApplyPush` 0054f05e, otherwise the same code
with the same constants, but without `AlignToGround_005ee7d7` after the move) read `+0x248`
before `MoveToPoint`, and when the push lands on another tile while `+0x248` is 0 and `+0x24c`
is not, take `+0x24c` plus the tick instead; after the move they store it back and add the tick.
A unit taken off the map has both at 0 (`MarkUnitOffMap_005331a9` zeroes `+0x248`, then the move
to -10000 in `TakeUnitOffMap_005ef8a8`, 005ef95d, copies it), so a passenger set down starts afresh.
The helicopter's (0054c861) and the submarine's (005517f3) do neither: the move clears it and the
tick is added. In the port `World::relocate` makes the tile change and `World::apply_push`
puts the time back (`Unit::blocked_before_ms`, saved). The submarine's push (unit class 10, the only class the factory
`EEUnitClass_cpp_0062188d` builds on `EEPMSubmergedNaval`, `DAT_00919be4`; class 27 has a model
of its own) is otherwise the base's (read 2026-12-03, `port/transports4`): the same cap
(`DAT_0082d0e0` 0.005 over `dt`, or the top speed when higher), floor (`DAT_0082d0dc` 0.02),
tile and diagonal tests and rate reset, but its scaled `y` is stored to a float as `x` is, it
touches no animation, and after the move it steps its height (`StepSubmergedHeight_0062a4b8`,
through `FUN_005513ad`) and commits through `MoveToVector_005f033a` instead of aligning to the
ground. Ported in `World::apply_submarine_push` (`game::collision`); the height, the swim and
the turns are `game::submerged`'s (section 6).

### 3.2 Moving units: soft collision

Constants below were read from the user's `Empire Earth.exe`.

**Who collides** **[sure for the code]**. `EEComplexUnit::Initialize_005ed24b` turns a unit's
collisions on (`+0x2d8 = 1`) when its class has `path_obstacle` (dbobjects `0x208`, `class+0x606`), unless the
class is a flying one (`class+0x5d4` bit 0) that answers no to slot 23, has `class+0x620`, or is
object 260. In the user's data 434 classes have `path_obstacle`: soldiers, citizens, ships,
buildings and trees; fighters and bombers do not. Helicopters have it but are flying classes,
and their classes answer yes to slot 23 (`004b129c` for the helicopter 00833148 and the
helicopter priest 00832434, the flying bit `006264ed` for the helicopter transport 008329d0),
so they collide, with each other only; the airplane's answers no (`004b129f`, 008334c8). Their
own slots 14 and 3 are in §6.3. `class+0x620` is set for the projectiles' classes (9, 11, 12,
20; `crate::cloak`) **[sure]**.

**Contacts** **[sure]**. `FindContacts_005e8f0e` runs whenever a unit with collisions on changes
tile (from `CommitTransformation_005f043b` and its two siblings 005f02b7 and 005f033a, after
`FUN_005e960d` empties the old list) and when units are placed. It takes the class's inner
sphere (`class+0x474`, read through the unit's class pointer `+0x2c`), not the unit's own
collision radius `+0x244`, which a growing animal scales (`crate::herds`); so a young animal
searches as far as a grown one (in the port since 2026-12-20). It doubles it from 1 up (`DAT_00831480` = 1),
halves it, and holds it to at least 0.5; every tile from `floor(x − r)` to `floor(x + r)` on
both axes (x outer, y inner) is scanned, and each unit on it that is not the scanner, has
collisions on, has hit points (`+0x3c > 0`), is not a foundation still to begin (vtable `+0x58` is
`mov al, [ecx+0x345]`; `+0x345` is set as a foundation is laid and cleared by the blow that begins
it, so a begun site is met like a finished building; the port passed over every unfinished one until
2026-12-21, the capture `Night908`, physics tick 481), answers class
slot 23 the same, is submerged (unit class 10 or 27) alike and is on water alike
(`class+0x5d4` bit 2, which `EEUnitClass::EEUnitClass` sets for unit classes 4, 8, 10, 14, 18,
21, 22 and 27) is added to **both** units' contact lists (`AddContact_005e8b77`, no duplicates).

**When** **[sure]**. `RunPhysicsAction` 00549f82 ends with slot 18, `ResolveCollisions`
00549e61, after the mover. With collisions off it clears the blocked time `+0x248` and stops.
With no contacts and no blocked time it stops. A unit whose speed and yaw rate are both 0 goes on
only when its class can move (`class+0x430 > 0`) and either push component is at least 0.001
(`DAT_0082cbd8`), or it is a melee class (`+0x61a`) on an attack goal (kind 2); otherwise it
clears its blocked time and, idle in animation 13 (walking), returns to animation 7. Then slot 14
(the contacts) and slot 3 (the push).

**Pairs** **[sure]** (`ResolveContacts` 005498c4). Each contact in list order, unless excluded:
a contact with `+0x347` set (a citizen or fishing boat, unit classes 6 and 22, `Initialize_005ed24b`)
whose head goal gathers (type 6) or builds (type 4) is resolved only by a unit that also has
`+0x347` and a head goal of the same type on the same resource (`goal+0x38`) or site (`+0x3c`):
nobody else jostles a citizen at its work. A gate (unit class 25) is resolved only while closed
(action 15001), so units walk through an open one unpushed. The answer lives in one flag
(`[ebp-1]`) that a contact with no say in it does not reset, so it carries over to the contacts
that follow in the list until another worker or gate changes it (00549922, 00549950, 00549995,
0054999b). Ported 2026-12-12 (`game::pair_rules`).
A pair where either radius is under 1 (`DAT_0082cbe4`) or the unit cannot move goes to slot 15,
two large mobile units to slot 16; a true answer ends the walk (only slot 16 can give one).

**The overlap push** **[sure]** (slot 15, `virtual_15` 00549179), unit `A` (resolving) against
neighbour `B`, radii `ra`, `rb`, offset `(dx, dy) = A − B`:

1. `reach = (ra + rb)·0.5`; nothing when `dx² + dy² > reach²`. When both offsets are 0 their
   squares are taken as 0.1 each (`DAT_008254f0`).
2. `depth = ra/rb·(reach² − dx² − dy²)` (squared tiles, used as tiles per second), shared
   between the axes by `dx²/(dx² + dy²)`; each component points away from `A` (negative when
   the offset is at least 0).
3. When `A` has exactly one waypoint and `B` stands within `rb/2` of it, `A` stops: speed 0 and
   order code `+0x330 = 8`, which its arrival test reads as arrived (§1.6).
4. When `ra < rb` or `A` cannot move, `B` only gets the nudge `(0.001, 0.001)`, and only when both
   its components are under 0.001: enough to wake its own step, too little to move it.
   Otherwise `B`'s push gains the push, a quarter of it (`DAT_00825450`) when `A`'s goal is to
   attack `B`. Before that, a melee attacker slides round its target's crowd rather than through it
   (ported, `game::pair_rules`, 2026-12-12): its push is turned along the neighbour, with its
   facing. Whether `B` can move is asked of `B`'s own class, so an immovable neighbour shoves
   `A` back. Last comes trampling (item 6).
5. When `B` is stopped (speed 0) and larger (`rb > ra`) or `A` cannot move, `A`'s push loses
   twice the push: it is shoved back.
6. With bit 1 of `DAT_00918e7c` set, a moving larger unit damages a smaller single-tile enemy
   standing still in it and at war with it (trampling): `TakeDamage(A, 1, A's player, 1)`, one hit
   point a tick, when the squared distance between them passes `DAT_008abc70` (`dbworld` row 79,
   0.4) and `A`'s blow, `F·W·(A − round(R))` with its stats `+0xd8`, would pass 1. The word is the
   world's own, `+0xb7c` of the world at 0x918300, and the world's constructor sets it to 15
   (0052cf0a), so trampling is on in every game. Its one other writer is the `Execute` of a debug
   message (004bf54b: with no positive argument it counts the word up, modulo 16). Ported
   (`game::pair_rules`, 2026-12-12) **[sure, read in the disassembly]**.

**The slide** **[sure]** (00549353 to 0054963d, `game::pair_rules`). `A`'s class is
hand-to-hand (`+0x61a`), its radius equals `B`'s, their owners are the same or `A`'s is not at war
with `B`'s, `A`'s speed is above 0, `B` is reloading (`+0x2a0` not 0), both head goals attack a
unit (type 2), and `A` is within `sqrt(2·ra + 4)` (`DAT_00825988`) of its goal's point (slot 10),
heights included. The point is the goal's own (`EEUGAttackUnit` `+0x20..+0x28`): one that a blow
answered interrupts comes up again with the point it last stored, not the other's, and a goal made
starts at its target's tile's centre (0060ad45; `game::goal_queues`; until 2026-12-22 the port kept
one point a unit, sea game 833, tick 14,436). A goal made against the head of a chain (a gate, a
wall, an Airport before its runway) aims at the part `PickGateChainPart_006311a8` picks, but its
point is the centre of the tile of the unit it was asked for (0060ae19 reads `EBX`, the argument,
where 0060adfc reads `EDI`, the part), so the slide waits for GetDestination when that lies
farther off (`World::attack_goal_asked`; air game 9003, tick 10,097) **[sure: disassembly and
NeoEE's memory]**. With `d` the unit vector from `A` to `B` and `f` `A`'s forward axis times its
speed, when `d·f > 0` `A`'s push loses the step `(0, speed, 0)` turned by the yaw read back off
its transformation (`UMArcTan2(m10, m00)`), then `d·(d·f)/(d·d)`. `B` still gets its push.
The attack goal's point is not in a saved game: a load makes the goal with (0, 0, 0) there
(00628755), so until its GetDestination (0060af05) stores one an attacker does not slide, but for
within reach of the map's origin **[sure: NeoEE's own save, tick 6 after the load]**.

**The head-on rule** (slot 16, `ResolveHeadOnCollision` 00548a3c) **[sure]**, unit `A` against
neighbour `B`, used by `ResolveContacts` when both radii are at least 1 and `B`'s top speed is
positive (`GetMaxSpeed` of the contact, 005499c6). Each unit's forward axis (its transformation
applied to `(0, 1, 0)`, so with the pitch it holds: a ship's bob, a land unit's ground when its
class tilts), normalized over its three components, makes a line from its position with its
direction scaled by its radius. The crossings are taken on the map, so a pitched facing is a
little shorter there; the angle between two facings is of the whole vectors. `A`'s line crosses `B`'s at parameters `t` (along `A`'s, in its radii) and `u` (along
`B`'s) (`GE3DLine::IntersectsIn2D`, `lle` 10025a93; none when parallel), and crosses the line
through `B` across `B`'s facing at `s` along `A`'s and `v` across. The pair is **head-on** when
that second crossing exists, `|v|·rb ≤ 0.5`, either `0 < s ≤ (ra + rb)·0.5` or `A` stands, and
the angle between the facings, `UMArcCos` of their dot product folded into `[0, π/2]`, is at most
5° (`DAT_0082cbe8`); then `t = ±0.5` by the sign of `s`. When the first crossing exists, a `t` or
`u` in `(0, 0.25)` (`DAT_0082cbec`) is negated, each one's side is −1 when positive and 1
otherwise, and both become magnitudes. Not head-on, the rule does nothing unless the lines cross
within 0.75 (`DAT_008257b0`) of both. Then:

- `rb > ra`, head-on, or `B` immobile: `A` gives way. If `A` moves and the pair is head-on: with
  order code 2 it stops, gives up (blocker cleared, blocked time 0, physics action 6, goal queue
  cleared, action 5000, class slot 29) and **ends the walk**. The code asks for 4006 when the
  head goal is a gather on wood, but reads the head (`+0x1f0`) after `ClearGoalQueue(0)`, whose
  `RefreshHeadGoal` (005efc7c) has nulled it (00548f9a, 00548faf; ships 0054fd40, 0054fd57), so
  every unit enters 5000;
  with order code 0 and `B` standing it names `B` its waypoint's blocker; otherwise
  `k = max(speed, t) − 0.5` (else `k = 0.75`). `A`'s push gains `(k + 0.5 − t)·max speed` along
  its scaled facing times its side; its speed halves if `k > 0`, else it stops and its blocked
  time grows by the tick; and `B`, if both push components are under 0.001, is nudged to
  `(0.001, 0.001)`.
- Otherwise `B` is pushed: when both move and their radii are equal, `A` first slows to a quarter
  (blocked time 0) when its remaining path is the longer, or as long with `B`'s id (`+0x24`) the
  smaller; then `B`'s push gains `(1.25 − t)·B's max speed` (`DAT_00827588`) along `B`'s scaled
  facing times `B`'s side.

Ships override the slot (`EEPMNaval::ResolveHeadOnCollision` 0054f84c) **[sure]** with the same
geometry and stores, and these differences: head-on needs `|v|·rb ≤ 0.75` and `s > 0` (no upper
bound) or `A` standing; `A` also gives way when `B`'s wait `+0x320` has not passed (the clock
`+0xd0` at most it) or `B`'s goal is to attack a unit (type 2), but there is no let-through for
equal ships; giving way, when both ships have speed and yaw rate 0, `A`'s push becomes
`(0.001, 0.001)` and its wait the clock plus 5000 ms instead of the push; otherwise a push back
(side −1) also stops `A` and its turning; `B` is never nudged; pushing `B`, its push gains its
top speed along its scaled facing times its side (no `1.25 − t`), each part stored, and when
pushed back with `u > t` it stops and stops turning. The order code 2 is set by the static
collision when it gives a waypoint up to a blocker (§3.1) and by GetNextMoveWaypoint
(`virtual_50`); 8 by the overlap push (step 3). Ported for land and ships (`game::head_on`) in
the original's x87 order, but for the blocker reference **[port]**.

**A loaded ship can be left out at sea by this rule, in the original too.** Ordered to unload
where another ship already lies, it stops for that ship and looks for a local path; when the
waypoint it reaches for lies under the other ship there is none, which sets order code 2, and at
the next head-on step it gives its goal up (0054fd0d) and idles with everybody aboard. Traced in the
port in The War Against Napoleon (2026-12-22: `find_local_path` finds nothing to (111, 53), three
ticks later action 5000 at (109, 53)). **Seen in NeoEE**: with three transports ordered as one
selection to unload on the same shore of that map, its code and the port left the second loaded
ship at (108, 53) with its four soldiers aboard, at the same ticks and on the same tiles. That
NeoEE's ship stops by this same rule is **[read, not seen]**. Ordering the ship again lands it.

**Applying the push** **[sure]** (slot 3, `ApplyPush` 00549a08). The push is multiplied by the
scale `DAT_008abc84 = ceil(active units / 2000)` (at least 1; `DAT_008abc80` = 2000, set each
tick by `UpdateActiveUnits_00547aad`); components whose magnitudes sum under 0.02
(`DAT_0082cbd4`) are dropped; the larger is held to `max(max speed, 0.005/dt)` (`DAT_0082cbe0`)
and the other in proportion. The point `position + dt·push` must be on a tile the unit may enter
(`IsTilePassableForUnit_0062c7c8`: the tile class, the edge lines, the depth byte for water
classes and every object's `+0x48`), with the diagonal corner rule; then the unit moves there
(`FUN_005f0252`) and its blocked time grows by the tick's milliseconds (so being pushed for long
also leads to `ObstacleDetected`). Under a physics action other than 0 and 5, a move whose two
capped magnitudes sum above 0.03 (`DAT_0082cbdc`) starts an idle unit's walk (Idle, animation 0,
7 or 8: animation 13, its `+0x337` cleared) or clears a walking one's `+0x337`; a smaller move,
or none, puts an idle unit walking (13) back to animation 7. Under actions 0 and 5 a move leaves
the animation alone. The push is then cleared, moved or not. "Collision: Turning Unit %d angular velocity set to %f" is a debug
line for action 5.

**In the port** (`crates/game/src/collision.rs`): who collides, the pair push, the stop on an
occupied last waypoint, the nudge, the push back, the attacker's quarter, the scale, cap, floor,
tile test and blocked time are as above, each unit's step after its own update; the contact
lists and their order are in 3.2.1.

**Contact order** **[sure]**: `AddContact_005e8b77` pushes a new contact to the **front** of the
list, and `ClearContacts_005e960d` (on a tile change, before `FindContacts`) unlinks the unit from
each contact's list too (`RemoveContact_005ef0ad`). So `ResolveContacts` meets contacts newest
first, and the order matters: the f32 push sums are not associative, and the head-on rule can end
the walk.

**Units without scripts** **[sure, from the user's `dbobjects`]** (2026-12-21): the port's own
movement and combat for units no script drives (`World::act`) has no counterpart in the original,
and no game on the user's files runs it. The only classes that name no behavior group are 56
resources and 3 ambient things, all with speed and attack 0. Projectiles' scripts hold an action
units' behavior does not run (SelectNewTarget 14000), but projectiles are `game::shots`, never
units (`world_builder::scripts` tests it over every class).

#### 3.2.1 Tile lists and contact lists, as the port keeps them

**The tile order** **[sure]** (`notes/world.md` 3.3.1). `EEUnit::SetTile` (00616f9d), on a tile
change with its notify flag, takes the unit off its old tiles (class slot 37) and prepends it to
its new ones (slot 33, `EETile` slot 6 makes the node and puts it at the head). So a tile lists
its objects **newest listed first**. Buildings (unit classes 2, 19, 21, 24, 25, 29), resources
(1) and ambient objects (0) are listed on every tile of their footprint, the anchor tile first;
everything else on its anchor tile only. `EEComplexUnit::Initialize_005ed24b` sets the tile
without notifying (`SetTile(x, y, 0)`), so placement lists the unit later **[sure]**: every
`CreateUnit` (0061eb9d) and `CreateUnitAtTile` (0061ed60) queues the unit on the world
(`QueueUnitForWorldAdd_0053b8e7`), and the tick's end (`FlushQueuedPlacements` 0053b8ac) runs the
world's slot 10 (`RelistUnitsAfterRestore_005313d6`) over the queue in the order made: each unit is
added to its tiles' lists (class slot 33) and, when complex, to its region cell (slot 32) and the
influence grid (`FUN_004a04fd`) when on the map, linked on the world's list, and, with hit points
and collisions on, given its contacts (`ClearContacts`, `FindContacts`). Until then no scan meets
it. The port (`crate::unit_list`, `World::place_queued_units`) stamps, regions and finds the
contacts of a unit made in a tick there, and the contact scan and the influence readers skip a
unit with no stamp; a unit made outside a tick is listed at once.

**What does not wait for the tick's end** **[sure]**. `CreateBuildingFoundation_0062ef8a` (a
person's build order, `EEMBuildUnit::Execute` 004b3d85; a computer player's, 0046580a; a citizen's
Settlement, 0048b367) ends by having its player add its waiting units (slot 1, the
`AddPendingUnits` of the tick's end) and then flushing the world's queue, every player's units in
it. So a foundation scans for contacts as its order runs, before the tick's units move, and the
units on its ground are pushed off it in that same tick: `FindContacts_005e8f0e` tests the other
unit for a foundation still to begin (`+0x345`), never the scanner. A computer's wall line
(00497c3f) ends the same way; a person's wall order does not. The port does so in
`World::place_foundation`; until 2026-12-20 it waited for the tick's end, so a citizen carrying a
load across a new foundation was pushed one tick late (neoee-31, tick 5972, seen at 5992). A
trigger's units (005acd49) are flushed one by one too **[gap: the port places them at the tick's
end]**.

**Who refreshes contacts** **[sure]**. Only the unit that changes tile: `MoveToPoint_005f0252`
(pushes), `MoveToVector_005f033a` and `CommitTransformation_005f043b` (every model's step) call
`ClearContacts` then `FindContacts` when collisions are on (`+0x2d8`) and the floored tile differs
from `+0x1c/+0x20`. A neighbour that stays on its tile keeps its list; it gains or loses the mover
only through the mover's own refresh, so the lists stay symmetric. `EEComplexUnit::Kill`
(005ed43f) and `EEComplexUnit::Invalidate` (005e91c3) clear them. `EEWorld::RelistUnitsAfterRestore_005313d6`,
after a saved game is restored, relists every unit through slot 33 in list order and, for each
with hit points and collisions on, clears and finds its contacts; nothing saves the lists.
`ResolveContacts` reads no hit points: a contact stays in the list until one side moves tile or
dies, near or far (the pair push then finds nothing beyond reach). `ResolveCollisions` reads the
list's count (`+0xc8`): no contacts and no blocked time, nothing happens.

**The scan** **[sure]**. `FindContacts` walks the square of tiles x outer, y inner; on each tile
the list front to back; each qualifying unit is pushed to the front of the neighbour's list
(skipped if there) and then of its own (skipped if there, which only a footprint listed on two
scanned tiles can be). The scanner's own list therefore ends in **reverse scan order**: the last
unit met is resolved first.

**A crashing helicopter** **[sure]**. The scan asks hit points of the units it finds, not of the one
scanning, and `CommitTransformation_005f043b` asks nothing of its unit but its collisions and its
tile. So a helicopter falling onto another tile, whose death had emptied its list, joins the lists of
the helicopters near it. It gives and takes no push (0054d32a), but the contact opens the
neighbour's collision step, which spends a push that one still held: in a battle played in NeoEE's
code (2026-12-22) one moved 0.005 of a tile so, 1.2 tiles from the wreck.

**In the port** (`crates/game/src/contacts.rs`, `crates/game/src/collision.rs`): every unit carries
`Unit::listed`, a stamp from `World`'s listing counter given each time it is listed (placed, set
down, or moved onto a new tile); a tile's list is its units by descending stamp. The derived hot
record (`lookup::Hot`) keeps each unit's anchor tile and footprint side, so `World::moved` sees the
tile change and runs `World::relist`: a fresh stamp, `clear_contacts`, `find_contacts`. The scan
takes the grid's candidates in the square (widened by the widest colliding footprint), sorts them
by (first scanned tile of their footprint, newest stamp) and adds each to both lists. The lists
live in a caller-lent pool (`units::Storage::contacts`, `contacts::nodes(slots)`: a head per slot
and eight nodes a slot), are saved (version 60, each unit's stamp and its list in order) and
hashed. Death (`World::kill`) and leaving the map (held) clear them. A spent pool skips the contact
and counts it (`Pool::dropped`) **[port: the original allocates]**; no game played has spent it.
`collide` walks the list in order, so pushes sum as the original sums them.

**Derivable on load?** The tile order is history (when each unit last crossed a tile), not
position, so it is saved as the stamps; the contact lists likewise (when each pair was found), so
they are saved too. The original's own restore rebuilds both in list order instead
(`RelistUnitsAfterRestore_005313d6`), so a game the original saves and reloads continues
differently from one that is not reloaded. The port's loader of the original's saved games does
the same once the units' records are back (`World::relist_loaded_units`), in the order it placed
them **[sure: until 2026-12-23 each found its contacts as it was placed, before a site had its
begun word, so a citizen beside an unfinished House was not pushed off it as NeoEE's was]**. The
towns' patrol points, made after every unit by the players' `Update` as the file loads (0055a48b),
come after them all in that walk, so each is the newest on its tile **[sure: powers 905, saved at
24,000, NeoEE's list at 0062e7c4 in tick 2,940]**.

**Still differently** **[port]**: units on orders, which keep no speed, count as moving while they
have waypoints; a unit on orders that stops on an occupied last waypoint passes it, and ends a move
whose goal it was. The head-on rule between two large mobile units is ported
(`crate::head_on`). Not kept: the formation and gate exemptions, the melee slide, trampling, helicopters' collisions,
the three object exceptions, and slot 23's test (which classes answer it is a **[gap]**). Simple
objects (an `EEUnit` with no complex part: object `+0x30` null; mines, trees, bushes) are never
contacts (`FindContacts_005e8f0e`), nor in the port since 2026-12-20: before, a gold mine pushed
whoever walked past it (the recording neoee-31, tick 1715). `ResolveCollisions` clears the blocked time of a
unit with collisions off every tick, and lets a standing melee attacker resolve its contacts;
both ported 2026-12-14 (`World::collide`). Collisions are off (`Initialize_005ed24b`) for a
class that is no path obstacle (`class+0x606`), flies other than as a helicopter, is a
projectile's (`class+0x620`, unit classes 9, 11, 12 and 20), or is object 0x104 (260, the
"Waypoint" marker): `collision::collisions_on`. A push asks `FUN_0062c7c8` of its landing tile
even when it is the unit's own (`ApplyPush` 00549a08, `EEPMSubmergedNaval::ApplyPush` 005517f3),
where the step accepts its own tile at once (`0054e275`): `World::may_push` against
`World::may_step`. The unit is listed on its own anchor tile (3.3.1 of `notes/world.md`), but
its own `RefusesPassage_005ec317` lets it by, as a mover's class does not block, so only the
ground, its water mode or another object refuse it there. The original keeps no count of what
blocks a tile: each test asks the objects on the tile's list then and there. So a building site
refuses pushes, steps and searches on its tiles from the blow that begins it (`+0x345` cleared,
0060d7a5), within the tick, for every unit updated after its builder, and a building lets
everyone through from the moment its hit points are gone **[sure]**. The port keeps a count a
tile, taken before each tick, and corrects it at those two moments (`World::blocking_changed`,
since 2026-12-21; before, a citizen was pushed off a site for one tick too many, the recording
`lan13`, physics tick 3403). Gates are asked live, and what is deleted leaves its tiles at the
tick's end in both.
- Footprint: `class+0x58c` is the footprint side in tiles; `EEMPathTo::Execute` moves a goal
  that lands inside a multi-tile object to a tile beside it (`FUN_0061680d`). Collision radii are
  dbobjects `outer_collision_sphere` (class `+0x470`) and `inner_collision_sphere` (`+0x474`);
  `EEMChangeSelectedUnitCollisionSphere` and `EEMToggleCollisionDetection` are debug commands.

### 3.3 Repathing **[likely]**

Every request bumps the unit's path counter `+0x2d4` (004a1c02), which nothing reads: only
`EEComplexUnit::Reset` (005ecd26) writes it otherwise, and neither `Save` (005e6c29) nor
`Restore` (005e191d) nor the checksum touches it, so the port keeps none **[sure]**. Repaths come from behavior actions
(`RepathAroundObstacle`), from abandoned waypoints, and from `FUN_004a2a4c` re-issuing a tile path
to the next auto waypoint after a graph path is delivered. `CannotPathToTarget` (8011) is the
failure condition.

#### 3.3.1 RepathAroundObstacle and the blocker (2026-11-28, `port/units10`) **[sure, read in the disassembly]**

`EEUnitClass::RepathAroundObstacle` (006225e7, class slot 53, action 9002) is a `__thiscall` on
the class with the unit on the stack; Ghidra's listing loses `this`, so the slot-53 call it makes
and the class flags it reads (`+0x5d4`) look uninitialized there. Head `H` is `+0x1f0`, order `O`
`+0x1ec`.

- **Melee.** With `H`, a melee class (`+0x61a`) whose speed `+0x238` is above 0 and `O` an attack
  goal (type 2): when `H`'s slot-10 point has x above 0.1 and lies within `2r + 5` of the unit
  (`GE3DPoint::DistanceToSquared`, 3D, against `(2r + 5)²`, `r` = `class+0x474`), the unit stops
  (`StopMoving`); on `O`'s first sidestep (`O+0x3c` 0) a wall target, or any target when `H+0x1c`
  is clear, is marked unreachable and `FUN_00630013` runs with `EEFOFindNewTargetInMeleeRange`
  (006233d2: accept 00623410 takes hit points above 0 and `SquaredDistanceToAimPoint_00633541`
  below the old target's, cached as an `f32`; the candidate's is compared unrounded, 0062343a, so
  the old target passes itself whenever the caching rounded up; a wide one then has the finds
  sorted by id, and one marked before from another tile, whose mark was only renewed with the
  first tiles, may be chosen again) in a box of 1 round the unit's tile, `param_6` the
  target's wall flag, `param_7` 1; found, `O+0x3c` = 0 and done. Else the sidestep: `+0x248` and
  the blocker cleared, `v = (−(ty − y), tx − x, 0)` normalized (`GEVector::Normalize`) and scaled
  by `r + r`; four probes, the unit's side point and the target's on the right (`+v`), then both
  on the left (`−v` from the original), each the tile under the point: impassable
  (`IsTilePassableForUnit_0062c7c8`) leaves the side's count, a diagonal step from the unit's
  tile whose two corner tiles both hold a melee-blocking wall (`TileBlocksLineOfFire_00637c09`,
  height 0, melee) sets it to `0x7fffffff`, else the objects listed on the tile are added (an
  `inc` that wraps a closed side). Shots in flight, what remains of them and patrol points are on
  the list as any unit is (`World::apart_on`; the port left them out until 2026-12-22, and a hero
  in the lab's battle 2 stepped to the other side at tick 2446). A left side point that
  walls close ends the left there (00622acb): the target's point is neither probed nor moved across, so
  taking the right, which adds `2v` to both left points, leaves it at `target + 3v`. Left wins when below right and open; right closed (and left
  not taken): `O+0x3c` = 1 and slot 53 runs again (which then takes the local path); else the
  side's two points are pushed (`PushWaypoint`, unforced), `H+0x18` (attempts) += 8, `O+0x3c` += 1.
  The attack goal's slot 23 (0060ba00), given 0 attempts, clears `O+0x3c` as well, so each strike
  (0060b26f) and each goal pushed in front of it let the next blocked step be a sidestep again
  (until 2026-12-22 the port kept the count: in live game q2 a Short Sword blocked by a comrade
  gave up at tick 10333 where NeoEE's stepped round him).
  An old target that has gone into a building stands at (-10000, -10000), so every unit in the
  box is nearer than it, the building it entered first among them (branch 2101-12000-7).
- **Everything else** (`LAB_00622c7e`) clears `O+0x3c` of an attack order, then the local path
  (`crate::behavior::repath`'s module docs give the steps). Two facts worth keeping: the local
  path's last tile is replaced by the waypoint's exact point but the push loop stops one short
  (`i < size − 1`, 006231fa), so the waypoint aimed at is never pushed; and the tiles listed in
  `+0x194` outlive the repath: a tile search the unit makes copies them as it starts (the goal
  sub-object's slot 5, `0041d73a`) and marks them blocked in the machine's passability cache
  (slot 4, `0041d412`, `FUN_0042034e(x, y, 0)` sets bit 2). The first path **delivered** to the
  unit empties them (`VectorEraseAll_00412f8f`): `InstallDeliveredPath_004a2b29` as it begins
  (004a2ba9), `FUN_004a32c0` (004a3312), and the bounded search again at its end (004a26c0). So
  they block the repath's own local search, which delivers nothing, and the next request's
  bounded search, and nothing after it. Until 2026-12-21 the port kept them to the next repath:
  neoee-31 disagreed after tick 9989, a unit that had repathed at 9928 and asked for a path
  twice since going round a tile the original walked over. The line's tiles, the corners and the
  next waypoint go in one list, and the copy to `+0x194` leaves out the tile of the waypoint to
  reach wherever it stands in it (0062303b to 006230a8); only the blocker's tiles may cover it.
  That matters for a ship with fewer than three waypoints, whose point ahead is its goal's own
  destination: the waypoint beside it can be a corner of the diagonal step there. Until 2026-12-22
  the port left it out of the line only and so shut the ship's own waypoint (oracle seed 50001,
  tick 8204).
- **Which local paths are taken.** `FindLocalPath_004a1e11` answers yes when the machine's goal
  (`+0x4`, `+0x8`) is still the one asked for (004a1fb2). Only a failed search's end overwrites it
  (004a60ca: 004a6105, 004a617f), so a path that ends straight beside a closed goal is given too.
  The repath then takes a path whose last tile is the goal, or, failing that, any it was given
  when the last but one of the unit's waypoints is the goal (00623216 to 006232a8), pushing all
  of it joined to the waypoints left. Until 2026-12-23 the port gave no path that ended beside
  the goal: in fleet 513, tick 6,202, two buildings were founded across an infantryman's way, one
  of them over the waypoint it aimed for, and it went idle where NeoEE's went round.
- **`FindLocalPath_004a1e11`** is `RunBoundedPath` with a box of 50 (not 26) and the goal's
  `+0xa2` (machine `+0x122`, the sub-object's `+0x72`) set: in `EEAIBPGModifierSea::GetMoveCost`
  (004136b9) that takes the no-radius branch of the shore term (00413ac9) and prices no ship on
  the ring at all: the walk of the ring jumps over the ×2 and ×3 (00413a60 to 00413a94), so only
  a resting ship on the step's own tile costs, ×5 (until 2026-12-22 the port priced a ring of one
  tile: in live game sh2 a warship meeting another went round it on the other side at tick
  15101). The machine's slot 1 (`004a452d` → `0041221f` → `0041d60c`) clears
  it after every search, so it lasts only the local search. Its mode is 2 for a class on water
  (`+0x5d4` bit 2), not for one that may enter deep water.
- **The blocker** `+0x20c` (`SetWaypointBlocker` 005eff37, counted). Set by GetNextMoveWaypoint
  (00620c31, below), the land and naval static collisions (0054e275, 00550300) and three more
  (0054f84c, 005521a8, 00548a3c); cleared by the repath, `GiveUpOnUnreachableTarget_0062cd12`,
  `Kill` and two physics routines. ObstacleDetected (9000) holds at once while it is set, without
  drawing; otherwise it draws, scales the threshold by 0.5 for a moving melee unit whose order
  attacks and 1.5 for a moving citizen (6, 22) whose order builds, and when the blocked time
  passes it clears `+0x248`. Neither `+0x20c` nor `+0x194` is saved; the port saves both (with
  the sidestep count), so that its own loads go on as the world they left **[port]**. The
  repath asks nothing of the blocker's life (00622de0): a ship sunk and deleted since it was named
  is still avoided at the tiles it lay on. Until 2026-12-22 the port avoided nothing there, and a
  warship took the way over the wreck's tile (oracle seed 50001, tick 11,490).
- **GetNextMoveWaypoint** (00620c31): for classes with `+0x5d4` bit 1 and a waypoint after the
  reached one (`GetNextWaypoint_005eddf2`), the first object listed on that waypoint's tile that
  does not let the unit pass (slot 18) becomes the blocker; with none, a diagonal step from the
  unit's body tile needs an object refusing it on both corner tiles, the second corner's being
  the blocker. Order code 2, then the reached waypoint is popped.

The port (`game::behavior::repath`, `game::paths::find_local_path`): all of the above, with
these differences: the avoided tiles are kept as the repath listed them (the blocker's shape, the
corners, the next waypoint, the line, the goal they leave out) and expanded for each search slice
(`Avoid::tiles`, port-only bound `AVOID_TILES_MAX`); the head point's height is 0 for an auto
waypoint (`CreateAutoWaypointGoals_004a26e3` builds them with `FUN_00614c86(x + 0.5, y + 0.5, 0,
..)`); for the attack goal the height its GetDestination stored: the lead point's
(`FUN_0062c963` passes `(0, s_t·t, 0)` through the target's transformation as a point,
`PTR_008231c4`, into all three floats of the goal's point, so its height is the target's plus
the forward axis's height times the distance, nonzero for a pitched target), or the target's
own `+0x15c` when it falls back (`Unit::lead_height`, saved, version 173; 2026-11-28,
`port/units12`); the melee and approach branches store what they write (2026-11-28,
`port/units13`, `World::attack_point`): the attacker's own position's height when it already
reaches (`FUN_0062cf6a`'s `LAB_0062d046`, both branches), the target's when the approach falls
back to its position (slot `0x5c`), and for a ring or melee spot, which writes x and y only
(`FUN_0062bfca`, `FUN_0063234d`), the caller's buffer's: PrepareToMove (006222a8) zeroes it,
RepathAroundObstacle (006225e7) passes the goal's own point (slot 10), so the height before;
every call then records the target's own tile (`RecordTargetTile_0060b9d8`, `+0x34/+0x38`,
which EnemyUnitMoved 2034 compares; the port had kept the destination's tile from
PrepareToMove) and claims the point in the unit's group;
the melee search, for a
target that is not a wall (`FUN_00630013`'s sixth argument clear), passes over candidates whose
class's tech (`class+0x4e0`, `FUN_004019a1`) is of kind 6, a wall tech (00630198: the node's
`+0x48` against 6), which the earlier reading took for a targeting table; a
sidestep keeps both points exact (the far one as `Unit::snapped`, the near one before it as
`Unit::snapped_near`, saved), each at its height, the unit's own and the target's (`005e8bac`
copies the whole point; the port left both at 0 until 2026-12-22, which spoiled the lead of
whoever attacked the unit, 0062c963), and drops a point off the map **[port]**. The count holds
  for the world's first unit too, whose id is 0: until 2026-12-22 the port took 0 for no target and
  a Cataphract attacking that animal stepped aside for ever (sea game 837). The sidestep count lives
on the unit for the target it names **[port]**, and goes on to the new unit when that target is
replaced (`ReplaceUnit` 0060b931 writes the goal's `+0x30` alone; until 2026-12-22 the port lost
it there, and in mixed game 1118 a unit stepped aside a second time at tick 22,715).

**A ship blocker's turned line** **[sure, 0063305a read in the decompilation, 2026-11-28,
`port/units12`]**: a blocker with sphere 2 or more and a one-tile footprint is listed as its disk
unless it is complex (`+0x30`) and on water (`class+0x5d4` bit 2); then its transformation
applied to `(0, 1, 0)` (`GETransformation::Apply`, the hull bob's pitch included), normalized
(`GEVector::Normalize`), each component times `sphere + 0` stored, makes a `GE3DLine` from its
position, whose points at 0.5 (`DAT_00824ad0`) and −0.5 (`DAT_0082ab5c`) are floored, and the
tiles between them are listed with their ends and corner tiles (`RasterizeTileLine_0063379d(...,
1, 0)`). The port: `Shape::Line` in `game::behavior::repath` (saved as shape 4).

**A patrol point as the blocker** **[sure, NeoEE, fleet game 511, tick 10,259, 2026-12-23]**: a
patrol's PathPoint (object 223) is an object of its tile's list like any other. It refuses nobody,
so the walks (0054e275, 00550300, 00620c31) name it only as the last they read: when no object
refuses and the step's corners do, or for a corner off the map. The list is newest first, so the
last is the oldest of the tile, by the listing stamps units and points keep
(`World::last_on`). Named on the next waypoint's tile it undoes the step (order code 2) where the
port slid; the repath avoids its tile, its sphere being 0.5. **[gap: a point deleted while it is
named leaves no tile to avoid in the port]**

**A projectile as the blocker** **[sure, NeoEE, an autosave, tick 192,433, 2026-12-23]**:
an arrow in flight is on its tile's list too, and refuses nobody. Two riders whose next waypoint
lay diagonally between two walls were held there; as an arrow flew over the waypoint's tile the
collision named it (0054e3a1 keeps the last object read, 0054e422 asks for one), left order code 2,
and the next tick's repath (006225e7) found no way round and gave their attack up (0062331a). With
the tile empty they are only held.

**Which of a tile's objects is the last** **[sure, read in the machine code 2026-12-23]**: whoever
changes tile goes to the new tile's list's head (`EEUnit::SetTile` 00616f9d), a projectile too, and
one that keeps its tile keeps its place. So the walk that nobody stops ends at the one that came
first: the arrow when a unit walked under it after, the unit when the arrow came after. The port
stamps each projectile's place on the world's list by the count that stamps the units' listings
(`UnitList::stamp`, saved since version 344), and a loaded game lists each before the first unit
after it in the file (005313d6). **[port: two that stand in the file between the same two units,
one in flight and one lying, are listed in that order]**

**A projectile deleted before the repath** **[sure, read in the machine code]**: the blocker is a
counted reference (005eff37), and neither `DeleteQueuedUnits` (0055f947) nor the unit's removal
(0061637d, 00628b8e) writes its tile (`+0x1c`, `+0x20`), which the repath reads without asking
whether the object lives (00622e49). So the tile it was deleted on is avoided. The port notes that
tile on the unit as the projectile goes (`World::projectiles_leave_tiles`, `Unit::blocker_tile`).

**The static collisions' blocker** **[sure, 0054e275 read in the decompilation]**: the land step
walks the refused tile's objects (`+8` list) and stops at the first that refuses the unit (slot
18, a mobile unit not flagged `+0x340` excepted); `local_18` keeps the last object looked at, so
when every object lets the unit by but a diagonal step's corners refuse it, the tile's last
object. Only with an object (`local_18` non-null) and the next waypoint (`FUN_005ec69d`) on that
tile does it call `SetWaypointBlocker(local_18)`, set order code 2 and undo the step; a tile
refused by its class or an edge line names nobody and the unit slides. The naval rule
(00550300) names the object the same way, `local_30` set for every object read on any try and
never reset. The land step (`crate::land_collision`) and the ship's
(`World::naval_step_along`, 2026-12-20) keep it so; the unscripted mover (`World::accepted_step`)
still gives a refused next waypoint up when no object is listed (the port's tile flags stand for
the objects) **[port]**.

**The ship's static collision** (00550300, and 005521a8 for submarines and sea animals)
**[sure, read with the disassembly, 2026-12-20]** is the land step's loop with the depth byte
(`tile+0x14` against `u+0x2e0`) before the objects and no exception for sites: the point is
edited in place (a stepped point on no tile undone, `x − dx`, then `x + dx, y − dy`, then
`x − dx` untried); a slide onto no tile ends the walk with the ship left there; a give-up moves
the point back by the step (`GE3DPoint::operator-=` at 00550510) and the movers commit it, so the
ship is moved; only a point let in goes through the diamond's clip, and every outcome but a
give-up adds `tick · 0.33` (the whole tick under water). A give-up is no arrival:
`EEUCNaval::IsAtWaypoint` (00606578) answers at once only for order code 8.
A ship left on no tile stands off the map: the commit keeps its coordinates with no tile
(`EEUnit::SetTile` 00616f9d stores a null `+0x14`), and nothing in the step tests for it, so its
later steps onto no tile are undone and one onto open water brings it back. It takes a step long
enough to cross the edge lines, more than a tile: a slow host's few ticks a second, or a
cinematic's speed.

**Scripted land units** (2026-11-28, `port/units12`) **[sure, 0054e275 read in the
decompilation]** now move through the same rule (`game::land_collision`), from both the step
(`EEPMLand::UpdateMovement` 0054d7ae) and the stop (`EEPMLand::UpdateStop` 0054de35, which calls
slot 21 too), with the original's arithmetic: the point is the position plus the stored step, a
step onto no tile is undone (`point − step`, no blocked time), and the slides chain on the stored
point, `x − dx`, then `x + dx, y − dy`, then `x − dx` untried, so a refused step does not always
land back on the start. The object looked at (`local_18`) carries over to the slides' tiles; a
slide onto the next waypoint's tile with an object looked at names it and undoes from there.
Unlike the port's orders path (`World::accepted_step`), the waypoint is not popped: the order
code 2 and the blocker are left for ObstacleDetected and the repath, and the arrival test (slot
34) reads order code 8, not 2.

#### 3.1.1 The base slot: the clip to the diamond

**`EEPhysicsModel::ResolveStaticCollision` 00549ff3** **[sure, read in the disassembly
2026-11-28, `port/units13`; the decompilation drops every `GE3DLine`/`GE3DPlane` `this`]**. The
land (0054e275) and naval (00550300) rules call it when their last try let the point in (not
after a waypoint given up, a refused third slide or a slide off the grid), the helicopter
has it as its whole collision. With line `A` from the point along the step (three parts) and the
map's four edge planes (`+0xca8` normal `(1, −1)`, `+0xcc0` `(−1, 1)`, `+0xcd8` `(1, 1)`,
`+0xcf0` `(−1, −1)`, the terrain mesh's, `GETerrainMesh::InitializePlanes`):

1. a step of exactly `(0, 0, 0)`: accepted;
2. no tile under the point: `A` at −1 (`point − step`), refused;
3. tile `(x − 1, y − 1)` missing: plane `+0xcd8`, else tile `(x + 1, y + 1)` missing: `+0xcf0`.
   A point on or below it is refused and moved to `A`'s crossing (`GE3DLine::Intersects`; none,
   or one outside `[−1, 0]`, gives −1), nudged 0.001 along both axes the normal's way
   (`DAT_0082cbd0`); still on or below, carried along the normal onto the plane (line `B`) and
   nudged again; `A` then starts there;
4. tile `(x − 1, y + 1)` missing: `+0xca8`, else `(x + 1, y − 1)` (the grid read in place):
   `+0xcc0`; the same moves, from the original point's tiles.

It answers whether the point stood; land's step reads that only for a class that does not tilt
(a refused clip sets the yaw-only orientation again). `Intersects` (lle 10025b07) divides
`(Δz·nz + Δy·ny) + Δx·nx` by `(dz·nz + dy·ny) + dx·nx` on the stack and stores the quotient;
`GetPointAt` stores `start + d·t` per part. A helicopter's height moves along its step with the
point. The port: `game::edge_clip` (`clip`, `World::hover_clip`), from `World::land_step`,
`World::naval_step_along` and the helicopter's step, turn and stop. Not kept: the unscripted
fallback mover's fliers and the airplanes keep the port's "stay when off the map".

---

## 4. Groups and formations

### 4.1 Move command **[sure]** — `EEMPathTo::Execute` 004b9d7b

The target point is snapped onto the map (`FUN_005185ca`) and moved off any multi-tile obstacle.
The selection is split into up to **four** `EEActiveGroup`s by category (`FUN_005dd18b(.., i)`,
`i = 1..4`); each group gets a move goal (`FUN_00614d47`, 0x38
bytes) with the message's flags, including "use formation" (goal `+0x33`) and "synchronize speed"
(`FUN_005dd436`), state 8000 (`MovePreparationComplete`), and `FUN_005dd463` hands each member its
goal. A random member (from `URandom`) plays the acknowledgement — so even the sound choice draws
from the synchronized generator.

**Read further (2026-11-27)** **[sure unless marked: the disassembly of 005db641, 005e0641,
0062d460, 004d79d9, 005dce49]**:
- The kinds (`UnitMatchesMovementGroupKind_005dd2d8`): 1 flies (class flag `+0x5d4` bit 0, unit
  classes 3, 7, 17, 26, 28), 2 bit 1 (unit classes 5, 6, 13, 16, 23, and 2 for objects 0x2f,
  0x1cd..0x1d2 and 0x43; `EEUnitClass::EEUnitClass` 0061c35b) or the class's slot 21 (the base
  answers false, 004b129f; the land classes' override is **[likely]** true), 3 floats (bit 2) but
  not unit class 10, 4 unit class 10. The groups run in that order, each from the whole
  selection; a group's members are in the world with hit points, and `FUN_005dee09` then drops
  those without commands, hit points or speed (stats `+0xac` 0, but object 0x42).
- The group's speed `+0x70` (005dce49) is the members' stats `+0xac` summed and stored one by
  one, over the count, held to the slowest's times `dbworld` row 49 when that is lower.
- IssueMoveGoals (005db641) for a location goal: the formation (the selection's, `+0x34`, a
  short line until `EEMChangeFormation`) is centred on the goal's point at its height and turned
  to the message's yaw (`SetOrientationYPR(yaw, 0, 0)`); its layout gives member `i` slot `i`. The
  line (`EEFLine::LayoutPositions` 004d79d9): the row table is `0, −s, s, −2s, 2s` for odd widths
  and `−s/2, s/2, −3s/2, …` for even ones (`EEFLine::EEFLine_004d78e8`, `DAT_0082ab5c` −0.5);
  the lateral is the largest outer sphere (`class+0x470`, from 0) times the table, plus the
  stagger (unscaled) on even rows, one store; the depth is `−(row · s · largest)` on the stack,
  stored; the row counter starts at 1 and steps 2 when it reaches a multiple of the period `+0x70`
  (6 for every line: all four constructors pass 5, stored plus one), the depth counter with it, so
  each line skips a row after every fifth. So the depth factor is the spacing.
- Unless the group keeps formation speed (`+0xb6`) with its largest inner sphere (`class+0x474`)
  under 1 (`DAT_0083140c`) and its speed above 0.5 (`DAT_00831410`), the slots are paired afresh:
  when the goal is inside the members' box (`RectangleContainsPoint_005df4bd`) or its squared
  distance to the box (`FUN_005dfafc`) is at most the square of the box's longer side, the
  members are sorted (`std::sort` with 005e0641: class top speed `+0x430` up, inner sphere down,
  then index up when at least half the members stand within π/2 of +y from the goal by
  `FUN_0062d460`, else down) and each takes the nearest slot left (`GE3DPoint::DistanceToSquared`,
  scanning from the last, strictly nearer), which leaves the list; otherwise slots and members are
  each sorted by `|y·a + x·b| + |0.1·b·y − 0.1·a·x|` (stored at each `+`), where `a = dx / (|dx| +
  |dy|)`, `b = dy / (|a| + |dy|)` with `a` unrounded, `dx` the slots' centre less the members'
  stored and `dy` the members' centre less the slots' on the stack, and paired in order.
  `FUN_0062d460` measures against a default `GETransformation`, so its forward is always +y.
- Each member with a slot: `+0x298` its slot index, `+0x2dc` `_ftol(index / count · 4)`, a
  location goal at the slot (`EEUGLocation`, the slot's yaw), `+0x1d` set for a fresh order;
  queue 0 replaced and PrepareToMove (1000 for an idle airplane), or appended when shift-queued
  behind a head goal.
  The loop tests only that the slot holds a pointer, not that its unit lives: a member an earlier
  member's goal has ended (a computer player's site its builder leaves, 00468218, when a trigger
  moves both) takes its goal as well, but the entry (005efcf0) leaves a unit in its dying actions
  (6000 to 6005) where it is, and the group's upkeep (`RemoveInvalidUnits_005df36c`) drops it. For
  a person's own order the only such death read is a grounded airplane with no working Airport,
  which crashes as it takes off (005fbba0).

The port (`game::group_move`): the original's 0x4d decodes to one `Action::GroupMove` per selected
unit (`lockstep::original_orders`, with the slot's formation from 0x78), and the last runs the
move: the four kinds, the speed, the kept members, the line and wedge layouts as read, the
circles through `stalking::circle`, both pairings with the box's nearest point as the code finds
it, an exact location goal at each slot with the move's height, and the acknowledgement draw per
group. **[simplified]**: the held airplanes' launch, `+0x298`, the group as a lasting object
(its membership and shared rates beyond the pace), and a wedge's arms carried from move to move.

**Read further (2026-11-28, `port/formation`)** **[sure: disassembly of 005dbe6c..005dbefb,
005dc8ad..005dc966, 005dfafc, 005dfdd8, 005dffe3, 005e04d1, 005e0c51, 004d7f8c, 006222a8 and
`lle` 10001a71, 1007e08b; the wedge layout 004d8079 read from the code]**:
- The box's nearest point (`FUN_005dfafc`) is not a clamp: the corner nearest the goal
  (`FUN_005dfdd8`, from (left, bottom), then (left, top), (right, bottom), (right, top), each
  strictly nearer than the best stored), then along each of its two edges `FUN_005dffe3`: the
  cosine of the normalized goal − corner and edge directions (`GEVector::Normalize`, which leaves
  a vector within 1e-4 of zero at zero), and if it is not below 0 the corner plus the edge's
  direction times `|goal − corner|` (a double root) times the cosine, unclamped
  (`FUN_005e04d1`), else the nearer end; of the two, the second unless the first is strictly
  nearer. IssueMoveGoals stores its squared distance and the box's height, keeps the width on
  the stack against the height, stores the longer, and takes the nearest-slot pairing when the
  goal is inside or the longer's square (on the stack) is at least that distance.
- Each member goal is `FUN_00614d47(slot point, group goal +0x1c, +0x30, +0x31, slot facing, 0,
  1)`: its path mode `+0x34` is 1. PrepareToMove (006222a8, after the speed and on-point tests)
  asks `RequestUnitPath_004a1aff` for the sub-sector graph only when a location goal has `+0x32`
  (auto waypoint) and `+0x1d` clear, and pushes 15 for its cap when `+0x34` is 1, setting it to
  2; RequestUnitPath hands a cap above 0 to the tile machine (slot `0x24`) in place of
  `FUN_004a0e2f`'s. IssueMoveGoals sets a fresh goal's `+0x1d` (and an appended goal's `+0x34`
  to 0), so a group move's members never ask for a sub-sector route, and each fresh goal's first
  full tile search is capped at 15 expansions. Ported (`Unit::capped`, `paths::GROUP_FIRST_CAP`).
- A fresh member enters 8000, or for an airplane (unit class 3) whose current action is Idle
  (5000), Takeoff (1000); the airplane's height added to the slot's `z` after the goal is made
  changes nothing. The airplanes the group drops first are those held (`u+0x1d8`), not those
  with an airport (`u+0x1d4`).
- The wedge (`FUN_004d7f8c`, formation 4 spacing 1 angle π/4, 5 spacing 1 angle 1.3962634, 21 a
  block): depth `+0x7c` = `n · s · 0.5` or `s / UMTan(a/2)` when lower (`UMTan(x)` = `UMCos(π/2 −
  x) / UMCos(x)` on the stack, with `UMCos(x)` stored and tested against 0); arms `(−sin h · s,
  −cos h · s)` and `(sin h · s, −cos h · s)`, each stored. The layout (004d8079) multiplies the
  formation object's own arms by the largest outer sphere, turns them, steps the tip back by
  `−(sphere · depth)` turned at each block after the first, places left then right pairs by
  `GE3DPoint::operator+=`, and divides the arms back at the end: the formation is the
  selection's (a counted reference, `FUN_005f707b`), so the arms can drift by an ulp from move to
  move **[gap]**.

**Read further (2026-11-27, `port/subtile4`)** **[sure: disassembly of 004b9d7b, 005dd2d8,
0061680d, 0061c35b, the class factory's switch and the vtables' slot 21]**:
- Execute's point: the units listed on the point's tile (`RTSTile+8`, newest first); the first
  whose class covers more than one tile (`+0x58c` above 1) and refuses the selection's first
  unit (`FUN_004039d7`) passage (unit slot 18, `RefusesPassage_005ec317`) moves the point to the
  centre of `NearestFootprintTile_0061680d`: from the footprint's corner, at its integer squared
  distance from the first unit's tile, each edge tile column by column (a middle column's
  interior skipped), a strictly nearer one taking it. The height is the new tile's. With no
  selected unit Execute does nothing. Ported (`World::point_off_footprint`).
- The kinds' flags (`class+0x5d4`, 0061c35b): bit 0 unit classes 3, 7, 17, 26, 28; bit 1 5, 6,
  13, 16, 23 and some of 2; bit 2 4, 8, 10, 14, 18, 21, 22, 27. Kind 0 is every unit. Slot 21
  (`+0x54`) answers true (`004b129c`) only for the vtables of unit classes 2 and 19
  (`EEUCBuilding`, 008335a8), 24 (008325fc), 25 (the gate, 00832518) and 29 (008327c0); every
  other (`EEUCLand` 00832194 among them) false (`004b129f`). So kind 2 is unit classes 2, 5, 6,
  13, 16, 19, 23, 24, 25 and 29, and a unit of class 15 (or 0, 1, 9, 11, 12, 20) is in no group
  and is not moved. Ported.

#### 4.1.1 Every order's acknowledgement draw (2026-11-27, `port/subtile4`) **[sure for the list]**

The move is not alone: every order `Execute` on the selection builds the kinds' groups 1 to 4
(`BuildFromSelection_005dd18b`, units with `+0x2b` set and hit points), filters them, and draws
`FUN_005531c2(0, n − 1)` once per group left with members (the acknowledgement's member). Read
from the export (`FUN_005531c2` and `005dd18b` in the body): add patrol point 004b2f61, attack
ground 004b35b1, attack unit 004b3958, build unit 004b3d85, build wall 004b420a, drop off
004b586f, explore 004b6202, gather 004b6cbe, heal 004b74e0, path to 004b9d7b, patrol 004ba255,
repair 004bb27c and smart farmers 004be8b4. Unload (004bf756) builds groups and does not draw;
the rest (stop, garrison, board, return to base, the airports' orders, stances, rallies, ...) do
neither. A draw's range does not matter to the generator (one step), only whether a group kept
members.

The filters differ: attack ground keeps classes with `+0x5f6` (`FUN_005de7cb`) and draws before
its goals; explore keeps the movers (`FUN_005dee09`) and draws after; attack unit
(`FUN_005de545`) drops the dead and the members that cannot attack the target, and sends those
that cannot (but not priests, classes 13, 14, 26, nor out-of-range-only ones) to the target's
tile's corner as a move group of their own, with its own draw: at a target inside an airport, a
transport or a garrison, whose tile is (-10000, -10000), they set out for there; add patrol point
makes one patrol point per group (`FUN_00615446`, `FUN_00552616`) unless the first unit already
patrols.

Ported: attack ground (`game::group_move::ATTACK_GROUND`). Its selection order is carried as
`Action::Member`s (the plain order's fields, first and last marked), which the decoder makes
from 0x9f, the app sends for its aim, and `original_guest_orders` sends as 0x4e and one 0x9f;
the last member's `World::acknowledge` draws per kind's group of members that may attack the
ground. The port draws after all members' goals, the original before each group's **[likely
equal: the goals draw nothing]**. Already ported elsewhere: patrol's (`crate::patrol`). Not ported
**[gap]**: the other ten orders' draws (smart farmers' is noted in `behavior::farms`), each
needing its filter read. Drop off's too (since 2026-12-12 run once on its list with the
rest, `game::selection_orders::DROP_OFF`): its splitter `SplitOffOtherUnitsToMoveToTile_005deb70` keeps the
citizens and fishing boats that take commands and sends the rest that move as a move group of
their own, which draws first; then the drop-off group draws. Build (0x56) and build wall (0x59)
draw in `build_order` and `wall_orders`. Since 2026-12-03 (`port/net2`) attack unit (0x4c),
gather (0x51), repair (0x57), add patrol point (0x72), explore (0x79), smart farmers (0x8f) and
heal (0x92) run once on their members' list with their draws (`game::selection_orders`; every
order's filters, splits and draw points are tabled in `notes/network_messages.md` 8.2). Patrol
(0x73) with −1 (the leader's town) too; a named point is not run **[gap]**.

#### 4.1.2 State and next steps (2026-11-28, end of `port/subtile4`)

Done: the app's and the plans' moves as the original's client sends them (4.1, `notes/neoee_join.md`
5), Execute's footprint point, the kinds' class sets, attack ground's acknowledgement draw
(4.1.1). Next, in order:
1. The other ten orders' acknowledgement draws (4.1.1), each with its `Execute`'s filter read,
   carried as `Action::Member` (`game::group_move::member`, `member_of`; add the message type,
   the plain action's two words, and the filter in `World::acknowledge`). Attack unit
   (004b3958, filter `FUN_005de545`) also gives the members that cannot attack a move group of
   their own to the target's tile, with its own draw. Patrol points (004b2f61) are made per
   group, which `game::reserved_ids` (from `port/flagged`) must spend per group, not per unit.
2. Done (`port/subtile5`): the ranged approach point and the lead point (`notes/combat.md` 2.1.3,
   `behavior::ranged`), and the line-of-fire rejection of every standing tile.
3. Done (`crate::behavior::loads`, `transport`): the container goals' rendezvous points
   (`006132b4`, `006136e4`). As read (`port/subtile5`):
   `EEUGLoadContainer::GetDestination` 006132b4 answers, for the container itself, its tile
   `+0x54` centre; for a passenger, the container's point for it (container class slot `+0xf8`)
   unless the container is loadable and already reaches it (`FUN_006090ed`: the passenger's
   position), else the first usable standing tile (`FUN_0062c315` with its third argument 1,
   `HasUsableApproachTile_0062c697`), else the rendezvous tile `+0x5c, +0x60` centre; the
   point is kept at `+0x44..+0x4c` with its height, the ground's for the free spot beside a moving
   transport (0060a00f), and claimed in the group. The last waypoint takes that height too
   (`SnapLastWaypoint`), and so the path's length: the port left it at 0 until 2026-12-22, and two
   passengers' ways, 1.0012177 and 1.0012176 in NeoEE, came out 0.9999999 and 1, so the longer
   no longer slowed for the other (00548e58; mixed game 5010, tick 9,083).
4. The group move's rest: the wedges' slots (`EEFWedge::LayoutPositions` 004d8079, constructor
   004d7f8c: arms `(−sin h·s, −cos h·s)` and `(sin h·s, −cos h·s)` at `+0x60`, `+0x6c`, scaled by
   the largest outer sphere, blocks of `+0x80`, back step `+0x7c`, `FUN_004d74c5` per slot),
   the box distance (`FUN_005dfafc`: the nearest corner's two edges, `FUN_005dfdd8`, each point
   projected by `FUN_005dffe3`, the nearer kept), airplanes with an airport (005db641: queues 0
   and 1 cleared unless shifted with a head goal, a location goal in each, queue 1's timer
   started, `FUN_005f5b43`, then the plane leaves the group; the port has no airplane goal
   queue 1 yet), and `+0x298`. Done (`port/subtile5`): `+0x2dc`, the lane (2.4, `Unit::lane`).
   Read for the wedges (`port/subtile5`): the formation object belongs to the selection's
   `EEGroup` (made by `EEMChangeFormation::Execute` 004b49bc through the factory 004d7cfc, saved
   with the group, `EEGroup` Load 005f667d) and lives across moves; LayoutPositions multiplies
   the arms `+0x60..+0x70` by the largest outer sphere (`class+0x470`) in place and divides them
   back at the end, each stored, so a wedge's arms can drift in the last bit from move to move.
   A faithful port keeps each group's formation with its arms. The box distance differs from the
   port's clamp only in rounding (the nearest point outside a box lies on an edge of its nearest
   corner either way) **[likely]**.
5. The facing byte (18) of a NeoEE player's move: carried since `port/heroes11` as
   `game::group_move::FACING_REQUIRED` (bit 8 of the move's settings, which became a `u16`),
   and set as each member goal's `+0x31`: Execute (004b9d7b) builds the template goal with
   `FUN_00614d47(point, 1, +0x1c, +0x1d, yaw, 0, 0)`, so the message's byte 18 lands at
   `+0x31`, and IssueMoveGoals (005db641) passes the template's `+0x31` to every member's
   constructor with the slot's facing **[sure]**.

#### 4.1.3 The move's remaining branches (2026-11-28, `port/groupmove2`) **[sure, read from the code]**

- **Off the map** (Execute 004b9df3): when the truncated tile (`_ftol`) of the point is not a
  tile of the map, the point becomes the centre of the tile `GETerrainMesh::GetClosestTile`
  (`lle` 1003bad6) gives for that tile's centre. Its four planes (`InitializePlanes` 1003bcd1)
  stand at row 0's and the last row's first column + 1, normals `(1, -1)`, `(-1, 1)`, `(1, 1)`,
  `(-1, -1)`; a point on or below the `(1, 1)` plane, else the `(-1, -1)` one, is carried along
  the normal onto it and nudged in by 0.001 (`DAT_10096568`) on both axes; then the same for
  the `(1, -1)`, else `(-1, 1)` plane; the tile is the floor. Ported: `game::closest_tile`.
- **Held airplanes** (005db6c4): an airplane with a container (`u+0x1d8`) clears goal queues 0
  and 1 (unless shifted with a head goal: appended), takes a location goal at the move's own
  point in each, starts queue 1's timer, and leaves the group. The port gives its one queue
  the goal (as Scramble does); the airport launches it.
- **Carriers and the Airport** (005dc969, 005dcaa8): unit kind 15 (objects 126, 127) with its
  slot on land (tile on the map, lowest corner at or above 0) puts the goal in queue 1 (its
  planes') and enters AirportOpen; on water it moves as any member. The Airport (object 0x42)
  puts copies in queues 3, 2, 1 and enters AirportOpen (shifted: appended, no action).
- **Leaving the group** (005dccc5, 005dcd60): every Airport is listed (`ebp-0x114`) and removed
  from the group after the loop. A shifted move's members with no head goal go on another list
  (`ebp-0xf4`, 005dc955), which the group's route is asked for (4.1.7); they stay in the group
  (corrected in `port/groupmove5`: an earlier reading had them leave, so a shifted move of
  idle units drew nothing).
- **The formation object** (`EEMChangeFormation::Execute` 004b49bc makes a fresh one each
  message; `BuildFromSelection` gives every kind's group the selection's): a wedge's arms are
  scaled and divided back in place by each layout, so they drift move to move. Ported:
  `game::group_move::Formations`, saved; the decoder marks the first move after 0x78.

#### 4.1.4 The group after the order (2026-11-28, `port/groupmove3`) **[sure, read from the code]**

- **It lasts.** Execute keeps each kind's group with members in the player's list `+0x838`
  (`PointerVectorPushBack_004c210e`), group action 8000; each member points at it (`u+0x1c8`,
  a counted reference, `SetCountedReference_005e15a6`). The player's upkeep (`EEPlayer::UpdateUpkeep`
  0055c802, `FUN_00547df5` the list's length) runs each group's `RemoveInvalidUnits` (005df36c,
  slot 13): a member with `+0x2b` clear or no hit points leaves through slot 10; a group with no
  path request pending (`+0x10`) and no member ends (`Finish` 005dd2aa), else it hands found
  paths on (slot 15, `MoveAlongFoundPaths` 005f7699). `EEPlayer::virtual_13` (00559515) also
  ends the empty groups.
- **Leaving** (slot 10, `EEActiveGroup::RemoveUnit` 005df0fc: erased in place, `u+0x1c8`
  cleared, the rates computed again, slot 19, and the member's path request dropped): when
  another order's `BuildFromSelection_005dd18b` takes the unit (it calls the old group's slot 10
  before joining), when `FUN_005dee09` drops a member that cannot move, a held airplane after its
  launch goals, a shifted move's members with fresh goals and every Airport after the goals
  (005dcd60), and on entering Idle: Idle's entry (0061ad41, after StopMoving and the water mode,
  before AdvanceGoalQueue) calls the player's slot 50, `EEPlayer::OnUnitCreated` (0055c567),
  which takes a unit whose queue 0 holds fewer than two goals (`+0x14`) and whose build queue
  (`u+0x68`, emptied by `ClearBuildTargets` 005e95d2) is empty out of its group. Joining
  (`MoveUnitIntoGroup_005db455`, slot 18 through slot 1) refuses the dead and object 0x182.
- **The rates** (`ComputeGroupSpeed` 005dce49, run at every join and leave): the members' stats
  `+0xac`, `+0xa8`, `+0xb4`, `+0xb0` summed in order (each sum stored), with their highest and
  lowest (strict tests, the lowest from `FLT_MAX` at `0083146c`); each mean (`sum / (float)n`,
  stored) held to `lowest · row 49` when that product, on the stack, is below the stored mean,
  except the turn acceleration's, tested against its quotient unstored; the reciprocals `1/x`
  (0 for `x ≤ 0`) at `+0xa0..+0xac`. The getters (`GetMaxSpeed_0046123f` and kin, 4.2) answer
  them for a member while `+0xb6` is set. So the group's speed follows its members: when the
  fastest arrive and go Idle, the rest slow down, and a member slower than half the mean is
  carried faster than its own top speed.
- **The speed IssueMoveGoals reads** (`+0x70`) is the group's after the immobile and the held
  airplanes left, not the speed before them (the port used the earlier one before
  `port/groupmove3`).

Ported (`game::active_groups`): the groups (saved, version 137), the leaving rules above, the
rates and the getters, which every reader of the top speed and the land, ship and flight
controllers' acceleration and turn rates now ask (`World::rates_of`); `+0x298` as
`Unit::formation_slot`. Since 2026-12-20 every other order on a selection builds its group too
(`World::order_group`), as its `Execute` does and for as long as a move's: gather 004b6cbe (the
hunters in one of their own, 005de859), repair 004bb27c, attack 004b3958, attack ground 004b35b1,
build 004b3d85, build wall 004b420a, drop off 004b586f, explore 004b6202, heal 004b74e0, patrol
004ba255. It sets no formation, so no rate changes; but its members claim their standing points
in it, and a lone member its own too (1.7), and the path costs take them for one company.
Without it two citizens sent to one tree took other points than NeoEE gives them: neoee-29 parts
there at tick 1652 and neoee-31 at 980. After the members' turns a repair puts each of them back
(`MoveUnitIntoGroup_005db455`), a build those that entered Idle. Smart farmers' group is finished
as the order ends (004bec4d, `Finish` 005dd2aa), but its members stay in it until the tick's end
clears it (005de3fe), so they ask for their paths as one company: the port makes it and lets it go
there (`World::group_finish`). Without it, mixed games 316 and 317 parted on a citizen that went
round one still at rest beside the granary. Stop, garrison, board
and return to base leave it in; a cast's casters leave as they take their goals. **[gap]**: the group's own route (slot 17 at the end of
IssueMoveGoals calls `RequestClusterPaths` 005db4b8 on all members, slot 16 on a shifted move's
list; ported in `port/groupmove5`, 4.1.7); the group
action and goal as such; a full table (1024 groups **[port]**; the original has no limit) leaves a move's members with the
pace.

#### 4.1.5 The selection's order (2026-11-28, `port/groupmove3`) **[sure, read from the code]**

- `BuildFromSelection_005dd18b` with `param_3` 0 (the move, gather, build, build wall, repair,
  patrol, add patrol point, attack ground, drop off, smart farmers) first calls
  `SortGroupUnitsIfDirty_005f95d3` on the selection (`ECX` is the selection, 005dd1da): when its
  `+0x44` is set it is sorted (`FUN_005f9c29`, `std::sort` with the comparator `FUN_005f91bc`)
  and the flag cleared. The selection's slot 1 (005f9375) is `EESelectedGroup::AddUnit(unit,
  1)` (005f9329), which sets the flag, so any unit added since the last sort sorts it again; a
  unit removed leaves the rest in place. `GetGroupLeader_004039d7`, the leader Execute tests
  the footprint with, is read before the sort.
- **The comparator** (`FUN_005f91bc`, `a` before `b`): of one class (`u+0x2c`): `hp /
  stats+0x144` above 0.1 (`00831634`) before at or below, else the lower id (`u+0x24`). Of two:
  the shorter range (stats `+0x9c`); then if neither class is melee (`class+0x61a`) the smaller
  scale (stats `+0x98`), else the stronger attack (stats `+0xd8`); then the lower object id
  (`class+0x4b8`). Any two units are ordered, but not transitively across a melee class and
  others: with equal ranges, `A` melee (attack 5, scale 1), `B` (attack 1, scale 2) and `C`
  (attack 9, scale 3) not, `A` goes before `B` (the attack), `B` before `C` (the scale) and `C`
  before `A` (the attack). Then the library's steps, not an order, decide the result: a range of
  up to sixteen is `_Insertion_sort` (an element before the first goes to the front, else back
  past those it is before), so selected `A B C` sorts to `C A B`, where a plain insertion sort
  leaves `A B C`. The port sorts with `crate::stl_sort::sort_any_order` (since `port/tests8`;
  it had a plain insertion sort with an assertion that the result was ordered, which a cycle
  could trip). A longer range with a cycle can send the unguarded partition's scans past its
  ends (`_Unguarded_partition` has no bound). The selection's vector (`EEGroup+0x24` start,
  `+0x28` end, `+0x2c` capacity) leaves stale pointers in its spare capacity (an erase copies
  down and destroys nothing), so a scan past the end compares with units that left the
  selection, possibly freed, and past the capacity, or before the start (the heap block's
  header), with whatever the heap holds: a crash or a result from freed memory, not
  reproducible. The port's scans stop at the range's ends and the cut is held inside it, so
  the sort never panics and is deterministic; with no cycle the ends are never reached and the
  library's result is unchanged **[port, since `port/groupmove6`]**
  (`stl_sort::tests::a_cycle_never_runs_past_the_range`, 17 to 60 elements).
- `param_3` 1 (attack unit, explore, heal, unload) runs `FUN_005dfd39` instead, after the
  members joined: a sort of the group's own members (`FinalInsertionSort_Stride4_005e0371` with
  `FUN_005db33d`: one stats object, fewer hit points first; else the slower top speed first). It
  lays nothing out, so it does not drift a wedge's arms (an earlier note said it did).

**The flag, read whole (2026-11-28, `port/groupmove4`)** **[sure, read from the code]**:
- Set: only `EESelectedGroup::AddUnit` (005f9329) with its flag, which the selection's slot 1
  passes; every add goes through slot 1, each only for a unit not yet held (vtable `+0xc`):
  `SelectUnits_0055b3fb` (0x4e), `AddUnitsToSelection_00554887` (0x4f), `AddUnitToSelection`
  00554e85 (0x48, and 0x49 and 0x76 through `FUN_0055480e`), select these units (004bcd9d,
  0x96, no held test), a saved group's add (004bc2bd, 0x82) and select (`FUN_005f93b0` →
  `SetFromPlacedUnits_005f652a`, 0x84). The flag is set whether or not the order changed.
- Cleared: by the sort, and by `EESelectedGroup::Clear` (005f94e4, slot 9: 0x48 with its
  clear, 0x4b through 0055c618, 0x4e, 0x96, 0x84). A cleared selection is empty, so the
  next unit sets the flag again: the flag reads as "a unit was added since the last sort".
- A unit removed (slot 10: 0x4a and 0x49 on a held unit through `RemoveUnitFromSelection`
  00559e80; a conversion, `ChangeUnitOwner_00638670`; a unit taken off the map,
  `TakeUnitOffMap_005ef8a8`; the upkeep's sweep `EESelectedGroup::RemoveInvalidUnits` 005f960d,
  from `EEPlayer::UpdateUpkeep` 0055c802 before the groups) leaves the flag and the others'
  order. The sweep drops only a member that fails all three of its tests: in the world
  (`+0x2b`, which a unit aboard keeps), on a tile, an airplane held by a container. So a unit
  that boards leaves through `TakeUnitOffMap`, but one selected while aboard stays selected and
  takes the next order (landing game s4, tick 16,905; `World::stays_selected`). A deletion
  clears `+0x2b` alone (00628b8e, from `DeleteQueuedUnits` 0055f947) and leaves the tile, so a
  unit deleted where it stood, never having rotted, stays too: an unfinished building its player
  deletes goes on leading the selection until a message changes it (mixed game 5089, tick 6,837).
  **[gap]** A deleted path point keeps its tile as well; the port's leaves the selection.
- Where it is spent: `BuildFromSelection(…, 0, …)` in the move 004b9d7b, gather 004b6cbe
  (needs the target with `+0x40` above 0), build 004b3d85, build wall 004b420a (the selection
  of the player at `+0x24`), repair 004bb27c (a target), patrol 004ba255 (a target, or −1 and
  the leader's town; not for a path point leader), add patrol point 004b2f61 (not for a path
  point leader nor one already patrolling, `+0x1f0`), attack ground 004b35b1, drop off
  004b586f (an `EEUnit` target) and smart farmers 004be8b4 (an `EEUnit` target); each needs a
  leader (`GetGroupLeader_004039d7`: the vector's first, or none when empty).
- **On the wire** a peer learns of every change: the selection messages (0x48, 0x49, 0x4a,
  0x4b, 0x4e, 0x4f, 0x76, 0x82, 0x84, 0x96; `notes/network_messages.md` 3.3) are lockstep
  messages, and no order carries its selection. NeoEE's client sends 0x4e before its orders
  (`notes/neoee_join.md` 5), so a re-sent selection is a clear and its adds, which sets the
  flag even when the units are the same.

Ported (`game::selection_order`): the world keeps each player's vector and its flag (saved,
version 149) from `Action::Select` and `Action::Unselect`, which the app sends as its
selection changes (before a move, so the move finds them) and the decoder makes of every
selection message (`lockstep::original_orders`: after a clear, every old unit's removal and
every unit's add; else the units out, then the units in); the upkeep sweeps it. A sorting
order other than the move goes first as `Action::SortSelection` with its target, which sorts
past that order's tests; the move sorts in its own run after reading the leader. A unit
joins only when it is the player's own and alive. Since `port/groupmove5` the decoder
toggles a held unit out on 0x49 (004b3395), and on 0x49 for a unit not held and on 0x76
(004b356c) empties the selection first unless the unit is the slot's player's own and the
leader has its owner (`FUN_0055480e`, `Judge::keeps_selection`), then adds it as
`EEPlayer::SelectUnit` (0055b2e2) would. 0x49's second toggle only runs on the sender's interface selection (4.1.8). A saved group's select (0x84) gives the selection the group's formation object
(`FUN_005f707b` in `FUN_005f652a`, a counted reference): create (0x83, 004bc51a →
`FUN_005f9097`, which first sorts the selection, its argument, when a unit was added since the
last sort (005f909f; `World::saved_group_order`)) shares the
selection's object with the group, so after a change formation (0x78, a fresh object for the
selection) a select brings the old object back with its arms as they drifted; ported since `port/groupmove6` (4.1.8). An active group's later layouts (4.1.7) use the object
it was given. The app sends no
`SortSelection` for its own gathers and builds **[port: the port's own protocol only]**.
`FUN_005dfd39`'s member sort is the unload's since `port/groupmove7` and, since 2026-12-12
(`port/loops2`), also attack unit's, explore's and heal's (`World::sorted_group` in
`game::selection_orders`): right after the fill and before any filter, so the members take
their goals, and make their draws, by hit points within a class and by speed between classes.
The speed is the owner's stats' (`u+0x34`, `+0xac`), upgrades counted, not the class's.

#### 4.1.6 The group's own route, read so far (2026-11-28, `port/groupmove4`) **[sure for the outline, read from the code; not ported]**

- `RequestClusterPaths_005db4b8(members)`: the group's goal point (goal object slot 10,
  `+0x28`) floored to a tile (`ROUND` then one less when above, each axis), which may lie off
  the map (a target aboard a transport stands at (-10000, -10000)): the route query brings it
  onto the map as it does the start (004a1756, 004a668a), so the group is led to the edge
  (NeoEE, landing games x1, x2 and s1); with members,
  `MakeClusters_005f70a3(members, out, 10, 1)`; then for each cluster from the last,
  `EEGroup::RequestPath_005f670a(first member's tile +0x1c/+0x20, goal tile, cluster)` and the
  cluster freed. Returns whether any cluster was made.
- `MakeClusters_005f70a3` (distance argument squared, so 100 tiles²): members walked from the
  last. A member whose class answers slot 21 (`+0x54`, the buildings) goes to a list of its own
  per object id (type 3 clusters); one whose class flag `+0x5d4` bit 0 is set (it flies) to a
  per-object list (type 2); any other takes its class's movement requirement (slot 10, `+0x28`,
  0x11 bytes plus a word) and joins the first existing type-1 cluster, from the last, with the
  same requirement (`memcmp` of 0x11 bytes) and, when the fourth argument is set, whose box
  (`+0x28..+0x34`) it lies inside or within the distance of (`FUN_0040ddc6`, `FUN_00409914`,
  `FUN_005f82b4`), growing the box; else it starts a type-1 cluster (0x40 bytes,
  `FUN_005f849a`) with the requirement at `+0x10..+0x24` and the box at its tile.
- `EEGroup::RequestPath_005f670a`: collects the cluster's member ids (`+0x24`), queues a route
  query (`QueueRouteQuery_004a15e7`: a 0x50-byte request, `FUN_004a08da`, then
  `SubsectorGraphRouteQuery_004a1681` with the owner, the two tiles, the requirement, 1, −1, 0,
  0) and wraps it (0x34 bytes, `FUN_005f60e9`). Done at once (`+0x4c`), slot 14 (`+0x38`) takes
  the path; else it waits in the group's list, and the upkeep's `MoveAlongFoundPaths_005f7699`
  hands each finished one to slot 14 and frees it.
- Slot 14 runs `BuildRegionWaypoints_005f6809` (the cluster's living, placed members that the
  formation accepts; the route's nodes from the second to the one before the last, each a
  sub-sector's tile `+0x3c/+0x40` plus 0.5; at each, the formation laid out again (formation
  object slot 2) and each point floored to its tile) and `AssignMemberGoals_005edf6b` (location
  goals pushed in front of the members' queues). 545 decompiled lines for those three.
- The port's `routes::route_query` is per unit (its waiting query keyed by unit id, the auto-path
  made on the unit); the group's needs a query keyed by the group with the cluster's
  requirement, delivered to slot 14. Not ported **[gap]**: a group move's members walk to their
  slots with their capped tile searches alone.

#### 4.1.7 The group's own route, ported (2026-11-28, `port/groupmove5`) **[sure, read from the disassembly of 005db4b8, 005f70a3, 005f82b4, 005f670a, 004a15e7, 004a1681, 004a26e3, 005f7699, 005f6809, 005edf6b and 005dcd97..005dce0a]**

- **When** (005dcdc5): after the Airports leave, an unshifted move asks for every member (slot 17,
  `005db4ae`, the member list `+0x20`); a shifted one only when a member had no head goal
  (`ebp-0x130`) and for the list of those (slot 16). Before it, a group goal of type 8 calls
  `FUN_004b12a2` with 0xbb or 0xb8 (the markers, 4.1.9).
- **Clusters** (`MakeClusters_005f70a3`): as 4.1.6, with the box read: top, left, right,
  bottom (`FUN_004164ef` grows it); a member joins a type-1 cluster with its allowance whose box
  holds its tile, or whose centre (`FUN_0045f734`: `(right − left)/2 + left`, `(top − bottom)/2
  + bottom`, integer halves) or nearest corner (`FUN_005f82b4`: (left, bottom), (left, top),
  (right, bottom), (right, top), a strictly nearer one taking it) is at most 100 tiles² away.
  The building and flier lists are keyed by the member's tile's area id (`FUN_0041e111` →
  `GetTileAreaId_00412f4c`), two maps; their clusters follow the type-1 ones, buildings' first,
  by key, each with a zero allowance. RequestClusterPaths walks the clusters from the last.
- **The query** (`QueueRouteQuery_004a15e7` → `SubsectorGraphRouteQuery_004a1681(0, start, goal,
  &done, owner, request, 1, −1, 0, 0)`): no unit, so no waiting query is dropped and the
  allowance is the request's copy (`FUN_004a6426(request + 0x18)`); slice 15; the cap from the
  distance as a unit's (`FUN_004a0ce8`). The request (`FUN_004a08da`, 0x50 bytes) holds its
  number (`+0x44`, the path manager's `+0xd0` counter), owner, tiles, requirement, done
  (`+0x4c`) and route. Done (`CreateAutoWaypointGoals_004a26e3` with unit 0): the route's
  sub-sectors' tiles (`+0x3c/+0x40`), start first, and a cost sum `+0x48` nothing here reads.
- **RequestPath** (005f670a): the cluster's member ids, last first, in a 0x34-byte wrapper
  (`FUN_005f60e9`); done at once, slot 14 runs and the wrapper is freed; else the wrapper
  waits in a map by the request's number, and `MoveAlongFoundPaths_005f7699` (slot 15, from
  the owner's upkeep) hands the done ones on in that order.
- **BuildRegionWaypoints** (slot 14, 005f6809): the ids walked from the last, each a living
  unit (`+0x3c`), not `+0x33b`, on a tile (`+0x14`) and in the group (slot 3, 005f6507). With
  a route of two tiles or more and a member: each route tile but the first and last gives a
  waypoint at its sub-sector's tile plus 0.5 (`DAT_00824ad0`), height 0; for each, the
  formation's centre (`+0x48`) is set to it (its facing as the move left it) and slot 2
  (`LayoutPositions`) lays the members out; walking the members from the last, each takes the
  positions' last (`FUN_0059900b`), popped while more than one is left (`FUN_0059903e`): the
  slot when its floored tile is on the map (`DAT_00917cf0/4`) with the waypoint's region
  (`GetRegionAtPoint_00425f16` `+0x7a`, through `FUN_005f84d8` for the waypoint), else the
  waypoint. The centre is put back; each member from the last gets its list
  (`AssignMemberGoals_005edf6b`). Too short a route, or none: every member gets an empty list.
- **AssignMemberGoals** (005edf6b, on the unit): nothing for a unit dead, `+0x33b` or off the
  map. Head goal (`+0x1f0`) a location (`EEUGLocation`, `008a2998`): its `+0x34` set to 3; an
  attack (`0089fd98`) the player did not order (`+0x1c` clear): behind, with at least two goals
  in queue 0; any other only in Idle (5000). Then queue 0 holds a goal, and its last goal
  (`FUN_0055f56e`: the deque's start plus count less one) is not a location auto waypoint
  (`+5` 1 with `+0x32`). With two points or more, the leading ones whose sector
  (`FUN_00425fd4`, `+0x40`) is within squared distance 2 of the unit's are skipped, three at
  most; the rest become `FUN_00614d47(point, head +0x1c, location +0x30, 0, 0, 1, 0)` (auto
  waypoint, path mode 0) pushed from the last in front (`PushUnitGoal_005f05bd(goal, 1, 0)`),
  the head it covers first starting its tries over (slot 23 given 0, an attack's sidesteps too),
  or behind the attack at place 1 (`InsertGoal_005f5b65`). With none in front: a location head
  goal whose floored point is the unit's tile, or the last tile of its path (`u+0x7c`, count
  `+0x8c`), is left; else its `+0x34` becomes 4. Then `SetAction(8000)` and `EnterAction`.
  Path modes 3 and 4 differ from 1 only in PrepareToMove's cap test (006222a8 compares with 1).

Ported (`game::cluster_paths`): the clusters, the request as a group search in the graph
queue (`routes::Search::request`, `World::group_route_query`), the hand-on at once or in the
upkeep, the waypoints per member, and the goals as the unit's chain with exact points
(`routes::Chain::points`, save version 159). **[port]**: requests are not saved (as the graph
searches are not); a request keeps the formation's facing from its move, while the original's
formation turns with a later move of the same selection; a member that already walks an
auto-path takes the new waypoints in front of its chain; the chain keeps the 32 nearest; the
behind case keeps one route. The last-goal test is never true in the port's queue (its last
goal is never an auto waypoint). The type-8 goal's call `FUN_004b12a2` places the markers (4.1.9).

#### 4.1.8 The formation objects and 0x49's second toggle (2026-11-28, `port/groupmove6`) **[sure, read from the code]**

- **Who holds one.** Every `EEGroup` is built with a short line of its own
  (`EEGroup::EEGroup` 005f61a4: `CreateFormation_004d7cfc(0)` at `+0x34`): the selection and
  each of the twenty saved groups (`player+0x964`). `EEGroup::SetFormation` (005f707b) swaps the
  counted reference. `FUN_005f652a(dest, src)` (the saved groups' copy) clears `dest`, gives it
  `src`'s object and adds `src`'s units in the world and on a tile.
- **Change formation** (0x78, `EEMChangeFormation::Execute` 004b49bc): a fresh object of the
  message's type (`+0x5c` the message's byte 9, not read further) for the selection, and, when
  the selection's `+0x3c` names a saved group, for that group too.
- **Create group** (0x83, 004bc51a, only with something selected) runs `FUN_005f9097`: the
  selection is sorted when dirty, then the saved group made a copy of it, so it shares the selection's object; the
  selection's `+0x3c` becomes the group. **Select group** (0x84, 004bc636 → `FUN_005f93b0` with
  1) makes the selection a copy of the group, so it takes the group's object, and sets `+0x3c`
  to the group. Nothing else writes `+0x3c`; add selection (0x82, 004bc2bd) and clear (0x93,
  004bc403 → `ClearSavedGroup` 00555c79) leave the objects alone.
- So after 0x83 on a wedge and a later 0x78, a select of the group brings the wedge back with its
  arms as they drifted; and the group the selection came from follows its changes of formation.
- **The active groups** take the selection's object when built and lay out with it for as long
  as they last, the route's waypoints (4.1.7) included, with the facing the group's last move
  gave it (an object shared with a later move of the same selection is turned by that move).

Ported (`game::formation_objects`, save version 160): a table of objects (type, a wedge's arms,
the facing), the selection's, the saved groups' and the active groups' references, and the
saved group each selection came from; `Action::GroupFormation` carries 0x78, 0x83 and 0x84
(the decoder sends it after the selection's changes and mirrors the types, so a decoded move's
formation is always its selection's object's). The references are not counted: an object no
holder names is freed when the next is made **[port, unobservable]**. Neither checksum reads
the objects. The port's own moves still carry their formation, and a different one makes a
fresh object as 0x78 would.

- **0x49's second toggle** (`EEMAddUnitToSelectedGroup::Execute` 004b3395): it toggles a second
  time when the communications object (`DAT_0091984c`, the game's `EEClient` or `EEServer`)
  is a client with its `+0xf4` set or a server with its `+0x34a` set. Those bytes are set only
  around `EEPlayer::RunOnSecondarySelection_0055636c` in `EEClient::HandleUserInput` (004b0aa3)
  and `EEServer::PrepareLocalInput` (004c3d90): the sender runs each selection message (0x48 to
  0x4b, 0x4e to 0x50, 0x76, 0x82, 0x84, 0x96) at once on its secondary selection (`+0x9c0`, the
  interface's), stamped with a sequence number, and clears the byte after. The lockstep run of
  the message, the one that changes the simulation's selection (`+0x9bc`), always finds both
  clear and toggles once, which the decoder does. Nothing to port for the simulation.

#### 4.1.9 The unload on the selection, a held airplane's queue 1, and attack-moves (2026-11-28, `port/groupmove7`) **[sure, read from the disassembly of 004bf756, 005dee6a, 005db641's type-8 branches, 005dd463, 005dd18b, 005db33d, 005df3d5, 00615a1f, 00615cf5, 004bc873, 00600a5c, 0060147b, 005fe6aa, 005f5aa2, 005f5b43, 0061c251 and the condition switch at 0061b6e7]**

- **The unload orders the selection** (`EEMUnloadTransport::Execute` 004bf756; the message names
  no transport). For each kind 1 to 4: `BuildFromSelection_005dd18b(selection, 1, kind)` (no
  selection sort; the rates computed in the selection's order, then the members sorted by
  `FUN_005dfd39`, `std::sort` with `FUN_005db33d`: of one stats object fewer hit points first,
  else the slower top speed first, which is not a strict weak order across stats objects).
- `FUN_005dee6a(x, y)` then keeps the transports (`+0x335`, hit points,
  `IsTransportContainerKind_00404b37`: unit classes 16, 17, 18, 29). Every other member leaves;
  those with hit points and speed join a second group, its point the tile's corner `(x, y)` as
  floats (not the centre), or for a unit on the map, when the first unit listed on the tile that
  covers more than one tile refuses it passage has its nearest edge tile on the map, that
  tile's corner; the last such unit's point stands. The second group takes the first's
  formation (the selection's), faces `UMArcTan2(−(x + 0.5 − leader.x), y + 0.5 − leader.y)`
  (each step stored as a float; the leader the second group's first member), and moves on
  `EEUGLocation_00614ce6(point, 1, 1, 1, yaw, 0, 0)`: the player's, no-engage, facing required,
  path mode 0, `+0xb5` the first group's (0). DispatchGoal runs IssueMoveGoals; then one
  synchronized draw `RandomIntInRange_005531c2(0, n − 1)` for its acknowledgement. Neither
  `FUN_005dee09` nor `ResetUnitsPaths` runs on it.
- **The template goal**: `EEUGUnloadTransport(leader, x, y, 0)` (`[unit+0x30]` is the unit
  itself); its constructor runs `ComputeApproachPoints_00615cf5` when the leader carries someone,
  which asks `CanUnloadAtPoint` first and then moves the point to slot 57's. The members are
  scanned for the first carrying someone (`TerrainObjectListCount_0042e347` on the occupant
  list); the flag (`ebp-1`) is set once per Execute and never cleared before a scan, so after a
  kind that found one every later kind skips the scan and takes its leader. Found:
  `SetTransport_00615f99(found)`, and `CanUnloadAtPoint` with the found transport's class on the
  goal's point. Accepted: the group goal is the unload goal, action 12001; `DispatchGoal`
  (005dd463) sets `+0xb6` for 12001 (keep formation) and runs IssueMoveGoals. Refused: the goal
  is deleted, a loaded transport gives the alert 0x7c3b, and the group moves on
  `EEUGLocation_00614c86(x, y, 0, 0, 1, 0, …)`: the point the tile's corner at height 0, not the
  player's, no-engage, facing 0.0 not required; action 8000, `+0xb6` clear.
- **IssueMoveGoals for type 8**: a held airplane takes `EEUGLocation(point, goal+0x1c, 1, …)`
  (none can be in an unload group: `FUN_005dee6a` removed them). The formation faces
  `AngleToPoint_005df3d5(first member's tile, goal +0x34/+0x38)`:
  `UMArcTan2(−(px − tx), py − ty)` of the integers as floats, stored. The centre is
  `GetDestination` (00615c6f): the point's tile centre at `GetMeshZ`. Each member carrying
  someone takes `EEUGUnloadTransport(member, ⌊slot.x⌋, ⌊slot.y⌋, 1)` (`fistp` then one less when
  above), its point approached as the template's, kept when `CanUnloadAtPoint` accepts it
  (`ebp-9` set); every other member `EEUGLocation(slot, 0, 1, 0, 0, 0, 0)`: not the player's,
  no-engage, facing 0.0, path mode 0 (no capped search), routed (`+0x1d`). Then the common
  branches (PrepareToMove), the markers, and the group's route (slot 17, every member). The
  unload goal is given like a move's too (005dccee..005dcd03): the queue advances before it is
  emptied, so the goal behind the head is activated for a moment. For a ship on its way along auto
  waypoints that asks a path to the next one, and the path delivered empties the tiles its last
  repath avoids (`+0x194`), so the path to unload may cross them. Until 2026-12-23 the port only
  emptied the queue, and the ship went round those tiles (islands game 8605: apart at tick 6,849,
  the checksum after 6,877).
- **The markers** (`ShowOrderMarkerEffects_004b12a2`, after a type-8 goal 0xbb when a transport
  took an unload goal, else 0xb8; also Execute's refused branch and `FUN_005dee6a`'s group):
  graphic effects through `FUN_004fb6d4` with `+0x2d` set and `+0x20` the player, only when the
  communications object's `+0x2d` is clear; no draw, no unit. The sender's interface only.
- **A held airplane's goal queue 1** (`u+0xbc`): the move's held branch puts its goal in queues
  0 and 1 and calls `StartOrExtendTimer_005f5b43(1)` on queue 1; ScrambleAircraft (004bc873)
  clears both, appends its goal to each and starts 1000 ms. `AirplaneAvailableToLaunch`
  (00600a5c), for each held airplane at full hit points in loading order: a person's (owner
  slot 0x74) is taken for its kind's command (unless the command's owner is shifted,
  `FUN_005f5b1c`) or a head goal, a computer's for a head goal only; taken, a person's airplane
  with a head goal empties queue 0 (`+0x341` clear); then, taken or not, an airplane whose queue
  1 holds a goal empties queue 0 and is taken, entering 11002 for an exploration.
  `LaunchNextAirplane` (0060147b): with queue 1 holding goals, each is appended to queue 0 in
  order (a goal the airplane can take, slot 0x70, cloned; an attack on a target gone or not
  attackable a move to the target's tile; another, as a gather or a build of an airport's rally,
  which only citizens and fishing boats take (0060e247), a location at its destination, not the
  player's); else the
  kind's command (a person's) or the head goal, and none puts the airplane back. The timer:
  `EEUCAirplane::UpdateUnit` (005fe6aa, 005fe7a6..005fe82a, every action) calls
  `ExpireTimer_005f5aa2` on each queue whose `+0x24` is set and which holds goals; once
  `start + duration` (unsigned) has reached the clock (`+0xd0`) the queue is emptied and the
  timer reset. **The stay changes no turning rate** (2026-12-22): the update of the turn an
  airplane boards in runs no physics once it is off the map (005fe6aa asks `+0x1c`), so no stop
  clears its pitch rate, and neither the boarding (005fbd2e to 005fbd70) nor the launch writes
  `+0x17c` or `+0x180`; the launch sets the orientation to the runway's yaw with the pitch and
  roll 0. In the emulator's game 30004 a plane that landed with a pitch rate of 0.0873 took off
  with a first pitch of 0.01745, two steps' worth, where one never flown had 0.00873. A held
  airplane is not updated, so a move's queue 1 ends on the first update
  out; a rally starts no timer, so a rallied airplane's queue 1 stays and each launch copies it.
- **Attack-moves**: AttackMoveEnabled (2029, case 0x7ed) is a location goal, the class's slot 4
  true and `+0x30` clear. Slot 4 answers true (`004b129c`) for the vtables of unit classes 3, 4,
  5, 7, 8, 10, 13, 14, 15, 17, 23, 26 and 27 and false (`004b129f`) for 0, 1, 2, 6, 9, 11, 12,
  16, 18, 19, 20, 21, 22, 24, 25, 28 and 29 (read from the factory's vtables). The pending test
  (`IsAttackMovePending_0061c251`: a location goal in queue 0 with `+0x30` clear) overrides the
  stance: CanFlee (2045, `+10`), ReturnsToInitialContactLocation (2049, `+9`) and ShouldIRun
  (20000) need it false; CanITargetEnemies (2047, `+8`), CanIMoveFreely (2050), CanIPursue
  (2051, `+7`), ShouldIRetaliate (20001) and CanISeeEnemy (20002) take it in place of `+8` or
  `+7`.

Ported: `game::group_unload` (the decoder's 0x68 is one `Action::Member` of order 0x68 a
selected unit; the app sends its unload so too), `game::queue_one` (save version 166), and the
conditions in `behavior::conditions`. **[port]**: a rally's queue 1 is `Unit::rally` and the
move's and the scramble's one goal `Unit::queue_one` (one queue in the original, each order
emptying the other); a computer's held airplane is still taken for its kind's command
**[simplified]**; a move appended behind a held airplane's head goal joins queue 1 only when
it is empty; the unload's own markers (0xbb, and 0xb8 after an accepted unload) are not kept
**[gap, view only]**; the plain moves' rings are `game::order_markers`'s. The port's own `Action::Unload` (computer
players, triggers) still orders its one transport, as one member of the original's group would.
Units 11 (the transports' scripts): the unload goal each transport now takes is the same
`Target::Unload` as before, given by `World::unload_goal` (`transport.rs`).

#### 4.1.10 DispatchGoal's airplane, Airport and carrier branches (2026-12-03, `port/transports4`) **[sure, read from the code of 005dd463, 005e9664, 005f05bd, 004412d4, 005f5b43, 0060ec79, 0060ed7f and 0060f34e]**

`EEActiveGroup::DispatchGoal` (005dd463) switches on the group action (`+0x6c`); for each
member (`+0x14` of the group's vtable, up to the count at `+0x18`) the branches below test the
member's class (`class+0x4b4` the unit class, `+0x4b8` the object, `+0x4cc` the unit kind),
whether it is held (`+0x1d8`), whether it takes commands (`+0x335`), and the group's shift flag
(`+0xb5`) with the member's head goal (`+0x1f0`). "On the ground" is the airplane's speed
(`+0x238`) exactly 0 or its height (`+0x15c`) equal to its tile's lowest corner
(`*(+0x14)+0x10`). A held airplane's launch goals are always: unless shifted behind a head,
`ClearGoalQueue_005e9664(0)` and `(1)`; the goal's copy (the group goal's slot 0x10, Clone)
appended to queue 0 and another to queue 1 (`AppendGoal_004412d4`), then queue 1's timer
started or extended by 1 ms (`StartOrExtendTimer_005f5b43(1)`, reached through an inlined deque
lookup, `FUN_005b9d91` and `FUN_0053cd30`). Unlike the move's (4.1.9), DispatchGoal does not
take the airplane out of the group.

- **Attack (0x7d1, `EEUGAttackUnit`).** Object 0x42: not shifted, for queues 3, 2, 1 in turn
  `AdvanceGoalQueue_005eae25(q)`, `ClearGoalQueue(q)` and a copy pushed (`PushUnitGoal_005f05bd`),
  then action 13000 (AirportOpen) set and entered (`FUN_005efcf0`, class slot 0x74); shifted,
  each queue with no head (`FUN_005e154f(q)` 0) has the copy pushed and the rest appended, and
  no action. A held airplane: its launch goals. An airplane on the ground, not shifted behind a
  head: queue 0 emptied, the copy pushed, action 1000 (Takeoff). A priest (unit classes 13, 14,
  26) converting what it may (class slot 0xdc) goes to 2004; a carrier (kind 15) has queue 1
  advanced, emptied and the copy pushed, then 13000, or appended when shifted behind a queue 1
  head. Every other member, airplanes in the air among them: queue 0 emptied, the copy pushed,
  action 2016; shifted behind a head, appended.
- **Attack ground (0x7d2),** members whose class attacks the ground (`class+0x5f6`): a held
  airplane its launch goals; the rest queue 0 emptied, pushed, 8000, or appended.
- **Explore (0x2afa, `EEUGExplore`).** A held airplane: its launch goals, never appended.
  Object 0x42: queues 3, 2, 1 advanced and emptied, each taking a copy whose `+0x3c`, `+0x40`
  (the picked tile) are the Airport's own tile; then 11002 entered, then 13000. The rest: queue 0
  advanced (`AdvanceGoalQueue_005eae25(0)`), the copy pushed, 11002 entered, and an airplane on
  the ground (read before) then enters 1000. The copy (`EEUGExplore::Clone` 0060ed7f) keeps only
  `+0x1c`; the picked tile and the two search flags start at 0, and the search runs round the
  unit's own tile (`EEUGExplore::PickTarget_0060eda9` reads `+0x1c`, `+0x20` of the unit).
- **Heal (0x3e81, `EEUGHealUnit`),** the target's point (`+0x13c`, `+0x14c`, `+0x15c`) read
  first. A held airplane (no `+0x335` test): its launch goals, each a location at that point
  (`EEUGLocation_00614d47(point, 0, 1)`: not player-initiated, no engaging). A member that does
  not take commands or cannot take the heal goal (its slot 0x70), with a top speed (stats
  `+0xac`) above 0: that location pushed and 8000. The rest: the heal goal pushed and 16001.
  Then the order markers (0xba with a healer, else 0xb8).
- **Gather (0xfa4, `EEUGGather`).** In the member's zone (`IsTileInUnitZone_004256be`), a head
  goal that is a gather on the same resource (`+0x38`) leaves the member as it is, shifted or
  not; another head gather on a resource whose type (`+0x38` of the resource) is not 3 and whose
  family is not 0x11 gives up its worker place (`SetWorkerPlace_005f007a(0)`) before the copy is
  pushed (no `ClearGoalQueue`: the goals behind stay) and 4023 entered.

Ported in `game::air_dispatch` for the attack, attack ground, explore and heal branches of
airplanes, the Airport and carriers, the heal's walk for a non-healer, and the gather's
same-resource rule; the other members keep the port's plain orders (`crate::selection_orders`).
**[port]**: the port's queue 1 and an Airport's or carrier's commands hold one goal, so a copy
appended behind one is dropped; the explore goal keeps its search's centre (`home`) at the
member's tile when ordered; an unscripted member (action 0) takes the plain order where the heal
pushes its walk. The gather's replace, which keeps the goals behind the head, is 4.1.11's.

**A queue has no limit (2026-12-23) [sure for the code]**: `AppendGoal` 004412d4 puts the goal at
the back through 00402314 and 005f05bd at the front through 004517b0, a `std::deque`'s two pushes,
blocks of 1,024 pointers, and neither they nor `DispatchGoal` 005dd463 looks at the length. A unit
in a recorded battle against NeoEE held 391 goals. In party 7110 a computer player's ship
(08000025, the first at 1,506 ticks) was given a new walk in front of an unfinished one again and
again. Each interrupted walk stays in the queue, its waypoints and the goal they lead to
(`game::laid_waypoints`): 33 goals at tick 8,069, 386 at 13,530, and as many still at 27,906.
That is 64 a thousand ticks while it grows, 13,824 in three hours of game (216,000 ticks), so the
port's bounds are 16,383 behind a head and 65,534 for all units (`game::goal_queues`; 255 and
8,192 before save version 332). A chain holds 832 waypoints (`game::far_waypoints`); a longer run
is taken up in parts. Past a bound an appended goal is refused and one pushed in front drops the
last. The original's file counts a queue's goals in a whole word (`LoadGoalQueues_005f5bad`,
stream slot `+0x5c`) and tests no bound, so a saved game holds the longest queue either way
(`game::save_record`, `game::restore`). At 255 a unit lost its 257th goal
and the games parted once it got there.

#### 4.1.11 SetGoal, the patrol branch, the gather's replace and the priest's attack (2026-12-03, `port/transports5`) **[sure, read from the code and disassembly of 005dd436, 005dd463, 005f05bd, 0061573b, 0055274c, 0055d8ca, 00622017, 004c02a3, 0061c35b (0061d401..0061d453) and every `EEUG*` vtable's slot 26]**

- **SetGoal** (005dd436) stores the goal (`+0x68`), the shift flag (`+0xb5`), and `+0xb6` =
  goal type 1 (location) with `+0x33`. Only `EEMPathTo::Execute` sets a location's `+0x33`
  (004b9d7b, from the message); every `EEUGLocation` constructor (00614c86, 00614ce6,
  00614d47) clears it, and `EEUGLocation::Clone` copies it. `+0x68` and `+0xb5` are read only
  while the order runs (DispatchGoal, IssueMoveGoals, RequestClusterPaths) and `+0x68` is
  deleted by `Finish`; no load of a unit's group (`u+0x1c8`) in the binary is followed by a
  read of them. So the port holds only `+0xb6` (`World::group_set_goal`, `game::active_groups`).
- **Members aboard.** DispatchGoal asks no member where it is, only whether it takes commands
  (`+0x335`): soldiers told to attack, explore, heal or patrol inside their transport take the
  goal and its first action there (NeoEE: landing game x1 at tick 10,906, whose machine gunners
  stand in 2016 under the attack; fleet game 332 at 7,793, an explorer aboard in 11002). The port
  does so through `World::reached`; its gather, drop-off and farm orders still pass by a unit held
  **[port]**.
- **Group action 7001** (0x1b59, `Finish` on the group) is dead: each of the 25 calls of
  DispatchGoal follows a constant store to `+0x6c` (or `EEMLoadTransport`'s 8000 in a
  register), none 7001.
- **Patrol (0x1f4d)**, for members that take commands: the point is the goal's current point
  (`+0x24`) or the group's last (`FUN_0055d8ca`). A held airplane: queues 0 and 1 emptied
  whatever the shift, a location there (`EEUGLocation(point, 1, 1, 0, 0.0, 0, 0)`) appended to
  each, queue 1's timer +1 ms. A class without patrols: `class+0x623` is set by the class
  constructor when one of the first eight command buttons (`+0x34c`, `dbobjects` 0x16c..) is
  Patrol (18) and the action table has 8020 (`GetActionEntry_00622017`); without it, unless the
  unit is held by its computer (`u+0x341`) and its table has 8020, the location is pushed
  (`PushUnitGoal`, nothing emptied) and 8000 entered. The rest: the patrol goal pushed and 8020
  entered with no activation (`PushUnitGoal` calls only the goal's slot 15, empty for
  `EEUGPatrol`). GetNextPatrolPoint's entry (0061573b) then takes the point after the current
  one, so a town's patrol (start = nearest point: `CreatePatrolGroupsForUnits_0055c631`,
  `EEMPatrol`, trigger behaviour 4) walks to the point after the nearest, and a goal with no
  current point (`EEMAddPatrolPoint`'s 00615446, the trigger's order at 005b3ef7) to the first
  point (`FUN_0055274c(null)`), even standing on it (the one-point test needs a current point).
  Ported: `World::dispatch_patrol` (`game::dispatch_goal`), from `World::order_patrol`,
  `World::patrol_town` and the trigger's patrol. The location copies the
  point unit's whole position (005de288, 005de370), so the walk's goal has the height the point
  was made at (fleet game 333: (39.5, 22.5, −0.119684)). **[port]**: the shared group of an add-patrol-point's kind group
  is one group a unit.
- **PushUnitGoal without keep** (005f066c..005f06e2): pops every leading location goal with
  `+0x32` (auto waypoints), then the head once more, then pushes; the goals behind stay. Every
  goal class's slot 26 (`0054a4c7`, `ret 4`), called on the popped goal, is empty: the push
  gives up no worker place, and neither does the port's `push_goal`. `AdvanceGoalQueue`
  (005eae25) and `ClearGoalQueue` (005e9664) do, first. An advance also *activates* the goal
  that comes up (slot 21): a plain move (`IssueMoveGoals` 005dccee..005dcd03), a new site put
  first (`PutSiteFirst`) and the last loop of a wall order advance this way and then clear or
  push, so a member with goals behind its head enters the next one's action for a moment, with
  that entry's draws, before its new order (`World::advance_and_activate`).
- **A citizen without a gather slot** (slot 0xd8 null) sent to a resource outside its zone still
  walks there as any out-of-zone gatherer does: the zone test comes before the slot's.
- **Gather (0xfa4)** in the zone, not shifted behind a head, not the same resource: a head
  gather on a resource whose type is not 3 (wood) and whose family is not 0x11 gives up its
  place; the gather replaces the head, the goals behind kept, 4023 entered
  (`World::gather_replace`).
- **The priest's attack** (unit classes 13, 14, 26): `CanConvertTarget` (slot 55) → the attack
  replaces queue 0 (or is appended, shifted behind a head) and 2004; else
  `CanAttackTarget_004c02a3` (the unit's attack above 0, the target's class slot 26, the family
  table above 0 for its ammunition) → as any member, 2016; else nothing at all
  (`World::dispatch_priest`).
- A member a selection order dispatches leaves its old group first, whichever branch takes it
  (`BuildFromSelection_005dd18b`); the air branches skipped that before.
- **The wedge's NaN arms** (004d8079 divides the arms by the largest outer sphere,
  `class+0x470`, so with every member's 0 they become 0/0): unreachable with the shipped data.
  Read from the user's `dbobjects.dat` (724 records of 1,948 bytes; top speed at 0x94, unit
  class 0x120, outer sphere 0x200), the records with a top speed above 0 and an outer sphere of
  0 are 13: the shells, cannon and stone balls (unit class 9) and the Furies' bomb (11). Neither
  class is of a movement kind (4.1), so none joins a move's group, and a member kept without
  speed (object 0x42, the Airport) has a sphere. The class's sphere is not a per-player stat, so
  no tech changes it. The port keeps the arms as they were where the original would make them
  NaN, which only a modified database could show.
- **Goal queues 1 to 3** hold any number of goals (`game::queue_tails`): an Airport's and a
  carrier's commands and an airplane's queue 1 are appended to with Shift (the order's `+0x20`),
  never advanced, and copied whole, in order, at each launch
  (`game::behavior::launch_copies`, `LaunchNextAirplane_0060147b`) **[sure]**.
  An attack the airplane cannot make (0060b96b) becomes a flight to the target's tile,
  (-10000, -10000) for one indoors: a bomber, which cannot hit airplanes, launched at one in its
  airport flies off the map (helicopter battle 24, tick 10,717).

### 4.2 Group speed **[sure]** — `EEActiveGroup::virtual_19` 005dce49

The group stores average, maximum and minimum of its members' max speed, acceleration, angular
acceleration and max angular velocity, then caps each average at `minimum × factor`, and stores reciprocals. The factor is `dbworld`
record 0x31 (49, id 53), read through `FUN_0059e3c5` (28-byte records): its float value, 2.0
in the user's install, so a group's averaged speed is at most twice its slowest member's
**[sure]**. When the group's
synchronize flag `+0xb6` is set (goal type 1 with `+0x33`), every member uses the group's values
(§0), so the formation moves at about the slowest member's pace.

The port's original moves (`game::group_move`) keep the group and its four rates
(`game::active_groups`, 4.1.4), which the getters answer (`World::rates_of`). The port's own
`Action::MoveAt` still carries a pace (`game::formation::group_pace`, hundredths of a tile a
second, `Unit::pace`) that only holds the top speed down. The factor is the user's value as a
constant rather than read from `dbworld` **[simplified]**.

### 4.3 Formation types **[sure]** — factory `FUN_004d7cfc`, `EEMChangeFormation::Execute` 004b49bc

| Id | Class | Parameters (spacing, stagger/angle, width, gap) |
| --- | --- | --- |
| 0 | `EEFShortLine` | 1.0, 0.0, 5 wide, extra gap every 6 rows |
| 1 | `EEFLongLine` | 1.0, 0.0, 10 wide |
| 2 | `EEFLooseLine` | 2.0, 0.0, 5 wide |
| 3 | `EEFStaggeredLine` | 1.5, offset 0.75 on alternate rows, 5 wide |
| 4 | `EEFDeepWedge` | 1.0, π/4, 21 |
| 5 | `EEFShallowWedge` | 1.0, 80° (1.396 rad), 21 |
| 6, 7 | `EEFCircle` variants (`EEFInwardCircle` / `EEFOutwardCircle`, order not settled) | `EEFCircle(1|2, id)` |

Line layout (`FUN_004d78e8`, `EEFLine::virtual_2` 004d79d9): a row's lateral slots are
symmetric about the center (0, ±s, ±2s… for odd widths; ±s/2, ±3s/2… for even), `s` = spacing;
both lateral and depth offsets are multiplied by the **largest outer collision sphere** among the
members; rows step back by `row × depth factor × radius`, alternate rows shift by the stagger, and
every sixth row leaves an extra gap. Offsets are rotated by the formation's facing and added to its
center.

Circles (`EEFCircle::LayoutPositions` 004d7235, constructor 004d71f3; constants π at `+0x60`,
1/2π at 0082758c, 0.5 at 0082ab18..0082ab20, read from the user's `Empire Earth.exe`): `n`
members stand round a ring of radius `max(n·r/2π, 0.5)`, `r` the largest member's outer
collision sphere starting from 0.5, so each member has one sphere of arc; the members are
walked from the last, the first placed one step round (`2π/n`) and each later one a step
further, so member `i` stands at `(n − i)·2π/n`; a lone member stands at the centre. The two
circles (`+0x70` 1 and 2) differ only in whether members face the centre or away **[sure for
the arithmetic; the rotation's direction is likely]**.

Wedges (`EEFWedge::LayoutPositions` 004d8079, constructor `FUN_004d7f8c`; constants 0.5 at
00824ad0 and π/2 at 00825984 read from the user's `Empire Earth.exe`): with spacing `s`, angle
`θ` and `h = θ/2`, the left arm steps `(−sin h, −cos h)·s` and the right `(sin h, −cos h)·s`,
y forward; the block's back step `+0x7c` is `width·s/2`, held to `s/tan h` when `θ ≠ 0`; all
scaled by the largest member's outer collision sphere. Members are placed in blocks of the
width (21): the first at the tip, then the left and right arms a step further out each pair;
each later block's tip moves back by the back step **[sure: the disassembly names the
receivers the decompiler hid, 004d8222 the tip at `ebp−0x30` taking the turned back step,
004d829d the left point `ebp−0x48` taking the turned left arm `ebp−0x74`, 004d82aa the right
point `ebp−0x3c` the right arm `ebp−0x80`; each slot `FUN_004d74c5` on the output (the third
argument, `ebp+0xc`) with the member and the formation's facing `+0x54`]**.

Every formation's slot 1 is one function (`EEFormation::ArrangeGroupUnits` 004d7e0b, in each
formation vtable at 0x82ab28..0x82ac0c, read in the disassembly): `ECX` the formation, it takes
the group and the output, sizes a vector to the group's count (group slot 6, `+0x18`), fills it
from the last member to the first (group slot 5, `+0x14`, member `i` into element `i`), and calls
the formation's own slot 2 (`+0x8`: `EEFLine` 004d79d9, `EEFWedge` 004d8079, `EEFCircle`
004d7235) with the vector and the output. So the layouts see the members in the group's order;
the port's `World::layout` is this slot.

The port lays out every formation in `game::group_move` (4.1), as the original's moves run
them; `game::formation` keeps only the shared pace. Its first layouts (a short line turned from
the group's centre to the goal, and a circle turned to the group's facing) were removed
(2026-12-03): the original's circle (004d7235) turns `(0, r, 0)` counter-clockwise by
`SetOrientationYPR` and `Rotate` and never turns the ring to the facing, as
`crate::stalking::circle` does **[sure]**.

---

## 5. Transports

A transport is a unit whose class is an `EEUCTransport` (carrier unit class `+0x4b4` 16, 17, 18
or 29) with room. Unlike a garrison (`notes/garrisons.md`), it really holds units: passengers
come out again. Ported in `crates/game/src/transport.rs`.

### 5.1 Data and who fits where **[sure]**

| dbobjects | Class | Meaning |
| --- | --- | --- |
| `0x120` unit_class | `+0x4b4` | 16 land transport, 17 helicopter, 18 naval, 29 Fortress (`IsTransportContainerKind_00404b37` tests these four) |
| `0x1b0` transport_capacity | `+0x54c` | room, in population; upgrade stat 15 raises it |
| `0x1ac` population | `+0x558` | what one passenger takes |
| `0x3a4` load_range (new) | `+0x4a8` | boarding reach |
| `0x3a8` unload_range (new) | `+0x4ac` | unloading reach |
| `0x1e8`, `0x1e9`, `0x1ea`, `0x2e3` | `+0x602`, `+0x601`, `+0x603`, `+0x604` | the passenger fits a land transport, a helicopter, a ship, the Fortress |

`CanTransport` (slot 60, 00609095) requires the flag that matches the carrier's unit class: 16
needs `+0x602`, 17 `+0x601`, 18 `+0x603`, 29 `+0x604`. The land override (006057cd) also needs
both on the map and in the same area id (`GetTileAreaId_00412f4c`), and the Fortress, which
derives from the land transport (`EEUCFortress` → `EEUCLandTransport`, names/classes.tsv),
inherits it; the naval override (006075f9) needs both on the map and the two areas related by
`FUN_00607751` **[sure]**: the same area, or `a` has a neighbour `n ≠ a` in the continent
manager's touching matrix (`FUN_0042559f`, ids `count − 1` down to 1) that is `b`, or that is not
a cliff area (kind 3) and touches `b`. So a ship's water reaches the land beside it and one area
further through anything but a cliff.

`CanUnloadAt` (slot 61) **[sure]**: the base (0060a15b, the helicopter's parent) wants a tile of
the map that is not a cliff (class 9) and not on an edge line; the helicopter (00605099) also
refuses deep water (class 1); the land transport (00605844) wants the tile in its own area; the
Fortress (00601e7d) wants that and the tile's centre within `unload_range` of it (squared, in the
FPU's precision); the ship (0060766b) refuses deep water and cliffs, needs area records at both
ends and the base, then from a land area asks `FUN_00607751`, from a water area the touching
matrix, and from any other kind nothing more. `EEMUnloadTransport::Execute` (004bf756) asks it
through `CanUnloadAtPoint_00615cbc`; refused, the group is only moved there (location goal,
action 8000) with the alert 0x7c3b. Ported in `game::transport_rules`. In the
user's data the transports are: Siege Tower 103 and Heavy Tower 308, Trojan Horse 209, Cargo
Truck 215 and Staff Car 397 (16); the helicopters 3 and 376 (17); the transports 110 to 114 and
313 (18); the Fortress 672 (29, 40 room). Load ranges: 1.5 land, 2 helicopters and the Fortress,
3 ships; unload ranges 1 to 4. Carriers (class 21) have room but are not transports.

### 5.2 Loading **[sure unless marked]**

`EEMLoadTransport` (0x67) carries the transport id at `+0x10` and a passenger id at `+0x14`, or
−1 for the sender's whole selection less the transport. `Execute` (004b9446) requires the
transport alive with hit points and of a transport kind; it checks no owner **[likely: the
interface does]**. Class slot 63 (0060a1fe) splits the candidates into those it can carry (taking
commands, without the plague, not already in a container `+0x1d8`, and `CanTransport`) and the
rest. If none can be carried, the rest walk to the transport. Otherwise the transport gets a new
`EEUGLoadTransport` goal (type 7, 0x68 bytes, `EEUGLoadTransport_0061487f`) unless its current
goal already is one, in which case the new passengers are added (`AddLoadUnits_00613277`). Its
action becomes PrepareToMove 8000 when it can move (speed above the threshold) or
PickedUpLoadableUnits 12003 when it cannot. Each passenger gets a clone of the goal and action
8000; the rest are split into the four movement groups and sent to the rendezvous point.

The goal's rendezvous (`ComputeRendezvousPoint` 00614939 → class slot 56) depends on the kind:

- base (00608e30, so the Fortress): the transport's own position. Passengers walk to it.
- land (00605699): slot 55 (00608d6b) picks the passenger nearest the transport; along the
  line of tiles from the transport to it (`TraceTilesAlongLine_004ea51e`, not a path), the tile
  at `⌊n × v_t / (v_p + v_t)⌋` (speeds from class `+0x430`) is the meeting point, so each
  covers a share of the way in proportion to its speed (5.2.3); `FUN_00608e7f` moves it to a
  nearby tile where unloading is allowed and nothing blocks when it is not one.
- helicopter (00604e75): the nearest passenger's position.
- naval (006072e3): the base when ship and passenger share an area, else the ship's water
  tile toward the passenger nearest the ship and the shore tile beside it nearest the
  passenger (5.2.2).

Boarding reach (`ComputeLoadRange` 006148d4): `(load_range + inner collision sphere of the
first passenger × 0.5)²`, rounded up to a whole number. Condition ContainerInRange 12002 on the
passenger (`EEUGLoadTransport::EvaluateCondition` 00614b6c → `FUN_006090ed`) compares squared
distances with it, with an area test and a path and line test when the two differ in area
**[likely; details not traced]**. Then `TryLoadUnit` (00614a6e): the passenger must be in the
goal's set; `FUN_005e8715` refuses (returns 7) when its population exceeds the room `+0x2a4`
or it is dead, and the passenger goes Idle 5000 outside; otherwise the room drops by its
population, the transport is stored in the passenger's `+0x1d8`, the passenger is appended to
the transport's occupant list (`+0x70..+0x74`), taken off the map (`TakeUnitOffMap_005ef8a8`:
position −10000, deactivated; a unit with a head goal enters Idle, its goals untouched before
that), and sound 0x183 plays. Idle's entry takes the load off the queue and activates the next
goal, which plans no path off the map (`RequestUnitPath_004a1aff`); a citizen or fishing boat with
goals behind its load keeps them all (`World::idle_keeps_goals`). A passenger refused goes on the
same way, to its next goal at once. Ported 2026-12-12 (`World::board`, `World::take_off_map`). The room is set to the
capacity on reset (`EEComplexUnit::Reset` 005ecd26).

A load ordered while some of its units are already aboard puts those with the ones the transport
cannot take (class slot 63, 0060a1fe: `+0x1d8` set), and the rest's group keeps them, since a held
unit stays in the world and takes commands (`KeepMobileUnitsInGroup_005dee09`: `+0x2b`,
`+0x335`). Each takes its place's location goal, counted from (−10000, −10000), and enters
PrepareToMove, whose request plans no path off the map (`RequestUnitPath` 004a1b38); it stays
aboard, and let out goes Idle. A move does the same (`World::walks_or_held`; emulator game r8,
tick 8904). **[port]** The other group orders still leave held units out.

The transport's script (`load container.tai`, included by `transport.tai`): PickedUpLoadableUnits
goes to BumpExtraLoadableUnits when ContainerIsFull (the passengers left are turned away), and
idles when NoMoreLoadableUnitsToPickUp; ReacquireGoal waits for passengers once at the
rendezvous point (WaitForPassengers).

#### 5.2.1 The load goal's hooks and the passengers' actions **[sure unless marked]**

The goal (vtable 0x831dc0) answers for the transport and for every passenger holding a clone;
`param_2` is the unit asking, `+0x50` the container. `EvaluateCondition` 00614b6c:
GoalIsLoadContainer 12000 is the goal's type 7; ContainerInRange 12002 is false for the
container itself and otherwise needs the container's hit points at least 1, the passenger
loadable (`FUN_00613666`: in the clone's set, `dx² + dy²` of the two positions within `+0x64`,
and no wall on the tile line from the passenger to the container, `FUN_00637d65`) and the
transports' reach test `FUN_006090ed`; LoadableUnitLoaded 12007 is the container's hit points
at least 1 and the asker among its occupants (`FUN_0044e4e0`). The rest go to
`EEUGLoadContainer::EvaluateCondition` 00613b1a: ContainerIsFull 12003 the room (`+0x2a4`, goal
slot 34) below 1; ContainerIsDead 12004 no container or its hit points below 1; ContainerIsIdle
12005 its action 5000; NoMoreLoadableUnitsToPickUp 12006 no room or an empty set (slot 34,
`FUN_0040dd91`); ExtraLoadableUnitsBumped 12008 the populations of the set summed (slot 33,
00614a34, class `+0x558`) at 0; HaveReachedRendezvousPoint 12011 and its negation 12012 the
squared distance from the asker's position to its point's tile corner (`FUN_0060a845`, the
container's `+0x54` for the container, `+0x5c` for a passenger) at most 1.0 (`_DAT_008254dc`);
MoreLoadableUnitsToPickUp 12013 room and somebody in the set; ContainerHasLostGoal 12015 the
container's current goal (`+0x1ec`) not a load-container goal or the asker not in its set;
ContainerHasNoMoreWaypoints 12016 the container's hit points at least 1 and no path (`+0x8c`).

`FUN_006090ed` (this the container's class, reach `+0x4a8` squared): when the two stand in the
same area (`GetTileAreaId_00412f4c`), the passenger's path distance to the container's tile
(`FUN_00635924`, 16 expansions, asked twice and multiplied) within the reach, or else the
passenger's tile among the tiles round the container (class slot 17 with both flags 0, 006091c4:
a corner whose two neighbours on the ring hold walls is left out, 006310f1); across areas, the
passengers' rendezvous tile of the container's load goal (`+0x5c`; without one, `FUN_00609c7b`)
must exist, lie within the reach of the passenger, and of both summed, and then the passenger
path to it (distance not 10000.0), or else the two within the reach centre to centre with no
wall between.

`EnterAction` 006136fc: LoadIntoContainer 12000 calls `TryLoadUnit` (slot 36) when the passenger
is loadable; BumpExtraLoadableUnits 12006 empties the set with no room (`FUN_0061329c`);
WaitForPassengers 12010 and WaitForTransport 12011 stand and play idle animation 7 or 8;
CannotReachContainer 12012 takes the passenger out of the container goal's set and its own
(`FUN_00613a4c`); the rest do nothing. A clone removed from a passenger (slot 19, 00613992)
takes it out of the container's set while it is not aboard. A clone that waited behind another
goal is activated without a look at the set (005eae25, 00628690): when its container has since
made a new load, whose set is another, the passenger walks on in no set until
GetContainerProgress finds the goal lost (NeoEE, mixed game 5001, ticks 9,361 to 9,385).

The passengers' side of `generic movement.tai`: PrepareToMove waits (WaitForTransport) when
the container is already in reach; at each waypoint and at the end of the path the passenger
asks GetContainerProgress: Idle when the container is dead or has lost the goal, boards in
reach, walks on or waits at the rendezvous; WaitForTransport gives up (CannotReachContainer,
then PrepareToMove) when both have stopped short of each other.

The port (`game::behavior::loads`) runs all of this for a transport whose script has the load
actions and a passenger whose script has the passenger actions; the set is the passengers whose
`ferry` boards the transport, and the reach `+0x64` is kept on the goal from the set's first
passenger (2026-12-03; before, each asker's own sphere). A passenger's destination is `GetDestination`'s (006132b4, ported 2026-11-28,
`World::passenger_destination`): its own position when loadable and in the transport's reach,
else the transport's point for it (`EEUCTransport` slot 62, `0060a00f`: for a transport that
does not move the first standing tile with room round it, else the rendezvous tile's centre),
or for a garrison the first standing tile round the building; the point is the goal's slot-10
point, which the path's end snaps to, claimed in the group. A transport that moves asks the
free-spot search (`FUN_0062e201`, `game::free_spot`) round the rendezvous tile with its
footprint's size, one ring, the walls tested, a touching area allowed, and ring 0 searched unless
the transport walks (`class+0x5d4` bit 1); with none found, the rendezvous tile's centre.

#### 5.2.2 The ship's rendezvous and CanIMove **[sure unless marked]**

Read from the disassembly of 006072e3, 00608e7f, 0060a3bd and the base condition switch
(0061b677); ported in `game::ship_rendezvous` and `game::behavior::conditions`.

**The ship's two tiles** (`EEUCNavalTransport::GetRendezvousPoint` 006072e3, class slot 56,
called by `ComputeRendezvousPoint` 00614939 with the goal's set, the ship, `+0x54` and `+0x5c`).
It takes the areas (`GetTileAreaId_00412f4c`) of the set's first passenger and of the ship, then
asks slot 55 (`PickNearestPassenger_00608d6b`) for the passenger nearest the ship and drops the
answer. In one area both tiles are the ship's own (the base, 00608e30). In two, the ship's tile
is `FUN_00609869(ship, from = its tile, to = the passenger's tile, target = its own tile, water
= 1)`: the water tile of the passenger's land nearest **the ship**, not the passenger, so a ship
already by that land's shore barely moves; the passengers' is `PickShoreTileNear_00609523(ship,
that tile, toward = the passenger's tile)` into the goal's `+0x5c`, which the base constructor
(00613080) zeroed. Either way `FindUnloadTile_00608e7f(ship, first passenger, own, passengers)`
follows.

**`FindUnloadTile_00608e7f`** (`this` the class): the passengers' tile stays when slot 61
(`CanUnloadAt`) accepts it. Otherwise `ListTilesInSquare_006355cc(x, y, 2, 1)` lists the 25
tiles round it (x outer, both ends), the library sort (`FinalInsertionSort_Stride8_0060a3bd`, its
insertion sort 0060a4a3 and partitioning 0060a4d6, `game::stl_sort`) orders them by
`LessBySquaredDistance_00608d31` (integer `dx² + dy²` to the passengers' tile, 00409914), and
the first on the map (`MapGetTile_004039ac`) that slot 61 accepts and `GetTileBlockers_00629759`
(the transport's player, the class's object) finds free is taken. With none, a ship
(`class+0x4b4` 0x12) takes its own tile, any other transport its first passenger's. The land
transport's rendezvous (00605699) passes its point through it as both tiles.

**CanIMove** (8012, case 0x1f4c of 0061b677): the unit's top speed (`GetMaxSpeed_0046123f`, a
synchronized group's pace) above 0.1 (`_DAT_008254f0`). `Load Container.tai` enters
PickedUpLoadableUnits at every waypoint of the transport's way and leaves it only by CanIMove
(or a full transport, or nobody left); `Transport.tai`'s ReacquireGoal plans again by it when
the unload point is still out of reach. The port did not answer 8012 until 2026-12-02, so it was
false: a loading transport stopped for good at the first turn of its way (both it and its
passengers waited in 12003 and 12011 for ever), and an unloading one went Idle wherever its
first path ended (`notes/private/campaigns.md` 5.2).

**The order, not the head.** ContainerHasLostGoal (12015) casts the container's `+0x1ec`, its
order goal behind any auto waypoints it walks first (`Unit::order_goal`), as `EEMLoadTransport::
Execute` does to add passengers to a load goal already held, and the clone's slot 19 does. The
port read the head (`+0x1f0`), so passengers of a transport routed round an obstacle found it
lost and went Idle at their first waypoint, and a second order made the transport a new goal.
The transport's own load conditions and `FUN_006090ed` do read the head.

**The set dies with its goal.** The load goal's destructor takes the set (`+0x24`) with it; a
passenger's clone removed while not aboard (slot 19, 00613992) leaves the set of the load goal
its transport holds (`FUN_00613cf3`, `FUN_00613a4c`), and stays in one waiting behind another
goal. In the port the set is the passengers' `ferry`, cleared on both (`World::load_goal_dropped`);
before, a transport gone Idle full from WaitForPassengers left those it turned away bound for
it, to board the next time it passed.

**A push leaves it waiting (2026-12-20).** Slot 19 is called where a passenger's goals are
advanced or emptied (005eae25, 005e9664: a move, a stop), not where an order only pushes its
goal over the clone (`PushUnitGoal_005f05bd`, whose pop 005f5cbb calls the empty slot 26). So a
passenger sent into a second transport, or into a garrison, stays in the first one's set, and the
first waits until its own goal goes. So does one that turns on an enemy, whose attack goal is
pushed the same way (2026-12-22: in the emulator's game 30002 five soldiers fought on the shore and
their ship sailed on to them, where the port's stopped with nobody to fetch). The port keeps that as `Unit::awaited_by` (save version 274).

**Every container left waits (2026-12-22, mixed game 5007).** Each load goal has a set of its own
(`+0x20`, `AddUnitToSetIfAbsent` 0061321d), so a passenger ordered aboard one transport after
another is in the sets of all, and `TryLoadUnit` (00614a6e) takes it out of the one it boards alone;
a garrison's goal is the same class. The port kept one transport a passenger. In that game
04000014, awaited by 04000023, was ordered aboard 04000029 and at tick 5,957 told so again: the
repeat put 04000029 in the first one's place, and 04000023 went Idle where NeoEE's waited on
(12010), so the load ordered at 6,006 joined NeoEE's goal and made the port a new one. The port now
keeps eight a unit (`load_sets::Awaiting`); a ninth makes it forget the first **[port]**.

**The dead stay too (2026-12-22, mixed game 315).** The set holds its units themselves, counted
references (0061321d), and nothing of `EEComplexUnit::Kill` (005ed43f) looks for the unit in one:
it empties the goal queue (005e9664 at 005ed6ac), whose clones' slot 19 takes a passenger killed on
its way out, and no more **[sure as read]**. One that a push had sent elsewhere and that then died
counts in the set's size (0040dd91) and population (00614a34) for as long as the container holds
the goal. In that game a tank ordered aboard at tick 8,926 and sent to gather at 8,948 died;
NeoEE's ship was still at that load goal at 9,622, so the three units sent aboard joined it and its
reach (5.0, the tank's), where the port made a new goal (6.0) and took the first of them in at
once. The port keeps them as a count on the container (`Unit::awaited_dead`, save version 301),
citizens bound for a garrison's goal the same way. A unit rebuilt as another is not one of
its dead: it leaves the set or is swapped for the new one (below).

**A clone asks its own set (2026-12-23, seed 961)** **[sure]**. A clone is made with a copy of the
goal's set and reach (`Clone` 0061499b and 006142e8, into 00612fcf), the passenger in it: every
order adds the passenger to the container's goal before it clones it, and a trained unit's clone
has the unit added (slot 1, 00614060). Loadable (00613666, for ContainerInRange, LoadIntoContainer,
the destination 006132b4) and `TryLoadUnit` (00614a6e, 00614484) ask the set of the goal they are
called on, so the clone's; ContainerHasLostGoal alone asks the container's. Of what takes a
passenger out, TryLoadUnit and slot 19 (00613992) ask the container's set, and
CannotReachContainer (006137b5 to 006137c0) both. So a passenger whose transport's goal is gone
still waits for it in reach (12011, with its draw), and boards. The port asked the container's:
010000d8, in reach of an idle transport at tick 9,223, walked on (2015) where NeoEE's waited. The
port keeps, on the clone, its reach and whether it gave up (`behavior::OwnSet`, save version 315).
A saved record's clone lists its set too (00613a5c), which the port wrote empty, with a reach of 0:
NeoEE turns such a passenger away after a load **[sure: seen in the emulator]**, and so does the port.

**So does boarding a transport under way (2026-12-22).** `TryLoadUnit` (00614a6e) takes the
passenger out of the set of the transport's head goal (`+0x1f0`, 00614aad) if that is a load goal.
A transport sailing for an auto waypoint has its load goal behind it, so the passenger stays in
the set aboard; the clone's slot 19, which asks the order (`+0x1ec`, 006139ac), does nothing for a
unit inside another (`+0x1d8`, 006139a3). The transport goes on waiting: in fleet game 334 NeoEE's,
its other passenger sent elsewhere at tick 6451, sailed on where the port's was done.

**Only the script boards (2026-12-22).** `TryLoadUnit` runs from LoadIntoContainer 12000, which a
passenger enters only under a load goal at its head. One walking an auto waypoint with its load
behind it passes its ship within reach and walks on. The port's own walk, for scripts without the
passenger actions, boarded it by the distance (`World::ferry_turn`): NeoEE, fleet game 91025, a
passenger 3.2 tiles from its ship at tick 8500.

**A clone behind a waypoint leaves the set too (2026-12-22).** Emptying a queue calls slot 19
(00613992) of every goal in it (005e9664), so a passenger given a move or a stop while it walks an
auto waypoint toward its load leaves its ship's set all the same. The port keeps that load apart, as
the order its waypoints lead to (`routes::Chain`), and did not ask it: the ship went on waiting for
two soldiers long gone, where NeoEE's was done as its last passenger gave up (fleet game 91027,
tick 8835; the two left at 8339 and 8358).

**A passenger rebuilt leaves the set (2026-12-22)** **[sure]**. A tech that turns a class into another
kills each old unit (005ed43f), which empties its goal queues, so the clone's slot 19 (00613992)
takes the old unit out of the set; `CopyFrom` (005e979b) gives the new unit a clone of the clone and
puts it in no set. So the transport stops waiting for it, and its own clone ends as lost once the
transport holds no load. Only a unit still in a set as the tick ends (awaited while at another goal,
with no clone to take it out) is swapped for its new one (the load goal's slot 27, 00613d0b, for a
replacement of the same owner). The port rebuilds a unit in its own slot and kept its `ferry` until
then: in the mixed game of seed 4 three archers were rebuilt on their way to two ships at tick 7843,
and the port's ships waited on (`World::rebuilt_from`).

**A passenger killed after its ship is rebuilt stays in the set (2026-12-22)** **[sure]**. The new
ship holds a copy of the load goal with its set, but the passenger's clone names the old ship until
the tick's swaps, and the old ship's kill left it no goal. So slot 19 (00613992), which looks for
the load goal in the queue of the ship the clone names (`+0x1ec`, 006139ac), finds none and takes
nothing out: the new ship waits for the dead passenger. In the sea game of seed 843, at tick 8,937,
an upgrade rebuilt a transport and its only passenger was killed later in the same tick; NeoEE's
ship sailed on and the port's ended its path (`World::dead_still_awaited`).

#### 5.2.3 The load on a list (2026-12-03, `port/transports2`) **[sure unless marked]**

Read from the disassembly of 004b9446, 0060a1fe, 00613080, 00613277, 00613d6c, 0047f666,
00614939, 00608d6b, 00605699 and 004ea51e; ported in `game::group_load`.

**The list.** `EEMLoadTransport::Execute` takes the transport (`LookUpObjectById_0053b889` of
`+0x10`, alive with hit points), requires the sender's selection to have a leader
(`GetGroupLeader_004039d7` on `player+0x9bc`) and the transport to be of a transport kind
(`IsTransportContainerKind_00404b37`); without any of these it does nothing, a named passenger's
load too (mixed game 1102, tick 13,149: NeoEE's leader test answered none for a load that named a
citizen, which went on exploring, and the port took it aboard; `World::apply` asks since
2026-12-22). Then it lists the passengers: with `+0x14` −1, every unit of
the selection but the transport, by index in the selection's vector (no sort); else the named
one. Slot 63 (0060a1fe) moves, in order, every unit that takes no commands
(`+0x335`: one a trigger froze), with the plague (`+0x250` bit 0, 0060a27d, the affliction bits of `notes/calamities.md` 5.1; bit 4 is
asked too, but no calamity sets it), contained (`+0x1d8`), on no tile or on deep water (tile
`+4` = 1), or refused by slot 60 to a second list, the rest.

**The set.** Into an order goal (`+0x1ec`) that is already a load goal (type 7), the list is
added as it stands (`AddLoadUnits_00613277`: each not in the set appended, counted). Otherwise
the goal's constructor (00613080) is handed the list by address: it sorts it in place by unit
id (`FinalInsertionSort_Stride4_00613d6c`, its insertion sort `InsertionSortByField24_0047f666`
comparing `u+0x24`), removes repeats (`std::unique` 00415102, erase 004d043b) and adds it, so the
set is in ascending id order, and the clones are handed out in that order after the
transport's goal and action. The rendezvous (00614939, slot 56) then reads the set: the ship its
first (lowest id) passenger's area and tile (5.2.2); the helicopter (00604e75) and the land
transport the passenger slot 55 picks (`PickNearestPassenger_00608d6b`: integer squared tile
distance to the transport's tile, `IntPointSquaredDistanceFloat_0041210d`, strictly less, so the
first of equals in set order); the base the transport's tile.

**The land transport's point** (00605699): not a path but the line of tiles from the
transport's tile to that passenger's (`TraceTilesAlongLine_004ea51e` with step 1.0, ported in
`game::behavior::forests`), `n` tiles; the index is `n · v_t / (v_p + v_t)` with the classes'
own speeds (`class+0x430`), computed on the x87 stack (`fild n; fmul v_t; fld v_p; fadd v_t;
fdivp`), stored as `f32`, rounded by `fistp` and taken one down when the rounded value is above
it (the floor). A passenger with no speed gives `n`, past the vector's end **[the original reads
it; the port keeps the last tile]**. The tile goes through `FindUnloadTile_00608e7f` as both.
The port used the straight segment between the two positions at the same share.

**The rest** walk (004b9671..004b9772) to the passengers' tile (or, with nobody to carry, the
transport's `+0x1c/+0x20`) as a corner: for each movement kind 1 to 4 a new active group of
those of that kind with its own short line, kept to the members that can move
(`KeepMobileUnitsInGroup_005dee09`), the player's location goal with no-engage and facing 0 not
required (`EEUGLocation_00614ce6(point, 1, 1, 0, 0, 0, 0)`), keeping no formation
(`SetGoal_005dd436(goal, 0)`), action 8000, dispatched. No draw. Then the player's slot 35
(`+0x8c`) with the transport, the interface's acknowledgement.

The port's selection's load arrives as `Action::Member`s of order 0x67, the transport among
them, the last running the order on the list; a named passenger is a list of one, taken
without asking the port's selection for a leader **[port]**. The port's own direct loads (the
computer players', the triggers') are taken only for a passenger the transport may carry
**[port]**. The reach (`ComputeLoadRange` 006148d4) is made from the set's first passenger and
kept on the goal (`Target::Load`'s `reach`), which every passenger's loadable test reads.

### 5.3 Carried

Passengers are off the map at −10000 and do nothing **[sure]**; they do not move with the
transport, and their position is set when they leave. When the transport is killed,
`EEComplexUnit::Kill` (005ed43f) calls `FUN_005eb000`, which kills every occupant through slot
24 without an animation and records the deaths **[sure]**. It records them itself, as the
unanimated kill skips the statistic: each occupant whose object is not 0xdf counts as a building
(unit classes 2, 19, 24, 25, 29) or a unit lost to its owner (`RecordKillStatistic_0055dbcf`
1 or 4), and nobody is credited (`World::sink`) **[sure]**; the pair test `FUN_00546478` and the
per-kind rows 13 to 15 it lowers are not kept **[gap]**. A passenger killed aboard leaves the
transport's list and gives its room back (`DropOccupant_005ee9e3`): in the port, `kill` clears
its link and the room is derived from the passengers **[sure]**. A passenger of a class that
leaves an explosion object (the Mech Fury) leaves it at its container's point, since its kill
has no flags and `FUN_006238f3` reads the container's transformation and tile when `u+0x1d8` is
set, a height at or below 0 raised to 0.3 (`World::explode`) **[sure]**. The last aboard is
killed first (`FUN_0055ce7d` answers the occupant list's back).

### 5.4 Unloading **[sure unless marked]**

`EEMUnloadTransport` (0x68, 17 bytes): `+0x10` a word `Execute` does not read, `+0x14` x and
`+0x18` y, whole tiles as `u32` **[likely: x first, as the goal's `+0x34/+0x38` mirror the
unit's `+0x1c/+0x20`]**. `Execute` (004bf756) builds the sender's selection into up to four
movement groups (`BuildFromSelection_005dd18b` kinds 1..4). A group holding a transport with
occupants gets an `EEUGUnloadTransport` goal (type 8, 0x40 bytes, `FUN_00615a1f`) for its
leader, if slot 61 `CanUnloadAt` (00615cbc) accepts the point, and action 12001; any other group
just moves to the point (a location goal, 8000) with a minimap flare. An unload
goal that comes up from the queue (slot 21, `EEUGUnloadTransport::Activate` 00615e6a) enters
PrepareToMove only when the transport is its own and holds somebody (00615e93..00615e9a); an empty
one stays in the action it was in, with the goal at the head **[sure: a ship given the same unload
four times stays Idle after the first, `cargo oracle hunt` seed 40009, tick 6,319]**.

`CanUnloadAt` (slot 61): base 0060a15b, a map tile whose terrain kind is not 9 and that is not on
the map's edge lines; land 00605844 also the transport's own area; naval 0060766b also a tile not
of kind 1 or 9 with area records at both ends. The goal (`+0x20` transport, `+0x34/+0x38` the
point, `+0x3c` = unload_range², `+0x24..+0x30` two approach points from slot 57, `FUN_00615cf5`)
is activated (00615e6a) with action 8000: the transport walks there. Slot 57 **[sure, read from
the binary's vtables: Ghidra made no functions of the first two]**: the land transport's and the
helicopter's (00608e52) copy the point to all three outputs, so it stands; the Fortress's
(00601dd6) copies the Fortress's own tile, so a Fortress lets its passengers out around itself;
the ship's (00607410) picks a shore tile on the line toward the point (not ported **[gap]**).
ContainerInRange for this goal (`PointInUnloadRange_00615c87`) measures from the transport's
tile to the point in whole tiles, squared in integers, against `+0x3c` (the float
`unload_range²`), so a transport unloads as soon as its tile is that close. `transport.tai`: in
PrepareToMove, GetNextMoveWaypoint and ReacquireGoal, `allof(GoalIsUnloadTransport,
ContainerInRange)` goes to UnloadTransport; ReacquireGoal otherwise moves again while it can
(CanIMove, 5.2.2), else Idle. UnloadTransport then goes Idle.

The goal's own hooks, read from the binary's vtable at 0x831f5c (Ghidra made no functions of
them): slot 25, `EvaluateCondition` (00615fc4), answers 12001 GoalIsUnloadTransport with the
goal's type being 8 and 12002 ContainerInRange as above, and passes every other id to the base
goal's (0062871e: true only for UnitFacingNotRequired); slot 16, `EnterAction` (00615d56), calls
`UnloadAtPoint_006160b2` when the action entered is 12001; slot 10, `GetDestination`
(00615c6f), is the point's tile centre (`TileCentrePosition_0051200b`); slot 2 (00615aa4) is the water point
`+0x24`'s centre, which every transport's PrepareToMove (006222a8, and the helicopter's own,
`EEUCHelicopterTransport::EnterAction` 0060510f) makes for: a ship sails to the water beside the
shore, not to the unload point (the port steered for that until 2026-12-22; oracle seed 40004,
tick 2500); slot 12 (0061614c) answers 8000; slot 28 (0061609f), the validity test, holds
while the goal has its transport. In the port a scripted transport holds the goal
(`Target::Unload`, save tag 15) and runs `Transport.tai` (`game::behavior::unloads`); an
unscripted one keeps the port's own `Ferry::Unloading`. Loading is still the port's own
(`Ferry::Meeting`): the transport walks to the rendezvous under a location goal rather than an
`EEUGLoadTransport` **[port]**.

The unload itself (`FUN_006160b2` → slot 64, 0060a2ed → `FUN_005eeae8`): occupants last to
first; a dead one is dropped (`FUN_005ee9e3`, its room given back); a living one is placed by
the free-spot search (`FUN_0062e201`, 5.6) round the point within `round(unload_range)` (the
class's `+0x4ac`, else stats `+0x9c`), size 1, from the tile itself, unchecked for the siege
towers (objects 103 and 308, `FUN_0060a2ed`) **[sure]**. `EEMImmediateCargoUnload`'s one
passenger (`FUN_005eeeb8`) searches round the holder's own tile and footprint side (`+0x58c`),
unchecked when the holder is in unit set 99 (`FamilySetContains_0052bfa4` on
`FUN_00492969(99)`) **[likely: the set at position 99]**, related areas allowed for a holder
on water (`+0x5d4` bit 2) **[sure]**. A placed
occupant (`UnloadOccupant_005eed30`) gets the transform, is activated, goes Idle 5000, loses
`+0x1d8`, and gives back its population to the room. One that cannot be placed stays aboard.
The search's transform holds the ground's height at the point (`PointWithTerrainHeight_004c0201`,
from 0062e54b) whatever the unit is, so a mech that flies (Ares, Ares II and Apollo, the only
helicopter classes that fit a transport or a Fortress) stands on the ground as it lands and climbs
from there to its cruise altitude **[sure: measured, epoch 13's landing at tick 10,969]**.
Sound 0x184 plays when the count changed.

**Landing** **[sure]** (2026-12-12, `UnloadOccupants_005eeae8`, `UnloadOccupant_005eed30`). The
occupants are asked from the last boarded to the first: each is let out only if the class's slot
59 agrees (a Fortress counts its owner's population cap afresh for each), within the class's
unload range, or the stats' range (`+0x9c`) for a holder that is no transport. A computer player's
citizen or fishing boat first loses its holder (`+0x1d8`); then every unit but a computer player's
flier enters Idle again, and the holder goes after it. So a soldier's head goal comes off the
queue a second time, landing: ordered to board and then to make two moves, it makes only the
second. An airplane a person launches is set out the same way (`LaunchNextAirplane_0060147b`
unloads it before it reads any goal, 2026-12-20): with one goal of its own and no command at the
airport it has none left and goes back inside. A person's citizen with goals queued keeps them, its completed load still at the head, and
stands idle; a computer player's goes on to the next.

### 5.5 Gaps

The Fortress's own overrides (`EEUCFortress::CanUnloadAt` 00601e7d) and whether it has its own
rendezvous; what conversion does to passengers; the computer players'
transport use **[gap]**.

### 5.4.1 The ship's unload approach and the reach test **[sure unless marked]**

Read from the disassembly; ported in `game::unload_approach`. The unload goal's constructor
(00615a1f) sends its point through class slot 57 (`FUN_00615cf5`) whenever the transport has
occupants and slot 61 accepts the point: `slot57(transport, &point, &+0x24, &+0x2c, &out)`, and
the point becomes `out`. Activation (00615e6a) asks again only for a transport whose player is
not human (slot 29) and whose first occupant (the occupant list at `+0x6c`, element 0) is of
unit class 6 or 0x16. An order activated as it is made gets the same points again, so the port asks
once; a goal that waited (0048cc10, behind a load) is asked again from the point it holds, not from
the one ordered, and from where the ship is by then.
A unit rebuilt in a new class by an upgrade has its goals cloned into the new unit
(`EEComplexUnit::CopyFrom` 005e979b): an unload goal is first given the new unit and its class's
reach (`FUN_00615f99`, only for the same owner), and its clone (slot 4, 00615abc) goes through the
constructor, so with the passengers already handed over (`FUN_00638b72`) the point is asked
again, from where the ship is, out of the old goal's point, whether or not auto waypoints stand
before it (`World::unload_goals_copied`; mixed game 5055: upgraded at 7,512, parted at 7,744).

**The ship's slot 57** (00607410, `r² = (class+0x4ac)²` stored as `f32`):
1. The water point `+0x24` = `FUN_00609869(transport, from = its tile, to = the point,
   target = the point, water = 1)`.
2. The shore tile `+0x2c` = `PickShoreTileNear_00609523(transport, the water point, toward =
   the point, out = +0x2c as it was)`.
3. When `dx² + dy²` (integers, `IntPointSquaredDistanceFloat_0041210d`) from the water point to
   the point is below `r²` and the reach test (below, with no transport) of the first occupant
   holds for the point, it is asked again and the point stays (else the shore tile).
4. Otherwise the line from the shore tile to the point (`RasterizeTileLine_0063379d` with the
   ends, not thin) is walked while each tile is within `r²` of the water point (`>` stops),
   unblocked for the transport (`GetTileBlockers_00629759`, its player and object) and passes
   the reach test; the unload point is the last tile accepted, the line's first when none.

**`FUN_00609869`** (`unit, from, to, target, water, out`): `out = (0, 0)`; the body `b` of
`from` (`GetAreaBodyId_00425f9f(from, 1)`, the path region's `+0x84`). In one area: with `b = 0`,
`to` itself; else the candidates are the area's tiles of body `b` (slot 12). In two areas: with
`b = 0`, `to`; when the target's area lists tiles of body `b`, `FUN_00609c7b`; else the
transport's area's tiles of `b`, next to the target's area when the two areas touch (the matrix
`DAT_00917cc4`), else next to its own. **Candidates** are walked from the last: each next to the
area goes to `FUN_0060979a` (on the map; with `water` the transport must be of unit class 0x12
and the tile deep water or shallows; unblocked; taken when its squared distance to the target is
`<=` the best or the best is still 0, so the last of equals wins); when the list holds `from`,
`FUN_006096df` then takes `from` itself if it passes the same tests and lies within 25 (squared,
`<`).

**`FUN_00609c7b`**: `out = (-10000, -10000)`; nothing without `from`'s area. With `b ≠ 0` and the
target's area land: its tiles of body `b` (or, when none and the areas touch, the transport's
area's), next to the target's area; else with the target's body `b'`: `b' ≠ 0` and the
transport's area land, the target's area's tiles of `b'` next to the target's area; `b' = 0` and
the transport's area land, the transport's area's tiles next to the target's area (slot 11);
the transport's area not land, the target's area's tiles next to the transport's area. The same
walk; with candidates and none taken, the list's first tile.

**`PickShoreTileNear_00609523`**: shallows: the water point; deep water: of its ring
(`GetRingTiles_00608fc8`: `(x, y+1), (x, y-1), (x+1, y), (x-1, y), (x-1, y+1), (x+1, y+1),
(x+1, y-1), (x-1, y-1)`), the tiles not deep water nor cliff, next to the water point's area,
unblocked, with no wall between (`IsLineOfFireClearToLocation_00637d65`), the last of the
nearest to the point (`<=`), else the water point; a cliff: the transport's tile; else `out`
unchanged.

**The continent records' tile lists** (`EEAIContinent+0x68`), read by slot 11
(`GetTilesNextToArea_004218cb(area, out)`: appends, from the last tile, those next to `area`,
all for 0) and slot 12 (`004220cb(id, out)` → slot 13 `CollectTilesNextToAreas_00421946` with
`{id}`: clears `out`; for a zero id the whole list first to last; else from the last tile, those
whose path region's body `+0x84` is the id, or with no body, in a land area and with a
neighbour on the grid of that body). The list is not the flood's tiles: `BuildShoreLists_004235f0`
fills it from the manager's shore list (`+0x1c`: water tiles, deep or shallow, outside edge
areas, with a neighbour not water nor cliff, `FUN_004282b8`): each such tile on its own area's
list, and for a water area's tile, each neighbouring land tile that is not shallows
(`FUN_00422fa3`) and the water tile itself on that land area's list. Each list is then sorted
(`FUN_00417aa4`: `y` ascending, then `x` descending) and made unique (`0042217c`), so the port
derives it from the map.

**The reach test** (`FUN_006092f3(class; transport or none, occupant, water point, shore tile,
point)`), also condition 12002 ContainerInRange of the unload goal for every transport kind,
after `PointInUnloadRange_00615c87` and with occupants (`EEUGUnloadTransport::EvaluateCondition`
00615fc4): with the water point and the point in one area (`GetTileAreaId_00412f4c`), the
occupant is set (`MoveToVector_005f033a`) on the shore tile's centre, or the transport's own tile
for unit classes 0x10 and 0x1d, and `PathTileDistanceToPoint_00635924` (asked twice) gives the
truncated distance when a path of at most 16 expansions (`FindBoundedPath_004a189c`, in the box
round both ends widened by half its larger side, at least 1) reaches the point, else 10000
(asked with mode 11, so no class gets the sea's modifier, which `FindBoundedPath` makes for mode 2
alone at 004a1932: the default prices and passability, and with the walls' modifier a plain 10 or
14 a step, 004148b9); the
test holds when its square (`f32`) is below `r²`. Across areas, the squared distance between the
shore tile's centre (`TileCentrePosition_0051200b`, with the ground's height) and the
transport's body (`FUN_0060a86b`, `+0x13c/+0x14c/+0x15c`), or with no transport the water
point's centre (`GE3DPoint::DistanceToSquared`), must be below `r²`, and that plus the path's
square too. The occupant goes back to −10000 after each ask. The siege towers' path
(objects 0x67, 0x134: `EEAIBPGModifierWallsDoNotBlock` 00413f4b) passes every wall piece on a tile
(class `+0x612`), and any other object that lets the passenger by, so a tower sets its men down
past a wall (`World::path_distance`'s `over_walls`). The port's bounded machine is the one
`BoundedLocalPathSearch_004a24e1` uses **[likely: the same machine, `+0xbc`]**. The port keeps each
passenger's place in the occupant list (`Unit::boarded`) for the first occupant.

### 5.6 The free-spot search **[sure unless marked]**

`FUN_0062e201(orientation, unit, class, x, y, size, rings, unchecked, own_tile, sorted,
related, out transformation, point)` finds where a unit taken off the map comes back down:
transports' unloads (5.4) and Teleport and Time Warp (`notes/calamities.md`). Ported in
`game::free_spot`, the fit test in `game::behavior::approach` (`room_on`).

- **Rings.** From ring 0 when `own_tile` is set, else ring 1, to `rings` inclusive, stopping at
  the first spot. A ring (`EEGetRingTiles` 00635b6e) is ring 0's centre alone, or the ring round
  the square of side `size − 2 + 2·ring` whose low corner is `(x − ring + 1, y − ring + 1)`: its
  side tiles then its corners (`EEGetSquareRingOfSize_00630c3b`, `EEGetCornerTiles` 00631425,
  whose flag, `unchecked` here, leaves a corner between two walls in when set). Twelve tiles (a
  two-tile footprint's first ring) are taken in the order 4, 6, 10, 1, 3, 11, 7, 5, 9, 2, 0, 8,
  round from the tile below the footprint's corner; eight (a one-tile footprint's first ring)
  get the centre appended and are taken as 8, 2, 6, 1, 7, 3, 5, 0, 4: the centre first, then
  round from the tile below it. So ring 1 of a one-tile search tries the centre too. Any other
  count keeps the order. Tiles off the map or on its four edge lines are then dropped
  (`FUN_00635aed`, `RTSMap::IsTileOnDiagonalEdge_0063a412`). The `sorted` variant takes
  `EEGetSortedRingTiles` (0062c443) and faces the unit toward the orientation's point (5.6.1).
- **Candidates.** A tile whose terrain kind the class passes (`class+0x5d6`), off the four edge
  lines, with an area record, the centre's area having one too, and the same area or, for a
  class on water (`+0x5d4` bit 2) or with `related`, an area the touching matrix marks.
- **Walls.** With `unchecked` clear and more than one ring, a tile from which a wall stands in
  the way to the centre (or the `point` argument's tile, `FUN_006310b7`, when given) is passed
  over: `IsLineOfFireClearToLocation_00637d65` in its walls-only mode, which lists the thin line
  without its ends (`RasterizeTileLine` with flags 0 and 1); each tile blocks when it lists a
  wall (`+0x612`) whose slot 18 with no mover refuses passage and its lowest corner plus 1.0 is
  above the start tile's lowest corner (`FUN_00637c09`); a diagonal step blocks only when both
  tiles beside it block, and the last step onto the end is tested only that way.
- **Room** (`FUN_0062bfca`, `notes/citizens.md` 6.5). Measured from the tile itself when
  `own_tile` is set (its offset table's row `(0, 0)`, `floor(1/r)²` points from `(r/2, r/2)`
  stepping `r` up the tile), else from the centre with the footprint's size. The search's flag
  goes on to `FUN_0062a886`, where it squares every row's count but the size exceptions and the
  default. A class of radius 0 has no point (`1/0` rounds to the integer indefinite), so it
  never finds room. Objects that neither block (`+0x600`) nor are path obstacles (`+0x606`)
  leave room, so such units may come down on one point.
- **Out.** The transformation's translation is the point; its yaw is π (or the angle to the
  orientation's point for `sorted`), its height the class's flags `+0x5f3`/`+0x5f4` derive
  (`FUN_0051216a`, `FUN_00512257`). A passenger set down (005eed30) and a caster Teleport brings
  back (004ac2d8) are committed with it whole, so they face π (`exit_spot::PLAIN_YAW`); Time
  Warp puts back the yaw it took (004acc75). A Fortress's search starts at its footprint's low
  corner, the tile it keeps at `+0x1c`, `+0x20` (`World::holder_tile`).

#### 5.6.1 A trained unit's way out (2026-11-28, `port/pathareas7`) **[sure unless marked]**

Read from the disassembly of `UpdateProduction_00624df8` (00624f66..0062509e) and
`FindPlacementNearBuilding_0062e1cf` (which pushes its eleven arguments on with `unit` 0 and
`own_tile` 0). A land class (`+0x5d4` bit 2 clear) comes out through `FUN_0062e201` with no
unit, the class from the global table, the building's tile and tile size as the centre and
size, `rings` 1 when the owner answers `IsHuman` (slot 29) and 5 otherwise, `unchecked` the
negation of that answer, `related` 0, and `sorted` set when the building's goal queue (2 for a
class of family 16 from any building but object 0x41, else 1; `FUN_005e154f`) holds a goal,
whose destination (slot 10) the rings are sorted toward. An airport (object 0x42) takes its
point from the goal's unit instead (`+0x30`, slot 0x5c). A ship goes through
`FindExitPointAroundFootprint_0062d91e` (`game::ship_exit`); its way out may touch neither half
of the shore list (2.3: the water beside land, and the land beside a water body's shore), so it
crosses no beach. The port asked for the water half alone until 2026-12-22, and a computer
player's ship came out beside the land where the original's went round (hunted game 003, tick
1472). No spot: the item waits 5000 ms (`notes/economy.md` 4.3). So a person's building
whose first ring is full trains nothing until it clears, and nothing comes out on the
building's own tiles, whose tile lists refuse every mover.

`EEGetSortedRingTiles` (0062c443) lists ring 0 as the centre, or the side tiles and then the
corners (`EEGetSquareRingOfSize_00630c3b`, `EEGetCornerTiles` 00631425, the walls flag as the
plain variant's), with no reordering and no edge filter, truncates the point to integers
(`FUN_006393d3`, `ftol` twice) and sorts with `FinalInsertionSort_Stride8_006394e7`, which despite
its name is the library's whole sort: above sixteen elements it calls the partitioning loop
0063a8c9 (partition 0063b521, heap 0063b490) before the closing insertion pass, all with
`LessByTileDistance_006290d7` (integer squared distance from the point, strictly less). So tiles
as near keep their order in a ring of up to sixteen (a footprint of three or less at ring 1) and
not in a longer one (`game::stl_sort::sort`). The port ran the closing pass alone until
2026-12-21, from the name; `behavior::ranged` already had the whole sort for the same function. A
null unit in `FUN_0062bfca` asks no group claim and is no object on the tile; an object's slot
18 sees no mover, so a closed gate refuses it (`free_spot::NO_MOVER`).

Ported in `game::exit_spot` (`World::exit_spot`, from `place_beside`). **[port]** The rally's
destination is the tile the port keeps, so the facing is measured to its centre; queue 2 and the
airport's goals are not kept for this, so those units come out unsorted, facing π; ships keep the
port's tile ring **[gap]**.

---

### 5.7 Passengers let out at a tenth; a replaced transport (2026-12-03, `port/transports3`) **[sure unless marked]**

Read from the disassembly. `EEUnit::TakeDamage` (006172bc), after the chain forwarding, the
scenario hold, the dead's return and the morale and calamity changes to the blow, takes the
class's maximum hit points (stats `+0x144`) times the float at `008254f0` (0.1f, so a little
over a tenth) on the stack (`fild`, `fmul dword`, unrounded) and, when the hit points are above
it and the hit points less the blow (an integer, which may be negative) are at or below it,
calls the unit's class slot 35 (`+0x8c`) with the unit (617462). Then the owner's hit hook
(slot 33) and the rest. Slot 35 does nothing for `EEUnitClass` (0054a4c7, `ret 4`) and
`EEUCTransport` (006048ab), so for the ship and the helicopter; the vtables of
`EEUCLandTransport` (0x832ad8) and `EEUCFortress` (0x8327c0) both hold `UnloadAllOccupants`
(006058a0). That copies the occupant list (`u+0x70`, nulls skipped, in list order, which is
boarding order) and calls `FUN_005eeeb8` (`TryUnloadOccupant`) on the holder for each: the
class's slot 59 may refuse (the Fortress past its owner's population cap), a dead occupant is
dropped (`FUN_005ee9e3`), and a living one is set down by the free-spot search round the
holder's own tile within `round(unload_range)` (5.4), or stays aboard when there is no room.
No alert and no sound: `EEMImmediateCargoUnload` (004b77fa) raises its alert itself on a
refusal. Ported in `game::unload_all`, called from `World::harm_by`.

**A replaced transport's unload goal** (`EEUGUnloadTransport::ReplaceUnit` 00616052, goal slot
27, asked for each pair at the tick's end by `ApplyUnitReplacements_00547025`, see
`game::unit_swaps`): when the goal's transport (`+0x20`, the unit that holds the goal) is the
old unit, a new unit of the same owner takes its place (its reference counted, the old one's
released) and `+0x3c` becomes the new class's `unload_range²`; a new unit of another owner
instead sets action 5000 when the old unit still has hit points. In the port the goal names no
transport (`Target::Unload` is held by the transport itself) and the reach is read from the
holder's class whenever it is tested, so a transport upgraded in place (`World::research`
keeps the slot and changes the class) keeps its goal with the new class's reach, as the
original. Both replacements kill the old unit before the tick's end (`EEUnit::Kill` zeroes
`+0x3c`), so the other owner's branch never finds hit points **[sure]**: nothing to port.

## 6. Ships and aircraft

### 6.0 Which model a class gets **[sure]**

The class factory `EEUnitClass_cpp_0062188d` hands each class one of the physics singletons that
`CreatePhysicsModelSingletons_00547f3d` allocates. By `unit_class` (dbobjects `0x120`): the naval
model (`DAT_00919be0`, vtable 0082ce30) for 4 naval, 14 naval priest (`EEUCNavalPriest` 00607098),
18 naval transport, 21 naval building and 22 naval citizen; the helicopter model (`DAT_00919bd8`,
vtable 0082cee8) for 7 helicopter, 17 helicopter transport and 26 helicopter priest.
`EEUCTransport::EEUCTransport` 006264f9 indexes the singleton array with its argument (0 land,
2 helicopter, 4 naval). 10 submerged naval gets `EEPMSubmergedNaval`.

Slots read from the vtables in the binary **[sure]**. Naval overrides 1, 2, 3, 4, 6, 10, 12,
16, 17, 19, 20, 21 and keeps the base 7 (turn), 8 (speed) and 9 (speed state). Helicopter
overrides 1, 2, 3, 4, 9, 12, 14 to 17, 19, 20, 22, 23 and keeps the base 6 (pitch), 7, 8 and
**21** (`EEPhysicsModel::ResolveStaticCollision` 00549ff3, the diamond clip only).

The building model (`EEPMBuilding`, `DAT_00919bf0`, vtable 0082ccc0) is for 2 and 19 buildings, 25
the gate (006264a3) and 29 the fortress (`EEUCTransport` with index 8); the building class 24 is on
the land model. Its step, turn, stops and turn to a facing (slots 1, 4, 19, 20, 17 and 2) are a bare
return (0054a4c7): only the collapse (slot 12, 0054bf34) moves a building, so a tower keeps its
facing whatever it shoots at **[sure]**. The port turned one as a land unit until 2026-12-22, which
moved its muzzle and its shells' course (hunt seeds 50001 at tick 4720 and 10002 at 10276;
`game::physics::stands`). Its slot 18 does nothing either, so a building takes no collision step
(mixed game 5013, tick 2,088).

### 6.1 Ships

**The step** (`EEPMNaval::UpdateMovement` 0054eb00) **[sure]**. Same order as land (§1.3): with
waypoints, the 2D distance `d` (zero under 0.05), the base turn controller (slot 7, §1.5), the
base speed controller (slots 8 and 9, §1.4), translate by `speed·dt` along the facing, then the
naval collision (slot 21). Differences from land:

- no `GetMeshZ` and no terrain pitch or roll: the proposed point's height is set to 0 and the
  orientation is yaw only; if the collision refuses the step the yaw is re-applied;
- the arrival test is `EEUCNaval::IsAtWaypoint` 00606578 (below), on the distance measured
  before the step;
- afterwards slot 2 (`EEPMNaval::virtual_2` 0054ecf5) **bobs** the hull: a phase at unit `+0x220`
  advances by `π/2000` per game millisecond (`DAT_0082d090`, one cycle per 4 s) and wraps past
  π; with `f = (sin(phase) + 1)/2`, the pitch is `(f − 0.5)·class+0x490` and the height
  `−class+0x48c·f`. Height and orientation only **[sure]**; the two class fields
  are dbobjects `bob_height` (0x358) and `bob_pitch_degrees` times one degree. Every naval
  physics action ends in it: `UpdateMovement` (with a waypoint), `TurnTowardTarget` 0054ee13,
  `UpdateStop` 00550008 and `TurnToFacing` 005501e0 **[sure]**. Ported as `crate::hull`. The
  action before it commits a level orientation; the bob reads the yaw back from the
  transformation (`UMArcTan2(−m01, m11)`) and sets it again with the new pitch, and a ship at
  rest first goes through slot 17 (`EEPMNaval::RemoveBob` 0054ff76, from
  `DispatchStationaryOrMoving_005488d1` and `UpdateStop`), which reads it through the old pitch
  and sets it level. Through the engine's tables the yaw read back is seldom the yaw set, so a
  ship's yaw passes through them once more a tick under way and twice a tick at rest **[sure]**.

A file's transformation may be one the tables never made (the editor writes such ones), and then
no yaw reads its heading back: the port keeps that heading until the unit's transformation is
written again (`World::restore_read_heading`, `World::held_heading`). In `liveprep-two` a unit
standing so from the file turned a hair apart at tick 2,329, and stood on another tile by 2,543.

The slope rule of the speed state (§1.4) is in the base slot 9 and so applies to ships too, but
ships have no terrain pitch, so it never slows them **[likely]**.

**Arrival** (`EEUCNaval::IsAtWaypoint` 00606578) **[sure]**: arrived when the order code is 8 or
`d ≤ 0.05`; otherwise only on the waypoint's tile, and then when `d ≤` the current collision
radius `+0x244` (the inner collision sphere, class `+0x474`, set by `EEComplexUnit::Initialize_005ed24b`).
On the last waypoint with that radius under 2, the tile test is not enough unless the unit's
goal queue 0 (`GetGoalQueue_005f3473(0)`) holds two goals or more and the head goal's type
(`+0x1f0` byte 5) is 1, a location (no exploration exception for ships) **[sure, read
2026-11-28; `motion::leads_on`]**. A **fishing boat** (unit class 22, vtable 00833228) is on the
naval model but keeps the land default in slot 34 (006213d8, §1.6), so one exploring has arrived
as soon as it is on its last waypoint's tile **[sure: the vtable; NeoEE, work game 87010, tick
8481; `motion::step_arrival` since 2026-12-22]**.

**Collision** (`EEPMNaval::ResolveStaticCollision` 00550300) **[sure]**. Same skeleton as land's
(§3.1): the proposed tile is accepted when it is the unit's own tile, or when the class allows its
tile class, it is not on an edge line, every object on it lets the unit pass (object vtable
`+0x48`), and a diagonal tile change has a passable orthogonal corner (`FUN_0062c7c8`). Then the
base slot clips to the diamond. Against a refused tile it gives up the next waypoint when an object
it consulted stands on that waypoint's tile (order `+0x330 = 2`, `SetWaypointBlocker`, step undone),
else slides with only the y part of the step, then only the x part, else stays. Differences from
land:

- **the depth byte**: a tile whose signed byte `+0x14` is nonzero is refused when it is negative
  and unit `+0x2e0` is not 0, or positive and `+0x2e0` is 3 (`notes/world.md` §3.3 (d)); land's
  step does not test it **[sure]**. Which mode a ship holds when is in `notes/world.md` §3.3,
  ported in `game::water`; a mode 2 ship refuses only the negative byte. The port tests it in
  every step, which for a land unit (always mode 0) changes nothing;
- **no exemption for mobile units**: land lets any object that is a mobile unit (class slot 21,
  not `+0x340`) pass whatever its `+0x48` says; the naval loop asks `+0x48` only **[sure]**. Since
  mobile units' blocks flag is clear (`notes/world.md` §3.3.1), this matters only for units whose
  `+0x48` refuses for other reasons (a closed gate) **[likely]**;
- **the blocked time**: land adds the tick's milliseconds only when it slid. The naval rule adds
  `0.33 ×` the tick's milliseconds (`DAT_0082d0b0`) on **every** call that did not give up a
  waypoint, accepted steps included **[sure for the code]**. `EEPhysicsModel::ResolveCollisions`
  00549e61 resets it only while the unit is stopped, so a ship under way reaches the
  `ObstacleDetected` threshold (`uniform(0.75, 1.25) × 4000 ms`) after about 9 to 15 s of sailing
  and repaths **[likely: the periodic repath is the purpose]**;
- a slide onto a tile that is not on the grid ends the loop with the point left there, refused
  (the same in land's) **[sure; whether it can happen inside the diamond is a gap]**.

A naval transport's arrival (00607830) and a carrier's (`EEUCNavalBuilding::IsAtWaypoint`
00606c39: order code 8, `d ≤ 0.05`, or the waypoint's tile at any distance, the last waypoint's
too) are their own (`motion::transport_arrival`, `motion::carrier_arrival`) **[sure]**.

Ship path searches use `EEAIPathGoalModifierSea` (§2.4) and the class passability (tile classes 1
and 10). The head-on rule between ships (0054f84c) is in 3.2.

**Sinking** (`EEPMNaval::UpdateSinking` 0054f49b, slot 12, physics action 2 from Dying; read from
the disassembly) **[sure]**: the forward axis `(0, 1, 0)` through the held transformation gives
the yaw (`UMArcTan2(−f.x, f.y)`, stored) and the pitch (`UMArcCos(−f.z) − π/2`, on the stack).
Facing in `[−π/4, 3π/4]` with the pitch rate `+0x180` not below 0, a pitch below 0.4π
(`DAT_0082d0cc`) is driven toward it; otherwise a pitch above −0.4π toward that, by the naval
pitch controller (slot 6, 0054f6c8: the base controller's shape, but its stopping test is slot 10,
0054f7c7, `(n + 1)·n·0.5·dt²·a` with `n = T·|rate|/a` unrounded, `a` the class's angular
acceleration `+0x43c`, and the rate is held to the class's **top speed** `+0x430`). The roll is
`|pitch|·0.5` facing before −3π/4 or past π/4, `|pitch|·−0.5` between, and 0 for a model scale
(`+0x42c`) above 3. The orientation is rebuilt from yaw, pitch and roll, the rates `+0x17c`,
`+0x184` kept, and the height falls by `|pitch|·(1/π)·top speed·dt` (`DAT_0082d0a0`). A
ship's `DyingAnimationFinished` (006066a1 for warships and transports, 00606ef0, 006071af: the
same code) holds once the frame's
bounding box, through the unit's transformation composed with the frame's, scaled by `+0x174` and
put at the unit's position, tops out below 0. Ported as `crate::sinking`; the port keeps the yaw
and pitch and recomputes the roll, exact after a step. The rebuilt transformation is the one
others aim at: a unit attacking a ship as it sinks picks its spot (`FUN_0063234d`) from the aim
point with that roll (mixed game 5013, tick 4,158), so `World::placement` takes it too.
### 6.2 Airplanes

**Which classes** **[sure]**. The factory (`CreateUnitClassesFromDatabase_0062188d`) builds
`unit_class` 3 as `EEUCAirplane` on the airplane model (`DAT_00919bd4`, vtable 0082cf4c). Class 28
is also an `EEUCAirplane`, but on the singleton `DAT_00919bf8`, whose vtable 0082cbf8 has
`EEPMAirAnimal::UpdateMovement` 0054a5ae in slot 1: birds, not airplanes. The airplane vtable
overrides slots 1 (0054aa2b), 4 (`TurnTowardTarget` 0054ae53), 7 (`UpdateYaw` 0054b132), 9
(`GetSpeedChange` 0054b3df), 12 (the crash, 0054b540), 19 (`UpdateStop` 0054bc24), 22 (0054b4ea)
and 23 (0055108f); it keeps the base 5 (pitch target, 005481a6), 6 (pitch controller), 8
(speed) and 21.

**Behavior states the movement code tests** (ids from `crates/tai`): 1002 Taxi (`0x3ea`), 1008
Circle (`0x3f0`), 1009 WaitForLandingClearance (`0x3f1`), 1012/1013 Descend/ContinueToDescend
(`0x3f4`/`0x3f5`), 1014/1015 Brake/ContinueToBrake (`0x3f6`/`0x3f7`), 1022
CircleAirtrafficController (`0x3fe`) and 2012 FaceEnemyUnit (`0x7dc`). (The earlier reading here
called `0x3f4`/`0x3f5` takeoff and landing: they are the descent.)

**The step** (`EEPMAirplane::UpdateMovement` 0054aa2b) **[sure]**:

1. For a class whose `+0x28` is 2, while it sits on a moving base `+0x1d4` in Taxi or Brake,
   `FUN_0054ba1e`/`FUN_0054b25a` carry it along with that base: a carrier's airplane rolling on
   its deck (`+0x28` is the air traffic kind), ported as `carry_on_deck` in
   `game::behavior::carriers`, whose module comment gives the conditions. Nothing
   compares the new place with the old (0054bb4d, 0063854f), so an airplane whose carrier sailed
   on before it was carried comes back over several tiles at once. Such a class also scales its acceleration `+0x174` by height: half
   below ground level, `0.5 + 0.5·z/flight height` below the flight height `+0x418`, full above.
2. The orientation is rebuilt from the held angles `+0x188/+0x18c/+0x190`.
3. **Target.** With waypoints: the top waypoint at the cruise altitude `+0x210`, `d` the 3D
   distance; under 0.05 the airplane is **put on the target** and `d = 0`. Without waypoints the
   target is one tile straight ahead at the cruise altitude: the airplane **never stops**, it flies
   on.
4. Yaw by its own slot 7 (below), pitch by the base slots 5 and 6 (target pitch
   `acos(−(altitude − z)/d) − π/2`, the three-state angular controller of §1.5), roll held 0.
5. Speed by the base slot 8 with its own slot 9 (below). Translate by `speed·dt` along the full 3D
   facing.
6. During Descend (1012/1013) `z` never goes below `GetMeshZ` (0 off the map).
7. **No collision step at all**: slot 21 is not called, so no tile class, object, cliff or map
   edge test. The shown pitch (slot 22: during descent a nose-down pitch is shown as nose-up,
   at most `DAT_0082d068` = 15°) and roll (slot 23) are orientation only. `FUN_0063854f` commits.
8. Arrival is `EEUCAirplane::IsAtWaypoint` 005fd338 (below), stored in `+0x33f`.

**Steering order** (`FUN_005fd12f`, run from `EEUCAirplane::UpdateUnit` 005fe6aa) **[sure for the
code; likely for the meaning]**. Each tick the class picks one of three orders into `+0x268`:
with `r = max speed / max angular velocity` (the stats' own values, the turning radius), the
target (the top waypoint; with none, the goal's by its type: 1 and 3 the point at `+0x20`, 2 the
target's position, or a simple unit's tile centre, 9 the patrol point's, 10 slot `0x7c`'s
destination, and for any other goal or none the order is 5; `World::steering_aim`) is put, with its
height, in the airplane's frame (`MakeInverse` of `+0x130`: `+y` forward, `+x` to the right; the
height in that frame is then dropped). `+0x130` holds the pitch and roll the last step showed
(0054aa2b, 0054ae53), so a banked airplane sees a point far below it shifted to its side
(`World::placement`; the port took a level frame until 2026-12-20). If it lies within `r` of any of three
points, `(r, 0)` and `(−r, 0)` (the centres of the right and left turning circles) or `(0, −r)`
(behind), the airplane cannot reach it by turning toward it, and the order is 1 when the target is
on the right (`x ≥ 0`), else 0. Otherwise the order is 5. A change between 0 and 1 is held back
unless the countdown `+0x28c` crossed a whole second this tick or is under one second, or the state
is FaceEnemyUnit **[likely: `+0x28c` is the flight time]**; changes to and from 5 are immediate. In
Circle, WaitForLandingClearance and CircleAirtrafficController the order is not re-chosen (the two
waiting actions fly the waypoints they hold, as 0054aa2b has no case for them, with order 5 after
a waypoint is passed): Circle's
entry (`EEUCAirplane::EnterAction` 005fbba0) picks 0 or 1 by a coin toss from the synchronized
generator and keeps it, so **an airplane circles by turning at its full rate one way**, wherever
it is; it does not circle round a target point **[sure]**.

**Yaw** (`EEPMAirplane::UpdateYaw` 0054b132) **[sure]**. Order 5 is the base turn toward the
target (§1.5) at the class's full angular speed. Orders 0 and 1 ignore the target: the yaw rate
steps by `angular acceleration·dt` down (0) or up (1), held within `±min(max angular velocity,
DAT_0082d070)`, `DAT_0082d070` being 0.349 rad/s (20°/s) except in FaceEnemyUnit, and the yaw
advances by `rate·dt`. Order 1 is a positive yaw rate, a turn toward `−x` in the airplane's frame:
**it turns away from the side the target is on**, opening the distance until the target leaves the
circles. The heading error handed to the speed controller is 0.

**Speed** (`EEPMAirplane::GetSpeedChange` 0054b3df with base `UpdateSpeed` 0054858e) **[sure]**.
Outside Taxi, Descend and Brake the state is always "accelerate": an airplane does not brake for
turns or for the end of its path. Accelerating is `speed + acceleration·dt` up to the maximum; only
on the last waypoint, and only while that sum is still within the maximum, the speed is cut to `d`
(a number of tiles used as tiles per second). An airplane already at top speed therefore keeps it
to the end. Taxi on a non-carrier class uses the base rules (§1.4); in Descend and Brake with few
waypoints left (3 for a carrier class, 6 otherwise) the speed holds near `0.75 ×` the maximum plus
the base's speed: it speeds up at or below that and slows above it (0054b4ac; ported 2026-12-20 as
`World::flight_throttle`; before, the port's airplanes always sped up, so they landed and braked at
full speed). **There is no stall speed in the movement code**; the least speed in flight is
what the last-waypoint cut leaves, about 0.5 tiles/s at arrival.

**Turning radius** **[sure]**. In flight the yaw rate is at most the class's maximum angular
velocity (order 5) or 0.349 rad/s (orders 0 and 1), so the tightest circle is `speed / rate`. The
straight-line waypoints below are spaced a turning diameter apart.

**Cruise altitude** **[sure for the code; likely for the meaning]**. The target height is `+0x210`
throughout. `EEUCAirplane::GetAltitudeAt` 005fb3b7 (`crate::airplane`) differs from the
helicopter's (§6.3) in three ways. The height added to each vertex is not the class's flight
height but the point's own height above its tile's lowest corner (`RTSTile+0x10`), or its whole
height when that corner is below sea level; the start is the point's height; and there is no
floor, only the ceiling 12 (`DAT_00831650`), so a runway waypoint brings the airplane down to
it. The tiles in the way depend on the steering order `+0x268`: order 5, the tile line from the
airplane's tile to the point's; orders 0 and 1, every tile within `2 + r` (`DAT_00831658`) of the
turning circle's centre (`FUN_00635288`), the centre being the position plus the transformation's
x column times `r = top speed / angular speed`, `+r` for order 0 and `−r` for order 1. The
transformation then holds the shown pitch and roll of the last step (slots 22 and 23).
Pitch only climbs or descends toward the altitude; at it the airplane is level and its ground
step is the full `speed·dt`.

**Waypoint heights** **[sure]**. `AddFlightWaypoint_0061d72c` stores a waypoint's `z` as its
tile's lowest corner plus the height asked for, or the height alone over a corner below sea
level; asked not to fall back, a point off the map adds nothing. `PlanStraightFlight_00621277`
asks the flight height (`class+0x418`) for every point (and the end point's own height only for
a flight shorter than 0.01). Takeoff asks 0.1 (`DAT_0083165c`) on the ground run and 0.75 of the
flight height (`DAT_008257b0`) at the climb point; Land asks the flight height to the glide
point, half of it (`DAT_00824ad0`) one step past the approach, 0.15 (`DAT_00825504`) at the
approach, and 0.1 on the runway.

**When the cruise altitude is taken** **[sure]**: by Takeoff's entry (toward the ground run,
order 5), HoldingPattern's (toward the airport, after its coin sets order 0 or 1), Land's and
RecalculateLanding's (order 5), Circle's (over the airplane's own position, after its coin), all
in `EEUCAirplane::EnterAction` 005fbba0; and on every tile change with a waypoint
(`MoveToPoint_005f0252`, `CommitTransformation_005f043b`), with the order the tick chose.

**Pitch** **[sure]**. The airplane keeps the base slot 5 (`EEPhysicsModel::GetTargetPitch`
005481a6): it reads the current pitch back from the orientation's forward column,
`UMArcCos(−sin pitch) − π/2` (stored), keeps it with no rate when `d` is 0, and otherwise steers
it with the pitch controller (slot 6, §6.3) toward `UMArcCos(−(altitude − z)/d) − π/2`. With no
waypoint the target is one tile along the held facing at the cruise altitude.

**The landing's glide** (`FUN_005fd69d` +y, `FUN_005fd966` −y, `FUN_005fd3d6` +x, `FUN_005fdc2e`
−x) **[sure]**. Along the runway's axis from the airport's point `a`, the way `s = ±1` it runs:
`r` is `top speed / angular speed` rounded up, `step = 1.5·r` (`DAT_00827584`) and
`glide = step / UMTan(30°) + step` (`DAT_00831654`). When the airplane lies within the squared
distance `2.5·r` (`DAT_00827940`; a squared distance against a length) of the axis point
`a + 7s − glide`, it first flies straight to the approach `a + 7s`. Then it flies straight to the
glide point, `a + 7 + glide` on the positive layouts and `a − 7 − glide` on the negative ones
(so the test point is beyond the airport on the positive layouts and the glide point itself on
the negative ones), and adds `a + 7s + s·step`, the approach, and `a + 3s`, `a + s` and `a`.
The airport becomes the goal (an `EEUGLocation` at the airport's point and its tile's lowest
corner), the head goal kept only for an exploration.

**Arrival** (`EEUCAirplane::IsAtWaypoint` 005fd338) **[sure]**: within 0.5 tiles of the waypoint
measured flat (squared 2D distance from the committed position `< DAT_00825450` = 0.25). In Brake
on the last waypoint, for a non-carrier class, `d < 0.05` instead.

**Paths** (`EEUnitClass_cpp_00621277`) **[sure for the code; likely for its use]**. Airplanes do
not search tiles. A flight from one point to another is cut by `GE3DPoint::InterpolateTo` asked
for points every `s = 2·max speed / max angular velocity` along the straight line (strictly short
of the end) plus the end point; as it scales the unit direction by `s` and then also steps the
line's parameter by `s` (`lle` 10026113), the points lie `s²` apart **[sure]**. Every one but
the start becomes a waypoint at the flight height
(`EEUnitClass_cpp_0061d72c`). A flight shorter than 0.01 tiles is the end point alone. Water,
cliffs, forests and buildings neither bend the line nor stop the step. Which orders build their
waypoints this way beyond the return to an airport (below) was not traced **[gap]**. The points
are kept as they are computed (`PushWaypoint` 005e8bac): none moved to its tile's centre, two in
one tile both kept, no bound on how many, and those of an airplane or an air animal kept off the
map too, at heights over the map's nearest tile. The port flew from tile centre to tile centre
until 2026-12-20; NeoEE's neoee-29 parts from it there at tick 518, two eagles bound off the map.
It now keeps the points (`game::flight_path`, `Unit::waypoint_points`; a save holds them since
version 269).

**Takeoff and landing** are behavior that lays out waypoints (`notes/actions.md` §11.1)
**[sure unless marked]**. HoldingPattern (`0x3f2`, 1010) stops the airplane and builds the
straight line to its airport's tile plus 1.5 at the flight height, with a coin toss for the way
to circle. Takeoff (1000) lays a ground run along the runway to 3 tiles out (`DAT_00825ac4`), a
climb to 7 tiles out (`DAT_00831660`) at 0.75 of the flight height, then the straight line to the
goal; the runway's direction is the airport's `+0x26c` (0: +y, 1: −y, 2: +x, 3: −x;
`FUN_005fdfb4`, `FUN_005fe072`, `FUN_005fdef6`, `FUN_005fe130`), whose setter was not read
**[gap]**. Land (`0x3f3`; `FUN_005fd69d` and three siblings) flies to a glide point beyond 7
tiles out, then 7, 3 and 1 tiles out and the airport's point, the last three on the ground.
Taxi, Descend and Brake use the speed rules above (the base rules for Taxi, the 0.75 hold near
the end of Descend and Brake); in Descend the height never goes below the ground. Arrival in
Brake on the last waypoint is within 0.05. The flight time and the air traffic control are in
`notes/actions.md` §11.1.

**`TurnTowardTarget` 0054ae53** (physics action 1) is the same step without waypoints: it aims at
the goal's target (the shown attitude, with the turn controller's facing flag), or five tiles
ahead with no attack target (`game::physics` `turning_flight`) **[sure]**. The target's place is read with no
test of its life (0054af4b), so a plane waiting to reload over a target it has shot down makes for
the wreck, with the pitch of that distance (`turning_aim`; oracle seed 30002, tick 5044; until
2026-12-22 the port flew straight on, and parted by the last bit of x three ticks later).

**The turn at a waypoint** **[sure]**: every UpdateMovement hands the yaw controller the real
points, also when the distance counts as 0 (below 0.05), so a unit that stands almost on its
waypoint still turns to it. A flier or sea animal is put on the waypoint first, so its aim is
`UMArcTan2(-0, 0)`, π/2. Fliers take their yaw from the orientation they kept (`+0x188`,
`+0x18c`), read back unrounded (`motion::unrounded_heading`); a helicopter takes its
yaw from the transformation, which its stop may have turned on from the kept one
(`Unit::kept_yaw`).

**Killed in its own turn** **[sure]**. `TickUnit_00547e0e` runs a unit's transitions (005f0f7e)
and then its class's update (slot 45), without asking whether the transitions killed it. So an
airplane that crashes itself, refused every landing (`EnterAction` 005fbba0, case 0x3fd, `Kill`),
takes the first step of its crash in that same turn, and any unit its own actions kill has a
body's update then (`World::dying_update`). The port ended the turn at the death, and the
airplane stayed a tick behind: mixed game 5063, tick 9,657.

**The crash** (`EEPMAirplane::UpdateCrash` 0054b540, slot 12, physics action 2; read with the
disassembly) **[sure]**. The Dying entry (`EEUCAirplane::EnterAction` 005fbba0, case 6000) sets
physics action 2, starts animation 4, stops (`StopMoving`), sets the roll `+0x220` to the roll the
airplane showed (`GetShownRoll` of its yaw rate) and the rates `+0x17c..+0x184` to (yaw rate,
pitch rate, yaw rate). Each tick of the crash, after the carrier airplanes' low scale:

1. The yaw `UMArcTan2(−f.x, f.y)` (stored) and the pitch `UMArcCos(−f.z) − π/2` (on the stack) are
   read back from the transformation's forward axis `f`.
2. Above sea level (`z > 0`): the pitch rate falls by `angular acceleration · dt` (stored), held at
   `−top angular rate`; the pitch is `rate · dt` plus the pitch read back, compared unrounded with
   −72° (`DAT_0082d080`) and held there. The roll rate grows by `4 · angular acceleration · dt`
   (`DAT_00825988`, on the stack) when the yaw rate is not negative (up to `4 · top`, stored),
   else falls by it (down to its negative); the roll takes the unrounded rate's step. The yaw
   rate is kept: **a crashing airplane does not turn, it rolls**. The orientation is set to
   (yaw, pitch, roll), the speed grows by the acceleration (the group's, `FUN_0054a4ca`) to at
   most the stats' top speed `+0xac`, and the airplane steps `speed · dt` along its forward axis;
   off the map's tiles it keeps its place but takes the new height. A step to or below sea level
   starts animation 5 (and the water splash over a tile below 0).
3. At or below sea level: the orientation straight down (0, −π/2, 0) and the height falls by
   `0.5 · dt`.
4. Below the lowest corner of its tile (`RTSTile+0x10`) the speed becomes 0 (and the crash effect
   `class+0x378` plays on dry ground).

The airplane's DyingAnimationFinished (6000 in `EEUCAirplane::EvaluateCondition` 005fe2d8) is
`speed == 0`, so its dying lasts until it is down; ResourcesRotting's entry sets physics action 6.
Ported as `game::airplane_crash` (the roll and its rate kept in the first two waypoint heights).

**The stop** (`EEPMAirplane::UpdateStop` 0054bc24, slot 19, physics actions 3 and 4: Idle) **[sure]**.
After the low scale and the carry along a carrier (which holds only in Taxi and Brake), the yaw
rate decays by `angular acceleration · dt` to 0, the pitch and roll rates become 0, and the speed
falls by the acceleration to 0, held to `GetMaxSpeed`. It then builds the step along the new yaw
in a second transformation (`ebp−0x7c`, its shown pitch and roll applied) but commits the first
(`ebp−0xbc`, the copy of the held one), so **an idle airplane slows where it is and keeps its
facing**. Ported as `World::airplane_stop`.

**Air animals** (`port/sweep3`, read from the decompilation and the vtables) **[sure]**. The air
animal model's vtable (0082cbf8) is the airplane's but for three slots: the step (slot 1,
`EEPMAirAnimal::UpdateMovement` 0054a5ae), the yaw (slot 7, 00550f41) and the speed change
(slot 9, 0054a8f6); its slots 4 (`TurnTowardTarget` 0054ae53), 5, 6 and 8 are the airplane's
and the base's, and its slots 12, 19, 22 and 23 (0054aa07, 0054aa1f, 0054a9df, 0054a9f3) call
the airplane's crash, stop, shown pitch and shown roll. The step is the airplane's (§ above:
the top waypoint at the cruise altitude, put on it within 0.05, one tile ahead with no
waypoint, so a bird never stops; no collision step) without the descent floor. The yaw takes
order 5 to the base turn (005484d9) and turns away under orders 0 and 1 by the stats' angular
acceleration (`+0xb0`) to the full angular speed (`+0xb4`): no 20° a second cap and no
FaceEnemyUnit case. The speed change answers 3, accelerate, outside Taxi, Descend and Brake
(the base's `UpdateSpeed` then gives `speed + acceleration·dt` to the top, cut to `d` on the last
waypoint), so a bird's speed is the airplane's in flight. `EEUCAirAnimal::UpdateUnit` (005fb0fd)
counts the flight time down and picks the order with the airplane's hysteresis (no FaceEnemyUnit
case); `EEUCAirAnimal::EnterAction` (005fa9f2) plans PrepareToMove's straight flight
(`PlanStraightFlight_00621277` with 1) and takes the cruise altitude toward the top waypoint, as
the airplane's does (005fbba0 at 005fc1f2), and Circle draws its way as the airplane's.
Port: `crate::physics::airborne` sends birds through the airplane's flight
(`World::fly_step`, `free_flight`, `bank_turn` without the cap, no descent floor), plans their
moves with `plan_flight`, keeps their height when moved, takes them out of soft collisions and
stops them as airplanes; every other rule keeps them on the land model. The order is kept from
tick to tick with the hysteresis, for airplanes too (`crate::flight_order`, `Unit::bank`; before
`port/sweep3` the port chose it afresh each tick): the Eagle (dbobjects 327) has 1,000 seconds of
flight time, so its turn changes side only as a second runs out. The entries that start a leg
(Takeoff, the Continue actions, Land and RecalculateLanding, PrepareToMove) set order 5, and
PrepareToMove takes the cruise toward the top waypoint, airplanes included. A dying bird falls on
the airplane's crash (`port/pathareas8`): `EEUCAirAnimal::EnterAction` 005fa9f2's case 6000 is the
airplane's Dying entry (the death sound, physics action 2, animation 4, `StopMoving`, the roll
from the model's `GetShownRoll` of the yaw rate, the rates set to (yaw, pitch, yaw)), slot 12
of its model calls `UpdateCrash` 0054b540, and `EEUCAirAnimal::EvaluateCondition` 005faefd
answers DyingAnimationFinished with the speed exactly 0, as the airplane's does
(`airplane_crash::crashes_as_airplane`, test `a_dying_bird_falls_as_an_airplane_does`). A bird
also shows the airplane's pitch and roll (slots 22 and 23), which its turning circle reads
(`flight::shown_attitude`; it showed level before).

**The air animal's own slots** (`port/units20`, read from the decompilation and the disassembly)
**[sure]**. `EEUCAirAnimal::EnterAction` (005fa9f2) is the airplane's without airports or
carriers: Takeoff (1000) steers toward (order 5), lays the run ahead (`LayTakeoffRun_005fa38d`)
and always fills the flight time (`u+0x28c` from stats `+0x130`) and the ammunition; the Fly
cases (0x3ea, 0x3ec, 0x3ee, 0x3f4, 0x3f6) set physics action 0, order 5, clear `+0x33f` and
the roll `+0x220`; the Continue cases (0x3eb, 0x3ed, 0x3ef, 0x3f5, 0x3f7, 0x3fc) set order 5
and pop the waypoint (`FUN_005edcf4`), with no carrier climb; Circle (0x3f0) is the airplane's
(the head goal dropped unless an exploration, the coin, the cruise altitude over itself) but does
not forget the contact (`u+0x214`); Land and RecalculateLanding (0x3f3, 0x3fb) only set physics
action 0 and order 5, then, as Takeoff, the animation 13 and, with a waypoint ahead, the cruise
altitude toward it by slot 9. Every other action, RequestLanding, HoldingPattern, BoardTransport
and the rest, goes to the base `EnterAction` (0061ad41), which has no case for them.
`EEUCAirAnimal::EvaluateCondition` (005faefd) answers DyingAnimationFinished (speed `+0x238`
0), MovePreparationComplete (waypoints left `+0x8c` above 0), and from the next waypoint
(`FUN_005ec69d`; all heights 0 without one) WaypointOnGround (9008: reached, waypoints left,
its height equal to the ground's under it, the tile at its floor or the nearest, `+0x10`, at
least 0), WaypointInAir (9009: above it), WaypointIsHigherElevation (9010: the waypoint's height
less the bird's above 0), WaypointIsSameElevation (9011: equal; for air traffic kind 2, at most
one waypoint left) and WaypointIsLowerElevation (9012: below; for kind 2, any waypoint left);
the rest go to the base, which has no case for the airplane's 1000 to 1008. The Eagle is of
kind 1. `EEUCAirAnimal::IsAtWaypoint` (005fae5a), like the airplane's (005fd338), tests the
distance the step stored when braking (0x3f6) with at most one waypoint left and the class not of
kind 2, there exactly 0 (the airplane's at most 0.05); otherwise the flat squared distance to the
waypoint (`GE3DPoint::DistanceToSquared` with both heights 0, unrounded) at most 0.25 (the port
had the airplane's strictly below). Port: `game::behavior::air_animals`.

**Off the map** (`port/pathareas10`, read from the disassembly of `FUN_0063854f`) **[sure]**.
Both steps commit through `FUN_0063854f`, which floors the new position (`ROUND`, one less
below) and looks the tile up. On the map it calls `CommitTransformation_005f043b` (a new cruise
altitude on a new tile, §6.2). With no tile there, off the grid or outside the diamond, it asks
`RTSMap::TileAtPosition_005185ca` (`GETerrainMesh::GetClosestTile`, `crate::closest_tile`) for
the nearest tile, assigns the new transformation to the unit's `+0x130` all the same, and calls
`EEUnit::SetTile` with that tile: the airplane or bird flies on past the edge, its position off
the map and its tile (`+0x1c`, `+0x20`) the map's nearest, with no new cruise altitude while it
is off. Ported as `game::off_map` (`Unit::off_map`, read by `Unit::tile` and the tile lists);
a point so far off that the nearest tile is itself off the grid keeps the last tile **[port]**.
Whoever reads that tile's list meets it there: hunt seed 40009 parted at tick 11,172 on an eagle
listed on a mine's waiting tile, which the search for a waiting citizen (00630e9c) scrambles.

### 6.3 Helicopters

**The step** (`EEPMHelicopter::UpdateMovement` 0054c19d) **[sure]**:

1. Slot 17 (`EEPMHelicopter::virtual_17` 0054d136) takes the hover bob out of the height
   (the inverse of slot 2 below); the orientation is restored from the held angles
   `+0x188/+0x18c/+0x190` (yaw, pitch, roll), as the airplane keeps them.
2. With waypoints, the target is the waypoint at the **cruise altitude** `+0x210`, and `d` is the
   3D distance to it (`GE3DPoint::DistanceTo`). Under 0.05 the helicopter is **put on the target**
   and `d = 0`, target pitch 0; otherwise the target pitch is `acos(−(altitude − z)/d) − π/2`
   (nose up when below the altitude).
3. Yaw by the base turn controller (slot 7); pitch by the base pitch controller (slot 6, the same
   three-state shape, §1.5) from the held pitch toward the target pitch.
4. Speed by the base slot 8, with the helicopter's own speed state (slot 9,
   `EEPMHelicopter::GetSpeedChange` 0054cb74): the same rules as land's (stopping distance with
   `k(k+1)/2`, under `1e-4` zero; slow for a heading error outside ±π/4 by the same turning
   displacement test; forced braking when the remaining path is within the stopping distance)
   **without the slope rule**, with two differences read from the disassembly (2026-12-12): the
   turning displacement takes the whole distance `d` (0054cbef), where land's holds it to half a
   tile, so a helicopter far from its waypoint turns sharply without braking; and `k` stays on
   the stack. Ported (`World::throttle`, `hover_stopping`, `displacement_throttle`).
5. Translate by `speed·dt` along the full 3D facing (so climbing or descending shortens the
   ground step by `cos(pitch)`).
6. Collision: slot 21 is the **base** one, which only clips the point to the map's diamond. No
   tile class, edge line, object or corner test: a moving helicopter crosses water, cliffs,
   forests and buildings alike. Its return value is ignored here.
7. The shown orientation: pitch from slot 22 (0054cacb: `speed / max speed × pitch` when the
   class has `+0x5f3`, else 0) and roll from slot 23 (0054caff: when the class has `+0x5f4`,
   the yaw rate as a fraction of the maximum, less a dead band `DAT_0082d078`, times
   `class+0x454·DAT_0082d074`). Orientation only.
8. Arrival is the class's slot 34. `EEUCHelicopter`'s vtable (00833148) keeps the land default
   `EEUnitClass::virtual_34` 006213d8 (§1.6), applied to the 3D `d`.
9. Slot 2 (`EEPMHelicopter::virtual_2` 0054c45c) bobs the height like a ship's (same phase and
   rate, amplitude `class+0x48c`), with no pitch.

**With no waypoint left** (0054c19d, read 2026-12-21; ported) the helicopter still takes a step:
steps 3 to 7 run toward where it is, and the point is clipped as any other.

**Off the map** **[sure]**: neither the fliers nor the ships test that the tile they end on exists
(`UpdateMovement` 0054c19d, 0054eb00), so a long tick may leave one over no tile for a while. The
port must read such a unit's tile as absent, never assert it.

**Altitude** **[sure for the code; likely for the meaning]**. `EEUCHelicopter::InitializeUnit`
006047ce (and the transport's 00605277 and the priest's 00604d8c) puts a new helicopter at
`EEUCHelicopter::GetAltitudeAt` 0060440d over its own tile and stores that height as `+0x210`.
`GetAltitudeAt` starts from the point's own height and takes the highest of the four vertices
of every on-map tile that `RasterizeTileLine_0063379d` lists from the unit's tile to the point's
(ends included, corner tiles too), each plus the class's flight height `+0x418` (dbobjects
0x1d4, which the schema calls `altitude_acceleration_threshold`), the sum stored; then at most
`DAT_00831688` (12) and at least the flight height. The helicopter transport's and the helicopter priest's
(`EEUCHelicopterTransport::GetAltitudeAt` 00604ec0, `EEUCHelicopterPriest::GetAltitudeAt` 0060499f)
are the same line with only the ceiling (`DAT_00831690`, `DAT_0083168c`, both 12, a strict test)
and **no floor**, so over a sea bed below 0 they fly lower than their flight height **[sure]**. The cruise altitude is taken afresh toward
the top waypoint whenever a unit of a flying class (`class+0x5d4 & 1`: unit classes 3, 7, 17, 26,
28) with a waypoint changes tile: `MoveToPoint_005f0252`, `MoveToVector_005f033a` and
`CommitTransformation_005f043b` each end with that test **[sure]**. A helicopter crossing a ridge
therefore pitches up toward the ridge's height plus its flight height as soon as it enters a tile
whose line to the waypoint crosses the ridge, and its ground step shrinks by `cos(pitch)` while it
climbs; at its altitude it flies level.

**Pitch** **[sure]**. The target pitch is `UMArcCos(−(altitude − z)/d) − π/2` (the quotient stored
as the argument, the difference stored), 0 within 0.05 of the waypoint.
`EEPhysicsModel::UpdatePitch` 005480a2 steers the held pitch `+0x18c` toward it with the pitch
rate `+0x180`, the yaw's angular acceleration and top rate, and the yaw's stopping test
(`UpdateTurn` 0054880e) on the error `target − pitch` (stored): accelerating, the rate moves by
`a·dt` toward the error's side, held to the top rate; braking, it moves by `a·dt` against the
error's side (not the rate's, unlike the yaw) and stops at 0. The new pitch is `rate·dt + pitch`;
unlike the yaw, the step is not cut at the error. The rate's and the pitch's stores are taken as
the yaw controller's (`Turn_00548266`) **[likely]**.

**The step along the facing** **[sure]**. `SetOrientationYPR(yaw, pitch, 0)` (`lle` 100472d3)
makes the forward column `(cos(pitch)·−sin(yaw), cos(pitch)·cos(yaw), sin(pitch))`, each entry a
stored product of the tables' values; the step adds each entry times `speed·dt` (stored) to the
position. Level, this is exactly the land step.

**The hover bob** **[sure]**. `RemoveHoverBob` 0054d136 (slot 17) adds
`bob·(sin(phase) + 1)·0.5` to the height before the step; `ApplyHoverBob` 0054c45c (slot 2) after
the commit moves the phase `+0x220` by the tick's milliseconds times π/2000 (`DAT_0082d090`,
stored), takes 2π off while it is above π, and subtracts the same expression at the new phase
(each height the sum on the stack, stored). `bob` is `class+0x48c` (dbobjects `bob_height`
0x358). `EEComplexUnit::Reset` 005ecd26 starts the phase at 2π, or at `URandom::Generate · 2π`
(the synchronized generator at `EEPhysics+0x18`, read from the disassembly at 005ece52) when its
third argument is set. `EEComplexUnit::Initialize_005ed24b` sets it (`push 1` at 005ed270), and
`NewComplexUnit_005ea105` runs that for every complex unit `CreateUnit` makes; the plain
re-initialization `FUN_005ea0af` does not **[sure]**. So every complex unit made draws once,
before its class's `InitializeUnit` and its first action's entry draw.

**Shown pitch and roll** **[sure]**. Slots 22 and 23 return what the step's final
`SetOrientationYPR` shows; they keep nothing. The helicopter's (0054cacb, 0054caff) need the
class's `+0x5f3` and `+0x5f4` (dbobjects `tilts_with_terrain_pitch` and
`tilts_with_terrain_roll`): the pitch `speed / top speed × pitch`, the roll
`bank × f × 1/0.9`. The airplane's (0054b4ea, 0055108f) always roll, `f × 1/0.9 × bank`, and show
the pitch, but nose-down in Descend or ContinueToDescend as nose-up, at most 15°. They run at a
step's end alone, by the action of that moment, so an airplane that enters Descend goes on showing
its nose down until its next step, and the order of that tick (005fd12f) is measured in the frame
it still shows (`World::hold_shown_pitch`; party game 7036, tick 16,822, traced on both sides).
`f` is the yaw rate over the top rate less 0.1 toward 0 (`DAT_0082d078`), 0 inside that band.

A helicopter's shown angles are likewise its last commit's (0054c3e4 to 0054c448), not what its
speed is now. A neighbour that ends its flight on its last waypoint sets the speed to 0 and writes
no transformation (`virtual_15` 00549179), and `ApplyPush` 0054c861 writes the position alone
(`MoveToPoint_005f0252`), so it stays tilted until its next step (`World::hold_shown`). The aim
point turns with it, and with that the end of an attacker's flight (`PointTowardUnit_006335d6`):
helicopter battle 23, tick 930, traced on both sides. The push's part is read, not seen in a game.

**Paths** **[sure]**. A scripted helicopter searches no tiles: its class's PrepareToMove (8000
in `EEUCHelicopter::EnterAction` 0060462a, the transport's 0060510f and the priest's 00604bbe)
replaces the base entry (no attempt count, no contact location, no path request). It sets
physics action 6 (nothing moves; `RunPhysicsAction` runs only the collision step), stops
(`StopMoving`), takes its destination (an attack goal's: the target's aim point
`GetAimPoint_00633413` moved 0.9 of the helicopter's range toward it in 3D,
`PointTowardUnit_006335d6`; the priest's cast goal its slot 2 and then
`CalamityCastPoint_0063366b`; kind 15 the goal's slot 10, a heal goal's healee's position
(`00612c20`); any other the goal's slot 2), lays the airplane's straight flight there
(`PlanStraightFlight_00621277`: points a turning diameter apart, at the flight height) and starts
animation 13. Its last argument is 0, so a point off the map is dropped
(`AddFlightWaypoint_0061d72c`) and so is one on the diamond's edge lines (`FUN_005e8bac`), the
end included: a flight may lay no waypoint **[sure]**. The port (`game::hover`) lays
the same points (`game::flight_path`). A flight
no longer than 0.01 tiles is its end alone at the end's own height, which the three entries set
to the class's flight height (`+0x418`) only under an explore goal (type 10) and leave 0
otherwise (`crate::physics::flight_is_short`). The same entries run the base Idle (with
whatever it activates) and then start animation 13, and give Stop (10006, which no script in
the data enters) physics action 4 and animation 13 (`World::hover_idle_after`,
`World::hover_stop_entry`).

**The cast's point** (`CalamityCastPoint_0063366b`, read from the disassembly) **[sure]**. The
cast goal's aim is its target unit's position (slot 0x5c) or, with none, its tile's centre at the
ground's height (`FUN_0051200b`, `GETerrainMesh::GetMeshZ`). The power the goal names is looked
up among the caster's player's (`+0x9d4`, `FUN_004019a1`; none found, the goal's destination
stands); its class's rounded range (`+0x1c`, an integer loaded by `fild`) times 0.9
(`DAT_00825530`) is the share. The offset caster − aim is stored per axis and normalized
(`GEVector::Normalize`); x and y steps are the share times it, stored, z unrounded; each sum is
stored. It is `PointTowardUnit_006335d6`'s arithmetic with the power's range. Unscripted helicopters (the
port's orders) still search tiles, which cross any terrain and forests but go round buildings
and rocks **[port]**.

**The crash** (`EEPMHelicopter::UpdateCrash` 0054cc8c, slot 12, read with the disassembly)
**[sure]**. Dying (6000) in the helicopter's, the transport's and the priest's `EnterAction`
(0060462a, 0060510f, 00604bbe) plays the class's death sound, sets physics action 2, starts
animation 13 and stops the unit (`StopMoving` 005e9770: the waypoints go); physics action 2 runs
slot 12 every tick (`RunPhysicsAction` 00549f82). Their DyingAnimationFinished is not an
animation's end: `FUN_00604852` (slot 39 of both the helicopter's and the transport's vtables)
and `EEUCHelicopterPriest::EvaluateCondition` 00604e10 hold when the height `+0x15c` is below
the lowest corner of the unit's tile (`RTSTile+0x10`). Each tick of the crash:

1. At or below height 0 it sinks: the orientation becomes `SetOrientationYPR(0, 0, 0)` and the
   height loses `dt·0.5` (on the stack, stored).
2. Otherwise, with `f = stats+0xb0 · 7.5` kept on the stack and the top `stats+0xb4 · 7.5`
   stored: unless the class has both `+0x5f3` and `+0x5f4` the yaw rate `+0x17c` falls by `f·dt`
   to no less than 0; with both it grows away from 0 by `f·dt` up to the top on its side. The
   word `+0x180` falls by `f·dt` to no less than −π/2 (`DAT_0082d07c`), compared unrounded, and
   is used as the pitch; `(+0x17c, +0x180, +0x184)` become `(yaw rate, pitch, 0)`.
3. The held transformation is turned by `Revolve(yaw rate·dt, 0, 0)` (`lle` 10046d98: the turn
   composed **after** it, `Apply` 100468a9), so the pitch and roll it showed as it died stay in
   it, and the yaw is read back as `UMArcTan2(−m01, m11)` of its forward axis: not the old yaw
   plus the turn once it is tilted.
4. The speed becomes `accel·dt + speed`, stored, held to the top speed (`SetSpeed`), and the
   unit steps `speed·dt` along a fresh `SetOrientationYPR(yaw, pitch, 0)`'s forward axis
   (`Apply` on a vector, `GE3DPoint +=`), the same step as the flight's. Onto a tile off the
   map it keeps its place and only falls.
5. At height 0 or below it starts animation 5 and, over water, the class's splash (`+0x394`).
   Below the lowest corner of its tile it stops (speed 0) and, on dry ground, shows the crash
   effect `+0x378`. The held transformation is committed.

The transformation committed at the end (`CommitTransformation_005f043b`, 0054d12a) is the
revolved one: the dive steers the fall and is never shown, so whoever still aims at the falling
helicopter (`GetAimPoint_00633413`) aims at it as level as it died. The step that reaches sea
level starts animation 5 (0054d038). Party game 7020 parted here at tick 17,893: the port aimed
a mech's flight at a body pitched into its dive.

The port (`game::crash`) runs this for the dying helicopters' bodies, keeping the held
transformation's nine axis entries in the first nine waypoint heights (`Unit::fallen_rows`, read
from a file's transformation as it loads); once it is below the ground its body decays
(`crate::animation`). The graphics and sounds are not kept.

**The turn** (`EEPMHelicopter::TurnTowardTarget` 0054c51d, slot 4, physics action 1, read with
the disassembly) **[sure]**. The bob out; the goal's point (its target unit's position, a tile's
centre, the cast's point, else the goal's slot 10) at the cruise altitude `+0x210`, and the 3D
distance to it, stored. The yaw by `UpdateYaw` 005484d9 without the facing flag (as the flight's),
the pitch by `UpdatePitch` toward 0 from the held pitch; both held (`+0x188`, `+0x18c`, roll 0),
the rates stored. The speed is `speed − dt·a` on the stack, stored, 0 below 0, with no top. The
step goes along a fresh `SetOrientationYPR(yaw, pitch, 0)`'s forward axis through the base
collision, the shown pitch and roll are set, and the class's slot 34 sets the arrival flag
`+0x33f` from the distance; the commit and the bob back end it.

**The stop** (`UpdateStop` 0054d36e, slot 19, read with the disassembly) **[sure]**. Physics
actions 3 and 4 both reach it: slot 13 (`DispatchStationaryOrMoving_005488d1`) only bobs a
unit at rest when its model is not the helicopter's (`DAT_00919bd8`). The bob out; at rest
(speed and yaw rate 0) the yaw read back from the transformation's forward axis and the
orientation `(yaw, 0, 0)`, nothing else. Moving: `DecayAngularVelocity_00548920` (the rate
toward 0 by `a·dt`, held to the top rate, and the yaw read back plus `rate·dt`), `UpdatePitch`
toward 0 from the held pitch, then only `+0x180` (pitch rate), `+0x184` (0) and `+0x17c` (yaw
rate) are written: the held yaw and pitch stay as they were, so the next flight or turn starts
its pitch from the pitch held before the stop. Its yaw does not: `UpdateYaw_005484d9` (slot 7),
which the step (0054c19d) and the turn (0054c51d) call, reads the heading from the
transformation (00548545, `unit+0x130`), and the kept `+0x188` goes only into a local matrix, so
they go on from the yaw the stop left. Only `TurnToFacing` 0054d5f5 sets the kept orientation
first. The stop shows the pitch it turned to (second reading, 2026-12-20). The speed is `speed − dt·a`, 0 below 0, then held
to the top speed (`GetMaxSpeed_0046123f`); the step goes along `(yaw, pitch)` through the base
collision; the shown orientation, the commit and the bob back.

**Collisions** (`ResolveCollisions` 00549e61 with slots 14 and 3) **[sure]**. `ResolveContacts`
0054d1dc does not walk the contact list (which only opens the collision step): it scans the
tiles from `floor(x − r)` to `floor(x + r)` (`r` the contact reach of `class+0x474`), x outer
and y inner, each tile's objects newest first, and calls slot 15 (the base pair push 00549179)
for every other unit whose class answers yes to slot 23, with collisions on and hit points. The
pair push always returns 0 (`xor al, al` at 005498bd), so the scan never stops early.
`ApplyPush` 0054c861: the cap is `0.005 / dt` (`DAT_0082d088`) or the unit's speed when more,
stored; `x·scale` stays on the stack, `y·scale` is stored; each sign is +1 above 0, else −1;
under 0.02 (`DAT_0082d084`) summed, or both 0, nothing; the larger is held to the cap and the
other in proportion; the new point is `dt·sign·v + position`, stored; it is taken when
`IsTilePassableForUnit_0062c7c8` allows its tile, which for a class answering yes to slot 23 is
the tile on the map, off the diamond's edge, and of a tile class the class may enter (no object
test). Then, in TurnToFacing (`+0x264 == 5`) with a radius of at least 1, the rates are zeroed;
the blocked time `+0x248` gains the tick; the push is cleared.

**The kept orientation of a new unit** **[sure]**: `EEComplexUnit::Reset` (005ecd26) copies the
cleared rates over `+0x188..+0x190` (005ed17e). Of the class's four creators only
`CreateUnitAtTile` (0061ed60) writes it after that (0061ef36: π and the ground's tilts).
`CreateUnit` (0061eb9d, slot 13, which training calls at 006250bf), its tile form 0061e7ba and
`CreateUnitAtPoint` (0061e99b) leave it 0. So a trained helicopter that has not flown turns to a
facing from 0, not from π, the way it stands: ordered to a tile it finds no path to, it shows the
goal's facing 0 one tick later (theme 21, battle 12, tick 5304).

**TurnToFacing** (0054d5f5, slot 20, physics action 5) **[sure]**: with a location goal
(or a heal goal: `EEUGHealUnit` derives from `EEUGLocation`, so the cast to one succeeds, and its
constructor 00612a8a gives facing 0, not required; a medic out of waypoints brakes for the two
ticks of TurnToUnitFacing and ReacquireGoal, probed at 00549f8e in battle 2, tick 2301; its
point `+0x20` is where the patient stood when the goal was made, which `AssignMemberGoals`
005edf6b compares with, and a swap of the patient keeps it, 00612de9; the goal's Save 00612d8d
leaves it out and a load makes the goal at 0, 0, 0, 00612a45), at
speed 0 it restores the held orientation, levels the pitch, and turns the held yaw toward the
goal's facing (`+0x2c`) by `Turn_00548266` without the facing flag; moving, it runs the stop
instead; under any other goal it does nothing (the land model's 0054e0f1 is the same, without
the pitch). TurnToUnitFacing (9006) sets physics action 5 unless its goal is a location whose
facing is met (`FUN_00614f52`, read from the disassembly at 0061b3f2: with no goal, or a goal of
another type, always). The test is made whether the facing is required or not, so a unit that
reaches a goal of facing 0 at rest turns toward 0 for the tick before UnitFacingNotRequired moves
it on. The port's location goals keep their facing and whether it is required (a group move's
members take the message's yaw, required when its facing byte, 18, is set), and all three
models turn at rest (`game::behavior::unit_facing`). In physics action 5 a push that moves a unit zeroes its rates when its radius is at
least 1 (the land `ApplyPush` 00549c8d on `+0x244`, the helicopter's 0054ca15 on
`class+0x474`, both against 1.0) **[sure]**.

**8000** **[sure]**. MovePreparationComplete in the helicopters' `EvaluateCondition`
(`FUN_00604852`, 00604e10) is `+0x8c > 0`, without the base's path-received byte `+0x33e`.

### 6.4 In the port

`crates/game/src/physics.rs` picks the model from `unit_class` (§6.0) and holds the naval
collision and the helicopter's step; both movers (`motion.rs` for scripted units, `units.rs`
`advance` for the rest) dispatch on it, and land is unchanged. A helicopter flies by
`crates/game/src/flight.rs` (`World::hover_step`), and turns, stops and collides by
`crates/game/src/hover.rs` (§6.3; the yaw read back through the orientation it shows, after a
stop taken with the held pitch **[port]**): the bob, the cruise altitude (set when it is
made and refreshed from `World::moved` on every tile change), the 3D distance, the pitch
controller and the pitched step, with its height kept through every move (`World::moved` does
not put a helicopter on the ground). The attitude (`Unit::attitude`: pitch, pitch rate, cruise
altitude, bob phase) is saved and hashed. Not kept for helicopters: the waypoints' own heights (taken as 0 in `GetAltitudeAt`, which only a line
with no tile on the map would read). Both movers fly a helicopter this way (`motion.rs` `steer`
and `units.rs` `advance`). Ships bob (`crate::hull`, `World::hull_bob`): after a step with a waypoint ahead, a turn toward a target, and a stop (Idle, PrepareToMove with no waypoint), the phase moves on and the height is set to `−bob·f` and the pitch to `(f − 0.5)·bob pitch`; the view rocks the hull with it. An unscripted ship (the port's fallback mover) does not bob **[port]**. Not kept for ships: their own stop and turn steps (a ship turning or stopping bobs but does not coast); the depth byte; the group exception in naval arrival; the
the naval blocked time adds 16.5 ms a tick, as the original's `f32` does.

Airplanes (`unit_class` 3) fly by their own model in both movers: the steering order, the yaw
rules, always accelerating (with the last-waypoint cut), no collision, arrival within 0.5 flat,
and straight-line waypoints a turning diameter apart instead of a tile search. Their height is
ported (`crate::airplane`): each waypoint's height (`Unit::waypoint_heights`, saved and hashed),
the cruise altitude at the entries and on tile changes, the pitch, the step along the pitched
facing, the 3D `d`, the descent's floor, and the landing's glide layout. A unit the class factory makes
(`game::factory`: training, foundations, triggers, calamities, births, and a random map's
starting units, herds and fish) draws its bob phase (`World::draw_bob_phase`), at tick 0 as later;
ships and helicopters keep it. A file's units are restored and draw none. The view draws a flier at its height, with its
shown pitch and roll (`game::flight::shown_attitude`, `game::flight::orientation`). Not kept for
airplanes: the 0/1 hold-back on `+0x28c` (the port counts the flight time down but turns as the original
does with that countdown under a second) and carrier rules (a takeoff from a carrier, `FUN_005fcec6`, lays its run from the carrier model's deck tag points, which wait for the models in the simulation). A takeoff runs from the airplane's own point along its airport's layout (`FUN_005fdfb4` and the three others). An airplane entering Takeoff with no airport (`u+0x1d4`; LaunchNextAirplane always sets one) takes the airport holding it when that one is registered with its air traffic control, else the first registered (the port's first in table order), and crashes when none is; it then runs along its own facing, not a runway (`LayTakeoffRun_005fa38d`, ported as `World::takeoff_ahead`): the point `(0, 3, 0)` through its transformation at the height of the ground under it, then `(0, 7, 0)` at 0.75 of the flight height (plus that ground height when the share is below it), both falling back to the map's nearest tile, then the straight flight to its goal **[sure; the yaw, pitch and roll it reads back into `u+0x188` are a gap]**. If the holder is not registered it keeps no airport, and its flight time is not filled.

Ships stop as land units do (`EEPMNaval::UpdateStop` 00550008, physics actions 3 and 4, `World::coast`): the yaw rate decays, the speed falls by `accel·dt`, and unless both are zero the ship steps along its facing, but through its own static collision (`ResolveStaticCollision` 00550300, `World::naval_coast`), and the hull bob follows **[sure]**. Turning in place (`EEPMNaval::TurnTowardTarget` 0054ee13, physics action 1), a ship brakes by `accel·dt` and drifts on along its new facing through the same collision, which it asks even at no speed (so the blocked time grows), then bobs **[sure]**; the turn itself is the land turn's controller. The aim (0054ee13, read with the disassembly) is an attack goal's (`EEUGAttackUnit`, cast to 0089fd98) target's position, a heal goal's (`EEUGHealUnit`, 008abe38) healee's (`+0x38`, `FUN_004a9a9e`), else the goal's own point (slot 10). `FUN_0040dd91` is a vector's size (`(end − begin) >> 2` at `+8`, `+0xc`), asked of the unit's graphic (unit slot 21): the turret list at the graphic's `+4`, as `EEComplexUnit::virtual_25` 005ed737 sizes the turret angles with it. So a ship with turrets only decays its yaw rate whatever it aims at, and one without turns through the model's yaw controller (slot 7, turn-only flag) **[sure]**; the port does both (`game::turn_in_place`). When the collision refuses the drift, the original sets the same yaw again with no pitch or roll before the commit, so the facing is the turned one either way. The aim reads the attack goal's target through its pointer (`+0x30 → +0x30`) with no test that it lives: a target that died or went into a building is still aimed at where it stands; a simple target (no complex part) falls through to the goal's own point **[sure; the port reads every target's position and keeps no attack goal's slot 10 point]**.

The land turn (`EEPMLand::TurnTowardTarget` 0054da82, read with the disassembly; Ghidra split its tail off at 0054dca6) is the same code with the land collision (slot 21, 0054dd11), the ground's height and the tilt of a class with `+0x5f3`/`+0x5f4` (as the stop's), and one more aim: an attack goal's simple target at its tile + 0.5, then a cast goal's (`EEUGCastCalamity`, 008a03d8) point through its slot 10, a heal goal's healee, else the goal's slot 10. The brake reads the acceleration getter (`GetAcceleration_0054a4ca`, a formation's group's when it keeps formation), and the unit drifts on along its new facing even at no speed **[sure]**; the port does it in `World::turn_in_place` (2026-12-03). A class with no acceleration, which the port's walk drives at top speed at once (`crate::motion`), stops at once in the turn **[port: no moving class of the game's data, 357 of 724, lacks one; the original would keep the speed and drift on]**: two behaviour tests whose fixture class has none had stalled under units 15's drift, the soldier sliding back and forth across its prey.

**`cargo battle`'s checksum** moved again with `game::hover` (`port/heroes8`): the battle's
helicopters now coast to a stop, turn and brake by their own model, push one another apart, and
fly PrepareToMove's straight flight to 0.9 of their range from their target instead of a path
onto its tile. Alive 233/301/240/301 with 39 shots in flight (257/301/246/301 and 43 before),
checksum `78ad29c4100368cd`. These are the original's helicopter slots, not a fault.

**`cargo battle`'s checksum** moved when the fliers' heights came in (`port/fliers2` and `port/fliers3`): from `ad44f562fc01bf2a` on their base to `a9539af4b79725dc`, and after the merge with the parity fix `e43cf9ad76d1066c` where main gives `811cc5574738edc2`. The battle's armies include helicopters and airplanes. Since then a helicopter rises to its cruise altitude when made and steps along its pitched 3D facing with the hover bob, and an airplane flies at its cruise altitude, pitches toward it and measures its distance in 3D, so they are elsewhere each tick. That moves who reaches and fires at whom, and the alive counts change (player 1 257 to 255, player 3 246 to 247, shots in flight 43 to 37). Ships take no part in the battle, and its units are spawned, not made by the factory, so they make no bob-phase draw. The change is the original's flight, not a fault. Air animals take the airplane's cruise altitude toward their waypoint (`EEUCAirAnimal::GetAltitudeAt` 005fa4d4, the same code with its own ceiling and margin, also 12 and 2), though they move on the land model; waypoints are the
tiles of the interpolated points (their centres are aimed at), at most 15 of them before the end;
a step off the map stays put; after the last waypoint an airplane without a script stops being
moved. A scripted airplane (`notes/actions.md` §11) flies on: it circles its held way in Circle,
flies at its attack target, or straight on, always speeding up. A flight to the airplane's own
tile is that tile alone, as in the original.

---

### 6.5 Sea animals **[sure]**

Read from the disassembly (2026-12-03). Unit class 27 (the sharks and dolphins) has the sea
animal model (`EEPMSeaAnimal`, vtable 0082cc5c): its own step (slot 1, 00550ab2), speed (slot 8,
00550e0e) and speed choice (slot 9, 0055110b); the air animal's yaw (slot 7, 00550f41); the
base pitch (slots 5 and 6); the airplane's shown pitch (slot 22, 00551039, with its own descent
cap `DAT_0082d0d4`) and shown roll (slot 23, 0055108f); the base collision step (slot 18,
through 0054cabf); and the submarine's stop, turn to a facing, contacts and static collision
(slots 19, 20, 14, 21). Its class's arrival test (slot 34, 006089fc) is the submarines'.

**The step** (00550ab2), run by physics action 0 with or without a waypoint: the transformation
is set from the orientation kept at `+0x188` (yaw, pitch, roll 0). With a waypoint the target
is the waypoint at its height and the distance `GE3DPoint::DistanceTo` (stored; within 0.05,
compared unrounded, the step starts on the waypoint and the distance is 0); with none, the
target is the forward column added to the position at the cruise height `+0x210`. The yaw
comes from slot 7 with the steering order `+0x268`, which every unit starts at 5 (`005ed086`)
and no sea animal's code changes, so from the base turn controller (`UpdateYaw` 005484d9) on the
heading read back through the pitch; the pitch from `GetTargetPitch` (005481a6) toward the
target's height. The rates go to `+0x17c` (yaw, pitch, 0) and the orientation to `+0x188`
(yaw, pitch, 0); the speed (slot 8) is set; the point moves by `speed·dt` (stored) along the
pitched forward column with no collision and is committed (`0063854f`). The transformation then
shows the shown pitch and roll. Arrival (`+0x33f`) is slot 34 with the distance before the step
and the tile after it: true when stopped (order code 8), else when the distance is at most 0.05,
or at most the collision radius `+0x244` on the waypoint's tile with more than one waypoint or
with goal queue 0 holding two goals or more under a location head goal. Rising through the
surface (the height before above 0, after at or below it) leaves graphic effect 13 there
(`FUN_004fb842` on `DAT_00918e1c`), the splash, which the port does not show **[gap]**.

**The speed.** The choice (0055110b) is the base one (`EEPhysicsModel::GetSpeedChange` 00548645,
§1.4) on a top speed and acceleration scaled first: with two waypoints or more, by the next
waypoint's height `h` and the unit's `z`, the factor `(h − z)·1.15` when `h > 0`, else
`(z − 1.15)·1.05` when `z > 0.015`, else none; a factor of 1 or less counts as 1, and both are
multiplied by twice it (stored). The braking distance takes the unscaled reciprocal of the
acceleration (`GetInverseAcceleration_0054a521`) for its tick count and the scaled acceleration
in its product. The slope test runs for any class with `class+0x488` below 1, sampling the
ground along the transformation's pitched forward column (`TerrainTiltAngleAlongY_0051216a`
transforms `(0, ±0.65, 0)`). The change (00550e0e) is the base one on its own scaling: with two
waypoints or more, the next above the surface and the unit below 0.3, by `(h − z)·1.15` as
above; otherwise unscaled.

Ported as `game::swimming` (2026-12-03, `port/sweep7`): `World::swim_step` from `motion.rs`'s
`steer` whatever the waypoints, the turn and pitch through the land and airplane controllers.
### 6.6 The submerged naval model **[sure]**

Read from the disassembly (2026-12-03, `port/sweep8`). `EEPMSubmergedNaval` (vtable 0082cdd4)
is the model of unit class 10, the submarines, alone. The sea animal model's slots 3, 4, 14, 19,
20 and 21 are one-call thunks into it (00550df6 → 005517f3, 00550dea → 005515ac, 00551371 →
00551fdc, 0055137d → 00551cee, 00551389 → 00551ec9, 00551395 → 005521a8), so sharks and
dolphins stop, turn, collide and are pushed by the submarine's code. Its other slots are the
base's but for the walk (slot 1, 005513bf) and the sinking (slot 12, 00551af6); slot 2, the bob,
is empty, and slots 15 and 16 thunk to the base pair push (00549179) and head-on rule (00548a3c).

- **The walk** (005513bf) is the ship's (0054eb00) from a level transformation
  (`SetOrientationYPR(yaw, 0, 0)`), through slot 21, without the bob; its arrival is the class's
  slot 34 (006089fc), on the tile it stood on before the step.
- **The stop** (00551cee), **the turn** (005515ac) and **the turn to a facing** (00551ec9) are
  the ship's (00550008, 0054ee13, 005501e0) without the bob and the stop's settling at rest; each
  sets the rates to (yaw rate, 0, 0). Standing at rest is slot 13's bob, here nothing.
- **The static collision** (005521a8) is the ship's (00550300) but for the blocked time, the
  whole tick instead of a third, and the height: it keeps the unit's, and under physics action 0
  (the walk) steps it (`StepSubmergedHeight_0062a4b8`).
- **The contacts** (00551fdc) scan the tiles round the unit as `FindContacts_005e8f0e` does,
  at the class's sphere's reach, for submarines and sea animals with collisions on and hit
  points, and meet each by the pair push, or by the head-on rule when both classes' spheres are
  at least 1, whose true answer ends the scan.
- **The push** (005517f3) has the helicopter's arithmetic (the scaled `x` on the stack, `y`
  stored) on a cap of the top speed or `0.005/dt` stored; the tile test is
  `IsTilePassableForUnit_0062c7c8` with a diagonal's open side; a move keeps the height, zeroes a
  large unit's rates while it turns to a facing, adds the tick to the blocked time, then steps the
  height.
- **The height step** (0062a4b8): 0.005 down while the ground (`FUN_0062a199`) is below the unit,
  to no deeper than `−class+0x418`, else 0.005 up to no higher than −0.4. The ground is the
  mesh's height at the point, then for each tile of the unit's turned line
  (`ListUnitFootprintTiles_0063305a` with 1: the sphere plus 1, `RasterizeTileLine_0063379d`
  with its ends and corners) the higher of it and the tile's two left corners (a tile off the
  mesh makes it 0), and last the last tile's two right corners the same way.

A sea animal's stop (when it moves) and turns commit the level transformation but leave the
orientation the swim keeps (`+0x188`), from which its next swim step starts again
(`Unit::kept_yaw`). Ported as `game::submerged`.

**Sinking** **[sure]** (`EEPMSubmergedNaval::UpdateSinking` 00551af6, physics action 2; ported in
`game::sinking`, 2026-12-12): as a ship's, but the hull tips only a tenth of pi either way
(0x3ea0d97c); one past the upper tip does not hold there as a ship does but falls through to the
other branch and is steered back down (00551bdd to 00551bf1). The pitch is the flight models'
controller, the roll is five times its share whatever the scale, and the body sinks by the class's
speed and its pitch. Dying ends (00608ac7) when it is below the floor, not below sea level.

A carrier (unit class 21) has the naval model as well (`EEUnitClass_cpp_0062188d`, case 0x15:
`DAT_00919be0`), so it sinks as a ship, without the building's two draws a tick, and twice a
tick: `EEUCNavalBuilding::UpdateUnit` (00606d22) runs the physics action, then
`EEUCBuilding::UpdateUnit` (00601c1f, or 00601c74 with an attack) runs action 2 again.

**Made** (00608748, 006087d4) **[sure]**: the point is raised to the mesh (0060860e), then the
height is the class's depth (`−class+0x418`) when the ground under its turned line lies below that
point, else −0.4 (0062a476); a tile's submarine stands on the tile's low corner, with no half tile
added. Ported as `game::submerged_depth`.

**A file's height** **[sure]**: every complex unit takes the height its record's transformation
holds, whatever its kind (`EEComplexUnit::Restore` 005e191d puts the matrix back whole;
`World::restore_height`), and keeps it until it commits a place of its own. For a land unit that is
its first step or turn, which takes the ground's height (`TurnTowardTarget` 0054da82, at 0054dd21,
then `CommitTransformation` 005f043b). In a generated battle whose file held every soldier at 0,
NeoEE's 01000026 stood at 0 for 9,350 ms over ground at −0.816 and took that height as it first
turned. Until 2026-12-22 the port gave a land unit, a ship and a flier the ground's height, or the
one they are made at, as the file loaded.

### 6.7 What a flight leads to, to the last digit (2026-12-22, `port/scn-heli`)

`GE3DPoint::InterpolateTo` cuts a flight by its whole length, height included, so a height wrong
by a thousandth of a tile moves every waypoint by a last digit, and the drift shows in the
checksum hundreds of ticks later. Compared with NeoEE running (`cargo oracle hunt`):

- **A patrol point's height [sure]**: a patrol's destination (`EEUGPatrol` slot 2, 0061572c) is
  its point's unit's position. The unit is made on the ground's mesh (`CreatePoint_00552947`) and
  never moved, so ground levelled later under it leaves it where it was: NeoEE's point 04000010 of
  seed 84002 stood at 0.001155. `game::patrol::Group::heights`; saves keep it from version 293.
- **A landing's goal [sure]**: the four landing layouts (005fd3d6, 005fd69d, 005fd966, 005fdc2e)
  push a location goal at the airport's own position (`+0x13c`, `+0x14c`, through 00614d47), a
  tile's corner for an airport of an even side, at the tile's lowest height. The airplane's last
  step, with no waypoint left, steers by it.
- **A dead target [sure]**: an airplane turning toward its target (0054ae53, 0054af4f) reads the
  target's position with no test of life: one killed earlier in the tick is still turned toward.
- **A helicopter in a scenario [sure]**: it keeps the height and the cruise altitude its file
  records: `EEComplexUnit::Restore` reads both (005e1b48, 005e1d94), and `InitializeUnit`
  (006047ce), which lifts a new one, is called only where a unit is created (0061e96b, 0061eb6c,
  0061eccb, 0061ef29). `World::restore_hover`.
- **A passenger's load outlives its transport's [sure]**: a load goal's clone that comes up after
  the transport has dropped its load, or taken another order, stays the goal. `AdvanceGoalQueue`
  (005eae25) asks only the goal's slot 28, always yes (006159d7), and activating it (00628690, a
  garrison's 0061459e) only enters PrepareToMove. At its next waypoint the passenger asks
  (GetContainerProgress) and goes Idle: ContainerHasLostGoal (00613b44) is true when the
  container's order (`+0x1ec`) is no load, or its set lacks the passenger. A dead container's is
  activated too: in LAN game 441 the transport was sunk while its passenger walked an auto
  waypoint, and at tick 19,038 GoalIsLoadContainer, answered by the load behind the waypoint,
  dropped the waypoint and put the passenger in PrepareToMove and on towards the point.

## 7. Floating point in movement

| Function | Used for | Implementation |
| --- | --- | --- |
| `sqrt` (x87, on doubles) | distances to waypoints, waypoint lengths, tile caps, `UMArcTan2` | CRT |
| `UMArcTan2(y, x)` | desired and current yaw | `sign(y) · UMArcCos(x / sqrt(x²+y²))`; `±π/2` when `x = 0` |
| `UMArcCos(x)` | pitch, heading-difference angles, terrain tilt | table of **32768** floats for `0 ≤ x < 0.9995` indexed `round(x·32768)`; for `0.9995 ≤ x < 1` the series `t − t³/3 + t⁵/5 − t⁷/7` with `t = sqrt(1−x²)/x`; `x < 0` → `π − acos(−x)` (clamped at −1); `x ≥ 1` → 0 |
| `UMCos(x)` | every `SetOrientationYPR` (sin is `UMCos(π/2 − x)`) | wrap into [−π, π] by 2π, take `|x|`, table of 16385 floats indexed `round(|x| · 16384/π)` |
| `ROUND` then decrement | float → tile | floor |

Both tables are precomputed in the DLL's `.data` (cos table at `0x100d9130`, acos table at
`0x100e9134`) **[sure]**. The x87 runs at the precision the physics thread sets (`notes/world.md`
§6.1), so intermediate results are not plain `f32`.

---

## 8. Gaps

Subsector construction and graph costs (so the subsector layer of §2.1 is not ported); wedge
and circle layouts; `EEPMLand::virtual_4/19/20`; the head-on collision rule, the formation
exemption, `+0x347` and `class+0x620` (§3.2); the naval and helicopter slots listed as gaps in
§6; how behavior states pop waypoints and trigger repaths (the
dbunitbehavior state machine); the game constant behind the group speed cap; the circle id order;
the exact value of the path reconstruction offset; `FUN_004a3e19` and the duplicate scan's region
table (2.5.1); the graph queue and auto-paths; delivery's long-path re-plan.

---

## 9. Compared with the machine code (2026-12-21, `port/sweep-walk`)

Each function read against the port's, from the pseudocode and, where a condition or an order was
in doubt, the disassembly. Rounding was left to another pass.

| Address | In the port | Verdict | Evidence |
| --- | --- | --- | --- |
| 0054d7ae `EEPMLand::UpdateMovement` | `motion`, `physics` | same | turn, speed, step, collision, height in that order |
| 005484d9 `UpdateYaw`, 00548266 | `facing::turn_toward` | fixed | on the point itself: π/2, not no turn |
| 0054858e, 00548645, 0054880e, 005488d1 speed | `motion` | same | states, ties, the stopping distance |
| 0054de35, 00548920, 0054da82, 0054e0f1, 00549f82 | `turn_in_place`, `behavior::physics` | same | the physics actions' updates |
| 0054e275 `ResolveStaticCollision` | `land_collision` | same | tile test, slides, order code |
| 00549e61, 005498c4, 00549179, 00549a08 contacts | `collision`, `contacts` | same | walk, exemptions, push, slide, trampling, application |
| 00548a3c head-on | `head_on` | same | geometry, sides, order codes, the nudge |
| 006213d8, 00606578 arrival | `motion` | same | strict and inclusive bounds |
| 006222a8 PrepareToMove | `behavior::prepare_to_move` | fixed | the point's height; both searches dropped on the point |
| 0061ad41 EnterAction | `behavior::entry` | fixed | Idle drops the graph search too; other cases same |
| 00620c31 GetNextMoveWaypoint | `behavior::repath` | same | the last object looked at is the blocker |
| 006225e7 RepathAroundObstacle | `behavior::repath`, `behavior::approach` | fixed | the head goal's own point goes to GetDestination in the buffer: a gatherer or a passenger with no tile to test keeps it, height too |
| 0062a886, 0062bfca, 0062c344, 0062c697 standing points | `behavior::approach` | same | every row of the table |
| 0063286b, 00632a11, 006311a8, 0063234d | `behavior::{approach, moving_spot}` | fixed | sort, filters, the moving target's points; with none free the target's height is stored too (0063282c) |
| 006283f8 the base destination, 0060e540, 006132b4 | `behavior::{approach, points}`, `group_claims` | fixed | patrol, explore, heal, cast and a container's own goal claim their points; a patrol's height is the ground's |
| 0060bec0, 0060a8eb destinations | `behavior::approach` | same | heights fixed above |
| 004a1aff, 004a327e, 004a32c0, 004a2b29, 004a239f | `paths` | fixed | `TrimPath` 004a2214 never cuts; an appended path keeps the waypoints' own points |
| 004a24e1, 004a25ce bounded search | `paths` | fixed | 12 to 14 with 8 to 10 waiting |
| 004a3757, 004a37a7, 005ee4e6, 005ee3d2, 004a3f1a, 004a2034, 004a1e11 | `paths` | fixed | joins, snapping, queue, local search; the waypoints merged keep their own points |
| 004a5428, 004a5e13, 004a5ef5, 004a59c4, 004a61de, 004a5936, 00412274, 0041230d, 00412948 | `rts_engine::path` | same | lists, relaxation, ends |
| 004a35aa, 004a3492 | `paths`, `routes` | fixed | the graph half |
| 004a1681, 004a0ce8, 004a26e3, 004a2a4c, 005f0844 | `routes` | same | an auto waypoint copies the head's `+0x30` (004a26e3: set for a head that is no location goal, a heal goal being one, whose class derives from it; a group's, `AssignMemberGoals_005edf6b` at 005ee21d, is clear for one), and the port's keeps it (`Chain::engages`). `attack_move_enabled` reads the head's; `IsAttackMovePending_0061c251` walks the whole queue, the waypoints and the goal they lead to included. Until 2026-12-22 the port looked at neither, and a routed attack-move that met an enemy (hunted game 003, tick 3579), or an attack met on the way back to the contact point (71002, tick 5318), was dropped |
| 004a399b, 004a5807, 004a5fd0, 004a5f68, 0041a28c..0041aca8, 0041e318..0041e5fa, 0042e9de | `routes` | same | lists, ties, the slice and the cap, the failed search's end, gates |
| 005eae25 AdvanceGoalQueue, 0061529e | `behavior::advance_goal`, `points` | fixed | an auto waypoint that comes up is activated like any goal: one that lets the unit fight sets its target scan (`+0x2ac`) to 0, which the port left alone until 2026-12-22 |
| 0054f84c, 00550300, 0054ee13, 00550008 ships | `head_on`, `physics`, `turn_in_place` | same | each branch of the head-on rule, the three slides, the give-up |
| 0041cfff, 004125dd default step cost | `move_costs` | fixed | the area asked is that of the tile stepped onto, not of the four at the radius (0041d1cb) |
| 00412fe7, 004136b9 sea step cost | `move_costs` | same | the ring, its skip test, the shore's byte, the doubling |
| 0041d36a, 0041d4a0, 004135b5, 00413ca0 passable tile | `paths`, `water` | same | the diamond's edges, the class table, the listed objects, the water mode |
| 005db641 IssueMoveGoals | `group_move` | same | pairing both ways, lanes, fresh and queued goals |
| 006220e8 MoveToValidMapLocation | `behavior::valid_map` | same | the original zeroes the pitch and roll rates, the port yaw's and pitch's |
| 005db4b8, 005f70a3, 005f670a, 005f6809, 005edf6b, 005f7699 a group's route | `cluster_paths` | fixed | 64 requests at most, now 512 (the original has no bound); clusters, members' order, slots popped, the skip, both ways a waypoint goes in; groups upkept by age hand on by number, since each order makes its group |
| 00549ff3 the map's edge | `edge_clip` | same | read whole from the disassembly: planes' order, the crossing's range, the second push |
| 006132b4, 0060a00f a passenger's point | `behavior::loads` | fixed | the free spot's height and the rendezvous tile's are the ground's; beside a transport that cannot move the point is what the search left, found or not |
| 006136fc, 00613666, 006090ed, 006148d4 | `behavior::{loads, transport}` | same | the container goal's entry and tests |
| 004d79d9, 004d78e8, 004d8079, 004d7235 formation layouts | `group_move`, `behavior::stalking` | same | line, wedge (and its constructor 004d7f8c) and circle |
| 0060fe7e, 0060fa29, 00636734 waiting areas | `behavior::places` | same | ring order, the test, the tie |
| 0062e201 free spot | `free_spot` | same | every caller's arguments (005eeae8, 005eeeb8, 0060a00f, rally) |
| 0062c443, 006394e7 sorted rings | `free_spot`, `behavior::ranged` | fixed | the whole sort, not the closing pass, orders ties past sixteen tiles |
| 005eeae8, 005eeeb8, 005eed30 unloading | `transport` | same | order, the spot, the yaw committed |
| 006072cc, 006291a0, 006070b8, 00606e01 path hooks | `smoothing`, `path_hooks` | same | |
| 0060462a, 0060510f, 00604bbe helicopter entries | `hover` | fixed | no attempt limit: they take 8000 before the base entry; the flight's update not compared |
| 005fbba0, 005fd338 airplane entry and arrival | `behavior::{aircraft, airports}` | same | |
| 005fdef6, 005fdfb4, 005fe072, 005fe130, 005fd3d6, 005fd69d, 005fd966, 005fdc2e runways | `behavior::airports` | same | the four take-off runs and the four landings: the detour, the glide, the goal pushed before an exploration |
| 005fcec6, 005fb29a a carrier's take-off and climb | `behavior::carriers` | same | |
| 005fcaa8 a carrier's landing and brake | `behavior::carriers` | same | read whole from the disassembly: the detour's test, its start handed on, both height tests, the goal |
| 005fb8e7 an airplane's flight goal point | `flight_path::takeoff_aim`, `behavior::explore` | same | the goals' order; an exploration at the corner picks its place first |
| 1003b6ac `GetMeshZ` | `rts_engine::map::mesh_height` | same | every step and store; its result stays on the stack, which only Time Warp's lift and return go on computing with (004acf74, 004acda7: fixed) among the callers that touch the state |
| 0060af05, 0062cf6a attack destination | `behavior::ranged` | same | |
| 00632cf4, 0063234d, 0062cd76, 0062cd12, 00632a8b hand to hand | `behavior::{melee, moving_spot, wall_side}` | fixed | a target given up leaves the point its search wrote (00632829, 0062bfca), not (0, 0) |
| 00614939, 006072e3, 00605699, 00608e30, 00608e7f rendezvous | `ship_rendezvous`, `group_load` | same | |
| 00607410, 006092f3, 00609869, 00609c7b, 0060979a, 006096df, 00609523 unload approach | `unload_approach` | same | lists walked backward, the last of equals, both reach tests |
| 0041b9c9, 0041ec45, 004288a7 what stands in the sub-sector graph | `subsectors` | fixed | a mine without hit points stays, a foundation still to begin does not count, and a building on a shore's shallows (kinds 8 and 9) counts |
| 00554887, 005f62fd, 005dd18b the size of a selection and of an order's groups | `group_move::MEMBERS_MAX`, `lockstep::original_orders` | fixed | no bound: 252 units were the most here, now 1,260 (`notes/network_messages.md` 3.3.1) |
| 0060fe7e, 00636734 waiting spot | `behavior::places` | same | the sort, both passes, the kinds allowed |
| 0051216a, 00512257, 004c0201 the slope's samples | `motion::ground_either_way` | fixed | past the map's diamond a sample keeps the point's own height |
| airplane and helicopter flight steps, submarines | `flight`, `hover` | not compared here | |

A path in a game the original saved keeps every point and height (`restore_path`). Known and
left: a gather goal waiting behind another keeps its standing point
without its height.

---

## Implications for the port

A minimal design that keeps the original's behavior and is deterministic under the port's
`f32`-restricted rules (`PORT.md`):

1. **Units.** Store position as `f32` tiles, yaw in radians, speed and yaw rate as `f32`, plus the
   tile, a fixed-capacity waypoint stack with cumulative lengths, and the collision counter in
   milliseconds. Read max speed, acceleration, angular acceleration and max angular velocity from
   dbobjects (`0x94`, `0x98`, `0x9c`, `0xa0`) and the two collision spheres (`0x200`, `0x204`).
   Precompute reciprocals at load like the original.
2. **Step.** With the fixed 50 ms tick, `dt = 0.05 × game speed` (or run more ticks): turn with the
   three-state angular controller, then the three-state speed controller (stopping distance by the
   discrete `k(k+1)/2` sum), translate, test the destination tile, slide x then y, clip to the map
   diamond, set `z` from `GetMeshZ`. Arrival: last waypoint within 0.05; intermediate within the
   inner sphere on the waypoint's tile. Pop waypoints in the behavior layer, as the original does.
3. **Trigonometry.** Implement `cos`/`acos`/`atan2` as the original does: two lookup tables (16385
   cos values over [0, π], 32768 acos values over [0, 1)) generated once at startup by our own
   deterministic routine built from `+ − × ÷ sqrt` (a fixed-iteration series), plus the 4-term
   arctan series near 1 and the same wrap rules. Table lookup with `round` is exactly
   reproducible on every peer and matches the original's coarse angles. Use the bit-exact `sqrt`
   already in `crates/rts_engine`.
4. **Pathfinding.** Integer A* on tiles: costs 10/14 plus the obstacle penalties (+50/+150, ×2
   for large units), Manhattan×10 heuristic, the N, W, E, S, NW, NE, SE, SW neighbor order, the
   one-corner diagonal rule, reopening of closed nodes, the adjacent-to-blocked-goal success rule,
   tile caps from distance × {375, 140, 145} (40 across continents), and the lowest-`f` passable
   fallback. For tie-breaking either port the 53-bucket hash plus 15-entry fast list exactly
   (identical paths to the original) or use a binary heap keyed by `(f, insertion sequence
   descending)`, which keeps the original's LIFO-among-equals flavor and is simpler; lockstep
   only needs our peers to agree.
5. **Scheduling.** Keep path requests in a synchronized FIFO: run the first 15-expansion slice
   when the command executes, then each tick round-robin slices (cap growing by one to 32) until 32
   expansions are spent. Results then arrive on the same tick on every peer. Done: `game::paths`
   (2.5.1). A per-search
   fixed-capacity node pool sized by the largest tile cap bounds memory.
6. **Hierarchy.** Start without subsectors: bounded local search, then full tile A*. Add the
   subsector graph (auto waypoints at subsector centers) once its builder is read; areas and
   continents (flood fill per passability class) are needed early for the 40× unreachable cap and
   for transports.
7. **Collisions.** Tile blocking by buildings and stationary units, mobile units passing through at
   tile level, soft pushes from contact pairs built in tile order, and the `ObstacleDetected`
   threshold `uniform(0.75, 1.25) × 4000 ms` drawn from the simulation's random generator.
8. **Groups.** Group speed = mean of members capped at slowest × factor; line formations with
   spacing scaled by the largest outer collision sphere; four category groups per move command.
9. **Checksum.** Positions, speeds, yaw rates, waypoint stacks, collision counters, the path queue
   and its in-progress searches all belong in the state checksum, as the original's OOS dump
   shows.

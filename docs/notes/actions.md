# Empire Earth unit actions: the land state machine, condition by condition

Scope: everything a land military unit's behavior table (`Land` behavior group: the `land.tai`
script and its includes `Generic Attack`, `Generic Movement`, `Generic Death`) needs to run:
what each condition tests, what entering each action does, what happens each tick inside an
action, how the evaluator drives it, and how attack and move orders start it. It builds on
`notes/units.md` §3.3–§4.2 (format, ids, evaluator outline), `notes/combat.md` §2–3 (range,
facing, firing) and `notes/movement.md` §1–3 (movers, waypoints, paths), and does not repeat
them. Addresses are in the base-game EXE; function names are those in `named/src/empire-earth/`.
Constants were read from `binaries/Empire Earth.exe`, database values with `cargo db show`.

Confidence tags: **[sure]** read directly (decompilation checked against the disassembly where
it was ambiguous); **[likely]** one clear reading; **[guess]** plausible, not confirmed;
**[gap]** not found.

Notation: `u` is the unit (`EEComplexUnit`, offsets from the unit), `class` is `u+0x2c`,
`stats` is `u+0x34`, `owner` is `u+0x18`. Two goal pointers matter and are easy to confuse:

- `head` = `u+0x1f0`: the front of goal queue 0 (`FUN_005efc7c`).
- `order` = `u+0x1ec`: the first goal of queue 0 that is **not** an auto-waypoint location goal
  (type 1 with `+0x32` set), or null (`FUN_005efc8e`). Every condition reads `order`, not
  `head`. They differ only while a path's intermediate auto-waypoints are queued in front of the
  real order.

---

## 1. Data the conditions read

### 1.1 Goals **[sure unless marked]**

Base `EEUnitGoal` (ctor `FUN_006283ab`):

| Offset | Meaning |
| --- | --- |
| +0x04 | u8, always 1 (slot 3 returns it) |
| +0x05 | type: 1 location (`EEUGLocation`), 2 attack unit, 3 attack ground, 7 load transport, 9 patrol, 10 explore, 11 cast calamity, 12 load garrison (the types read by the conditions below; 4 is used for citizens' gather goals **[guess]**) |
| +0x08 | resume action id (default 5000; `FUN_005f05bd` with `keep` writes the unit's current action here when another goal is pushed in front) |
| +0x0c | game time the unit last entered an action under this goal (slot 24 writes, slot 13 reads; written at the end of `EEUnitClass::virtual_29`) |
| +0x10 | creation time; +0x14 global serial |
| +0x18 | path attempt counter: +1 on every PrepareToMove entry (§3.3); slot 23 sets it |
| +0x1c | **player-initiated** (u8): set for orders from a player command, clear for goals the AI makes |
| +0x1d | u8, set on a fresh (non-queued) move order (`FUN_005db641`); passed to the path request |

`EEUGLocation` (0x38 bytes, ctor `FUN_00614d47(point, player_initiated, +0x30, +0x31, +0x2c,
+0x32, +0x34)`): `+0x20/+0x24/+0x28` point; `+0x2c` facing yaw to take on arrival; `+0x30`
**no-engage** flag (0 lets the unit attack what it meets on the way; see AttackMoveEnabled and
`FUN_0061c251`) **[likely: meaning from its two readers]**; `+0x31` facing required; `+0x32`
auto-waypoint; `+0x33` use formation; `+0x34` path mode (1 asks the path request for mode 15
once, then becomes 2).

`EEUGAttackUnit` (0x40 bytes, ctor 0060ad45): `+0x2c` attacker, `+0x30` target (a chain's head,
with a part below it and no container, gives way at once to the part `PickGateChainPart_006311a8`
picks, except for priests; a group's members take copies made with the leader still as the attacker,
0060b017, so a priest at the front keeps them all on the head: mixed 320 at tick 6,242; the
crowding count still goes up on the head; ported,
`game::crowding`; a dead part stays linked, 005ed43f never clearing `+0x1d0`, and is picked and
attacked when nearest, as an airport's deleted runway piece in mixed 1020 at tick 11,793),
`+0x34/+0x38` the target's tile when the path was last planned (set at creation and again by
`GetDestination` 0060af05 → `FUN_0060b9d8`), `+0x20..+0x28` destination point.

Slot 28 of `EEUGAttackUnit` (0060b96b, read with the disassembly) asks no life and no place:
a target object, another player's, one the attacker's player is at war with, and an attacker
class with no ammunition or a target class that can be damaged (slot 26) whose family the
table as read gives more than 0. A dead or garrisoned target keeps the goal valid, so it is
activated again when it comes up and its own conditions end it **[sure]**; the port does this in
`World::attack_valid` (2026-12-03), for both `DropUnsuitedGoals` and the goal coming up.
`EEUGAttackGround`: `+0x20/+0x24` the ground point.

Goal virtual slots used by the state machine:

| Slot | Base `EEUnitGoal` | `EEUGLocation` | `EEUGAttackUnit` | `EEUGAttackGround` |
| --- | --- | --- | --- | --- |
| 2 GetDestination | 006283f8 | base | 0060af05 (also refreshes +0x34/+0x38) | 0060a8eb |
| 11 attempt limit | 3 (006285bf) | 3 | `+0x18 + 1`, so never reached (0060b26a) | 3 |
| 12 initial action | – | 8000 PrepareToMove (0061614c) | 2013 CheckRange (004c2099) | 2013 |
| 16 action-entry hook | none (0054a4c7) | none | 0060b26f (§3.2) | 0060ab08 (§3.2) |
| 21 activate | set action = slot 12, run entry (00628690) | 0061529e: Idle (or TurnToUnitFacing if `+0x31`) when already exactly at the point, else PrepareToMove; clears the scan timer `u+0x2ac` when `+0x30 == 0` | InitialAttackState 2016 (0060b498) | 2016 |
| 25 condition hook | answers only 9014 UnitFacingNotRequired = 1 (0062871e) | 006153a3 | 0060b5cb | 0060ac49 |
| 28 still valid | pure virtual | always 1 | target exists, other owner, at war, and (my ammo type `class+0x4c8 < 0` or `target class` slot 26 true and family table `[target family][my ammo] > 0`) (0060b96b) | `class+0x3fc != 0` (has a projectile) (004c209f) |

### 1.2 Stance **[sure]**

`u+0x208` points to an `EEUnitBehavior` (12 bytes) built by the dbunitbehavior loader
`FUN_004d6a51` from bytes 0x6c–0x72 of the record. (`notes/units.md` §1.4 calls it an index; it
is a pointer into the vector that `EEMSetUnitBehavior` indexes.) Names below are from the
conditions that read each byte; values from `game/data/db/dbunitbehavior.dat`:

| Byte | Record | Meaning (reader) | Scout | Stand Ground | Guard | Harass | Cautious | Aggressive | Healing Hero | Morale Hero |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| +4 | 0x6c | moves freely (CanIMoveFreely) | 1 | 0 | 0 | 1 | 1 | 1 | 1 | 0 |
| +5 | 0x71 | melee units move freely | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 1 |
| +6 | 0x72 | ranged units move freely | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| +7 | 0x6d | pursues past initial-contact LOS | 0 | 0 | 1 | 0 | 0 | 1 | 0 | 0 |
| +8 | 0x6e | engages enemies (CanITargetEnemies, CanISeeEnemy, ShouldIRetaliate, assists in `virtual_54`) | 0 | 1 | 1 | 1 | 1 | 1 | 0 | 1 |
| +9 | 0x6f | returns to initial contact location | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 1 |
| +10 | 0x70 | flees when attacked (ShouldIRun, CanFlee) | 1 | 0 | 0 | 1 | 0 | 0 | 0 | 0 |

`schemas/dbunitbehavior.tsv` names 0x6e `assists_attacked_allies`; it is the general "engages"
switch.

"Melee" below is `class+0x61a`, dbobjects byte 0x3b0 (`EEUnitClass::EEUnitClass` 0061c35b):
1 for clubmen, swordsmen, spearmen, pikemen, cavalry, heroes, wolves; 0 for archers, gunners,
siege. **[likely: meaning from the data]**

**Attack-move pending** (`FUN_0061c251`): some goal in queue 0 is a location goal with
`+0x30 == 0`. Most stance tests are overridden by it. **[sure]**

### 1.3 Unit fields used here **[sure unless marked]**

| Offset | Meaning |
| --- | --- |
| +0x118/+0x11c/+0x120 | **initial contact point** (x, y, z = 0) |
| +0x214 | **initial contact yaw**; −10000 (`DAT_00832060`) means "no initial contact location" |
| +0x1dc | last attacker (ref-counted; set by `TakeDamage` through `FUN_00617917`) |
| +0x200 | nonzero suppresses CeaseFire and takes the unit off the normal `UpdateUnit` path **[gap: meaning]** |
| +0x20c | object blocking the next waypoint (`FUN_005eff37`) |
| +0x248 | ms spent blocked (slides); reset by `FUN_005e9770` and on popping a waypoint |
| +0x260 | animation index (0 attack, 8 attack "high", 7/8 idle, 0xd walk, 2 citizen carry, 5 decay) **[likely]** |
| +0x178 | current animation frame; `class`-model table `+0x3f8 + 4·anim` is the frame at which a shot is released |
| +0x264 | physics action: 0 follow waypoints, 1 turn toward target, 3 stand, 4 stop, 5 turn to facing, 6 dead (from the entry code below; `notes/units.md` §1.4 calls 3 "dying", which does not fit). It is state: `FUN_00549f82` runs it every tick, and an entry that sets none leaves the last one running, so a walk goes on through GetNextMoveWaypoint and LookForEnemies (`game::behavior::physics`, `notes/parity.md` 7.15) **[sure]** |
| +0x2a0 | reload countdown, ms (Reloaded is `== 0`) |
| +0x2ac | target-scan countdown, ms; refilled from `class+0x564` (dbobjects 0x1dc: 2000 ms for most soldiers, 1000 for towers and heroes) after each scan; counted down by `FUN_005fe985` |
| +0x330 | path "order code" (u16), cleared by NoMoreWaypoints and ArrivedAtMoveWaypoint |
| +0x337 | animation hold flag (set: no shot is released; also read by DyingAnimationFinished) |
| +0x33e / +0x33f | path received / arrived at waypoint (written by a step, cleared as Advance is entered and not as the waypoint is popped, 005edcf4: a unit that has arrived keeps it) |
| +0x8c | waypoint count |

---

## 2. Conditions

How a condition is answered (`EEUnitClass::virtual_39` 0061b677; land classes do not override
slot 39, `EEUCLand` vtable 00832194) **[sure]**:

1. If `order` is non-null, ask `order`'s slot 25 hook. A true answer returns **2 if `order !=
   head`** (auto-waypoints are queued in front of it), else 1.
2. Otherwise fall into a switch on the condition id. Ids the switch does not list answer 0.

So a condition handled only by a goal hook is 0 whenever the unit has no goal of that class;
the hook can only make a condition true, never false. Only the hook path can produce a 2.

### 2.1 Every condition the land table uses

"Hook X" = answered only by that goal class's slot 25; "switch" = `virtual_39`'s own switch.
`d²` is a squared 2D distance. All "the target" rows use `order`'s `+0x30`.

| Id | Name | Where | Test (true when …) | Tag |
| --- | --- | --- | --- | --- |
| 2003 | EnemyUnitDestroyed | hook AttackUnit | target HP (`+0x3c`) < 1, or target tile x = −10000 (off map) | sure |
| 2013 | UnitInWeaponRange | hook AttackUnit | `FUN_005f0ce8` (combat.md §2.2: aim-point `d² ≤ range²`, building allowance, line of fire) | sure |
| 2022 | UnitNotOnMap | hook AttackUnit | target tile x = −10000 | sure |
| 2026 | EnemyUnitNoLongerVisible | hook AttackUnit | only when the owner is human (player slot 29) or LOS `stats+0xa4` < range `stats+0x9c`: the target is not visible to the owner (`FUN_00631b64(target, owner, 0)`); otherwise never | sure |
| 2027 | FacingEnemyUnit | hook AttackUnit | `EEUnitClass_cpp_0061fc51(u, target, 0)`: target position (or tile center when it has no body) within 2.5° of the facing (combat.md §2.2) | sure |
| 2028 | EnemyUnitInsideFiringArch | hook AttackUnit | same with mode 1: within half the firing arc `class+0x45c` | sure |
| 2029 | AttackMoveEnabled | switch | `order` is a location goal, `class` slot 4 is true (unit classes 3, 4, 5, 7, 8, 10, 13, 14, 15, 17, 23, 26, 27; `notes/movement.md` 4.1.9), and the goal's `+0x30` (no-engage) is 0 | sure |
| 2033 | AttackerIsRangedUnit | hooks AttackUnit and AttackGround | range `stats+0x9c` > 1.0 (it is about this unit, despite the name) | sure |
| 2034 | EnemyUnitMoved | hook AttackUnit | target's tile ≠ the tile recorded when the path was planned (`+0x34/+0x38`); off the map (−10000) it always has | sure |
| 2035 | EnemyWithinMinimumRange | switch | `order` is type 2 or 3, and `d²` from `u` to the aim point (`FUN_00633413`; type 2 via `FUN_00633541`, type 3 via `FUN_0060a86b`) is **less than** `min_range² ` (`class+0x41c`); 0 for other goals | sure |
| 2036 | CeaseFire | hook AttackUnit | (target is mine, or my owner's stance toward the target's owner `owner+0x9e4[slot]` is 0) **and** `u+0x200 == 0` | sure |
| 2039 | IsAttackerInRetaliationRange | switch | `u+0x1dc` set and `d²` (positions `+0x13c/+0x14c`, `FUN_00406d5e`) < retaliation range², below; an attacker aboard or indoors stands at (-10000, -10000) (`TakeUnitOffMap_005ef8a8`), so it is never in range, nor in the unit's zone (2040, `InSameZone_005ecad0`): the unit it shot does not hit back (mixed game 1120, tick 26,497) | sure |
| 2040 | AttackerIsReachable | switch | `u+0x1dc` set and `FUN_005ecad0(u, attacker)`: same tile-connectivity zone (`FUN_004256be`, else the zone table at `DAT_00917cc4`) **[likely: "reachable" = same zone]** | sure |
| 2041 | CanDamageAttacker | switch | `u+0x1dc` set, attacker `class` slot 26 true, and family table `DAT_008d200c[attacker family +0x4c4][my ammo +0x4c8] ≠ 0` | sure |
| 2042 | BlockedByWall | hook AttackUnit | not a high shooter (`stats+0x15c == 0`) and the line of fire is blocked (`FUN_00637f5a`, combat.md §2.4) | sure |
| 2043 | AttackerIsNotBuilding | switch | `u+0x1dc` set and the attacker's family (`class+0x4c4`) is not 3 (no `HasValidAttacker`; no script asks it) | sure |
| 2044 | Reloaded | switch | `u+0x2a0 == 0` | sure |
| 2045 | CanFlee | switch | stance +10 and no attack-move pending | sure |
| 2047 | CanITargetEnemies | switch | stance +8, or attack-move pending | sure |
| 2048 | EnemyInsideInitialContactLOS | switch | `order` is type 2 or 3 and `d²` from the initial contact point `u+0x118` to the target's aim point ≤ LOS² (`stats+0xa4`), the aim point's height zeroed and the contact point's kept (0, but the height it flew at for an airplane, 005fc3ef); type 3's point is the goal's own, slot 10. Does not check that the contact point is valid. | sure |
| 2049 | ReturnsToInitialContactLocation | switch | stance +9 and no attack-move pending | sure |
| 2050 | CanIMoveFreely | switch | stance +4, or (melee ? stance +5 : stance +6) (`FUN_004d6b5b`), or attack-move pending | sure |
| 2051 | CanIPursuePastInitialContactLOS | switch | stance +7, or attack-move pending | sure |
| 2052 | HasValidInitialContactLocation | switch | `u+0x214 ≠ −10000` | sure |
| 2053 | LocationInsideFiringArch | hook AttackGround | `EEUnitClass_cpp_0061fcaf(u, point, 1)` (half the firing arc) | sure |
| 2054 | LocationInWeaponRange | hook AttackGround | `FUN_005f0e42(u, floor x, floor y)`: melee classes ask class slot 30 (005ecc45: the unit's own tile or one round its footprint); no projectile or a projectile not of kind 9/11: `d² ≤ range²` from the unit's position to the tile's whole coordinates (`FUN_004446ae`); arrow/shell kinds: a ballistic solution exists to that corner at the tile's lowest height (`FUN_0062cbb3`) and, unless a high shooter, the line of fire is clear (`FUN_00637d65`) | sure |
| 2055 | TargetIsSpecialEnemy | hook AttackUnit | target is a gate (`class+0x4b4 == 25`), `FUN_00414bea(gate)` is false, and the outermost container of the gate is not in action 15001 Closed (`EEUGAttackUnit_cpp_0060b175`) | sure (meaning [guess]: an open gate) |
| 2056 | EnemyUnitHasNotMovedOneTile | hook AttackUnit | target's tile = the recorded tile | sure |
| 2057 | UnitIdleOrAttackingDefenselessBuilding | switch | `order` is null, or it is type 2 whose target's class slot 21 is true (a building) and whose target's attack `stats+0xd8` is 0 | sure |
| 5000 | TakingLightDamage | switch | last-seen HP `u+0x29c` > HP `u+0x3c`, for every unit (`notes/citizens.md` 3.1) | sure |
| 5005 | EnemyUnitReachable | hook AttackUnit | `EEUGAttackUnit_cpp_0060b1ea`: melee units first need the same zone (`FUN_005ecad0`); then a path test `FUN_0062d696(u, target)` must succeed and the goal's attempt counter `+0x18` must be ≤ 25. On failure it calls `FUN_005e8651(target)` unless `FUN_005ec9bb(target,1)` (§2.3). The target is the goal's own object (`+0x30`), with no test of its life: one replaced earlier in the tick (`ReplaceUnitWithClass_0062f192`) is asked about dead, where it stood | sure |
| 5009 | GoalIsLocation | switch | `order` type 1 | sure |
| 5010 | GoalIsUnit | switch | `order` type 2 | sure |
| 5016 | GoalIsPlayerInitiated | switch | `order` non-null and `+0x1c ≠ 0` | sure |
| 5017 | GoalIsExplore | switch | `order` type 10 | sure |
| 5018 | AlwaysTrue | switch | always | sure |
| 5021 | GoalIsNotPlayerInitiated | switch | `order` null, or `+0x1c == 0` | sure |
| 5022 | UnitHasGoal | switch | `order` non-null (auto-waypoints alone do not count) | sure |
| 5023 | GoalIsAttackLocation | switch | `order` type 3 | sure |
| 5027 | LocationOffMap | switch | the position's floored tile (`+0x13c`, `+0x14c`, floored into unsigned tiles) is outside the map's row spans (`DAT_009183bc+0x17c6ec` rows, `+0x17b598` spans) | sure |
| 5028 | LocationWayOffMap | switch | `GETransformation::DistanceTo` from the tile's centre (`u+0x1c`, `u+0x20` plus 0.5) at the cruise altitude `u+0x210` to the position (the double root, unrounded) is above `dbworld` row 78 (`DAT_00917bb8+0x888`, 7.0) | sure |
| 6000 | DyingAnimationFinished | switch | `u+0x337` set, or the model's per-animation word (`model+0x468 + 4·anim`, model from the unit's slot 21) is 1 | sure (meaning [likely]) |
| 6001 | ResourcesRottedAway | switch | resource amount `u+0x40 == 0` | sure |
| 6002 | UnitRottedAway | switch | rot timer `u+0x2a8 == 0` | sure |
| 8000 | MovePreparationComplete | switch | path received `u+0x33e` and at least one waypoint | sure |
| 8009 | NoUnexploredAreasLeft | hook Explore (0060f568) | the hook answers 0 and the switch does not list it: **never true** | sure |
| 9000 | ObstacleDetected | switch | `u+0x20c` set (a blocker abandoned the next waypoint), or blocked time `u+0x248` > threshold, threshold = `uniform(0.75, 1.25) × 4000` ms drawn from the simulation `URandom` **every time it is tested**, ×0.5 for a moving melee unit whose `order` is type 2, ×1.5 for a moving citizen (kind 6/22) whose `order` is type 4; when it fires on time it zeroes `u+0x248` | sure |
| 9004 | ArrivedAtMoveWaypoint | switch | `u+0x33f`; also clears `u+0x330` | sure |
| 9005 | NextWaypointRetrieved | switch | with 0 or 1 waypoints left, first finish any pending path request now (`FUN_005eb119`, below); true unless still 0 waypoints | sure |
| 9006 | NoMoreWaypoints | switch | 0 waypoints. When 0 and the unit is not waiting on a graph request (or is in the path queue), `FUN_005eb119` is called first and the count re-read; on true clears `u+0x330` | sure |
| 9013 | GoalIsPatrol | switch | `order` type 9 | sure |
| 9014 | UnitFacingNotRequired | hooks | every goal answers 1, except `EEUGLocation`: 1 unless `+0x31` is set and it is the last goal in queue 0; with no goal 0 (0061b677 has no case for it), so a carrier with none stays in AirportOpen | sure |
| 9015 | CompletedUnitFacing | hook Location | `FUN_00614f52`: yaw within 1° (0.01745) of the goal's `+0x2c` (difference wrapped once into [−π, π)); on success snaps the orientation to exactly that yaw | sure |
| 9016 | ShouldMoveToNextAutoWaypoint | switch | `FUN_005f0844`: `head` is an auto-waypoint location goal, queue 0 has ≥ 2 goals, no path or graph request pending; then true when waypoints left ≤ `L`, or ≤ `2L` (another scale for classes with `class+0x5d4 & 4`) and a region test on the next goal passes **[likely]**. `L` (`DAT_00917dc8`) is 8, 10, 12, 14, 16 or 18 by map size (`FUN_0042434f`, thresholds 43/59/76/106/161/221) | sure |
| 9017 | OneWaypointRemaining | switch | exactly 1 waypoint and no path request queued for the unit (`FUN_004a151c`) | sure |
| 11003 | SearchingForAreaToExplore | hook Explore | explore goal `+0x44 ≠ 0` | sure |
| 12000 | GoalIsLoadContainer | hooks LoadTransport / LoadGarrison | goal type 7 / 12 | sure |
| 12001, 12002 | GoalIsUnloadTransport, ContainerInRange (a transport's) | hook UnloadTransport 00615fc4 | type 8; the point within reach, somebody aboard and the first occupant's reach test (`notes/movement.md` 5.4; `game::behavior::unloads`) | sure |
| 12002, 12004, 12005, 12007, 12011, 12012, 12015, 12016 | container conditions (a passenger's) | hooks `EEUGLoadContainer` 00613b1a and `EEUGLoadTransport` 00614b6c | 12002 not the container itself, the container's hit points at least 1, the passenger loadable (00613666) and in the transport's reach (006090ed); 12004 container gone or hit points below 1; 12005 its action Idle; 12007 hit points at least 1 and slot 0x80 (loaded); 12011/12012 the rendezvous point (the container's own `+0x54`, a passenger's `+0x5c`) within / beyond 1.0 (`FUN_0060a845`); 12015 the container's order goal (`+0x1ec`, behind any auto waypoints) no load-container goal, or the passenger not in its set (`FUN_00664fda`); 12016 hit points at least 1 and no waypoints (`+0x8c`) | sure (ported for transports: `game::behavior::loads`, `notes/movement.md` 5.2.1) |
| 12014 | GoalIsNotAttack | switch | `order` type is neither 2 nor 3 (true with no goal) | sure |
| 20000 | ShouldIRun | switch | stance +10, no attack-move pending, a valid attacker (`FUN_005f1214`, below), and `order` null or not player-initiated | sure |
| 20001 | ShouldIRetaliate | switch | valid attacker; stance +8 or attack-move pending; `order` not player-initiated; attacker's class slot 26 true and the family table entry ≠ 0 (I can hurt it); if `order` exists it must be type 2 against a building with zero attack; `d²` to the attacker < retaliation range²; attacker in my zone (`FUN_005ecad0`) | sure |
| 20002 | CanISeeEnemy | switch | stance +8 or attack-move pending, then the **target scan** (§2.2) found something | sure |
| 5004 | EnemyUnitSpotted | switch | the target scan (§2.2) found something | sure |

Retaliation range²: when the owner is a computer player (`owner+0x9b4 ≠ 0`), that player's
`+0xc40`; otherwise `DAT_008d0530`, which the dbcpbehavior loader `FUN_004d070e` sets to
attribute 48's float at record `+0x30` **squared**: 8.0 → 64, so 8 tiles. A trigger's Set AI Variable 48
writes a computer player's copy (`+0xc40`) as given, unsquared (005b0581, `Variables::float`). **[sure]**

Valid attacker (`FUN_005f1214`) **[sure]**: `u+0x1dc` is kept only while the attacker is still
attacking `u`: its `head` is an `EEUGAttackUnit` on `u`, `u` is in its weapon range
(`FUN_005f0ce8`), and its line of fire is clear (or it is a high shooter / `class+0x5e9`); or its
`head` is an `EEUGAttackGround` whose point lies within the attacker's area-effect radius
(`stats+0xa0`) of `u`. Otherwise `u+0x1dc` is released and cleared. So ShouldIRun and
ShouldIRetaliate also clean up a stale attacker as a side effect. They ask as soon as the
pointer is set (0061b6fd, 0061c14f, 0061c020), so an attacker whose body has been deleted is
forgotten too, but only when one of them is asked: of two soldiers hit by the same dead unit, one
held it still and was in danger to its computer player (00463b77), the other not (powers game 902,
tick 18,103). The range test leaves the
attacker on the weapon mount that reached (`+0x2e8`), and the line of fire after it starts from
that mount, not the one it had before (005f129f): the port forgot a battleship bobbing on the
water where NeoEE keeps it (mixed game 5108, `World::attacks_still`).

### 2.2 The target scan: EnemyUnitSpotted / CanISeeEnemy (`FUN_0061ac11`) **[sure]**

This condition **creates the attack goal** when it is true:

1. It scans only when the scan countdown `u+0x2ac` is ≤ 0, or `order` is a location goal with
   `+0x30 == 0` (attack-move: scan every evaluation). Otherwise it is false.
2. Scan center: the initial contact point (`u+0x118`, floored) when the unit has one, its stance
   returns (+9) and `order` is not player-initiated; else the unit's own tile.
3. `FindTargetInBox_0062ebee(u, x, y, 1.0)`: a box of half-size `ceil(max(LOS, range))` tiles
   around the center; nothing if the unit's attack `stats+0xd8` is 0 or the influence cells over
   the box hold no other player's threat (`EEInfluenceTable::SumOthersValueInWorldRect_0063dad6`,
   the all-players entry less the owner's, whatever the stances). Otherwise
   `PickAttackTarget_0062e99d` picks a target with the **dbaiunittargeting** record of how the
   unit fights (melee 0, `LOS ≥ range` 1, `range > LOS` 2: `GetTargetingRecord_0062ea64`).
   - **Who is weighed** (`IsAttackableCandidate_00639993`): another player's, at war, HP ≥ 1, not
     frozen (`+0x33b`), its anchor tile in the box.
   - **In what order.** The region table's cells over the box (3 tiles a side) go into two lists,
     those at most one cell from the unit's own and the rest. A shooter (`FUN_0063969a`)
     scrambles each list (`ScrambleCandidates_0040cfc7`) by the tick's draw rounded to 0 or 1
     (`EEPhysics+0xb0`) and walks the cells from the back, each cell's units from the back; the
     far list only when the near one chose nobody. A melee unit (`FUN_00639d7d`) sorts the near
     cells' candidates by squared distance from its own position, equals as met, then walks the
     far cells as a shooter does. The walk ends when a candidate is *chosen*. A building is
     listed in every cell its footprint touches (`AddUnitToGridCells_006368f4`), so it is met in
     the first of them walked; a candidate wider than a tile met again is passed over (the list
     at the walk's `+8`, `GetTargetWeight_006399ca`'s first test).
   - **The tests** (`GetTargetWeight_006399ca`): the squared distance to the aim point
     (`SquaredDistanceToAimPoint_00633541`), from the unit, or from the middle of the centre tile
     when that is not the unit's own, at most `max(LOS, range)²`; one of the world's (slot 0)
     only while its attack goal targets the unit and the unit is no guard tower (`+0x61e`,
     `FUN_0062d611`); no wall (`+0x612`) but a guard tower; a class that may be targeted
     (`FUN_006319bc`); not a foundation unbegun (slot 22) nor an open gate door; seen by the
     owner; if it is itself a priest (its class's `+0x4b4`, 00639b2a), one the unit can convert or
     attack (nothing of the kind is asked of a priest that scans); not given up (2.3); for a unit that
     cannot move in mode 1, nearer than its range; not inside the minimum range; a family factor
     above 0; and a clear line of fire.
   - **The score**: word 0 if the target attacks the unit, 2 if in range, 4 if its attack is less
     than the unit's (rounded), 3 if it is slower, 8 if it cannot move, plus word 7 over the
     squared distance and word 6 times the family factor, each rounded to nearest. A target of
     object word 5 (0 as shipped, none) scores 0 and is chosen. The score must pass the best so
     far (−100,000 at first) and the unit must have a way there (`CanPathToUnit_0062d696`), or
     the candidate is given up; a score of word 9 or more is *chosen*.
4. On a hit: a new `EEUGAttackUnit(u, target, player_initiated = 0)` replaces the head of
   queue 0 with `keep` set when the current `order` is a location, patrol or explore goal (so
   that order resumes after the fight), the owner's `+0xa28` flag is raised, and it returns 1.
5. Either way after a scan, `u+0x2ac = class+0x564`.

Because conditions are evaluated in script order and `allof`/`anyof` short-circuit, the scan
runs only when the earlier conditions of its transition held.

The port: `game::behavior::target_scan`, whole. It reads the shipped records (the user's table
is checked to hold them, `crates/game/tests/users_targeting.rs`).

### 2.3 Targets given up on (`+0xa0`; `MarkTargetUnreachable_005e8651`, `IsTargetMarkedUnreachable_005ec9bb`)

A unit keeps a deque of 24-byte entries at `+0xa0` (size at `+0xb0`): its own tile and the
target's tile when marked (`+0x1c`, `+0x20` of each), the target's id (`+0x24`) and an expiry,
the game clock in milliseconds plus 30000 **[sure]**.

- **Mark** (`005e8651`): found by id, only the expiry is renewed and the tiles stay as first
  recorded; otherwise a new entry goes on the back **[sure]**.
- **Look up** (`005ec9bb(target, still)`): not found is false. Expired (clock ≥ expiry): the
  entry and **every entry after it** are erased, false. Live: true, unless `still` is set and
  either unit has left the tile recorded, when that entry alone is erased and it is false
  **[sure]**. Nothing else removes entries in play **[likely]**.
- **Who marks and asks**: EnemyUnitReachable (5005, above); the target weight of the target
  scan (`GetTargetWeight_006399ca`: asks last of the candidate's tests, and only when the set
  holds any; marks a candidate whose `CanPathToUnit_0062d696` fails); the allies a retaliation
  calls (`00623450`: an ally that has the attacker marked stays out, one that cannot path to it
  marks it; the victim is asked too, which drops its own stale mark of the attacker); `RepathAroundObstacle` 006225e7 (a melee unit blocked near a wall target);
  `HandleUnreachableTarget_0062cd76`; and the computer's attack sub-group units
  (`FindBestTarget` 004620df, `CanAttackTarget` 00463b0d) **[sure]**.
- **A rebuilt unit** (an upgrade, a new owner) starts with none, and the old one's go with it.
  Until the tick's end a computer player's group still holds the old unit, dead on its tile, so
  `CanAttackTarget` answers by its marks **[sure: NeoEE's game 5019, tick 11,551]**.

In the port (`game::behavior::unreachable`, saved and checksummed): the set is ported with the
lookups of 5005, the target scan and the retaliation's allies, and the marks of 5005's attempt
limit and the target scan's path test; the repath, `0062cd76` and the computer's
lookups are not wired **[gap]**. The repath marks a wall target, or the target of an order no player gave, before its melee search (`game::behavior::repath`). A new mark goes in front of the deque (`FUN_005f1a58`, a `push_front`), so an expired one, erased to the end, takes the older marks and leaves the newer **[sure: 5f1a85..5f1ac9]** (until 2026-12-20 the port appended, and lost the newer). A unit holds its eight
newest entries and the older wait in a pool all units share, 1,048,576 places
(`game::given_up`) **[port-only]**: one unit of a user's game held at least 250 at once. Past them
the game stops. Until 2026-12-25 there were 65,536, and past those a mark was let go in silence: a
saved game of four computer players filled them within 4,500 ticks (86,016 at once with room for
them), one of its soldiers went on attacking ten targets NeoEE's had given up, and the draws parted
4,485 ticks after the load. A save of the original's holds no marks, so every unit starts without. Until
2026-12-20 the ninth pushed the oldest out, and the unit tried that target again.

---

## 3. Actions

### 3.1 The land table after includes **[sure]**

Includes are read in order (attack, movement, death) into one table. A transition testing one
condition replaces an earlier one-condition transition on the same condition; anything else is
appended (`crates/tai`, `FUN_00618ed9`). The effective table, in evaluation order (`→` true
target, `/` false target, `RtICL` = ShouldIReturnToInitialContactLocation, `Gone` =
`anyof(EnemyUnitDestroyed, CeaseFire, UnitNotOnMap, EnemyWithinMinimumRange)`, `Lost` =
`allof(EnemyUnitNoLongerVisible, GoalIsNotPlayerInitiated)`):

| Action (id) | Transitions |
| --- | --- |
| Idle 5000 | CanISeeEnemy → CheckRange |
| CheckRange 2013 | Gone → RtICL; Lost → RtICL; UnitInWeaponRange → FaceEnemyUnit; anyof(CanIMoveFreely, GoalIsPlayerInitiated) → ShouldIFollowEnemyUnit / RtICL |
| ShouldIFollowEnemyUnit 2024 | allof(OneWaypointRemaining, GoalIsUnit, EnemyUnitHasNotMovedOneTile) → Advance; anyof(CanIPursuePastInitialContactLOS, EnemyInsideInitialContactLOS, GoalIsPlayerInitiated) → PrepareToMove / RtICL |
| InitialAttackState 2016 | GoalIsUnit → FaceEnemyUnit; GoalIsAttackLocation → FaceLocation |
| FaceEnemyUnit 2012 | ShouldIRun → RunFromAttacker; Gone → RtICL; Lost → RtICL; UnitInWeaponRange / CheckRange; allof(TargetIsSpecialEnemy, Reloaded, EnemyUnitInsideFiringArch) → ChangeTargetForSpecialEnemy; allof(Reloaded, EnemyUnitInsideFiringArch) → AttackEnemyUnit; FacingEnemyUnit → WaitForReload |
| AttackEnemyUnit 2001 | ShouldIRun → RunFromAttacker; ShouldIRetaliate → RetaliateAgainstAttacker; EnemyUnitInsideFiringArch / FaceEnemyUnit; AlwaysTrue → WaitForReload |
| WaitForReload 2021 | ShouldIRun → RunFromAttacker; ShouldIRetaliate → Retaliate…; allof(GoalIsAttackLocation, Reloaded) → FaceLocation; Reloaded → FaceEnemyUnit; Gone → RtICL; Lost → RtICL |
| FaceLocation 2027 | ShouldIRun; ShouldIRetaliate; CeaseFire → Idle; LocationInWeaponRange / PrepareToMove; allof(Reloaded, LocationInsideFiringArch) → AttackLocation; LocationInsideFiringArch → WaitForReload |
| AttackLocation 2002 | ShouldIRun; ShouldIRetaliate; LocationInsideFiringArch / FaceLocation; AlwaysTrue → WaitForReload |
| ChangeTargetForSpecialEnemy 2031 | AlwaysTrue → ReacquireGoal |
| ReacquireGoal 5001 | BlockedByWall → RtICL; GoalIsUnit → ReacquireEnemyUnit; GoalIsAttackLocation → FaceLocation; GoalIsLocation → Idle; GoalIsExplore → FindUnexploredArea; GoalIsLoadContainer → ReacquireLoadContainer; UnitHasGoal / RtICL |
| ReacquireEnemyUnit 5002 | EnemyUnitReachable → CheckRange / RtICL |
| UnderAttack 2018 | CanFlee → RunFromAttacker; allof(CanITargetEnemies, UnitIdleOrAttackingDefenselessBuilding, IsAttackerInRetaliationRange, CanDamageAttacker, AttackerIsReachable) → RetaliateAgainstAttacker / ReacquireGoal |
| RetaliateAgainstAttacker 2020 | GoalIsUnit → CheckRange / PrepareToMove |
| RunFromAttacker 2019 | AlwaysTrue → PrepareToMove (never reached: the entry already switches, §3.2) |
| PrepareToMove 8000 | allof(GoalIsLoadContainer, ContainerInRange) → WaitForTransport; NoMoreWaypoints → TurnToUnitFacing; MovePreparationComplete → LookForEnemies |
| LookForEnemies 2015 | allof(CanITargetEnemies, GoalIsPatrol, EnemyUnitSpotted) → CheckRange; allof(GoalIsLocation, AttackMoveEnabled, EnemyUnitSpotted) → CheckRange; allof(CanITargetEnemies, GoalIsNotPlayerInitiated, GoalIsNotAttack, EnemyUnitSpotted) → CheckRange / Advance |
| Advance 10003 | ArrivedAtMoveWaypoint → GetNextMoveWaypoint; ObstacleDetected → RepathAroundObstacle; allof(OneWaypointRemaining, GoalIsUnit) → ReacquireEnemyUnit |
| GetNextMoveWaypoint 9000 | anyof(EnemyUnitDestroyed, CeaseFire) → RtICL; allof(GoalIsAttackLocation, LocationInWeaponRange) → FaceLocation; allof(AttackerIsRangedUnit, UnitInWeaponRange) → FaceEnemyUnit; EnemyUnitMoved → CheckRange; allof(GoalIsLoadContainer, NextWaypointRetrieved) → GetContainerProgress; ShouldMoveToNextAutoWaypoint → GetNextAutoWaypoint; NextWaypointRetrieved → LookForEnemies / TurnToUnitFacing |
| RepathAroundObstacle 9002 | MovePreparationComplete → Advance / RtICL |
| GetNextAutoWaypoint 8021 | UnitHasGoal → PrepareToMove / RtICL |
| TurnToUnitFacing 9006 | GoalIsLoadContainer → GetContainerProgress; anyof(UnitFacingNotRequired, CompletedUnitFacing) → ReacquireGoal; UnitHasGoal / ReacquireGoal |
| RtICL 2025 | allof(HasValidInitialContactLocation, ReturnsToInitialContactLocation, GoalIsNotPlayerInitiated) → ReturnToInitialContactLocation / Idle |
| ReturnToInitialContactLocation 2026 | AlwaysTrue → PrepareToMove |
| FindUnexploredArea 11002 | SearchingForAreaToExplore → FindUnexploredArea; NoUnexploredAreasLeft → Idle / PrepareToMove |
| ReacquireLoadContainer 12009, LoadIntoContainer 12000, GetContainerProgress 12004, WaitForTransport 12011, CannotReachContainer 12012 | passenger loading; see the script |
| Dying 6000 → ResourcesRotting 6001 → UnitRotting 6002 → Dead 6003 | on DyingAnimationFinished, ResourcesRottedAway, UnitRottedAway |

`X / Y` with no `→` (for example `UnitInWeaponRange / CheckRange`) means only a false target.

**An action the script lacks** leaves the unit with no action: `SetAction` (005efcf0) stores what
`GetActionEntry_00622017` finds for the id in the class's table (`class+0x370`), which is null, and
`RunGoalAcquisition` (005f0f7e) returns at 005f0fcd without asking any transition, Idle's neither,
until something sets another action **[sure]**. So a Prophet sent to attack in a group
(`prophet.tai` has no InitialAttackState 2016) keeps the goal, walks out the step it was in and
then stands, struck or not. The port keeps the id in `Unit::action` and finds no transitions
for it.

### 3.2 Entry code (`EEUnitClass::virtual_29` 0061ad41; land classes do not override it) **[sure unless marked]**

Every entry first calls `FUN_005e974d`, and every entry that reaches the common exit stamps the
time on `head` (`head` slot 24 ← clock), unless `DAT_00918e99` is set (the game ending; no tick
of play sets it). Actions with no entry code (default of the switch) **skip the stamp**:
LookForEnemies 2015, InitialAttackState 2016, UnderAttack 2018,
ShouldIReturnToInitialContactLocation 2025, AttackEnemyBuilding 2000, ReacquireLoadContainer
12009, and other unlisted ids (the port: `game::behavior::stamps`). "Goal hook" = `head` slot 16 (§1.1).

`FUN_005e9770` ("stop moving"): pops every waypoint (`FUN_005f3651`), cancels the path
bookkeeping (`FUN_00457f52`) and zeroes the blocked time `u+0x248`.

| Action | Entry |
| --- | --- |
| Idle 5000 | physics action 3; `u+0x254 = 0xffffffff`; unless the class is a building with no attack, or the animation is already idle (7, or 8 when not a high shooter): pick idle animation 7 or 8 (`URandom < 0.5` → 7; high shooters always 7) with **one simulation `URandom` draw**, set it (`FUN_005efd6d(anim, −1, 0)`), set `u+0x337 = 1`, and draw `u+0x2fc = FUN_005531c2(0, model+0x318[anim])` (**a second draw**); `FUN_005e9770`; for classes with `class+0x5d4 & 4`, `FUN_005ea17a(0)`; owner slot 50 (`EEPlayer` notification **[gap]**); **advance goal queue 0** (`FUN_005eae25(0)`, below) except for a citizen-kind unit with a home (`+0x1d8`) and ≥ 2 goals in queue 0; clear the initial contact location (`u+0x214 = −10000`); with no `head` left, drop the unit's pending path requests (`FUN_004a35aa(u, 1)`) |
| CheckRange 2013 | if there is no initial contact location: record it (point = current x, y, z 0 into `+0x118`; yaw from the transformation's forward axis, `UMArcTan2(−fx, fy)`, into `+0x214`) |
| ShouldIFollowEnemyUnit 2024 | same recording as CheckRange (`FUN_005fe8e6`) |
| FaceEnemyUnit 2012 | goal hook (AttackUnit): physics action 1; if not already facing (`0061fc51` mode 0) and not walking, set animation 0xd; `FUN_005e9770` |
| AttackEnemyUnit 2001, AttackLocation 2002 | goal hook (AttackUnit 0060b26f / AttackGround 0060ab08): physics action 1; animation index `i = 8` for a high shooter with `u+0x342`, else 0; set it; **if the animation's current frame is already its release frame, fire now** (`EEUnitClass_cpp_0061e11c`), else set the reload countdown `u+0x2a0 = stats+0x138`; clear the scan countdown `u+0x2ac`; `FUN_005e9770`; reset the goal's attempt counter (slot 23 ← 0) |
| WaitForReload 2021 | unless `class+0x5d4 & 1`, or the animation is already 0, or a high shooter in animation 8: physics action 3 and set animation 0 **held** (`u+0x337 = 1`, no release) |
| FaceLocation 2027 | goal hook (AttackGround): physics action 1; `FUN_005e9770` |
| ChangeTargetForSpecialEnemy 2031 | goal hook (AttackUnit) → `FUN_0060af6f`: when the target is a gate, retarget the goal to `FUN_006311a8(attacker, gate)` (`EEUGAttackUnit_cpp_0060b544`) **[likely]** |
| RunFromAttacker 2019 | class slot 38 (`EEUnitClass::virtual_38` 0062371e): attacker = `u+0x1dc`, else the nearest threat (`FUN_0062fe01`); with none, class slot 16 and stop. Distance: a random 1–2 tiles (`FUN_005531c2(1,2)`, simulation draw) for player slot 0, else `round(LOS × 1.5)`. Direction: the octant away from the attacker (`FUN_00632ffc`), then the next octants in numeric order, at most 7 tested (the counter reaching 8 stops first), until the point's tile is passable (`FUN_0062c7c8`; ported in `behavior::flee`, `notes/citizens.md` 4.3). Found: a location goal there (player-initiated: `EEUGLocation_00614ce6`'s second argument is 1 at 00623879, and at 006207d6 in FleeDanger, corrected 2026-12-20; facing flag set) replaces `head` (keep if `head` is an explore goal), and the action is set to **PrepareToMove** and entered; not found: **Idle**. Clears `u+0x1dc` The recorded attacker may be dead or removed: its tile (0045049e, `+0x1c`, `+0x20`) stays as it fell (0061637d writes neither). A shell gives its launcher (`+0x1e0`) as the attacker, and one a tech rebuilt in flight is the old, dead unit; the port keeps such bodies while somebody names them (`game::gone_bodies`) |
| RetaliateAgainstAttacker 2020 | class slot 54 (`virtual_54` 00623450): if the attacker is not visible to the owner and the unit can move, a location goal at the attacker's position, else `EEUGAttackUnit(attacker)`; either replaces `head` with **keep**. Then, unless the owner is player slot 0 (or a citizen attacked by slot 0), every unit of the same owner within **5 tiles** (`DAT_00832098`) that is alive, engages (stance +8), moves freely (`FUN_004d6b5b`), is not `class+0x620`, not a citizen, can target the attacker's class, and whose `head` is null or a non-player attack on a defenseless building, gets a clone of that goal with **keep** and enters the goal's initial action (slot 12: CheckRange for attacks) when it can path to the attacker (`FUN_0062d696`). Clears `u+0x1dc` |
| ReturnToInitialContactLocation 2026 | a new location goal at the initial contact point, not player-initiated, `+0x30 = 0` (engage on the way), facing required with the recorded yaw; replaces `head`, with **keep** when `head` is a location, patrol or explore goal; clears `u+0x2ac` |
| PrepareToMove 8000 | if `head`'s attempt counter exceeds its limit (`head` slot 11 < `+0x18`; a location goal allows 4 tries, an attack goal unlimited): **Idle** instead. Else class slot 52 (`virtual_52` 006222a8): `FUN_005e9770`; destination = `head` slot 2; if max speed > 0: when already exactly there, drop path requests; otherwise record the initial contact location if there is none (as CheckRange), increment `head+0x18`, and request a path from the unit's tile to the destination tile (`FUN_004a1aff`, movement.md §2). If no waypoints after that, physics action 4 |
| GetNextMoveWaypoint 9000 | class slot 50 (`virtual_50` 00620c31): for classes with `class+0x5d4 & 2`, abandon the next waypoint when an object on its tile (or both diagonal corner tiles) refuses passage (`u+0x20c` ← blocker, `u+0x330 = 2`); then **pop the reached waypoint** (`FUN_005edcf4`: snap the top waypoint onto the map, pop, zero `u+0x248`) |
| RepathAroundObstacle 9002 | class slot 53 (`virtual_53` 006225e7): the melee stop, retarget and sidestep, else the local path round the blocker with the tiles it lists avoided by the unit's searches from then on (`notes/movement.md` 3.3.1; ported, `game::behavior::repath`) |
| Advance 10003 | physics action 0 (follow waypoints); clear `u+0x33f`; animation 0xd (2 for a laden citizen) |
| TurnToUnitFacing 9006 | unless the location goal's facing is already met (`FUN_00614f52`): physics action 5; animation 0xd (2 for a laden citizen) |
| GetNextAutoWaypoint 8021 | advance goal queue 0 (`FUN_005eae25(0)`) |
| GetNextPatrolPoint 8020 | clear the initial contact location; goal hook when `head` is a patrol goal |
| ReacquireGoal 5001 | goal hook only when `head` is type 7 |
| ReacquireEnemyUnit 5002, FindUnexploredArea 11002, LoadIntoContainer 12000, GetContainerProgress 12004, WaitForTransport 12011, CannotReachContainer 12012 | goal hook (none for attack and location goals) |
| ReacquireLoadContainer 12009, LookForEnemies 2015, InitialAttackState 2016, UnderAttack 2018, RtICL 2025 | nothing |
| Dying 6000 | class slot 48 (notes/units.md §5.2) |
| ResourcesRotting 6001 | physics action 6; decay animation 5 unless `class+0x612`; rot timer 0; advance goal queue 0; units chained at `u+0x1d0` enter 6001 too |
| UnitRotting 6002 | `FUN_00559e80`; rot timer `u+0x2a8 = class+0x548`; chained units enter 6002 |
| Dead 6003 | physics action 6; queue `u` and every chained unit for deletion (`FUN_0055fd76`) |

A target is aimed at wherever its unit is kept **[sure]**: the attack goal holds the unit
itself, and neither the turn (`EEPMLand::TurnTowardTarget` 0054da82) nor the facing test
(`IsUnitFacingTarget_0061fc51`) asks whether it lives, is deleted or is on the map. Its
transformation outlasts the deletion (`EEComplexUnit::Invalidate` 005e91c3), so an attacker whose
target went walks on the spot toward where it lay, and enters Idle with the walk's animation, for
which Idle draws twice; one off the map is at (−10000, −10000). The port aimed at nothing until
2026-12-22 (hunt seed 3, tick 4514; `game::facing::target_place`).

The initial contact **[sure]**: the record (CheckRange 0x7dd, ShouldIFollowEnemyUnit 0x7e8
through `FUN_005fe8e6`, PrepareToMove 006222a8 when it makes a request) happens only while
`u+0x214` holds −10000 (`DAT_00832060`, `DAT_0083206c`); it stores the point `(x, y, 0)` at
`u+0x118` and the yaw `UMArcTan2(−f.x, f.y)` of the forward axis `(0, 1, 0)` turned by the
transformation at `u+0x214`. Idle's and GetNextPatrolPoint's entries put −10000 back. The return
goal (0x7ea, `EEUGLocation` 00614d47 with `(point, 0, 0, 1, yaw, 0, 0)`) is at that exact point,
not player-initiated, no-engage clear, facing required with the yaw; `FUN_005f05bd` pushes it
with keep when `head` is type 9, 1 or 10. The port: `World::record_contact`,
`World::return_to_contact` (`Unit::contact`, `Unit::contact_yaw`, saved since version 202).

Advancing a goal queue (`FUN_005eae25(q)`) **[sure]**: release the pending trigger object
(`FUN_005f007a(0)`); then repeatedly call the head's slot 19 (on-remove), pop it, refresh
`head`/`order`, and look at the new head: if its slot 28 says it is still valid, **activate it
(slot 21, which sets the unit's action and runs its entry)** and stop; if not, pop it too.

So **entering Idle completes the current order**: a finished attack, a reached location, an
abandoned move all end in Idle, which pops that goal and starts the next queued or interrupted
one. An interrupted goal (pushed down with `keep`) comes back through its slot 21, which
restarts it from its initial action (PrepareToMove for a move), not from the action recorded in
its `+0x08` **[likely: no reader of `+0x08` was found on this path]**.

Read case by case against the port (2026-12-03, units 18; part-045.c's listing of 0061ad41)
**[sure unless marked]**:

- **Idle (5000)** clears the initial contact (`u+0x214 = −10000`) *after* `AdvanceGoalQueue`,
  so the nested PrepareToMove entry of the goal it activates, which records a contact when none
  is held, leaves the unit with none; and with no head goal left it drops the unit's path
  requests (`RemoveUnitRequests_004a35aa(u, 1)`). A citizen or fishing boat (`class+0x4b4` 6
  or 22) held by another (`u+0x1d8`) with two goals or more in queue 0 does not advance, so it
  keeps its queue aboard (ported 2026-12-03, units 19: `World::idle_keeps_goals`; 2026-12-12
  boarding no longer drops a passenger's goals first, `World::board`).
- **The attack hooks** (`EEUGAttackUnit` 0060b26f, `EEUGAttackGround` 0060ab08) end, after the
  shot or the reload, by clearing the scan countdown `u+0x2ac`, `StopMoving` (005e9770) and
  setting the goal's attempts to 0 (slot 23), so EnemyUnitReachable's limit of 25 counts only
  the approaches since the last swing.
- **ReacquireGoal (5001)** reaches a goal hook only under `EEUGLoadTransport` (type 7); its
  hook's last branch stands (physics 3) and, unless an idle plays, draws which idle to start,
  as the waits do. WaitForTransport (12011) stands the same way.
- **PrepareToMove (8000)** first compares the goal's attempts (`+0x18`) with its slot 11:
  3 for the base (006285bf; location, patrol, ground, gather, build, heal, explore, cast),
  6 for the load goals (004b8180), 9 for the unload (004b8b21), and the attack's own
  attempts plus one (0060b26a, never reached); past it, Idle. Only then the class (slot 52).
- **A heal goal's slot 28** (00612fac) is `CanHealUnit_00630e07`, so a heal that comes up as the
  goal before it ends is popped when its patient is already whole (NeoEE, battle seed 16, tick
  10,902); the port asks it in `World::heal_valid`.
- **GetNextAutoWaypoint (8021)** is `AdvanceGoalQueue(0)`: the goal that comes up is activated
  inside the entry, so the unit is in its PrepareToMove (or Idle) the same tick.
- **PostCalamityFlee (2029)**: `NotifyComputerPlayerOrIdle_005edf00`, for a computer player's
  caster only: back to its attack sub-group's slot 32 when a group holds it (`FUN_0045125d`),
  else Idle at once. It became reachable once OwnerIsComputer read the owner (the cast goal's
  answer had made every caster a person's). The hand-back is the sub-group unit's slot 32,
  `EECPASGUProphet::Reposition` (0040c390): thirteen tries at a point `U(4, 12)` tiles from the
  caster along the bearing from the cast goal's point, in the caster's own area, then a location
  goal through the sub-group (slot 0xe4, priority 8000). Ported (`computer::prophets::reposition`,
  `notes/computer_players.md` 5.6.2).
- **After the switch** every case that does not return stamps the goal's time (goal slot 24,
  `004c208f`, `+0x0c`); slot 13 (`004c2081`) reads it back for OneSecondElapsed (5024),
  TwoSecondsElapsed (5025), ThreeSecondsElapsed (5026) and OneAndAHalfSecondsElapsed (5029) in
  `EvaluateCondition` 0061b677: under an order goal, `now − stamp` as an unsigned difference
  against 1000, 2000, 3000 or 1500; with none, false. A goal is made with 0 (006283ab). Ported
  2026-12-03 (units 19, `game::behavior::stamps`, `Unit::goal_stamp`, saved since version 208):
  the stamp is kept for the head goal on the unit, a new goal starting at 0
  **[port: a goal resumed through InitialAttackState, which stamps nothing, reads the stamp of
  the goal before it; the scripts ask the elapsed conditions only in CastCalamity, which its own
  entry stamps]**. The cast's elapsed conditions had read a timer CastCalamity's entry restarted,
  which the original does not keep.
- **Stop (10006)** for a class that does not override it: physics action 4, then the idle
  pair's draw (`URandom < 0.5` → 7; a high shooter 7) started unheld (ported 2026-12-03,
  `World::stop_entry`; a helicopter's own entry walks, `crate::hover`). No script enters it.
- Presentation only: the conversion effect released before the switch (005e974d), the gate's
  door noise, and the heal effect. ResourcesDepleting (6004) stands a resource (physics 3),
  which the port sets too since 2026-12-03 (`World::enter_death`); a body runs no physics, so
  only the saved state shows it.

### 3.3 Each tick while in an action (`EEUCLand::UpdateUnit` 00605347) **[sure unless marked]**

For a unit of a non-gaia owner with `u+0x200 == 0` (others take `FUN_006256fb`):

1. Last-seen HP `u+0x29c ← HP`.
2. If the class has a physics model and the unit is on the map: run the physics action
   (`FUN_00549f82`, movement.md §1.2: 0 waypoints, 1 turn toward the target, 3 stand, 4 stop,
   5 turn to the goal facing) and `FUN_0060086a`.
3. Class slots 46 and 47, reload countdown (`FUN_005fe95c`: `u+0x2a0 −= ms`, floor 0), scan
   countdown (`FUN_005fe985`: `u+0x2ac −= ms`, floor 0), `FUN_00625842`, `FUN_00625904`.
4. In AttackEnemyUnit, AttackLocation, WaitForReload or FaceLocation (the last for the land
   classes alone; a building's update 00601c74 has TrackEnemyUnit in its place, the other classes'
   neither, and a transport's, fishing boat's or air animal's releases nothing: slot 45 of each
   vtable, `behavior::releases_shots`): `FUN_0062405b` **releases
   the shot** (`EEUnitClass_cpp_0061e11c`, combat.md §2.3) when the attack animation (0, or 8
   in high mode) is playing, it is not held (`u+0x337 == 0`), slot 47 reported progress, and the
   animation frame crossed the release frame since the last tick (wrapping handled).
5. In UnitRotting: rot timer `u+0x2a8 −= ms`, floor 0.

So one attack cycle is: FaceEnemyUnit turns (physics 1) until Reloaded and inside the arc →
AttackEnemyUnit starts the attack animation and resets the reload timer → next tick
WaitForReload (the animation is already 0, so it is not held) → the shot is released when the
animation reaches its release frame → Reloaded → FaceEnemyUnit. Damage timing therefore comes
from the model's animation, the rate from `stats+0x138`.

### 3.4 The death sequence (`game::death`) **[sure unless marked]**

A complex unit killed with its animation (`EEComplexUnit::Kill` 005ed43f, second argument set)
keeps its body; without it (stranded, converted, garrisoned, carried in a sinking transport) it
enters Dead at once. The body runs its script's death actions like any other action, one
transition a tick from `FUN_005f0f7e` (skipped while frozen), then its class's `UpdateUnit`.

- **Dying (6000).** `EEUCBuilding::EnterAction` (00601204) first clears a building's resource
  word `u+0x40`. Then class slot 48 (`PlayDeathEffects_00620122`): the decal, effect and sound;
  physics action 2; the death animation (graphic 4, not held) unless the class is a wall
  (`class+0x612`); `u+0x335` cleared; stop moving. `EEUnit::Kill` (00616c31) has already
  cleared `u+0x40` for object 0x2a (the Farm) and unit classes 6 and 22 (whose word is a load).
- **DyingAnimationFinished (6000)** (`EvaluateCondition` 0061b677): `u+0x337` (held) set, or
  the current animation's frame count (`model+0x468 + 4·anim`) is 1. Overrides: a building
  (`EEUCBuilding::EvaluateCondition` 00601a4b) when its body's z (`+0x15c`) is below -2.0
  (`DAT_0083166c`); ships (`EEUCNaval` and `EEUCNavalTransport` 006066a1, `EEUCNavalCitizen`
  00606ef0, `EEUCNavalPriest` 006071af) and carriers (`EEUCNavalBuilding` 00606b3a) when the top of the model's bounding box is below 0;
  submarines and sea animals (00608ac7) when their point is below the terrain at it;
  helicopter priests (00604e10) and air animals (005faefd, `+0x238 == 0.0`) by height **[ported:
  the building's, the helicopters' (`crate::crash`), the ships' and
  carriers' (`crate::sinking`, with the submarines'), the air animals' (`crate::airplane_crash`)]**.
- **The building's sinking** (physics action 2, `EEPMBuilding::UpdateCollapse` 0054bf34, run by
  `EEUCBuilding::UpdateUnit` 00601c1f only in action 2, and by the attacking buildings' update
  `FUN_00601c74`): two synchronized draws, `x' = (0.5 − u₁) × 0.01 + x`, `y' = y + (0.5 − u₂) ×
  0.01`, `z' = z − seconds × 0.13` (`DAT_008254e4`), each computed on the x87 and stored to
  `f32`; the new place, height included, is committed only when `floor(x') = floor(x)` and
  `floor(y') = floor(y)`. Gates refresh their posts. So a building on level ground sinks for some
  310 ticks, drawing twice each tick, before it rots.
- **ResourcesRotting (6001)** (entry: physics action 6; the decay animation, graphic 5, unless a
  wall; the rot timer `u+0x2a8 = 0`; goal queue 0 advanced; the unit at `+0x1d0` enters 6001;
  a building's `u+0x40` cleared). The gaia branch of `EEUCLand::UpdateUnit` (`FUN_006256fb`:
  owner `+0x45c == 0`, in a herd `u+0x200`, or a herd animal on the map), the air animals'
  update (005fb0fd) and `FUN_006067a4` rot the resource: `t = ms + timer`; when `t > 4000`,
  `u+0x40 −= t / 4000` (at least 0) and `t %= 4000`; `timer = t`. No other update rots it, so a
  player's fishing boat killed with a load stays in ResourcesRotting **[sure: no other writer
  found]**. `ResourcesRottedAway` (6001) and `ResourceDepleted` (4008) are `u+0x40 == 0`.
- **UnitRotting (6002)** (entry: `RemoveUnitFromSelection_00559e80`; `u+0x2a8 = class+0x548`;
  the unit at `+0x1d0` enters 6002). Every class's update counts the timer down by the tick's
  milliseconds, floored at 0 (`EEUCLand::UpdateUnit`, the citizens', ships', aircraft's and
  missiles' updates; a building's in `UpdateProduction_00624df8`, which copies the value down
  the chain). `UnitRottedAway` (6002) is `u+0x2a8 == 0`.
- **Dead (6003)**: physics action 6; the unit and every unit chained after it queued for delete.

The scripts: Generic Death (Dying → DyingAnimationFinished → ResourcesRotting →
ResourcesRottedAway → UnitRotting → UnitRottedAway → Dead), Farm (Dying, AlwaysTrue, Dead) and
Stationary Naval Resource (Dying, AlwaysTrue, ResourcesDepleting 6004, whose entry sets physics
action 3; ResourceDepleted → UnitRotting → Dead). So a soldier with a non-looping death and a
40 s rot time keeps its body for the death animation, two ticks and 40 s; a hunted animal for
its death, then until its food is gathered or rots away at one unit every 4 s, then its rot
time. While a body remains it is in its player's list, counts for player attribute 9, adds its
tile (with 0 hit points) to the lockstep checksum, and is listed by trigger objects that name
6001 to 6004.

The port (`game::death`) runs all of this, from the class's table or Generic Death's when it
has none, except the sinking and crashing of ships and aircraft and their own
`DyingAnimationFinished`, which follow the animation rule **[gap]**. A falling
building tips back by 0.07 radians a game second (0054bf34; the Airport, object 0x42, does not),
in every tick: a tick whose shake would leave the tile keeps the place and height but not the tilt
(0054bffc sets it before the tile's test), and a building two tiles wide stands on a tile's corner,
where most shakes do. The tilt is in the transformation a shot is tested against (0061f8c4), so the
unit keeps it (`Attitude::pitch`, `World::collapse_pitch`). Shown on party game 7007, tick 20,468:
building 02000008, dead the tick before, stood in place 0.0052 radians back, and an arrow struck it
that passed over the port's level body **[sure]**. A gate's parts follow their head's action and timer (`game::chains`
**[simplified]**).

---

## 4. The evaluation loop (`FUN_005f0f7e`), beyond notes/units.md §3.3 **[sure]**

1. Special case first: for a unit with `u+0x347` (class kind 6 or 22) whose `head` is type 6,
   `head` slot 3 is asked for an action; if it answers false the unit is set to the action it
   wrote and entered, and evaluation ends for this tick.
2. **When Idle is evaluated.** The gate reads: skip Idle when `u+0x254 < clock` (unsigned).
   Idle's entry sets `u+0x254 = 0xffffffff`, and every Idle evaluation sets
   `u+0x254 = clock + 350`. Since a tick is far shorter than 350 ms, **Idle is evaluated every
   tick**; the gate only matters if a single tick exceeds 350 ms. (`notes/units.md` §3.3 and
   `notes/combat.md` §3 state the reverse, a 350 ms throttle; the comparison at 005f0fef is
   `jb` on `u+0x254` against the clock.) The real throttle on idle target search is the scan
   countdown `u+0x2ac` (§2.2).
3. The current action's transitions are tried in order (`FUN_00619ff5` → `FUN_00618ccb`); the
   first that returns non-zero wins. A transition returns 0 (and the next one is tried) when
   the outcome it reached has no target. `anyof`/single: the first condition that answers 1 or
   2 decides true; the result is 2 if that condition answered 2. `allof`: stops at the first 0;
   the result is 2 if **any** condition evaluated before the decision answered 2, **even when
   the transition takes its false target**.
4. Result 1: `u+0x1e8 ← target`, run its entry (class slot 29). Note this bypasses
   `FUN_005efcf0`, so the death-family guard of §3.3 in units.md does not apply to scripted
   transitions.
5. Result 2 (the deciding goal is queued behind auto-waypoints): `FUN_005ee965(0)` pops every
   leading auto-waypoint goal; the first real goal reached is activated (slot 28, then slot 21,
   which sets an action and runs its entry). If queue 0 is now empty: set Idle and enter it,
   and evaluate nothing more this turn (005f1011): a citizen on its way to a store with no
   resource to go back to ends so, and takes its build queue up a tick later (NeoEE,
   deathmatch 1179, tick 4,292).
   Otherwise the transitions of the **now current** action are evaluated once more (the
   disassembly reloads `u+0x1e8`), and a result of 1 is taken as in step 4; a second 2 is
   ignored. Ported with step 3 as `game::behavior::order_answers`: the order is read in place of
   the waypoint's goal by every condition that reads `u+0x1ec`. So an attacker walking auto
   waypoints drops them as it nears the first one (Advance's OneWaypointRemaining and GoalIsUnit
   lead to ReacquireEnemyUnit, whose EnemyUnitReachable is a 2).
6. After all this, if the unit is in Idle, `u+0x254 = clock + 350`.

Conditions with side effects run during evaluation even when their transition does not fire:
the target scan (new goal), ObstacleDetected (a random draw on every test), NoMoreWaypoints and
NextWaypointRetrieved (finish a pending path request synchronously), ShouldIRun /
ShouldIRetaliate (drop a stale attacker), CompletedUnitFacing (snap the yaw).

---

## 5. Orders

### 5.1 Attack order (`EEMAttackUnit::Execute` 004b3958 → `FUN_005dd463`, group action 2001) **[sure]**

The group goal is an `EEUGAttackUnit` on the clicked unit with **player-initiated = 1**. For each
member that accepts commands: airplanes and some special classes go through their own queues;
priests whose class can convert the target (class slot 55) get ConvertEnemyUnit 2004; a target
the member cannot attack at all (`FUN_004c02a3`) is skipped. Everyone else, unless the order is
shift-queued onto an existing goal (then the goal is appended, `FUN_004412d4`), gets queue 0
cleared (`FUN_005e9664(0)`, calling each goal's slot 19), a clone of the goal as the only goal,
and the action **InitialAttackState 2016**, whose entry does nothing. (`notes/units.md` §4.1
lists AttackEnemyUnit 2001 here; the binary sets 2016.)

No step compares a member with the target, so an order aimed at a member of its own group gives
that member the goal too, on itself: its walk or work is dropped, and the goal's own test
(0060b96b: the target's owner must be at war with the unit's) ends it at the next look. A swing
already under way releases its shot before that look, at the goal it then has: at the unit itself
(0062405b and 0061e11c compare the two nowhere), and does it no harm, as any blow on a unit of the
shooter's own player outside a herd (0061de61) [seen: oracle battle 1 agrees for 5,000 ticks].
The right click never sends one (00403cf1 makes the order for an enemy alone), so only another client does.

The unit's next evaluation takes InitialAttackState → FaceEnemyUnit (GoalIsUnit). If the target is not in range: FaceEnemyUnit → CheckRange (UnitInWeaponRange
false); CheckRange records the initial contact location and, because the goal is
player-initiated, goes to ShouldIFollowEnemyUnit → PrepareToMove (path to the target) →
MovePreparationComplete → LookForEnemies (GoalIsNotAttack fails, so false → Advance) → walk.
At each waypoint GetNextMoveWaypoint stops early for ranged units already in range
(AttackerIsRangedUnit & UnitInWeaponRange → FaceEnemyUnit) and re-plans when the target changed
tile (EnemyUnitMoved → CheckRange). Near the end, Advance's
`allof(OneWaypointRemaining, GoalIsUnit)` → ReacquireEnemyUnit → EnemyUnitReachable → CheckRange
→ FaceEnemyUnit. A player-ordered attack never gives up on visibility (Lost needs a non-player
goal) and its attempt limit is unlimited; it ends on Gone (target dead, off map, cease-fire, or
inside minimum range) → RtICL → (player-initiated, so) Idle → the goal is popped.

Attack ground (group action 2002, `EEUGAttackGround`): classes with `class+0x5f6` only; the goal
replaces queue 0 and the action is **PrepareToMove**; GetNextMoveWaypoint's
`allof(GoalIsAttackLocation, LocationInWeaponRange)` stops the walk at range → FaceLocation →
AttackLocation / WaitForReload, which repeat until a new order or CeaseFire (never true for a
ground goal, whose hook does not answer it) **[likely: the ground attack never ends by itself]**.

### 5.2 Move order (`EEMPathTo::Execute` 004b9d7b, group action 8000 → `FUN_005db641`) **[likely]**

The group location goal is built with player-initiated = 1, no-engage `+0x30` from message byte
`+0x1c`, facing-required `+0x31` from `+0x1d`, facing yaw from `+0x10`, formation `+0x33` from
`+0x1f` **[gap: which UI action clears the no-engage byte]**. `FUN_005db641` gives each member
its own location goal (formation slot), sets `+0x1d = 1` on fresh orders, clears queue 0 and
installs it (or appends when shift-queued), and sets **PrepareToMove 8000** (13000 for
airplanes with an airport).

PrepareToMove's entry plans the path and also records the initial contact location (the
starting point) if the unit had none. While walking, LookForEnemies tests, at every waypoint:
an attack-move goal (`+0x30 == 0`) engages anything the scan finds (second line); a
player-initiated plain move never engages (the third line needs a non-player goal). When the
path ends, NoMoreWaypoints / NextWaypointRetrieved false → TurnToUnitFacing → ReacquireGoal →
GoalIsLocation → Idle, which pops the goal.

---

### 5.3 Explore (`EEUGExplore`, goal type 10; FindUnexploredArea's entry `FUN_0060eda9`)

The explore goal keeps the place it last picked (`+0x3c`, `+0x40`), the tiles it has tried
(`+0x20`), a search window (`+0x44`) and two modes: re-scout (`+0x48`) and skip the search
(`+0x49`). Entering FindUnexploredArea (`EEUGExplore::EnterAction` 0060f34e) sets the modes and
runs the picker (`PickTarget_0060eda9`). **[sure, read in the code and the disassembly
2026-12-12]**

1. A ship whose owner has the Lighthouse (object 59) gets both modes while re-scout is clear; a
   player that is not human sets re-scout, one who sees the whole map the skip. With either, the
   picker goes to step 5.
2. The window grows by 5, held to the cap less the unit's sight (`ROUND(stats+0xa4)`). The cap
   is the rounded diagonal of the box of the unit's path area, or 30 for a unit of a group of
   five or more. The rings from sight + window - 5 up to, not including, sight + window round the
   unit's own tile (its holder's when held) are listed, shuffled whole (`8r - 1` synchronized
   draws) and walked from the last tile back.
3. It takes the first tile that is on the map off its edge, unexplored, not tried, not claimed
   near by the unit's group (005df23d), passable to the unit, and reached: a route query of ten
   expansions from the centre, run to its end, stops in the tile's sub-sector or one linked to
   it, or the two lie in one path area. A tile that fails the last two tests joins the tiles
   tried. A flyer refuses every tile, after the draws.
4. Not found below the cap, the window stays open, so SearchingForAreaToExplore (11003)
   re-enters the action; a tile found closes it. Meanwhile the goal's place is the last tile
   looked at, off the grid or on it, and an airplane steers toward its centre (0060f318; NeoEE,
   fleet game 313, tick 7900: (-15, 137)).
5. Past the cap, or with a mode set, the fallback picks a random point of the unit's area (a
   flyer's: of a random area), closes the window and, unless the unit is in a group of five or
   more, sets re-scout, so this goal never searches rings again.
   With no area to draw from, or with draws that fall off the grid (a held unit's, over the
   diamond's dimensions), the place stays off the grid, signed: nothing tests it (0060eda9).
   Whoever asks for the goal's position (slot 10 0060f336, and slot 2 006283f8, which claims it)
   then gets the caller's zeroed point, since `TileCentrePosition_0051200b` writes nothing for a
   tile off the map: the unit sets out for tile (0, 0), brought to the map's nearest
   (004a668a) [read in the code, not yet seen in NeoEE; the port stopped there, `cargo edges`
   seed 6, tick 10,359]. An airplane taking off uses the place's own centre (slot 31 0060f318)
   and picks again when neither coordinate is past 0.5 (005fb8e7).
6. With a place, `MarkContact` (0055609b) and the group's claim of its centre (005df33d) follow.
   NoUnexploredAreasLeft (8009) is never true.

The goal is routed once: `CreateAutoWaypointGoals_004a26e3` sets its `+0x1d` with the first route,
and picking another place runs the goal's slot 23 (004c2085), which clears the attempts alone. So
every later place is asked for as a tile path, with no auto waypoint on the way (neoee-31, seen at
tick 7434, 2026-12-20).

**The tiles tried** are a container of the goal's own (`+0x20`, a `U2DSparseArrayPointContainer`),
shared with no other goal or unit, and it has no bound **[sure: read]**:

- `PickTarget` (0060eda9) alone puts a tile in: the place the goal held last, unless the unit
  stands on it, and at 0060f176 each tile the search refuses, one the unit may not stand on or
  one it does not reach that lies in another path area.
- `Insert` (lle 100602a8, 10060330) keeps a tile already there once, so one goal holds at most
  every tile of the map.
- Nothing takes a tile out before the goal goes: a clone starts empty (0060ed7f), a save writes a
  count of 0 (0060f4be) and a load clears the container before it reads (0060f3fd).
- Only a person's goals fill one. A computer player's re-scout and never search, and an aircraft's
  search asks about no tile, so its goals add only their last places.

It fills fast: 22 explorers had tried 200,000 tiles together 2,000
ticks after the load of a user's save, which replayed in step with NeoEE.

The port (`game::behavior::explore`, `Action::Explore`, wire and save tag 15) does all of it; the
tiles tried live in one table the world owns, a bit a tile in blocks of 32 by 32 under their
goal's number (`game::explore_tried`, saved and hashed; `port_bounds.md` has its room).
**[port]** An explore order builds no group, so the group's rules are met only by a unit
still in one, and the contact is the nearest enemy rather than the heaviest by the targeting
weights. A kept explore goal resumes in FindUnexploredArea.

### 5.4 Patrol and rally points

**Patrol points are units.** A point is an object of database object 223 (`dbobjects` name
`PathPoint`, behavior group Generic Death) owned by the player **[sure]**. Its unit field `+0x1c4`
holds a counted reference to the group it belongs to (set by `FUN_005f0599`) **[sure]**. The
group is an `EEPPatrolGroup` (0x20 bytes, ctor `FUN_0055255c`, dtor 005525bb) **[sure]**:

| Offset | Meaning |
| --- | --- |
| +0x04 | reference count (goals, points and the player each hold one) |
| +0x08..+0x10 | ordered vector of point units (begin `+0x0c`, end `+0x10`) |
| +0x18 | group id from a global counter (`DAT_00919c00`); the OOS dump prints it |
| +0x1c | **closed loop** (u8): the chain wraps from the last point to the first |
| +0x1d | u8, set only on a town's group (below) **[likely: marks a computer-made group]** |

Every group is also kept in a per-player list (`FUN_005545c9` → `FUN_0055cec3`; saved as the
player's patrol groups) **[likely]**.

**Adding a point** (`FUN_00552616(group, point, player_index)`) **[sure]**: when the group already
has points and the clicked tile holds the group's *first* point, the group becomes a closed loop
and no point is added. Otherwise `FUN_00552947` creates a point unit at the tile through the
object factory (`DAT_00941c1c` slot 12, with the player index), links it to the group and
inserts it either at the end, or right after a given point (`FUN_005528d3`, used when the
player has a patrol point selected). The vector has no limit; the port's room, and what happens
past it, is in `notes/port_bounds.md` 1. Index lookup (`FUN_005527ca`) falls back to the point
nearest the given point's tile (`FUN_005526e3`, the nearest point of the group to a tile) when
the given point is not in the group.

**Messages.** `EEMAddPatrolPoint` (message 0x72, `Execute` 004b2f61; point at `+0x10`) works on
the first unit of the sender's selection (`player+0x9bc`) **[sure]**:
- nothing selected: a new group with one point, registered with the player and released by the
  message (so the player's list owns it; ported as a group no unit patrols, whose slot is freed
  only when the table is full, its points' terms kept);
- a patrol point selected: the new point goes into that point's group right after it;
- a unit whose current goal (`+0x1f0`) is an `EEUGPatrol`: the point is appended to that goal's
  group (extending a running patrol);
- otherwise the selection is split into up to four active groups (`FUN_005dd18b(.., i)`, as for
  other orders), and each non-empty one gets a new `EEUGPatrol` with a fresh one-point group,
  group action **8013**, distributed by `FUN_005dd463`. One synchronized draw (`FUN_005531c2`)
  per group picks the member passed to player slot 35 **[guess: the voice acknowledgement]**.

Which interface action sends 0x72 is a **[gap]**: only the message factory (`FUN_004b1b31`)
constructs it, and no UI code was found writing its id.

`EEMPatrol` (0x73, `Execute` 004ba255; target id `+0x10`) is the Patrol button's message, sent
with −1 **[sure]**. With −1, if the first selected unit stands in (or nearest to) one of its
owner's towns (`FUN_005ecb95` over `player+0x7d0`, notes/computer_players.md) and that town has a
patrol group (`town+0x6c`), the target becomes that group's point nearest the unit. With no
target nothing happens. If the first selected unit is itself a patrol point, a point is added at
the target's tile to its group. Otherwise each of the four active groups gets
`EEUGPatrol(target's group, start = target, player-initiated = 1)` and action 8013, with the
same acknowledgement draw as above. A town builds its group itself (`FUN_004a6817`): when it
has more than one building it creates one (`+0x1d = 1`) and `FUN_00552c98` syncs it to a list
of tiles, removing points not on it, adding missing ones, and closing the loop **[likely: the
tiles are the town's outline]**. `EEMSelectPatrolGroup` (004bcb72) selects the point's whole
group (`notes/network_messages.md` 8.4).

Ported whole (2026-12-12, `game::selection_orders` for both, `game::path_points` for the
points as a selection holds them). Every kind's group is given **one** goal, so its members
share one new patrol group, or the leader's town and the point nearest the leader; the port
made one a unit until then, which spent a serial and three draws for each.

**Removal** **[sure]**: when a point unit is invalidated (`EEComplexUnit::Invalidate` 005e91c3)
it is erased from its group (`FUN_00552a61`); a group left empty is taken off the player's list
and released (`FUN_00559850`). A group's destructor detaches and removes every remaining point
(`FUN_0055fd76`).

**When points are deleted** **[sure for the code, read 2026-11-28]**. Each point holds a counted
reference to its group (`FUN_005f0599` raises `+0x04`) and the player's list holds one, so no
group is freed while it has points, and no point goes with a released goal. A point leaves only
when it is itself deleted:
- **The Delete command** (`EEMKillUnit::Execute` 004b7ed0) on a selected point: it accepts object
  0xdf even with no hit points, and kills it with `(1, 0, 0)`. `EEComplexUnit::Kill` (005ed43f)
  acts only on a unit with hit points (`+0x3c`, 1 for a PathPoint, `dbobjects` 223), sets Dying
  (6000), and chains to `EEUnit::Kill` (00616c31), which zeroes the hit points (corrected
  2026-11-28: an earlier reading here said they stay). Kill asks to activate the inert point
  (`FUN_00530896` at 005ed45e), but `ActivateUnit` refuses object 0xdf, so the point is never on
  the active deque: it never runs Dying or its later actions, is never queued for delete and
  stays in its group, and in the checksum with no hit points, for the rest of the game
  **[sure for the code; likely that nothing else ticks it]**. A patrol walking past still finds
  it. (A point erased from its group by the paths below falls back to the nearest point of the
  group for a patrol whose current point it was: `IndexOfPoint` 005527ca → `FUN_005526e3`.)
- **A town resynced** (`SyncToTiles_00552c98`): points whose tiles left the town's hull.
  It walks the group's own points (`+0xc`) and no others: a tile merged into the town can hold a
  point of another town's, which stays **[sure for the code; party game 7087 at 16,062]**. The
  port names each group by the town that made it (`game::town_list::Town::group`).
- **Towns merged** (`AddBuildingToTowns_00554f11`): each merged town's points are erased, killed
  `(1, 0, 0)` and queued for delete (`FUN_0055fd76`). Once the keeper has taken the building, the
  player's units are walked (`player+0x450`), and each whose **head** goal (`+0x1f0`) is a patrol of
  a merged group gets the keeper's (005552fa to 0055538a, `AssignCountedReferenceAt20_0055d8e5`)
  **[sure, disassembled]**. No other goal is looked at, so a patrol waiting behind an attack or
  behind auto waypoints, or one of another player's unit, keeps the merged group, now empty. When
  such a unit's patrol heads its queue again, Activate (006158db) finds no nearest point and enters
  no action, and the unit goes Idle. (Fleet game 516, tick 7,408: until 2026-12-23 the port moved
  every goal to the keeper's group, and the unit patrolled on.)

The port keeps points as tiles with ids (`game::patrol`'s groups and `game::start`'s town
points): each takes its owner's next serial as the original's unit does, and the Delete command
naming one (`World::order_delete` → `World::kill_patrol_point`) takes its hit point away, which
the checksum term (`points_term`, `town_points_term`) reads; it stays in its group. The death
needs no timeline, since a killed point never runs one. Still a gap: its kind's statistics row
(`FUN_0055dd66`). The towns' resync and merge in play, which erase and delete points and make
new ones with their draws, are `game::town_patrols` (a building gained with the loading flag
down, `OnUnitGained` 00555ce7 → `AddBuildingToTowns_00554f11` → `BuildPatrolGroup_004a6817` →
`SyncToTiles_00552c98`), and as it loses one (`EEPlayer::OnUnitKilled` 0055c397 → `RemoveBuildingFromTowns_00559eca` → `EETown::RemoveBuilding` 004a6eef → `RemoveTile_004a7111` → `SyncToTiles_00552c98`, `World::town_lost`); a town left with no building leaves its player's list (`crate::town_list`) and, its hull empty, has its points deleted by the same sync. The town's own deletion (`EETown` slot 0 from `RemoveBuildingFromTowns_00559eca`) only releases its group reference (`EETown::Reset_004a6b7f`), so nothing else goes with it; the continent manager's `RemoveArea` (0042823e) is the AI's. The PathPoint class is inert (`dbobjects` byte
0x36c, class `+0x614`, `notes/units.md` 2); a saved game's points are units of the table, which
the active list leaves off as the original does (`crate::active`).

**The port** **[port for the tiles]**: the points are tiles of `game::patrol`'s groups. Each new
point still draws as a made PathPoint does (the factory's bob phase, then Idle's pair and hold,
as the town points of `notes/parity.md` 7.10) and takes its owner's next serial, and every point
adds 1 plus its tile to the original's checksum (`World::patrol_points_term`). Since each point
holds a counted reference to its group and the group holds its points, neither is ever freed
while the points stand; the port releases a group slot no goal names, so it keeps the released
points' terms (`Patrols::retired_term`, saved).

A town point killed in the very flush that made it is listed all the same, by the next flush
(`RTSWorld::FlushQueuedPlacements` 0053b8ac runs before the players add their units, so what they
make waits), and its tile stays in the checksum from there on: one tick later for the five parts
of a gate at a wall's end (live game n2, tick 7904), in the same tick for a replant order's farms,
whose own flush (004bb6c5) the tick's end follows (`game::town_patrols`, `TownPoint::dropped`).
It stays on its tile's own list as well (`+0x08`), invalid (`+0x2b` 0), Dying and with no hit
points **[sure, `cargo oracle`, 2026-12-22]**: in hunt seed 87011 the point 0x02000039 on (70, 40)
lies on the list of a Farm's waiting tiles at tick 9,762 and is scrambled with the citizens there
(`notes/citizens.md` 6.4), which decides who takes the free place. So whoever walks a tile's list
or asks whether it is empty meets it (`World::apart_on`), and the port saves it (version 297).
Until then the port kept it for the checksum and the dump alone, and woke another citizen.

A town point deleted later than that leaves its tile's list with its player's deletions at the
tick's end (`DeleteQueuedUnits` 0055f947), not as it is killed, so what turns after the death still
counts it **[sure, `cargo oracle`, 2026-12-22]**: in mixed game 1115 a Farm fell in tick 15,320 and
its town's point 0x02000020 on (66, 116) made the right side 3 to the left's 2 for the pikeman
0x07000057, which stepped left (006225e7). Until then the port took it off at once, counted 2 and 2,
and stepped right (`TownLists::leaving_points`).

**The goal `EEUGPatrol`** (0x2c bytes, goal type 9; ctors 00615446 (new empty group) and
0061549e (group, start point); OOS names its fields) **[sure]**: `+0x20` group, `+0x24`
current point (counted), `+0x28` going-forward flag (starts 1). Its slots: GetDestination is
the base, whose slot 10 (0061572c) asks the current point for its position, so **the
destination is the current point**. The initial action (slot 12) is **GetNextPatrolPoint 8020**;
attempt limit 3; still valid always; the condition hook is the base. `DispatchGoal` (005dd463)
hands each member a **clone** of the group's goal (vtable 00831ee0 slot 4 = 00615588), whose
current point is `PreviousPoint` (00552879) of the goal's, the first point when the goal has
none **[sure]**; Activate then moves on from it, so a unit walks first to the goal's own point
(`World::dispatch_patrol`, which started one point further until 2026-12-12). Activate (slot 21, 006158db)
drops the current point, takes the group's point **nearest the unit**, and sets PrepareToMove
8000 with its entry. So an order's start point is replaced by the nearest point **[sure]**.

GetNextPatrolPoint's entry (`EnterAction` 0061573b) **[sure]**:
1. If the group has exactly one point and the unit stands on its tile, do nothing.
2. Going forward: take the next point (`FUN_0055274c`: index + 1; past the end, the first point
   if the loop is closed or the group has one point, else none). If none, take the previous one
   (`FUN_00552879`: index − 1; before the start, the last point if closed, else none) and clear
   the flag. Going backward is the mirror image, setting the flag when it turns.
   A group with no point left has neither: the town's last building is gone, and
   `RemoveHullTile` (004a7111) synced its group to an empty hull, which deletes every point
   (00552c98) while the goals keep the group. The flag is turned, nothing is entered, and the
   unit goes Idle. Activate (006158db) does nothing either but drop the goal's point
   (helicopter battle 29, tick 5,648; `Group::count` 0, 2026-12-23).
3. With a point: it becomes current, the attempt counter is reset (slot 23), and the unit
   enters **PrepareToMove 8000** at once.

So an open chain ping-pongs end to end, a closed loop cycles in one direction, and a single
point is walked to once. The table (behavior group `Land Patrolling`, 139 database objects;
`Sea Patrolling` and `Land Healer Patrolling` too) adds an include to the land table of §3.1:
ReacquireGoal gains GoalIsPatrol → GetNextPatrolPoint, and GetNextPatrolPoint has
NextPatrolPointRetrieved (8010, true when the unit has waypoints, `u+0x8c > 0`) →
PrepareToMove / RtICL. Arrival runs NoMoreWaypoints → TurnToUnitFacing → ReacquireGoal →
GetNextPatrolPoint. Because GetNextPatrolPoint clears the initial contact location and the goal
is player-initiated, an exhausted patrol (one point, reached) falls to RtICL → **Idle**
**[likely: Idle then pops the goal as for a location goal]**. While walking, LookForEnemies'
first line `allof(CanITargetEnemies, GoalIsPatrol, EnemyUnitSpotted)` → CheckRange makes
patrolling units engage what they see; the scan pushes the attack goal with **keep** over the
patrol goal (§2.2), so the patrol resumes when the attack ends **[likely]**.

**Rally points.** UI mode 2 (`FUN_006597ff`) **[sure]**: when the panel unit's class allows a
rally (`class+0x607`), a click sends `EEMSetRallyGoal` (message 0x66, built by `FUN_004039f2`):
`+0x10/+0x14` the clicked map point, `+0x18` the id of the object under the cursor or −1,
`+0x1c` the building's id, `+0x20` an append flag from a held key (input id 0xe1) **[guess:
Shift]**. The mode stays while that key is held, else returns to 0.

`EEMSetRallyGoal::Execute` (004be00d) turns the click into a goal **[sure unless marked]**:
- no object: an `EEUGLocation` at the point (player-initiated, no-engage), with no test that it
  lies on the map: a Dock rallied to (151, 86) on a grid of 150 keeps it, and its boats' walk
  ends by the last tile towards it the Dock may stand on (live game Ships1, tick 5967);
- no unit found for a named id: nothing at all (no goal, nothing cleared);
- a unit with an amount (`+0x40 > 0`) gathers, `EEUGGather` on it, unless it is a living citizen
  (kinds 6, 22, `+0x3c > 0`) or, not a fish (family `class+0x4c4` 18), it has `+0x08` set
  (read as being complex, **[likely]**) and is unfinished (`+0x340`) or another player's;
- another player's object whose owner is at war with the sender (`owner+0x9e4 + 4·sender`),
  seen (`FUN_00631b64` with 1, or the sender's visible list) and targetable (`FUN_00631a09`),
  with an airplane's rally also `CanAttackTarget_004c02a3` → `EEUGAttackUnit`; else a
  location goal at the point;
- an own object: a Farm (object 42) or a damaged building (class slot 21, `+0x3c` below
  `stats+0x144`) →
  `EEUGBuildRepair`; a patrol point → `EEUGPatrol(its group, it)`; a garrisonable object with
  room (`class+0x550 > 0`, `+0x08` set, alive) → a load-garrison goal (`FUN_00614120`), which
  is first pushed on the container itself (action 12003 for one that cannot move, else 8000)
  unless its head is already one, the rally taking a copy; **the building itself →
  clear the rally**; anything else → a location goal.

The goal is cloned into **goal queue 1** of every selected unit with the same object id as the
building (or `FUN_00620f6b`), replacing it unless appending (so an appended click adds a further
rally waypoint). Airports (object 66) get the same goal in queues 3, 2 and 1; airplanes (kind
3) take it into queues 0 and 1 and restart (action 1000 when Idle, else 8000).
A carrier (0x7e, 0x7f; its panel has the button) takes it in queue 1 like a building and enters
no action, but that queue is what its airplanes fly by (`HasQueuedShipGoal_0060697e`): with a
place or an attack at its front its script finds an airplane to launch, so the Rally button is
how a person sends a carrier's airplanes to a place (`World::carrier_rally`; the port threw the
order away until 2026-12-23) **[sure, read; found by reading, not by a game]**.
The port (`World::order_rally`, `game::rally`) sets the goal on the commanded building and on
every building in the player's selection of the same object or one of
`IsEquivalentObjectId_00620f6b`'s three families (`classes::equivalent_objects`: {0x23, 0x29},
{0x24, 0x41}, {0x22, 0x36, 0x3f, 0x40, 0x44, 0x45, 0x24a}) **[sure]**. The selection (`+0x9bc`) is walked from
its first unit to its last, the commanded building in its own place, so airplanes enter their
action in the selection's order **[sure]** (`World::rally_takers`; until 2026-12-12 the port
went by the unit table, the commanded one first). The commanded building only names the
object: unselected, it takes nothing (004be417..004be5dc; the port set it until 2026-12-20). A container's own load-garrison goal is
`garrisons::rally_garrison_goal`: one that would take nobody (`+0x70` 0) is deleted, and then
the click changes no rally at all. An airplane (airplane classes take a rally,
`dbobjects+0x234`) is `rally::airplane_rally`, held in its airport or not; a held one is
launched by its airport rather than entering TakeOff **[port]** (`notes/camera_input.md` 6).

New units (`FUN_00624df8`, see notes/units.md §5.1) **[likely]**: the rally destination guides
where around the building the unit appears (`FUN_0062e1cf`). Then queue 0 is cleared and each
goal in the rally queue becomes one of the unit's goals: a goal the unit cannot take (goal slot
28 with the unit) becomes a location goal at its destination (not player-initiated, no-engage);
a location goal's point moves: the line of tiles from the unit's to the point's
(`RasterizeTileLine_0063379d`) is walked from the far end for the first tile the *building* may
stand on (`FUN_0062c7c8`), and the free-spot rings round it (`FUN_0062e201`, 10 outer collision
spheres, sorted toward the building) give the point, so units trained in a row do not share one; a citizen (kinds 6, 22) given an attack goal on a
gatherable target (`FUN_00616255`) gets `EEUGGather` instead; a gather-type queue goal (type 4)
adds the site to its build queue (`AppendToBuildQueue_005e8b19`) and no goal; a load-garrison
goal (type 12) for a unit that cannot garrison (`class+0x605`) is a walk to the container. The unit then enters its goal's
initial action (slot 12), e.g. PrepareToMove, CheckRange, or GetNextPatrolPoint for a patrol
rally (which first walks to the point *after* the clicked one).

The port (`game::rally`) carries the click's unit (`Action::SetRally { building, tile, target }`,
the original's `+0x18` at byte 13 both ways, the port's wire its own rally tag) and decides the
goal as above: a place, an attack, a gather, a build or a garrison (`rally::Rally`), kept in
order as `Unit::rally`, saved (version 128) and checksummed; an airport's goes to its three
commands (`Unit::sorties`, one each). A unit it trains takes each goal in turn
(`World::take_rallies`): its queue is emptied, all are appended, each walk's point moved as
above (`World::rally_spot`), and the head's action is entered once. A class of family 16
(helicopters, balloons) takes queue 2 from any building but object 0x41, so only an airport's
commands reach it (`World::rally_queue`). A citizen given an attack on what it may gather
gathers, in stance 5. That reaches an enemy's Dock (36) and Granary (52): their class has a
food type, and 0062554d asks for no amount. So the citizen gathers at the Dock when its footprint's
low corner is not on deep water, and attacks it when it is: 00616255 asks the tile at the unit's
`+0x14` and the exploration at `+0x1c`, `+0x20`, never the middle's (mixed 318, tick 4,539). A build goal for a citizen is a site whether or not the site still stands.
The point the new unit comes out toward and faces is the goal's own (`World::rally_point`): the
exact click, the low corner tile's centre of an attack's or gather's unit, a site's position, a
container's corner tile with no half added; an airport sorts for an attack alone.
A gather rally on a resource that is gone gives a soldier no walk **[port]**: the original keeps
the point with the goal, the port asks the resource. The right click, the panel's Rally Point aim and the minimap (−1) send the unit.

### 5.5 The goal queue and shift-queued orders **[sure unless marked]**

A complex unit's goal queues hang off `u+0x94`, a vector of 0x28-byte containers, each a deque
of goals; queue 0 is the unit's own, 1 to 3 an airport's per-kind launch goals. The head
`u+0x1f0` is queue 0's front (`RefreshHeadGoal` 005efc7c) and the order `u+0x1ec` its first goal
that is not an auto waypoint (`RefreshOrderGoal` 005efc8e). Four operations, each ending with
both refreshes:

- **`PushUnitGoal_005f05bd(goal, keep, queue)`**: with `keep`, the head stays behind the new goal
  with its resume action (`+0x08`) set to the unit's current action and its path attempts reset
  (slot 23 with 0); without, the leading auto waypoints are popped and then one goal, the order,
  so the goals behind it stay. The new goal is pushed in front, high mode (`+0x342`) ends.
- **`AppendGoal_004412d4(goal, queue)`**: the goal is pushed at the back (read from the
  disassembly: the push is on `container+4`, then the goal's slot 15 with `container+0x18`).
  The unit carries on with its head.
- **`ClearGoalQueue_005e9664(queue)`**: every goal is detached (slot 26), the deque emptied, the
  worker place given up; an airport's queued airplanes are cleared too.
- **`AdvanceGoalQueue` (005eae25)**: the worker place is given up and the head popped (slot 19
  first); then while goals remain, a valid head (slot 28) is activated (slot 21) and the loop
  ends, and an invalid one is popped in turn. `DropUnsuitedGoals` (005ede89) pops invalid heads
  the same way without activating, after `ReplaceUnitWithClass_0062f192`.

**Orders.** The attack, gather and repair messages carry a shift flag at the object's `+0x14`
(wire byte 9), the move at `+0x1e` (wire byte 19), which their `Execute` copies to the active
group's `+0xb5` and passes to `SetGoal_005dd436` (`EEMAttackUnit::Execute` 004b3958,
`EEMGatherResource` 004b6cbe, `EEMPathTo` 004b9d7b; `EEMRepairUnit` 004bb27c tests it to append
to the build queue rather than put the site first). Every other order's `Execute` passes 0:
attack-ground, explore, patrol, heal, garrison and the transports never queue from a message. The
right click (`EEAMouseClick::IssueRightClickOrder` 00403cf1) sets the flag from bit 0 of its key
state on the move, attack, gather, repair, smart-farmers (0x8f) and return-to-base (0x90)
messages and the rally's append byte, so Shift queues ground waypoints too. `DispatchGoal`
(005dd463) and `IssueMoveGoals_005db641` test it per member: with the flag and a head goal, the
member's goal is appended; otherwise queue 0 is cleared and the goal pushed without keep, and the
member enters the group action's first action. That holds for attack (2001), attack-ground
(2002), build-repair (4004, a location goal first when the site lies outside the unit's zone),
gather (4011) and move. Explore (11002) advances queue 0 and then pushes without keep, so the head
and the next valid goal both go; heal (16001) pushes without keep and clears nothing; garrison
(8013) and the transport branches clear queues 0 and 1 and append there.

**The port.** `Unit::goal` is the head and the goals behind it, nearest first, lie in the world's
arena (`game::goal_queues`; `Unit::queued` says where its run lies), up to `QUEUED_MAX` (255) a
unit and `GOALS_MAX` (8,192) in all **[port: the original's deque is unbounded (`AppendGoal`
pushes through `FUN_00402314` with no test); the user's saves hold queues of up to 35 and at most
1,494 goals in one game; one more appended past a bound is refused and a push in front of a queue
with no room drops its last]**. `EEComplexUnit::Kill` (005ed43f) empties the queues; the port keeps a
body's for its dying actions and gives their room back as the body is deleted
(`World::deleted_goals_go`), since a unit's slot is never used again. Until 2026-12-23 nothing did,
and the arena filled with the goals of the dead. `World::push_goal`,
`append_goal`, `clear_goals`, `advance_goal` and `drop_unsuited_goals` follow the four
operations; the auto waypoints stay in `routes::Chain` rather than in the queue (`crate::routes`).
`Action::Queue { unit, order }` is the shift flag on a move, attack, attack-ground, gather or
construct order (`command::Queued`), applied through `World::give_order`; a unit with no head goal
or no script takes the plain order. The queue is saved (version 74, a count then each goal) and
hashed after the head as the head and the next goal, then the rest, so a queue of one hashes as
the single kept goal did. Not ported: the resume action `+0x08` (a goal resumes through its own
start) and the build-repair append's location goal outside the zone **[gap]**. The app's Shift
with a right click sends `Action::Queue` for the walk, attack, gather and repair
(`app::orders::shifted`), and `lockstep::original_orders` and `original_encode` read and write
the original's flag.

**The other Shift messages** **[sure unless marked]**, read from their `Execute`:

- **A building placed** (`EEMBuildUnit::Execute` 004b3d85, byte 17 `+0x1c`): without the flag each
  member puts the site first (`PutSiteFirstInBuildQueue_005e8a3b`); with it, the site goes to the
  back of the member's build queue (`AppendToBuildQueue_005e8b19`), and a member whose head goal
  is not a build goal (type 4; no head counts as one) enters Idle (`SetAction(5000)` and the
  class's entry), whose entry drops its goal and whose BuildingInBuildQueue takes the queue up; a
  member already building carries on. A granary's farms follow either way. The port:
  `Queued::Build` and `World::append_site_order`; `PutSiteFirstInBuildQueue` now skips the leading
  auto waypoints first (`SkipAutoWaypointGoals` 005ee965, `World::skip_auto_waypoints`) without
  the activation of the goal they lead to **[gap]**.
- **Return to base** (`EEMReturnToBase::Execute` 004bc0f7, 0x90: the object's id at 5, the flag
  at 9 `+0x14`): every selected airplane (unit class 3) with flight time left (`+0x28c > 0`)
  takes the object as its airport (`SetAirport_005f0755`; the object is not tested further), and
  without the flag its flight time is zeroed, so FlightTimeAlarm brings it down there at once;
  with it, the airplane lands there when its time is up. The flag is a Shift that queues nothing
  in the goal queue. `Action::ReturnToBase`, `Queued::ReturnToBase`, `World::order_return_to_base`.
- **Smart farmers** (`EEMSmartFarmers::Execute` 004be8b4, 0x8f): the flag at 9 is carried and
  never read **[sure: corrects the earlier "carries the flag" reading]**; see
  `notes/citizens.md` 6.5. `Action::SmartFarmers`, whose `first` marks the selection's first
  member (the order's list of free farms is made once and shared out).
- **Rally append** (0x66 byte 21 `+0x20`): a plain click empties goal queue 1 and appends the
  new goal; with the byte it only appends, so the building gathers points (a click on the
  building itself empties it whatever the byte). The port keeps places only: `Unit::rally` the
  first and `Unit::rallies` the rest (at most `RALLIES_MAX`, 7, **[port]**), saved and hashed
  (only when present). A trained unit moves to the first and, scripted, appends a move to each
  of the others (`Queued::Rally`, `World::order_rally`).
- **Stop** (`EEMStopActiveGroup::Execute` 004bf2d7), to each selected unit with hit points: an
  airplane (unit class 3) empties its build and goal queues and, in Takeoff (1000) or any of
  1002 to 1005 and 1007 to 1022, runs its action's entry again; in any other it takes a location
  goal at its own tile (not the player's **[likely]**) and PrepareToMove; one inside its airport
  at (-10000, -10000), for which the airport opens (NeoEE, fleet game 217). Every other unit is
  reset (`ResetToIdle_005f0c73`: build queue, goal queue, Idle; an airplane there would Circle).
  The port sent airplanes Idle, out of the air **[corrected]**; an airport's queued airplanes
  still Idle are let go with its goals (`ClearQueuedAirplanes_00542bc2`,
  `World::clear_queued_airplanes`; a new command for a kind lets that kind go).

## 6. When units chase, and when they come back **[sure]**

All of it is decided by the transitions out of CheckRange and ShouldIFollowEnemyUnit, with the
initial contact location as the anchor.

- **Initial contact location** is recorded (position and yaw, `u+0x118`, `u+0x214`) on entering
  CheckRange, ShouldIFollowEnemyUnit or PrepareToMove when none is recorded, and cleared on
  entering Idle or GetNextPatrolPoint. For an idle unit that spots an enemy it is where the unit
  stood; for a moving unit it is where that move began. Clearing writes only the yaw's sentinel
  (`u+0x214` = −10000) and leaves the point; a record writes the point only when it differs
  (PrepareToMove 006223cd, `GE3DPoint::operator!=` then `operator=`), so the point outlives its
  clearing **[sure]**. The port forgets it with the yaw (`Unit::contact` is `None`): its one
  reader that ignores the sentinel, EnemyInsideInitialContactLOS, is a transition of
  ShouldIFollowEnemyUnit, whose entry records a contact first, so the stale point is never read
  there **[likely: the three scripts that name it, `generic attack`, `generic air attack` and
  `priest`, name it only there; an aircraft's own entry was not checked]**.
- **Leaving range** (CheckRange, target not in weapon range): the unit follows when its stance
  moves freely (CanIMoveFreely: Scout, Harass, Cautious, Aggressive, Healing Hero; melee
  units also under Guard and Morale Hero), or the order is the player's, or an attack-move is
  pending. Otherwise it goes to RtICL.
- **How far it follows** (ShouldIFollowEnemyUnit): it keeps re-pathing while the stance pursues
  past initial-contact LOS (Guard, Aggressive), or the target is still within the unit's LOS of
  the initial contact point, or the order is the player's. Otherwise RtICL. A melee unit next to
  a target that has not changed tile just Advances its last waypoint instead of re-pathing.
- **Losing sight** (Lost) and **target gone** (Gone) also go to RtICL from CheckRange,
  FaceEnemyUnit and WaitForReload; Lost applies only to AI-made goals.
- **Returning** (RtICL): only with a recorded contact location, a stance that returns (Guard,
  Morale Hero; and not while an attack-move is pending) and a non-player goal. The unit then
  walks back to the contact point with an engage-allowed, facing-required location goal
  (ReturnToInitialContactLocation), resuming any interrupted move, patrol or explore goal
  afterwards. Every other unit simply goes Idle where it is, which pops the finished goal.
- **Being hit while idle**: `TakeDamage` (006172bc) stores the attacker in `u+0x1dc` and, only
  when the unit is in Idle, switches it to UnderAttack and runs its entry (00617423, 00617431),
  all before the blow lets passengers out, is told to the owner or takes a hit point. UnderAttack flees (CanFlee: Scout,
  Harass) or retaliates when the stance engages, the unit has no goal or is only hitting a
  defenseless building, the attacker is within 8 tiles (computer players: their own range), the
  unit can hurt it and it is in the same zone; else ReacquireGoal.
- **Being hit while busy**: AttackEnemyUnit, AttackLocation, FaceLocation and WaitForReload test
  ShouldIRun and ShouldIRetaliate on every evaluation (same rules as above, plus a valid
  attacker); a unit whose order is player-initiated never retaliates or runs.
- **Assist**: entering RetaliateAgainstAttacker pulls in same-owner units within 5 tiles whose
  stance engages and moves freely (§3.2), asked from the last of the units
  `FindUnitsInCircle_00635f39` lists to the first (00623450) **[sure]**. Nature's blow on a
  citizen or a fishing boat calls nobody. The port (`World::assist`) gives each such unit the
  victim's goal, with its own kept behind: the attack goal, entering CheckRange, or, when the
  owner does not see the attacker and the victim moves, the location goal at the attacker's
  exact point (00623488 to 00623500), entering PrepareToMove. Whether the attacker still lives is
  never asked (00623479 to 0062351d), so one that fell since is answered with an attack on its
  body, which each gives up on its next turn; the port answered nothing until 2026-12-22 (NeoEE's
  lab game 929, tick 2387) **[sure]**. A unit qualifies when it is
  scripted, not a citizen, may attack the attacker, can path to it, and has no goal or is only
  hitting a defenceless building unasked.

---

## 7. Gates (`EEUCGate`, unit class 25; the `Gate` behavior group)

The Gate script includes Simple Building and adds four actions: Open 15000, Closed 15001,
Opening 15002 and Closing 15003.

- **Start** (`EEUCGate::InitializeUnit` 006032cc): the part of the gate that has a chain
  (`+0x1d0`) but no container (`+0x1cc`), so one part per gate, is set to **Closed** and its
  entry is run **[sure]**. A gate unit made with no links (as `CreateUnit` makes every part,
  before the build links them) keeps the building's Idle.
- **How open** (`u+0x228`, a float): each update (`EEUCGate::UpdateUnit` 00603790) the head
  adds 0.2 (`DAT_00831678`) in Opening, up to 1.0 (`DAT_00831670`), or takes 0.2 away in
  Closing, down to 0.0 (`DAT_00831674`), and copies the value to the two posts (part 0,
  `FUN_006030ea`, and part 4, `FUN_0060310e`; 7.1). The doors either side of the head keep
  0.0. It is a step per update, not per millisecond **[sure]**. The sum is stored as an `f32`
  each time (00603829) and the conditions compare it exactly with 1.0 and 0.0 (0060361a), so a
  gate opens in five updates but, once wholly open, closes in six: the fifth leaves 2^-25.
- **Entries** (`EEUCGate::EnterAction` 006031b9): Opening and Closing look up sound 0x1e1 and
  play it at the gate; all four just set the action. Any other id goes to the building's entry
  **[sure]**.
- **Conditions** (`EEUCGate::EvaluateCondition` 006035fc) **[sure]**:

| Id | Name | True when |
| --- | --- | --- |
| 17000 | IsOpen | `+0x228 == 1.0` |
| 17001 | IsClosed | `+0x228 == 0.0` |
| 17002 / 17003 | UnitInOpeningRange / UnitNotInOpeningRange | `FUN_00602ecd`, below, or its negation |
| 17004 / 17005 | Locked / NotLocked | the byte `+0x33c`, or its negation |
| 17006 / 17007 | SpecialUnitInOpeningRange / ...Not... | `FUN_00602d70`, below, or its negation |

- **Who opens a gate** (`FUN_00602ecd`) **[sure unless marked]**: the units within 2.5 tiles
  (`DAT_00831684`) of the gate unit's position, last found first. One counts when its HP is
  above 0 and either:
  - it is a friend: the gate's owner, or a player the gate's owner is not at war with
    (`owner+0x9e4[player]` = 0). It must also move (`stats+0xac` above 0) and have bit 1 of
    `class+0x5d4` **[gap: that bit's meaning; it also marks the movers that abandon a blocked
    waypoint, §3.2]**;
  - it is an enemy whose object is in unit set 98. The set is read only when the data version
    (`FUN_004a670a`) is 99 or more. In the user's data, `dbunitset` 98 is GateOpeners, which
    holds only object 209, the Trojan Horse.

  It must then be near one of three points: the unit itself, the unit after it (`+0x1d0`) and
  the one after that (for the head, the three doors) **[sure]**: its squared distance at most
  `0.5 × inner collision radius + 1.0` (`DAT_00824ad0`, `DAT_0083167c`). The squared distance
  is compared with that sum unsquared.
- **Special units** (`FUN_00602d70`) **[sure]**: the same search and nearness, but only
  enemies in unit set 98 whose owner is at war with the gate's owner (its own diplomacy entry,
  the reverse of the test above).
- **Passage** (`EEComplexUnit::RefusesPassage_005ec317`, slot 18, returns 1 to let through)
  **[sure]**: a living gate part refuses when its chain's head is frozen (`+0x33b`) or when it
  is a post (`EEUCGate::IsSidePart` 00414bea). A door lets anyone through unless it is itself in
  Closed (its own action, not the head's). A Closed door lets through its owner's units and
  those of players its owner is not at war with, when its own `+0x33c` is clear, and enemy
  Trojan Horses (object 0xd1). Everything else, a null mover too, is refused.
- **Locked** (`+0x33c`) is set by `EEMLockUnlock` (0x8c, 004b9866) on each selected unit and on
  parts 1 and 3 counted from its chain (`FUN_006030fc`, `FUN_00603123`) **[sure]**.

### 7.1 The chain **[sure unless marked]**

A gate is five units of a gate class (unit class 25) in a line, linked by `+0x1cc` (the unit
before, "container") and `+0x1d0` (the unit after), which `EEComplexUnit::SetContainer_005f0533`
writes together: setting a unit's container also makes the container name it next. Every gate
in the campaigns and the user's saves (1518 of them) is chained so: the middle tile's part has
no container and heads the chain, then the doors on either side (parts 1 and 3), then the posts
at the ends (parts 0 and 4), so `2 → 1 → 3 → 0 → 4` by `+0x1d0`. `EEUCGate::GetPart`
(00602af1) counts back from the chain's last: 4 is the last (`FUN_0060310e`), 0 its container
(`FUN_006030ea`), 3 the container of 0 (`FUN_00603123`), 1 the container of 3 (`FUN_006030fc`),
and 2 the unit asked. `IsSidePart` is true for the last unit and the one before it
(`IsMiddlePart` 00414c14), the posts.

**Deleted** (2026-12-22) **[sure: NeoEE, mixed game 5079, tick 1,216]**: a deleted unit's
`EEComplexUnit::Invalidate` (005e91c3) clears its own two links, never the one by which the unit
before it names it. So an airport whose second and third runway pieces were deleted has a chain
that ends at the second, and a citizen sent to repair it goes to that piece's old tile when it
is the nearest (`PickGateChainPart_006311a8`), never to the third's.

**Building** (`FUN_006022e3`, from `EEMBuildGate::Execute` 004b3c04 and the editor's
`EESEAPlaceGate::Execute` 00598e97): the tiles of the line (`EEGetWallGateTiles` 00602b38,
centred on the given tile: orientation 1 along x, 2 along y, 3 from `(x+2, y−2)` to
`(x−2, y+2)`, 4 from `(x−2, y−2)` to `(x+2, y+2)`), every unit on each tile in list order, the
wall pieces among them (`class+0x612`), the first five used. For each piece in turn its share of
health (`hp / max`, stored) is kept as the least so far, and it is rebuilt as a unit of the gate
class for the player (`ReplaceUnitWithClass_0062f192`: a new unit, hence new ids in part order,
its own share of the new maximum rounded, at least 1, and the piece killed with no body). Part
`i` stands on tile `i`. The new unit copies the piece's whole transformation (`CopyFrom`,
005e97fe, from `ReplaceUnitForNewOwner_0062f2e5`), so a door stands at the piece's height and not
at its tile's low corner, which `CreateUnitAtTile` gave it (the port's did until 2026-12-22:
NeoEE, town battle 2, tick 6457). A part is gained as it is made:
`ReplaceUnitForNewOwner_0062f2e5` ends with `SetConstructionFinished(1, 0, 1)` for a finished one,
whose `OnUnitGained` (00555ce7) adds it to its owner's towns, moves the units off its tile and
queues its sectors, all before the piece is killed; `AddUnit` adds it to the towns a second time.
The piece's kill takes its tile out of its own owner's towns, so where a gate goes over another
player's piece the tile stays in the builder's **[sure: NeoEE, powers game 901, tick 15595, probes
at 00554f11, 00559eca and 00552947: four of player 4's pieces and one of player 3's, whose tile
(60, 20) alone became a new vertex; the port made only the second add until 2026-12-23]**.
`FUN_006029ef` turns the posts (part 0: −π/2, 0, π/4, −π/4 by
orientation; part 4: π/2, π, −3π/4, 3π/4) and gives them graphic animation 9 (straight) or 10
(diagonal), the doors 11. The posts are set at the lower of their two ground heights. Then the
links (4 after 0, 0 after 3, 3 after 1, 1 after 2), the posts Idle (5000) and the three doors
Closed (15001) with no entries, and the head's hit points `round(max × least share)`. Nothing
is paid here. `FUN_006028df` is the fit test callers make first: exactly five living, finished
(`+0x340`) units of the wall's class on the line, and the ground (`FUN_006036c7`, read from the
disassembly): tile by tile in part order, each on the map, with 0 or 2 corners at least 0.4
(`DAT_00825998`) above its lowest (`RTSMap::CountRaisedCorners` 00517c10, the differences on
the x87 stack), its lowest and highest corners (`FUN_0060427f`, `FUN_006040f1`) folded into a
running lowest and highest that start at 100 and −100; then the highest less the lowest,
unstored, at most 0.6 (`DAT_00831680`; `ja` refuses only above it).

**When the parts are updated.** `ReplaceUnitWithClass` builds each part through
`ReplaceUnitForNewOwner_0062f2e5`, which calls the class's `CreateUnitAtTile` (slot 12, 0061ed60)
with the piece as the placement hint, copies the piece's state across (`CopyFrom` 005e979b),
then kills the piece (slot 24 with `(0, 1, 0)`: dead at once, its sectors queued) and queues the
pair for the physics (`EEPhysics::QueueUnitSwap` 0054770c, the vector at `EEPhysics+0xe8`).
`CreateUnitAtTile` pushes the part on its owner's pending vector (`player+0x14`, the push at
0061ef76) and the world's pending placements with the hint (`QueueUnitForWorldAdd_0053b8e7`); the
part's id stays −1 (`RTSUnit::Reset` 00628cdd), and `ActivateUnit_00530896` refuses such a unit,
so the part's own `SetTile` does not activate it. At the tick's end (`EEPhysics_cpp_00545c8f`):
the world links the placements into its complex-unit list, each right after its hint
(`RTSWorld::FlushQueuedPlacements` 0053b8ac → `RelistUnitsAfterRestore_005313d6`); every player
in index order adds its pending units (slot 1, `EEPlayer::AddPendingUnits` 00554584 →
`RTSPlayer::AddPendingUnits` 0055f8bb → `EEPlayer::AddUnit` 005549d1: the id, then
`ActivateUnit`); then the swaps (`ApplyUnitReplacements_00547025`) repoint each piece to its part
in the players' selections, control groups and air traffic (`EEPlayer::ReplaceUnitsInGroups`
00558fa5), the camera, contagion, the scenario's ids (`world+0xb24` slot 18) and the effects
(`world+0xb1c` slot 5; `ReplaceUnitEverywhere_00546f84`, read from the disassembly). No swap
touches the active deque: only `FlushPendingUnitQueues_0053066a` and the start's rebuild
(`FUN_00530989`) write it (every reference to `world+0xadc` in the disassembly). So a gate built
by a command is not updated in the command's tick, and its parts join the back of the active list
at the next tick's start, in part order. The port holds them back to the tick's end
(`World::defer_add`, `World::add_pending_units`; test
`chains::tests::a_commanded_gate_joins_after_its_tick_in_part_order`).

**What the links do.** `TakeDamage` (006172bc) forwards to the container first, so every part's
damage reaches the head. The rotting entries (6001, 6002) pass to the unit at `+0x1d0`, which
passes them on, and Dead (6003) queues the unit and its whole `+0x1d0` chain for delete
(`EEUnitClass::EnterAction` 0061ad41, read from the code; a unit removed outright enters Dead too,
so its site's runway piece already dying goes with it, mixed 5035 at tick 650). Dying passes by Kill itself:
`EEComplexUnit::Kill` (005ed43f) calls the next unit's Kill with its own animated flag
(005ed61d), so every part is a body in Dying at once, its hit points 0, refusing nobody passage,
and the loss counts once, for the head, whose container is clear. **Only the head has turns
[sure]**: `ActivateUnit` is asked for only where `+0x1cc` is clear (`EEPlayer::AddUnit` 005549d1,
the first tile 00616f9d, the start's rebuild 00530989), and a gate is linked before its parts are
added, so its doors and posts are never on the active list. Seen 2026-12-22 in the emulator: over
152 ticks of a saved game with a finished gate, `EEUCGate::EvaluateCondition` (006035fc) and
`TickUnit` ran for the head alone. The doors take the head's action instead: each of the gate's
four entries (`EEUCGate::EnterAction` 006031b9) ends by calling `SetAction` (005efcf0) on the
unit after the head and on the one after that (006032af to 006032c0; the disassembly, since
Ghidra drops both `this`) **[sure]**, so the three doors are always in one action. Seen in the
emulator over the 10,402 ticks of the recorded game PortHost4, where the port's doors stayed
Closed and a unit walked into one that stood open in NeoEE. A dying gate's head
(unit class 25, no container, a next part) runs `UpdateCollapse` on itself and on the two posts
(0054c0f7 to 0054c187, parts 0 and 4), six synchronized draws a tick; and the head rots, writing
its timer over the others' (`UpdateProduction_00624df8`, 006256b0), and takes the four with it.
Corrected 2026-12-22: the port updated all five, which opened a door on its own and drew
fourteen times. The port: `World::joins_when_placed`, `World::kill_as`, `World::enter_death`,
`World::collapse_posts`, `World::gate_entered`; tests
`behavior::gates::tests::gates_open_for_friends_and_gate_openers`, `chains::tests::the_parts_die_with_the_head_and_sink_with_it` and
`damage_goes_to_the_head_and_the_parts_die_with_it`. The class's slot 22 (00602d37,
read from the vtable) is "an open door": not a post, and the head not in Closed.
`PickGateChainPart_006311a8` walks from the head down and keeps the parts slot 22 refuses: the
head only as a fallback, then the first part found whatever its distance, then any nearer (the
squared distance on the x87 stack against the kept one stored). So with the gate closed a unit
is sent to the nearest of the doors and posts, and with it open to a post. The attack goal's
TargetIsSpecialEnemy (2055, `TargetIsOpenGate_0060b175`) is an open door, the head's action
read; ChangeTargetForSpecialEnemy (2031, `RetargetGate_0060af6f`) sets the target to the picked
part (`SetTarget_0060b544`, which keeps its tile). The build goal's site is the outermost of its
chain when the goal is made (`EEUGBuildRepair_0060bad0`), the head; RepairIsSpecialUnit (4037,
0060c927) is a door in an action other than Closed, its own action read; and
ChangeTargetForSpecialRepair (4031, 0060c0f5) replaces the site by the picked part
(`EEUGBuildRepair::ReplaceUnit` 0060d759, which takes it only when the part's owner is the
citizen's or not at war with it). The new site is a post, which RepairIsSpecialUnit no longer
calls special.

**A tech that converts the gate's class** (effect kind 19, `TechEffectConvertUnits` 005ba59d)
replaces only the units with hit points that head a chain or are in none (`+0x1cc` = 0), each
through `ReplaceUnitWithClass_0062f192`, which calls the *old* class's slot 8 with the old and
the new unit when the old one has no container. The gate's slot 8 (`EEUCGate::virtual_8`
00601fc5, read from the disassembly) takes the new head's class and orientation (`+0x270`,
copied by `CopyFrom` 005e979b with the action `+0x1e8`), and for parts 0, 1, 3 and 4 of the old
chain (`GetPart`) calls `ReplaceUnitWithClass` with the new head's owner and class; each new
part's transformation is passed through `FUN_006029ef` for its place and orientation and
committed (`CommitTransformation_005f043b`), the graphic animation it returns started from the
first frame, and `+0x270` set. Then the chain is linked as the build links it (4 after 0, 0 after
3, 3 after 1, 1 after the head), the posts are set Idle (5000) and the two doors to the **head's
current action** (`+0x1e8`'s id, 0 with none), all through `EEComplexUnit::SetAction` 005efcf0,
without entries. So a gate upgraded while open has open doors. Each new unit's health is
`ReplaceUnitWithClass`'s: the old share `hp / max` stored as `f32`, times the new maximum on the
x87 stack, rounded to the nearest (`fistp`), at least 1 (`SetHitPoints_00616f30`). But the
replaced part is killed at the end of its turn, and `Kill` (005ed43f, 005ed61d) goes on to the
unit after it (`+0x1d0`): old part 0 takes part 4 along and part 1 part 3, before their turns. So
their share is of nothing, and an upgraded gate's parts 3 and 4 stand with 1 hit point **[sure:
NeoEE, mixed game 5002, tick 8,126]**; damage goes to the head, which keeps its share. The port
(`World::rebuild_gate`, from `World::convert_units`) converts the parts in place, keeping their
ids and links, and takes the orientation from the posts' tiles; `convert_units` now skips units
with a container and rounds every converted unit's health to the nearest, as above (it rounded
up). Test: `research::tests::converting_a_gate_rebuilds_its_parts_in_the_new_class`.

**The computer's gates** (`AIOnBuildingSiteFinished` 00498017): when a line's last piece is
finished, its tiles sorted by distance to the line's middle **[likely: the comparator is built
from the middle tile]** are tried in turn (`FUN_00498431`): the first holding a living wall piece
over which a gate fits in orientation 1, 2, 3 or 4 gets an `EEMBuildGate` of the epoch's gate
class, unpaid.

The port (`game::chains`, `game::behavior::gates`) keeps the links as ids on each unit
(`Unit::container`, `Unit::next`), reads them from scenarios and saved games, saves and
checksums them, and does all of the above. Two things it does its own way **[port]**: when a
tech upgrades a gate class (`EEUCGate::virtual_8` 00601fc5) the original makes the four outer
parts as new units, and the port rebuilds them in place, giving them their new ids and places at
the tick's end (`game::rebuilt`); and for a part made during a tick, the part of `OnUnitGained`
(00555ce7) that is not listing, research, population or counts runs as it is placed, not at the
tick's end. "Moves" stands for the `+0x5d4` bit.

---

## 8. Priests (`EEUCBasicPriest`; the `Land Priest` behavior group)

The Priest script (`priest.tai`, included by Land Priest, Naval Priest and Priest Prophet)
replaces the land script's attack with conversion. Its attack goal is an `EEUGAttackUnit`; the
priest's conditions call it a conversion goal.

**Conditions** (`EEUCBasicPriest::EvaluateCondition` 006004f4, then the base switch) **[sure]**:

| Id | Name | True when |
| --- | --- | --- |
| 2037 | AmIUnderAttack | base switch: `u+0x1dc` set and still a valid attacker (`FUN_005f1214`, §2.1) |
| 11001 | SafeLocationFound | base switch: `order` is a location goal (type 1) |
| 15001 | EnemyUnitConverted | `head` is an attack goal and its target's owner is the priest's, or the priest's owner is not at war with it |
| 15004 | GoalIsConversion | `head` is an attack goal (`EEUGAttackUnit`) |
| 15006 | ConvertGoalStillValid | `head` is an attack goal with a target, and the target is a simple unit (`+8` = 0) or is not frozen (`+0x33b`) |
| 15008 | HasEnoughManaForConversion | `u+0x1dc` set and the mana `u+0x2d0` is at least the cost (`ConversionManaCost_005ffeea`) |
| 15009 | AttackerIsLegalConversionTarget | `u+0x1dc` set and class slot 55 (eligibility, `notes/combat.md` §4.2, mana included) accepts it |

**Entries** (`EEUCBasicPriest::EnterAction` 00600267) **[sure]**:

- **ConvertEnemyUnit 2004**: physics action 1 (turn toward the target); clear the scan
  countdown; animation 9. If the attempts' start time `+0x300` is 0, set it to now, clear the
  accumulator `+0x2b8`, and raise an attack event (`RaiseEvent_0055edd2` at 0060036e, kind 1
  with no string) for the target's owner, its point the target's tile and its seen point the
  priest's **[sure]**: as under a blow, the owner sees the priest's tile while the event is
  shown (`notes/players.md` 13). Each time the clock starts, not at each draw. The
  target is the goal's unit (`+0x30`), read with no test of its life: a queued conversion taken
  up after its target died is told of where that lay, so its owner sees the priest all the same
  (NeoEE, mixed game 5028, tick 10,775). Then stop moving.
- **WaitForReload 2021**: physics action 3, and nothing else: the animation goes on.
- Every other action uses the base entry. **FindSafeLocation 11001** there is class slot 49
  (`EEUnitClass::FindSafeLocation_00620207`): only for a computer player's priest
  (`owner+0x9b4`), it looks for a safe point (`FindSafeLocation_00630466`, below). If it finds
  one, it stops, pushes a location goal at it (height 0, not player-initiated, no-engage) and
  enters PrepareToMove. A human player's priest does nothing there, so the script's
  `CanITargetEnemies → RtICL; SafeLocationFound / RtICL` sends it back to its contact point or
  to Idle (`game::behavior::safe_location`).

  **The safe point** (00630466, read from the disassembly) **[sure]**. The threats are the units
  `FindUnitsInCircle_00635f39` lists within the priest's line of sight (`class+0xa4`) of its
  position that have hit points, belong to another player and whose player the priest's is at
  war with (`FUN_0063133a`). None: no point. Two or more are sorted by bearing from the priest
  (`FUN_0062d5a4`: `UMArcTan2(-(dx), dy)` of the tile differences) with the library's
  `std::sort`. The widest gap between neighbours in that order is found from the first pair on;
  the gap from the last back to the first is never measured, so with two threats the priest
  runs into the narrower side between them. The bearing is the gap's half plus its first
  bearing (one threat alone: the negated bearing). The point is the midpoint of the gap's two
  threats' positions pushed along `(-sin, cos)` of the bearing by `sqrt((r + 1)² − |d|²)`
  (`r` the sight rounded, `d` between the two threats), not pushed when `|d|²` reaches
  `(r + 1)²`; it stands if its tile is on the map. Otherwise (one threat, two in one place, a
  point off the map) the priest's tile is moved directly away from the first threat in the
  list (its octant turned four steps) by half its sight rounded, 1 for a class with none, and
  that stands if on the map. Neither path asks whether the priest can stand there.

**Each update** (`EEUCBasicPriest::UpdateUnit` 00600664) **[sure]**:

- Mana regenerates on the priest's own 5000 ms timer `+0x2cc`.
- In ConvertEnemyUnit, one attempt (`AttemptConversion_005fff1b`) runs:
  1. Without the mana for the cost, nothing happens.
  2. If the target is now the priest's own or an ally's, the goal queue advances (Idle when it
     empties), and the current action's entry runs.
  3. Otherwise a conversion effect (graphic 0x5e) is shown on the target once.
  4. Once the start delay (`class+0x5bc`) has passed since `+0x300`, the update's milliseconds
     are added to the accumulator. Below 1000 it is stored. At 1000 or more there is exactly
     one `URandom` draw. On a failure, or a frozen target, the sum less 1000 is stored. On a
     success (`ConvertTarget_006000c6`) the accumulator is left as it was, the mana drops by
     the cost, and `+0x300` is cleared.
- In WaitForReload the base shot release runs (no shot for a priest).
- In any action but ConvertEnemyUnit (and ResourcesRotting), `+0x300` is cleared. So leaving
  the action restarts the delay.

**Orders**: an attack order makes a priest that can convert the target enter ConvertEnemyUnit
at once (§5.1). With the target out of range, the script then walks it there
(ShouldIFollowEnemyUnit → PrepareToMove). Advance's `allof(GoalIsConversion,
UnitInWeaponRange)` stops it in range. An idle priest whose stats give no attack finds nothing
in the target scan (§2.2 needs `stats+0xd8` ≠ 0) **[likely: so idle priests do not seek
conversions themselves]**. When struck, UnderAttack turns on the attacker if it is in range,
legal and affordable.

The port (`game::behavior::priests`, `World::draw_conversion`) does all of the above with these
changes **[simplified]**:

- The conversion's effect, a picture, is not made.
- A class with no chance or no mana cost makes no draw. The original draws for it, and that
  draw succeeds only at exactly 0.
- The converted unit is a new unit with a new id, so the priest's goal follows it there. That
  way EnemyUnitConverted answers, as in the original, where the same object changes owner.
- CanDamageAttacker, the family table in the original (§2.1), counts a priest's conversion as
  harm.

---

## 9. Fishing boats and fish

Fishing boats run the citizen's gathering (`notes/citizens.md`); their script (`fishing
boat.tai`) is Gather with movement, death and `CheckRange → Idle`. The port runs it.
Two rules of the searches are the boat's own **[sure]**:

- The drop site (`FUN_005ff597`): a boat (unit class 22) takes only objects 36 (Dock) and 65,
  alive, finished and accepting the load.
- A new resource (`FUN_005ff50c`): a boat takes only resources of unit class 4 (fish).

Fish (object 315, group Stationary Naval Resource) run `Dying → ResourcesDepleting 6004 →
UnitRotting → Dead`. ResourcesDepleting has no entry of its own. ResourceDepleted (4008),
asked of the fish itself, is the base switch's own test: the unit's amount `u+0x40` is 0
**[sure]**. The citizen's version of 4008 answers about its goal's resource instead.

---

## 10. Healers (`Healer.tai`; the `Land Healer Patrolling` behavior group)

`Healer.tai` (included by Land Healer Patrolling, Military Healer Prophet and Priest Prophet)
adds a search, a heal goal and three actions to the land table. Its goal is an `EEUGHealUnit`
(0x40 bytes, goal type 15, a location goal underneath): `+0x38` the unit to heal, `+0x3c` the
milliseconds gathered toward the next heal **[sure]** (ctor 00612a8a, Save 00612d8d, slot 29).

**Class fields** (`EEUnitClass::EEUnitClass` 0061c35b) **[sure]**: `class+0x49c` the share of
full health at or below which a unit is healed (dbobjects `+0x3a0`, 1.0 on the medics);
`class+0x4a0` the healing range (`+0x39c`, 2 to 5); `class+0x4a4` the seconds between searches
(`+0x398`, 1 or 2); `class+0x5b8` the unit set of what it heals (`+0x350`, copied to stats
`+0x10c` by 00627942; 74 on the medics). The points a second are the stats' `+0x150`
(`healing_points`, 23 on Field Medic 11). `class+0x624` is set when the object is in unit set
129 (`CreateUnitClassesFromDatabase_0062188d`): only such classes count the search down and heal
(`EEUCLand::UpdateUnit` 00605347).

**Each update of a class in set 129** (`EEUCLand::UpdateUnit`) **[sure]**:

1. The search countdown `u+0x22c` (seconds, a float) loses the tick's milliseconds × 0.001,
   floored at 0 (`FUN_00600822`). `InitializeUnit` (0062113b) starts it at `class+0x4a4`.
2. If the head goal is a heal goal (type byte `+5` = 15), its slot 29 runs (00612ef8; Ghidra
   left it inside 00612e0e, so it was read from the disassembly): only in HealUnit (16001), with
   a target whose hit points are above 0 and that is the healer's own or of a player whose
   stance toward the healer's player is 0, the goal adds the tick's milliseconds (at least 1) to
   `+0x3c`; once that is above 1000, the target's hit points become the smaller of hit points
   plus the healer's points and the maximum, and 1000 comes off `+0x3c`. No draw.

**Conditions** **[sure]**. HealSearchTimeElapsed (18000) is the base switch's: the class has a
search time and `u+0x22c` is exactly 0. The others are the heal goal's (00612e0e) and so false
under any other goal:

| Id | Name | True when |
| --- | --- | --- |
| 18001 | TargetNeedsHealing | the target is hurt (`IsHurt_005edc82`: hit points above 0 and below the maximum, construction finished `+0x340`, so never a foundation; `World::hurt` **[sure]**), its share of full health (divided in the FPU) is at most `class+0x49c`, and it is the healer's own or its player is not at war with the healer's |
| 18002 | HealeeInHealingRange | the squared distance between the two centres is at most `class+0x4a0` squared (`FUN_00612c2f`); a patient off the map (lifted by a Teleport, aboard, garrisoned) stands at (−10000, −10000) and is out of range, so the healer walks on along the path it has |
| 18003 | GoalIsHeal | always (the goal is a heal goal) |
| 18004 | FacingHealee | `IsUnitFacingTarget_0061fc51` |
| 18005 | HealeeDestroyed | the target's hit points are below 1 |
| 18006 | HealeeNoLongerVisible | the owner is human (player slot 29) and the target is not visible to it (`FUN_00631b64`) |

**Entries** **[sure]**:

- **LookForHealee 16000** (`EEUnitClass::EnterAction` case 16000): the search
  (`EEUnitClass_cpp_00620a68`) lists the units in a circle of the healer's sight
  (`FindUnitsInCircle_00635f39`) and takes the last one in the list that `FUN_00630e07`
  accepts and that is in the healer's movement zone (`InSameZone_005ecad0`). `FUN_00630e07`
  wants a healable set (stats `+0x10c` not 0), a target other than the healer that is hurt and
  at or below the threshold, the healer's own or an ally's, whose object is in the healable set.
  A find pushes a heal goal, with the current goal kept behind when it is a patrol, a move or an
  exploration (types 9, 1, 10). Either way `u+0x22c` is reset to `class+0x4a4`.
- **TurnToFaceHealee 16002**: the heal goal's entry (00612ca3): physics action 1 (turn to the
  target), animation 13 unless facing, stop moving.
- **HealUnit 16001**: class slot 51 (`EEUnitClass::virtual_51` 00621019): stop moving; within
  the healing range, animation 3 and a graphic effect from the class's effect record
  (`class+0x380`, `CreateEffect_004fae07` / `FUN_004fb4df`). The effect is only a picture; the
  healing is the goal's slot 29 above.

**Orders**: the heal command (group action 16001, `EEActiveGroup::DispatchGoal` 005dd463) gives units of
classes that can heal the target (class `+0x335` and the area-effect test) a copy of the heal
goal and HealUnit; others that can move walk to the target's place (`crate::air_dispatch`).

The port (`game::behavior::healers`) does all of the above but the graphic effect: the healer
turns in place to its patient first (physics action 1, `crate::turn_in_place`; FacingHealee), only
a person's healer asks HealeeNoLongerVisible, and a cinematic (`DAT_00918ea0`, 00612f32) holds the
healing. Until 2026-12-20 the port's healer healed without turning and a computer player's dropped
a patient its owner could not see.

**A patient off the map** **[sure]**. The heal goal leads to the patient's position (slot 10,
00612c20) with no test of its life or place, so PrepareToMove for one carried off the map asks for a
path to (−10000, −10000), which `RequestUnitPath_004a1aff` brings to the map's nearest tile
(`SnapPointToMapTile_004a668a`): the medic sets out for the map's edge. In the sea game of seed 843,
played on past its orders, a computer player's medic did so at tick 16,016, its patient just taken
aboard a ship; the port's found no destination and stood Idle. Until its path comes it turns (physics
action 1) toward the same far point, slot 10 again.

---

## 11. Airplanes (`Generic Air Movement.tai`, `Generic Air Attack.tai`; Air and Bomber)

Air and Bomber are the two air scripts plus Generic Death. Their actions are the flight family
(1000–1022), the land attack actions, PrepareToMove and MoveToValidMapLocation (8022). The
entries are `EEUCAirplane::EnterAction` (005fbba0), the conditions
`EEUCAirplane::EvaluateCondition` (005fe2d8) before the base switch.

**A new airplane is Idle** **[sure]**. `EEUCAirplane`'s `InitializeUnit` (vtable 008334c8 slot
30, 005fc706, which Ghidra left inside its neighbour) calls `EEUnitClass::InitializeUnit`
(0062113b: `SetAction(5000)` and the class's entry, whose Idle case is the base's), then adds
the class's population (`+0x558`) to its air traffic control's `+0x1c` and clears `+0x210`.
Neither script has an Idle row, so an airplane a trigger or the editor places stays where it
is put, its flight time not counted, until a goal sends it through Takeoff. Circle is entered
by `ResetToIdle` (005f0c73: a freeze, the time warp), `ChangeUnitOwner` and the scripts, never
by the making. The port started airplanes circling until 2026-12-03 (`gates::initial_action`).

**Back onto the map** **[sure]** (`game::behavior::valid_map`, 2026-12-03). Circle asks
`allof(LocationOffMap, LocationWayOffMap)` (5027, 5028, the base switch: §2): an airplane flying
on past the edge stands on the map's nearest tile, and once it is more than `dbworld` row 78
(7.0) from that tile's centre it enters MoveToValidMapLocation (8022), whose entry is the base
class's (0061ad41, `FUN_006220e8`). With no head goal (`u+0x1f0`): physics action 0,
`StopMoving`, and a location goal pushed at the tile's centre (`EEUGLocation(point, 0, 1)`,
`PushUnitGoal_005f05bd(goal, 0, 0)`), its height the cruise altitude `u+0x210` for a flying
class (`class+0x5fd`) or the tile's; the script then goes to PrepareToMove. With one: a
transformation at the tile's centre at the unit's height, turned to face it
(`UMArcTan2(−dx, dy)`, `SetOrientationYPR(yaw, 0, 0)`), applied to `(0, 1 − row 78, 0)`: the
unit is set down 6 from the centre on its own side, level (`u+0x188` the yaw, `+0x18c` and
`+0x190` 0), and committed (`FUN_0063854f`).

**Entries** **[sure unless marked]**:

- **Takeoff 1000**: steering order 5; with no airport `u+0x1d4`, find one (or kill the
  airplane when there is none); then the taxi path, by the airport's layout (`+0x26c`) or the
  carrier's. The flight time `u+0x28c` is set from stats `+0x130` here, and only here.
- **Fly 1006**, Taxi 1002, 1004, Descend 1012: physics action 0, order 5, not yet arrived.
- **ContinueToFly 1007**, ContinueToTaxi 1003, 1005, 1013, 1015, 1020: order 5, pop the
  reached waypoint.
- **Circle 1008**: physics action 0, not arrived; a head goal that is not an exploration is
  dropped (`AdvanceGoalQueue` 005eae25, which activates a goal queued behind it, so an airplane
  with Shift orders goes on to the next one); one synchronized draw,
  made either way: under 0.5 order 0 (turn right), else order 1 (turn left); the initial
  contact point is cleared. The physics action is written before the queue advances, so an
  attack that comes up, whose InitialAttackState writes none, flies straight on for that tick
  (late game 1305, tick 17,762: NeoEE's fighter 07000975 there is in 2016 with physics action
  0, and turns again from FaceEnemyUnit at 17,763). The order is then held: the update
  does not re-choose it in Circle (1008), 1009 or 1022 (`EEUCAirplane::UpdateUnit` 005fe6aa).
- **PrepareToMove 8000**: physics action 0, order 5, stop, record the contact point, then the
  straight-line flight (`EEUnitClass_cpp_00621277`) to the goal's point (for an attack goal, the
  target's aim point), which always ends on the destination.
- **FaceEnemyUnit 2012, AttackEnemyUnit 2001**: order 5 (005fc341), then the base entry.
- **CheckRange 2013, ShouldIFollowEnemyUnit 2024**: with no initial contact, the airplane's
  whole place, its height included, and the yaw 0 (005fc3ef, 005fc428), instead of the base's
  `(x, y, 0)` and yaw; ReturnToInitialContactLocation's straight flight is laid to that height.
- **SearchForSecondaryTarget 1017**: physics action 6. With an attack goal: a box round the old
  target's tile (the airplane's own when the target is off the map; a building keeps its corner
  tile through its death and its deletion, for neither Invalidate, 005e91c3 and 00628b8e, writes
  `+0x1c`, and NeoEE's fighter searched about it: mixed game 5105, tick 11,796), half its side
  the larger of
  sight and three ranges rounded up (`FindTargetInBox_0062ebee`, `DAT_00825ac4` = 3), searched
  with the targeting scores; a find, when the stance engages, becomes the goal's new target
  (`EEUGAttackUnit_cpp_0060b544`). Failing that, a target still on the map gives a location goal
  at its tile's centre and its first action (PrepareToMove); otherwise the goal queue advances
  and a goal queued behind is activated, as in Circle; its InitialAttackState holds (6).
- **HoldingPattern 1010** (case 0x3f2): physics action 0; with no airport `u+0x1d4`, the
  airport of the player's first air traffic entry (`func_0x005fe9ae(0)`), or die with none;
  stop, the straight line to the airport's tile + 1.5 (`DAT_00827584`) at the flight height,
  and a synchronized coin for the way to turn (order 0 or 1), as Circle draws it. (An earlier
  reading called this case "the return"; the ids put it at HoldingPattern.)
- The landing chain, Takeoff, RequestLanding, EmergencyTakeoff and BoardTransport: §11.1.

**Conditions** **[sure]**: FlightTimeAlarm (1000) holds in the air (the airplane's height
`+0x15c` differs from the ground's under it) once `u+0x28c` has counted down to 0;
LandingClearanceGranted (1001) is `u+0x336`; HoldingPatternComputed (1002) always;
AirportDestroyed (1003) has no airport or one with no hit points (`+0x3c`), so an airport
a trigger freezes, which leaves its air traffic control (`Freeze_005f01cf`) but stands, is not
destroyed (The Red Baron's fighters); SecondaryTargetFound
(1004) is an attack goal whose target has hit points; AirtrafficControllerMoved (1007) is asked
only of an airport whose class `+0x28` is 2 (a carrier; `FUN_005fe1ee`: the landing point has
moved more than a tile); RequestStillValid (1008) holds while the airplane is in either of its
air traffic control's queues (`FUN_00543472` with 1, then 0); MovePreparationComplete (8000)
has waypoints. WaypointOnGround, WaypointInAir and the three elevation tests (9008 to 9012)
compare the next waypoint's height with the ground's under it and with the airplane's
(`FUN_005fbb59`, `FUN_005fbac2`), and need the waypoint reached (`+0x33f`) and waypoints left.
Of the airplane's own entries only the Fly cases, Circle, WaitForLandingClearance and
CircleAirtrafficController clear that flag (005fbc86, 005fc29f); the Continue cases (005fbdac),
Takeoff, Land, HoldingPattern and PrepareToMove leave it for the next step to write, and the air
animal's are alike (005faa8a, 005faace). It shows when a Stop (004bf2d7) runs the entry of the
action again between two turns: an airplane coming down that has just reached a waypoint goes
from ContinueToDescend to Descend in that very tick (battle 32 of theme 10, tick 3329) **[sure]**.
UnitInWeaponRange for a class whose projectile is a bomb (unit class 11) counts bombs instead
(`BombWouldHitTarget` 005fc749, `game::bombing`, `notes/combat.md` 2.9).

### 11.1 Flight time, airports and air traffic control

**Flight time** **[sure]**. `u+0x28c` is set from the stats' flight time (`+0x130`) in
Takeoff's entry. `EEUCAirplane::UpdateUnit` (005fe6aa) subtracts the tick's game milliseconds,
floored at 0, in every action but Idle (5000), unless the flag `DAT_00918ea0` is set **[gap:
which flag]**. It is also filled from the stats by `FUN_00483c59`, under two flags, from three
callers not traced **[gap]**, and `EEComplexUnit::CopyFrom` (005e979b) keeps its share of the
full time when a unit is replaced. So whether an airplane placed on the map by a scenario
starts full is a **[gap]** (the earlier "lands at once" consequence is withdrawn).

**Air traffic control** (`EEAirTrafficControl`, constructor 00542786) **[sure unless marked]**.
One per player and per class `+0x28` kind, at `player+0x9c8 + 4·kind`. Airports and carriers
(objects 0x42, 0x7e, 0x7f) join it when finished (`SetConstructionFinished` 005eff65) or
unfrozen (`SetUnitFrozen` 005f01cf) through `FUN_005428b2`, which adds their `class+0x54c` (the
transport capacity: 15 for the airport) to `ATC+0x18`; they leave on freezing
(`FUN_00543a92`), and an Airport as it dies (005ed43f, which asks for class 0x42 alone). A carrier
that sinks stays, its room and queues with it, until its owner's next upkeep looks its airports
over (0054401a; `World::in_air_control`). One with no airplane queued leaves ahead of its turn in
that pass **[port]**. The upkeep asks for hit points alone, so an airport that a change of owner left
standing with none leaves there too, and nothing but a thaw puts it back (`game::air_controls::LEFT`)
**[sure]**. `ATC+0x1c` is the sum of the player's airplanes' sizes (`class+0x558`, the
population). A loaded file gives both words as it has them (005436d6), and nothing counts them
again: in the campaign's Operation Sea Lion they are 105 and 91 for six airports of 15, and in
other files a size is below 0 (`game::traffic_load`) **[sure]**. Production builds an airplane
only while its size fits in `+0x18 − +0x1c` (`StartNextProduction` 005ef9ff). Each airport has an
entry (0x2c bytes) with two queues of airplanes: landing (A) and takeoff (B). An airport's room is
the generic held room `+0x2a4`
(`FUN_005e8715` loads an occupant that fits onto `+0x70` and sets its holder `+0x1d8`); its
free room for a landing (`FUN_005429be`) is that less the sizes of the airplanes queued to land
and not yet inside, plus those queued to take off still inside **[likely]**.

- **Request** (`FUN_005428fb`): refused (3) when `+0x1c > +0x18` for a landing, or when the
  airport is not registered; otherwise the airplane leaves both of that airport's queues, a landing must fit the
  free room (7 if not), and it joins the queue with `u+0x336` cleared (0). Landings go to A,
  takeoffs to B **[likely]**.
- **Each tick** (`FUN_0055c0c5` → `FUN_0054401a` per kind): for an airport that died, the dead
  are purged, takeoffs still low (the height itself under 0.35 of the class's flight height,
  `_DAT_008254d4`, carriers' airplanes alike, and not held) are killed, and landings go to the nearest other airport with
  room (RequestLanding) or are killed (`FUN_00543884`). In A (`FUN_005440bd`) **every**
  airplane is given `u+0x336 = 1`, up to the first that is dead or has landed (Idle,
  `FUN_0054352e`), which is removed; one whose airport's room has gone below minus its size is
  diverted the same way. In B (`FUN_005442cd`) only the front airplane is cleared; it leaves the
  queue once off the runway (not held, and above the flight height or far enough,
  `FUN_0054356c`), so airplanes take off one at a time.
- **The two controls in the port** (2026-12-12, `game::air_controls`): an airplane asks, counts
  against and is sent to its own kind's airports only (`class+0x28`: 1 the Airport's, 2 the
  carriers'), where the port had pooled both; each control's airports stand in the order they
  joined (a file's control lists them so), which decides the first airport, a tie in distance and
  the update's order (players, kinds, airports).
- `FUN_00543f92` gives the nearest of the player's airports with room for the airplane by tile
  distance (`FUN_005431ad`); none when `+0x1c > +0x18`.
- **Read again for the port (2026-11-26)** **[sure unless marked]**. A queue entry is 8 bytes,
  the airplane and its request kind (1 landing, 0 takeoff); A is the deque at `entry+0`, B the
  one at `entry+0x14`. `FUN_005429be`'s "plus takeoffs still inside" holds: a takeoff is asked
  for while the airplane is still held (the airport's WaitForTakeoffClearance, 0x32c9, calls
  `Request(airport, occupant +0x294, 0)`), cleared at B's front by the next pass, and launched
  by LaunchNextAirplane (0x32ca) once TakeoffClearanceGranted holds; so a launch comes a pass
  after its request. Condition 0x32cb holds when B is empty (`FUN_00543450`) or no occupant is
  chosen. `FUN_005431ad` lists the *other* registered airports whose free landing room is above
  zero, sorted by squared tile distance from its first argument; `FUN_00543f92` passes the
  airplane (so measures from it and excludes nothing), while `UpdateLandingQueue` and
  `DivertLandings` pass the airport (measuring from it and excluding it). `DivertLandings` does
  not request itself: it sets the new airport (`FUN_005f0755`) and enters RequestLanding, whose
  entry requests; `UpdateLandingQueue`'s diversion requests first and kills the airplane
  (slot 0x60 with 1) when refused. The flag `UpdateLandingQueue` raises to skip B comes from a
  direct call to a stub returning 0 (`004b6f21`, folded), so B always runs. `UnregisterAirport`
  does all of this at once, from death and freezing. `QueuePosition` (`FUN_00543472`) looks only
  in the airplane's own airport's entry: flag 0 is B, any other A; RequestStillValid asks both.
  `GetChecksum` (`FUN_005432d3`) is `+0x18 + +0x1c`, plus each entry's airport id, plus each
  queued airplane's id and kind.
- **A queue is its airport's, not the airplane's** (2026-12-22) **[sure: seen in NeoEE]**. The
  airplane's own airport (`u+0x1d4`) is another thing: `EEMReturnToBase` (004bc180) sets it and
  zeroes the flight time and leaves every queue as it is. `Request` (`FUN_005428fb`) and boarding
  (`RemoveFromQueues` 00543b07) take the airplane out of the one airport's entry they are given,
  both its deques (`FUN_00542d4e`). So an airplane may stand in several airports' queues at once,
  each of which lets it go by its own rule:
  - The takeoff queue tests the height over *its own* airport (`entry+0x28`, `FUN_0054356c`). In
    NeoEE (battle 9 of carriers and airports) airplane 01000042, launched from 0100001a and told
    at tick 2631 to return to 01000018, still stands first in 0100001a's queue at ticks 2643 to
    2645, and the airplane chosen behind it waits. The port filed it under its new airport and
    launched the next at 2644.
  - An airplane diverted by `UpdateLandingQueue` stays in the old airport's queue too.
  - One that dies stays until the queue meets it: a landing queue drops it and ends its walk, so
    those behind are not cleared that tick, and its size counts in `FUN_005429be` until then.
  - The clearance `u+0x336` is one flag for all of them. A request, `FUN_00542d4e`, B as it lets
    an airplane go (00544358), `ClearQueuedAirplanes` and `RemoveQueuedAirplane` take it back; A
    letting one go (0054428c) does not.
  - "Inside" in `FUN_005429be` is among *that* airport's occupants (`+0x6c`), not merely off the
    map.
- **In the port** (`game::air_queues`, `game::behavior::airports`): every place taken, of all
  airports, in one list in the order they were taken, by the airport's and the airplane's ids;
  saved from version 305 on. Airports are walked in the order they joined
  (`game::air_controls`). A list of 1,024 places **[port]**.

**The airplane's side** (`EEUCAirplane::EnterAction` 005fbba0) **[sure unless marked]**:

- **Takeoff 1000**: order 5; with no airport, the entry of its holder `+0x1d8`, else entry 0,
  else it dies (ported: `World::takeoff`). `FUN_005fa38d` (3 and 7 tiles along its own facing, `World::takeoff_ahead`), or with an airport its `+0x26c` layout (`FUN_005fdfb4` +y,
  `FUN_005fe072` −y, `FUN_005fdef6` +x, `FUN_005fe130` −x), stops it and lays the ground run to
  3 tiles out (`DAT_00825ac4`) on the ground, 7 tiles out (`DAT_00831660`) at 0.75 of the
  flight height, then the straight flight to its goal (`FUN_005fb8e7`). The flight time is
  filled. The script goes on to Taxi, ContinueToTaxi (pop) and, at a waypoint in the air, Fly.
- **RequestLanding 1021** (0x3fd): a landing request at its airport; refused, the nearest
  airport with room becomes its airport and it enters RequestLanding again; with none, it dies.
  Then HoldingPattern (above); WaitForLandingClearance (1009: physics action 0, the way to turn
  kept, since the update does not re-choose it there; but the step 0054aa2b follows waypoints
  whatever the order, so it flies HoldingPattern's to the airport and circles only with none left);
  ContinueToWaitForLandingClearance (pop); CircleAirtrafficController (1022: order 0, turning
  right). With RequestStillValid false it asks again.
- **Land 1011 / RecalculateLanding 1019** (0x3f3, 0x3fb; layout 0: `FUN_005fd69d`): stop; the
  straight flight to a glide point beyond 7 tiles out (its distance from stats `+0xac / +0xb4`
  and `UMTan(DAT_00831654)`) unless already close, then 7 tiles out at a share of the flight
  height, then 3 and 1 tiles out and the airport's own point on the ground; the goal becomes a
  location goal at the airport (the queue cleared unless the goal is an exploration). Then
  Descend and ContinueToDescend (the same height → Brake, higher or lower → Descend), Brake and
  ContinueToBrake, and with no waypoint left BoardTransport.
- **BoardTransport 1018** (0x3fa): out of the queues (`FUN_00543b07`), loaded into the airport
  (`FUN_005e8715`: held, holder `+0x1d8`), `u+0x1d4` cleared (`FUN_005f0755(0)`), then
  BoardedTransport → Idle. The load (`TakeUnitOffMap_005ef8a8`) enters Idle only when the
  airplane has a goal (005ef984); one whose goal is gone stays in BoardTransport inside, since a
  unit off the active list has no script run. With a goal it enters Idle with the goals as
  they are: the landing's location leaves the queue, and an exploration behind it comes up, on
  which a computer player's airport launches the airplane again (a person's drops it when
  chosen, 00600b68); the launch keeps the goals behind an airplane's own (00601859; ported
  2026-12-12). Its flight time is filled again only at its next Takeoff: that is the
  refuelling.
- **EmergencyTakeoff 1016** (0x3f8): the nearest airport with room; with none, or fewer than
  four waypoints left (`u+0x8c`), it dies; else that airport, and RequestLanding.

**The airport** (`EEUCBuilding`; EnterAction 00601204, EvaluateCondition 00601a4b; the Airport
script) **[sure unless marked]**: Idle opens (AirportOpen 13000, `+0x294 = −1`) when an enemy is
seen or an airplane is available. AirplaneAvailableToLaunch (13000, `virtual_55` 00600a5c) takes
the first held airplane, in loading order, at full hit points, when the airport holds a command
for its kind or it has a goal of its own **[likely]**; WaitForTakeoffClearance (13001) requests
its takeoff; TakeoffClearanceGranted (13001) is its `u+0x336`; LaunchNextAirplane (13002,
`FUN_0060147b`) puts it at the airport facing along the runway (`+0x26c`: 0, π, −π/2, π/2),
unloads it, gives it the airport's command for its kind unless it has goals of its own (an
attack on a target that is gone becomes a move to its place), sets its airport and Takeoff. The
kinds go by family (`class+0x4c4`): 5 fighters (queue 1), 20 bombers (queue 2), the rest
(queue 3). What becomes of airplanes held in an airport that dies was not traced **[gap]**.

**Messages** **[sure]**: SetAirportCommand (0x80, 004bd8c9) gives every selected Airport (object
0x42 alone, 004bda2e: a carrier takes none) an attack goal on the target or a location goal. The target is attacked when it is another
player's whose owner is at war with the sender (the target owner's stance toward the sender),
the sender sees it (`IsUnitVisibleToPlayer_00631b64` with 1), and either the command is 15 or
the planes can hurt it (class slot 26 and the family table's entry above 0, column 12 for 8 and
14, else 0): command 15 skips only the damage test. A named target that is not found gives no
goal at all. The goals go: commands 8 and 14 to queue 1, 9 and 13 to queue 2, 10 and 12 to queue 3, 15 to
all three; the queue is cleared first unless appended, and a clear stops the queue's timer
(`Clear_005f5ac9` ends in `ResetTimer_005f5dcf`, whoever calls `ClearGoalQueue_005e9664`:
commands 8 to 10, a rally, a move, a scramble, 0x87; `World::replace_sorties`,
`World::queue_one_clear`, 2026-12-20); 12 to 15 also restart a 60 s timer on
the queue (`ResetTimer_005f5dcf`, then `StartOrExtendTimer_005f5b43`: the goal queue
container's start `+0x1c`, duration `+0x20` and flag `+0x24`; queue `i` lies at
`unit+0x94 + 0x28·i`). Only one call reads a timer to act on it: `EEUCAirplane::UpdateUnit`
(005fe6aa, the call at 005fe811) walks the airplane's own queues and, for one whose flag is set
and which holds goals, calls `ExpireTimer_005f5aa2`, which empties it and resets the timer once
start plus duration has reached the clock (unsigned). The binary has no other call to 005f5aa2,
so an airport's timers are written (and saved with its queues, `LoadGoalQueues_005f5bad`) but
end nothing, and a launch copies an airport's goals one by one (`AppendGoal_004412d4`), not its
timer **[sure]**. ScrambleAircraft's timer is the airplane's own: 1000 ms on its queue 1
(004bc90a), the queue LaunchNextAirplane reads before the airport's command. ClearAirportCommands (0x87, 004b5518) clears
an airport's queues 0 to 3, sends it to AirportOpen and drops idle airplanes from its takeoff
queue. ScrambleAircraft (0xa0, 004bc873) names an airplane (the word at 13) and its holder's
tile (5, 9): the airplane's queues 0 and 1 become a move to that tile, so its airport launches
it to circle overhead. The unit icon bar sends it for a click on a held airplane's icon
(`EEUICUnitIconBar::MouseLButtonUp` 006443eb).

**The port** (`game::behavior::airports` and `game::behavior::aircraft`) runs all of this for
airports (not carriers), with these changes **[simplified]**: an airplane placed on the map
starts with its full flight time; being in the air and the elevation tests are read from the
path (the runway's ground tiles), since units have no height, and an airplane in the air takes
any waypoint ahead as lower; taxiing, descending and braking fly the
airplane model; the landing approach starts 7 tiles out, without the glide point; a refused
landing tries one other airport before crashing; the air traffic pass runs before the units
each tick; the command queues of each kind hold any number of goals, appended to with Shift and
copied whole at each launch (`game::queue_tails`, `game::behavior::launch_copies`); a boarded airplane goes Idle at once; airplanes held in an
airport that dies die with it, as passengers do; the
secondary target is the nearest enemy in the box; bombers count no bombs. With none, the
move to where the target was is made at the tile's centre and the class's flight height
(`+0x418`, the third argument 005fbba0 gives 00614c86), which the flight's points depend on
(006212c3; late game 92031, tick 4,013). Scramble has no
button yet (the port's panel shows no icon bar).

**The airport's script in the port** (`game::behavior::launches`, 2026-11-28) **[sure unless
marked]**. An airport whose script the port runs launches through its three actions, one step a
tick, as `EEUCBuilding::EnterAction` (00601204) and `EvaluateCondition` (00601a4b) read:

- AirportOpen's entry clears the choice `+0x294` (to −1). WaitForTakeoffClearance's, with a
  choice still held (`FindOccupantById_005ec40d`), asks the air traffic control for its takeoff
  (`Request` with kind 0). LaunchNextAirplane's (`FUN_0060147b`) launches the choice, and does
  nothing with none. TrackEnemyUnit (0x7db) has no entry for a building; PrepareToMove (8000)
  has none but for unit kind 15 (`+0x4cc`, the carriers); SearchForSecondaryTarget (0x3f9) retargets an attack goal
  (`EEUGAttackUnit::SetTarget_0060b544`) on the first living, targetable building in the rings
  1 to 19 round its old target (`FUN_00600f60`, `ListSquareRingTiles` order, each tile's list
  newest first, so a wide building is met at its nearest edge), whatever its owner.
- AirplaneAvailableToLaunch (13000) walks the held airplanes in the order they came in and
  takes the first at full hit points (`+0x3c == stats+0x144`) with somewhere to go, setting
  `+0x294`: a goal of its own, or a command for its kind, which only a person's airplane asks
  for (00600ab5; the port since 2026-12-20 too), or a goal in its queue 1. Since `port/groupmove7` a person's airplane drops its head goal when taken, and one whose
  goal queue 1 holds a goal is taken with queue 0 emptied, which the launch fills from queue 1
  (`game::queue_one`, `notes/movement.md` 4.1.9). A carrier (unit class 21) has its own rule
  (`EEUCNavalBuilding` slot 55, 0060697e, `World::naval_building_launches`) **[sure, read from
  the disassembly]**: of its airplanes at full hit points, a person's is taken when the front of
  the airplane's goal queue 1, or else of the carrier's queue 1 (whatever the airplane's family),
  is an attack, a location or an exploration; failing that, with a computer playing the carrier's
  owner, one with a head goal. It only chooses: no queue is emptied, so the launch keeps the
  airplane's queue 0 and adds queue 1's copies behind it. At the launch (0060147b) a person's
  airplane without a queue 1 drops its own goals for a command, a computer's keeps its own
  (with what waits behind it), and object 126 gives every airplane its queue 1's command.
  TakeoffClearance
  Granted (13001) is the choice's `u+0x336`; a choice no longer inside is forgotten and leaves
  the airport's queues (`RemoveFromQueues`). LaunchedAirplane (13002) always holds.
  NoLaunchRequests (13003) holds when the takeoff queue is empty or nothing is chosen.
- So a launch takes four ticks from Idle: Idle opens (the choice made then is cleared by
  AirportOpen's entry), AirportOpen chooses again and waits, the next air traffic pass clears
  the front of the takeoff queue, LaunchNextAirplane launches, and the airport opens again. The
  next airplane waits in WaitForTakeoffClearance until the first is off the runway.
- EEMClearAirportCommands sets AirportOpen and enters it. An airport that follows no script
  (a world given none) launches from its update as before. Carriers share the script and
  launch along their decks (below).

**A carrier's airplanes** (`game::behavior::carriers`, 2026-11-28, from the disassembly)
**[sure unless marked]**. A carrier's deck points are its weapon mounts (the tags named
`weapon_mount`) of its current animation: each the tag at the *airplane's* frame (`+0x178`
passed to `EETagPoint::GetPoint` 004d4ec4 against the carrier's models) through the carrier's
transformation with its rotation times its stats' scale (`FUN_004daa16`); without mounts, the
carrier's point at height 1. The user's two carriers (objects 126, 127) have them in every
animation that has any, at least three (`crates/game/tests/users_models.rs`).

- LaunchNextAirplane (`FUN_0060147b`) for a host whose class `+0x28` is not 1: the airplane
  takes the carrier's yaw (`ConvertToOrientation`, then `SetOrientationYPR(yaw, 0, 0)`) at
  deck point 0 (without mounts, the host's tile plus half its size at the tile's lowest
  corner), and its body scale is the stats' scale times `z·0.5 / flight height + 0.5`.
- Takeoff (case 1000) for an airplane whose class `+0x28` is not 1 (`005fcec6` with action
  1000): stopped, put at deck point 0 and committed, its body scale the stats' scale times
  `z / flight height · 0.5 + 0.5` below the flight height (whole at or above it; no test of
  the kind, no branch below 0); then `FUN_005fb29a` stops it again and lays one waypoint, deck
  point 2 at its own height. The flight time is filled as for an airport.
- ContinueToTaxi (case 0x3eb) for an airplane of kind 2 with its clearance `+0x336`
  (`005fcec6` with any other action): stopped, the point 10 ahead (`(0, 10, 0)`) of deck
  point 2 along the carrier's unscaled transformation moved there, at 0.7 of the flight height
  (`DAT_00825538`), then the straight flight to the goal (`PlanFlightToGoalTarget_005fb8e7`);
  the entry goes on as Taxi's, and the reached waypoint is not popped. Without the clearance
  it pops the waypoint as for any airplane.

**[port]**: the kind tests ask for kind 2 (the data's carriers and their airplanes; every
airport and airplane in the data is of kind 1 or 2); the flights are laid on tiles.

**A carrier's landing** (`game::behavior::carriers`, 2026-11-28, from the disassembly of
`FUN_005fcaa8`, `FUN_005fe1ee` and `AirplaneHasLanded_0054352e`) **[sure unless marked]**:

- Land and RecalculateLanding (cases 0x3f3, 0x3fb) for an airplane of kind other than 1 call
  `005fcaa8` (with a flag set for Land): stop; with no mounts on the carrier's current
  animation (or none loaded), nothing more. Otherwise deck point 0 is the landing point and
  the carrier's unscaled transformation moved there (`SetPosition`) lays the way in. `r` is the
  airplane's top speed over its angular speed (stats `+0xac / +0xb4`, stored) rounded up (the
  `fistp` and a step up when below), `step = 1.5·r` (`DAT_00827584`) and `glide = step /
  UMTan(30°) + step`, each stored. When `(y − deck.y)² + (x − (deck.x − glide))²` (unrounded;
  the x axis of the world, not the carrier's) is at most `2.5·r` (`DAT_00827940`), the straight
  flight to the deck point at 0.7 of the flight height (`DAT_00825538`), which becomes the start.
  For Land, or an airplane at or above the flight height (`class+0x418`), the straight flight to
  `(0, −glide, 0)` through the carrier at the flight height; for Land, or an airplane not below
  `deck.z + (h − deck.z)·0.3` (`DAT_008254e8`, unrounded), a waypoint at `(0, −step, 0)` at that
  height (stored). Then the deck point and the carrier's position (`AddFlightWaypoint` with its
  fallback). A head goal that is an `EEUGLocation` (by `__RTDynamicCast`; only `EEUGHealUnit`
  derives from it) takes the deck point as its point; any other is replaced by a location goal
  there, the queue cleared (`FUN_005e9664(0)`), explorations included.
- Brake (case 0x3f6) for kind 2 calls it with its own branch: the same stop and tests, then
  one waypoint at deck point 2, the carrier's orientation copied into the airplane's held angles
  (`ConvertToOrientation`, `+0x188..+0x190`), and the goal as above at that point. Its
  transformation (`+0x130`) is not touched until the tick's step sets it from the held angles
  (0054ab56), and `ChooseSteeringOrder_005fd12f`, asked in between (005fe733), measures the deck's
  end in it: the airplane may turn away on its first tick of braking by the facing it flew with.
- AirtrafficControllerMoved (1007) holds for an airplane whose airport is of kind 2 and whose
  head goal is an `EEUGLocation`, when the goal's point lies more than 1 from deck point 0 now
  (`GE3DPoint::DistanceToSquared` against 1.0). ContinueToDescend then recalculates.
- `AirplaneHasLanded` (0054352e), read by the landing queue's pass: an airplane of kind 2 has
  landed in any action but Brake; any other once Idle.

**[port]**: a goal at a tile's centre has its point at height 0 for the distance test.

**TrackEnemyUnit (2011)** (`Stationary Target Tracking.tai`, towers and the mobile weapons
platforms) **[sure]**: no entry in either class (0061ad41 and 00601204 pass it by), so the
physics action carries on. Its conditions, the attack goal's hooks (`EEUGAttackUnit::
EvaluateCondition` 0060b5cb): EnemyUnitLeftLOS (2023, 0x7e7): for a unit that sees less far
than it shoots, its owner no longer sees the target (`IsUnitVisibleToPlayer_00631b64` with 0),
else the target lies beyond its sight (`DistanceToUnit_00489d06`, squared); EnemyIsBuilding
(2038, 0x7f6): the target's family (`class+0x4c4`) is 3. AmIUnderAttack (2037, the base switch
0x7f5): `u+0x1dc` set and `HasValidAttacker`. UnitNotInWeaponRange (2021) is answered by no
switch, so it is false and TrackEnemyUnit's UnderAttack transition never fires.

---

## 12. Gaps

- Class slots 26 and 30 as used by CanDamageAttacker and melee
  LocationInWeaponRange; `RepathAroundObstacle`'s entry (slot 53); the Dying entry beyond
  units.md §5.2.
- `u+0x200` (it disables CeaseFire and the normal update path) and `DAT_00918e99`.
- Which command or setting produces a move with `+0x30 == 0` (attack-move).
- The container (passenger) conditions were listed, not traced.

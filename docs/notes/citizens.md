# Empire Earth citizens: gathering, building and repairing, condition by condition

Scope: everything the `Citizen` behavior group (`citizen.tai` and its includes `Gather.tai`,
`Generic Attack`, `Generic Movement`, `Generic Death`) needs beyond what `notes/actions.md`
already covers for land soldiers: the effective table, every citizen-only condition, every
citizen-only action's entry code and per-tick work, the searches (resources, drop sites, waiting
spots, farms), how gather, build and repair orders start the machine, and where the simulation
random generator is drawn. It builds on `notes/actions.md` (goals, evaluator, movement and combat
actions), `notes/economy.md` §2–3 (gather times, drop-off credit, build rate) and
`notes/units.md` §1–4, and does not repeat them. Addresses are in the base-game EXE; function
names are those in `named/src/empire-earth/`. Constants were read from
`binaries/Empire Earth.exe`; some code was read from the disassembly where Ghidra lost a
register or never made a function (noted).

Confidence tags: **[sure]** read directly; **[likely]** one clear reading; **[guess]** plausible,
not confirmed; **[gap]** not found.

Notation as in `notes/actions.md`: `u` the unit, `class` = `u+0x2c`, `stats` = `u+0x34`,
`owner` = `u+0x18`, `head` = `u+0x1f0`, `order` = `u+0x1ec`. `G` is the gather goal and `B` the
build/repair goal (below). `d²` is a squared 2D distance in tiles; `FUN_00489d06(a, b)`,
`FUN_00406d5e`, `FUN_005ffec0` and `FUN_00545a2a` all return **squared** distances (no square
root anywhere in them) **[sure]**.

---

## 1. Classes

Citizens (`dbobjects` unit class 6: Citizen 32, Female Citizen 480, Engineer 27) use the class
vtable at `00833308` **[likely: it holds `EEUCLandCitizen::UpdateUnit`; RTTI does not name it]**,
fishing boats (unit class 0x16) the `EEUCBasicCitizen` vtable `00833974`. Both share:

| Slot | Function | Role |
| --- | --- | --- |
| 29 enter action | `EEUCBasicCitizen::virtual_29` 005fec13 | §4.1 |
| 39 evaluate condition | `EEUCBasicCitizen::virtual_39` 005ffb75 | §3.1 |
| 45 UpdateUnit | land: `EEUCLandCitizen::UpdateUnit` 006054d6; boat: `EEUCBasicCitizen::UpdateUnit` 005ffd95 | §5 |
| 16 flee | `EEUnitClass::virtual_16` 00620687 | FleeDanger, §4.3 |

Every other slot the land table touches (38, 50, 52–54) is the base `EEUnitClass` one.

The citizen's default stance is `dbobjects` `unit_behavior` 0, **Scout** (moves freely, does not
engage, flees when attacked; `notes/actions.md` §1.2). So for a citizen `CanISeeEnemy` is false
unless an attack-move is pending, and `UnderAttack` → `CanFlee` → `RunFromAttacker`. **[sure]**

---

## 2. Goals

### 2.1 Gather goal `EEUGGather` (type **6**, 0x44 bytes, vtable 00831b80) **[sure]**

`notes/actions.md` §1.1 guessed that type 4 is the gather goal. It is not: type 4 is
`EEUGBuildRepair`, type 6 is `EEUGGather` (ctors `EEUGGather::EEUGGather` 0060f6a4 and 006287e2
pass 6 to the base ctor `FUN_006283ab`). This matters for `ObstacleDetected`: its ×1.5 patience
applies to a moving citizen whose `order` is a **build/repair** goal.

| Offset | Meaning |
| --- | --- |
| +0x04 | "still reachable" byte, 1 from the base ctor; cleared by slot 18 (below). A byte of the goal itself: a goal waiting behind a walk keeps its 0 and goes Idle as it comes up again, and a new goal for the same resource starts at 1 whatever the last one answered (emulated NeoEE, work games 87012 and 88010) |
| +0x1c | player-initiated (the gather command sets 1) |
| +0x20/+0x24/+0x28 | **waiting spot** (a point near the resource, §6.3); at creation the resource's (or storage's) position |
| +0x38 | **resource** (ref-counted; set through `FUN_0061133c`) |
| +0x3c | **storage** (drop site; ref-counted; `FUN_0061135d`) |
| +0x40 | mode byte "at resource" |
| +0x41 | mode byte "at waiting spot" |

The two mode bytes give three modes: **resource** (+0x40), **waiting spot** (+0x41), **storage**
(neither). The entries below switch between them.

| Slot | Function | Behavior |
| --- | --- | --- |
| 2 GetDestination | 0060f76d | waiting mode: the waiting spot. Resource mode: a farm gives one of its footprint tiles (+0.5); another resource gives an approach point (`FUN_0063286b`); when there is none and the resource is a tree or can move (max speed > 0), it is excluded and **replaced by a new search** (`FUN_005ff50c`), repeatedly. Storage mode: an approach point (`FUN_00632a11`); when none, the storage is excluded and replaced by `FUN_005ff597(u, 1)`. `FUN_005ff597` is a class method and is not given the list, and with `new` = 1 it starts from no drop site and excludes none, so the storage becomes the nearest drop site and the loop ends when that one has a point or is on the list already (read in the disassembly at 0060f934; ported, `World::storage_destination`). Neither a resource (in resource mode) nor a storage: the unit's own tile, its corner as floats, not stored. With no point found the caller's point stays, as the last write of the room test (`FUN_0062bfca` writes each point it tries into it) or, when no tile reached the test, as the caller passed it: PrepareToMove (006222a8) passes `(0, 0, 0)`, so the citizen walks toward tile (0, 0). The point is stored at `+0x2c` and, for a unit in a group (`u+0x1c8`), claimed there (`ClaimPoint_005df33d`, `game::group_claims`), every mode included. So computing the destination can retarget the goal. Ported (`World::gather_destination`). |
| 3 | 006129cc (no Ghidra function) | returns +0x04; when 0 it writes Idle 5000. The evaluator's citizen special case (`notes/actions.md` §4 step 1) asks it first on every evaluation: a gather goal whose path cannot reach puts the unit into Idle. |
| 12 initial action | 0061058d (no Ghidra function) | resource set → MoveToWaitingArea 4023; else storage set → MoveToStorage 8009; else FindNewResource 4006 |
| 16 action-entry hook | 006105ab (no Ghidra function) | §4.2 |
| 18 | `EEUGGather::virtual_18` 00611065 | +0x04 ← whether the unit's last waypoint reaches the target: waiting mode, within 1 tile (`d² < 1`) of the spot; resource mode, `FUN_00631777`; storage mode, `d² ≤ (storage inner radius × √2)²` **[sure]**: called by `InstallDeliveredPath_004a2b29` once a path is installed, never by `DeliverPath`'s plain branch (004a32c0), so a bounded path is not judged. Resource mode is `GatherDistanceWithinReach_006315b7`: `4d² < ((1.42 × 0.05 + r + r') × 1.42)²`, `r` the larger inner radius (1 for a tree, class `+0x619`), `r'` the gatherer's (1 for unit class 22); a simple resource is measured from its tile centre. Ported in `behavior::reach`: the storage and resource tests as read, from the standing point (§6.8) when the path ends on its tile, else the end tile's centre **[port]** (`World::point_in_gather_reach`; a fishing boat's short path to its fish, `notes/parity.md` 7.21) |
| 21 activate | 00611190 (no Ghidra function) | resource set → MoveToWaitingArea, else **Idle**; enters it |
| 25 condition hook | `EEUGGather::virtual_25` 00611420 | §3.2 |
| 28 still valid | 0060e247 | true for unit class 6 and 0x16 (citizens, fishing boats), false otherwise |
| 29 per action | `EEUGGather::virtual_29` 00611801 | §5.2 |

### 2.2 Build/repair goal `EEUGBuildRepair` (type **4**, 0x5c bytes, vtable 008319f0) **[sure]**

Built by `FUN_0060bad0(owner, building, player_initiated)`:

| Offset | Meaning |
| --- | --- |
| +0x20/+0x24/+0x28 | the site's position (body position, or tile + 0.5) |
| +0x38 | owner (`EEPlayer*`) |
| +0x3c | **site**: the building, followed up its container chain (`+0x1cc`) to the outermost (ref-counted) |
| +0x40 / +0x4c | site class / object id |
| +0x44 / +0x48 | the class's tech node / tech id (`class+0x4e0`, 100000 when none) |
| +0x50 | site tile size |
| +0x54 | first per-action amount (§5.3) |
| +0x58 | this builder is counted on the site (`site+0x274`) |
| +0x59 | the second action's correction has been applied |
| +0x5a | **repair**: the site is a complex unit, finished (`+0x340`), and not a Farm (object 42) |

| Slot | Function | Behavior |
| --- | --- | --- |
| 2 GetDestination | 0060bec0 | an approach point to the site (`FUN_00632a11`), else its position |
| 12 initial action | 0060e241 | MoveToRepairSite 8017 |
| 16 action-entry hook | `EEUGBuildRepair::virtual_16` 0060c987 | §4.2 |
| 19 on remove | 0060cace (no Ghidra function) | computer owners only: an unfinished site is reported to the AI (`owner+0x9b4 → +0xb90 → +0x3c`, `FUN_00468218`) |
| 21 activate | `EEUGBuildRepair::virtual_21` 0060cd3b | MoveToRepairSite, entered |
| 25 condition hook | `EEUGBuildRepair::virtual_25` 0060d4fd | §3.2 |
| 28 still valid | 0060e247 | as gather |
| 29 per action | `EEUGBuildRepair::virtual_29` 0060d7a5 | §5.3 |

Unit fields used below **[sure unless marked]**:

| Offset | Meaning |
| --- | --- |
| +0x38 / +0x40 | the citizen's load type / load (the `EEUnit` resource fields) |
| +0x58..+0x6c | the **citizen build queue** (a deque of buildings; count at +0x68) |
| +0x1f4 | last resource gathered (set each gather action; read by the drop-off bonus) |
| +0x1f8 | the resource whose worker count this unit holds (§6.4) |
| +0x27c | remaining build time shown for the site (ms) |
| +0x2b8 | gather/build action countdown, ms |
| site +0x274 | number of builders counted on the site |
| site +0x338 | paid for: 0 as a building is made (005ed062), 1 once its order pays (Farms on the first action) or it is finished (005f005f). An Airport's runway pieces are paid only as they are finished, so a smart citizen is not sent to them (0060c4bf; emulated NeoEE, work game 88044) |
| site +0x340 | construction finished **[likely: every reader treats it so; `notes/units.md` §1.4 calls it "area effects enabled"]** |
| site +0x345 | foundation not yet begun (unit slot 22 returns it) **[likely]** |

---

## 3. Conditions

### 3.1 How the citizen answers a condition (`EEUCBasicCitizen::virtual_39` 005ffb75) **[sure]**

Three routes, by id:

1. **Goal hook only**: 2001, 4001, 4003, 4005, 4006, 4008–4011, 4014, 4020–4023, 4026–4029,
   4031, 5007, 5008, 5019. `order`'s slot 25 is asked (1, or 2 when `order != head`); with no
   `order`, or a hook that says no, the answer is 0. The base switch is **not** consulted, so
   for example `ResourceDepleted` (4008), which the base answers from the unit's own `+0x40`, is
   0 for a citizen without a gather goal.
2. **The citizen's own switch**: 4024 BuildingInBuildQueue, 4032 BuildQueueEmpty, 4033
   SmartTaskNotAssigned, 5011 GoalIsRepairSite (below).
3. **Everything else** goes to `EEUnitClass::virtual_39` (hook first, then the base switch), as
   in `notes/actions.md` §2. Ids neither the hooks nor the base answer are 0.

The port follows the three routes (`World::citizen_condition`): ResourceCapacityFilled (4003)
and FarmNotFound (4035) hold only under a gather goal; OwnerIsHuman (5013) and OwnerIsComputer
(5014) read whether a person or a computer plays the owner (`World::is_human`,
`World::is_computer`), so a computer's farmer waiting for a place goes Idle
(`EnterWaitForOpenPosition` 00611946); TakingLightDamage (5000) compares the hit points with
those seen at the unit's last update (`u+0x29c`, `Unit::seen_hit_points`), which the update
refreshes after the unit's actions (006054d6, 00606ff3).

The entries (`EEUCBasicCitizen::EnterAction` 005fec13) go the same way: the goals' actions
(4002, 4004 to 4006, 4012, 4019, 4023 to 4026, 4029, 8008, 8009, 8017) to the head goal's
entry, nothing without one; TaskSmartCitizen (4028) only with a head and a human owner;
FindNewStorage (4007) and FindStorage (4021) to the head, else, for a citizen carrying a load,
`FindDropSite_005ff597` (new for 4007) and a gather goal to the drop site found, its entry not
run; Idle clears the build-time display `u+0x27c`, and the dying actions (6000, 6001) empty the
load, which `EEUnit::Kill` (00616c31) has done already; the rest to the base entry
(`World::citizen_entry`) **[sure]**.

A gather goal's point (`+0x20..+0x28`) is the goal's own: one queued with Shift is made with
its resource's tile when ordered and keeps it while it waits, and an interrupted goal waits
with the point it had (`game::goal_queues`, `Spot`).

### 3.2 Every condition the citizen table adds

`G.res` = the gather goal's resource, `G.sto` its storage, `B.site` the build goal's site. "Hook
G" = `EEUGGather::virtual_25`, "hook B" = `EEUGBuildRepair::virtual_25`. A resource is "gone"
when the pointer is null or its RTSUnit flag `+0x2b` is clear **[sure]**: `+0x2b` is
`mIsValid`, which `RTSUnit::Initialize_00628ca3` sets and only `RTSUnit::Invalidate` (00628b8e,
unit slot 1, asserting `this->mIsValid == true`) clears, from `EEPlayer::DeleteQueuedUnits`
(0055f947). The goal's counted reference keeps the unit readable, so a body or a felled tree is
present until its deletion. The hook asks two things of its pointers: "found" (non-null: 4006,
4011, and the resource of 4026, 4028, 4029, 4034) and "present" (also valid: 4008, 4009, 4010,
4020). The port (`game::behavior::gather_conditions`) reads "present" as not
`Unit::deleted`.

| Id | Name | Where | True when … | Tag |
| --- | --- | --- | --- | --- |
| 4003 | ResourceCapacityFilled | hook G | load `u+0x40` ≥ carry capacity `stats+0x14c`, both integers (`cmp` at 006114b7): a class carrying nothing is full at once (`behavior::gather_conditions`) | sure |
| 4005 | ResourceCapacityEmpty | hook G | load == 0 | sure |
| 4006 | NewResourceFound | hook G | `G.res` non-null (the FindNewResource entry did the search) | sure |
| 4008 | ResourceDepleted | hook G | `G.res` gone, or its amount `+0x40` == 0 | sure |
| 4009 | ResourceInRange | hook G | `G.res` present and: a **Farm**: the farm is among the objects on the citizen's own tile (`FUN_0051a037` on the tile's list, read from the disassembly); otherwise `FUN_00631634` → `FUN_006315b7`: `4·d² ≤ ((1.42·0.05 + R + r_u) · 1.42)²`, i.e. `d ≤ 0.71·(0.071 + R + r_u)`, `d` between the two positions (a simple unit's position is its tile corner + 0.5), `r_u` the citizen's `inner_collision_sphere` (`class+0x474`; 1.0 for a fishing boat), `R` = max(`r_u`, the resource's) but **1.0 for a tree** (class `+0x619`, resource type 3). Citizen: `r_u` 0.3, so a tree is in range within 0.97 tiles. **Side effect**: when true and not a boat, turn to face the resource (`FUN_005f0b9c`). The port: `World::resource_in_range` (`game::behavior::reach`) | sure |
| 4010 | StorageInRange | hook G | `G.sto` present, and `d²(G.sto, u) ≤ r² × √2`, `r` the storage's inner radius (`FUN_0061137e`, `DAT_0082c5bc` = 1.4142135; the disassembly multiplies `r` by itself, then by √2, so not `(r × √2)²`). The point test `IsPointNearTarget_006113bd`, which a delivered path's last point is put to in storage mode (`CheckPathReachesTarget_00611065`), is the other form: `d²(G.sto, p) ≤ (r × √2)²` | sure |
| 4011 | StorageFound | hook G | `G.sto` non-null | sure |
| 4020 | StorageDestroyed | hook G | `G.sto` gone, or its HP == 0 (so also true with **no** storage) | sure |
| 4026 | ResourceAccessible | hook G | citizen (unit class 6): `G.res` present and its tile's class (`[G.res+0x14]+4`: `+0x14` is the anchor tile record `FUN_00628f47` keeps, `+4` its tile class) ≠ 1; a fishing boat (class 22): = 1; any other unit: never; then same land region as the citizen (`FUN_0061296a`, `FUN_00412f4c` on both tiles) and the resource has a free approach point: the point `FUN_005ff7ef` picks beside its footprint does not floor to the resource's own tile (`FUN_005ffe43`) | sure |
| 4027 | WaitingAreaInRange | hook G | the citizen's tile equals `floor` of the goal's point (`+0x20`, `+0x24`), no resource needed: the waiting spot once found, else the tile centre of the resource, or of the storage, the goal was made with (`EEUGGather::EEUGGather` 0060f6a4) | sure |
| 4028 | ResourceTargetIsTree | hook G | `G.res` present and its resource type `+0x38` == 3 (wood) | sure |
| 4029 | OpenPositionAvailable | hook G | `FUN_00610e56`, §6.4 | sure |
| 4034 | ImAFarmer | hook G | `G.res` is a Farm (object 42) | sure |
| 4035 | FarmNotFound | hook G | **always** (the FindFarm entry already switched action if it found one) | sure |
| 4038 | CanUseThisTileAsWaitingArea | hook G | `FUN_0060fa29`: `G.res` present, `d²(u, G.res) ≤ 16` (4 tiles), the citizen's tile is one of the tiles `FUN_00636734` lists around the resource, and the citizen fits on its own tile (`FUN_0062bfca`) | likely |
| 5007 | GoalIsResource | hook G | resource mode (+0x40) | sure |
| 5008 | GoalIsStorage | hook G | storage mode (neither byte) | sure |
| 5019 | GoalIsWaitingArea | hook G | waiting mode (+0x41) | sure |
| 2042 | BlockedByWall | hook G | asked by the rows the citizen table takes from `Generic Attack.tai` (ReacquireGoal): line of fire from `u` to the resource (resource mode; false without one) or the storage (false without one) is blocked (`FUN_00637f5a`) | sure |
| 8011 | CannotPathToTarget | hook G | `PathTileDistanceToPoint_00635924(u, tile, 16, 0)` is 10000 (`DAT_00831b70`: the search did not reach), the tile the resource's (resource mode), else the storage's, else in waiting mode the floor of the goal's point; false with none. No citizen script asks it | sure |
| 2001 | BuildingDestroyed | hook B | `B.site` null, or its HP == 0 | sure |
| 4001 | BuildingRepaired | hook B | `B.site` null (a loaded goal whose site is gone; a killed site stays referenced, at 0 HP, and answers false, so `Done` sends its builder Idle; so does one a tech rebuilt this tick, until the tick's end repoints the goal, 00547025), or `FUN_0060bd19`: site HP ≥ its max HP (`stats+0x144`) **and** `head` is this goal. **Side effects** whenever HP ≥ max, §5.4 | sure |
| 4014 | RepairSiteInRange | hook B | `FUN_0060bc54`: the site (or, for a chain, the part `FUN_006311a8` picks) is within reach (`FUN_00631537`: `4·d² < ((1.42·0.05 + r_u + R)·1.5)²`, strictly, on the x87 stack with `d²` unstored, `R` the part's inner radius, 1 for a wall piece and at least 1; the outer factor is `DAT_00833ae4` = 1.5, not the gather reach's 1.42), and, unless a Farm, the citizen stands on one of the site's work tiles (class slot 17 with flag 1 lists them: the ring with every corner, as `FUN_0062c344` takes it; an Airport's ring goes round its four footprints along the runway, `EEUCBuilding::GetSurroundingTiles` 00601041). A 2-tile building of radius 2 is reached from its side tiles' centres (1.58 against 1.78 for a citizen of 0.3), not from its ring's corners' (2.12); a builder does not stop on a corner's centre, since every path that ends on the standing point's tile ends on the point itself (`SnapLastWaypoint` replaces the path's last waypoint, `notes/movement.md` 1.7, "Which end is which"), which lies within reach. The port: `World::repair_site_in_range`, `World::surrounding_tiles` | sure |
| 4021 | BuildSiteClear | hook B | `FUN_0060ced6`: a Farm is always clear; otherwise each footprint tile (`FUN_00635629`) is clear when the objects blocking it (`FUN_00629759`) are none, only the site itself, only an object 240 under a site of object 66, or all parts of the same gate chain **[likely: the loop has no early exit, so the last tile's verdict is returned]**. **Side effect** when not clear and not a Farm: `FUN_0060d4d0` → `FUN_0063892e(site, class, owner, tile, 0)` **[likely: asks the units on the footprint to move off]** | likely |
| 4022 | BuildSiteVisible | hook B | `B.site` present and `GE3DPoint::DistanceToSquared(u's position, goal centre) ≤ LOS² + side` (`stats+0xa4`, `class+0x58c`), on the stack: the centre (`+0x2c`, `FUN_0060e284`) is the goal's point plus half the side each way, at height 0: the point is the standing point GetDestination (0060bec0) last stored through `FUN_0060e268`, which moves the centre with it, else the root site's position (a simple one's tile centre) as the constructor and `RepairPointers` (0060cc3a) set it then: a ship under repair that sails on is still looked for where it was when the goal was made (`World::moving_site_point`; a fleet battle against NeoEE, seed 4, tick 899), and the goal keeps the point while it waits behind another, so the citizen's own height counts (disassembly 0060d580; `World::site_visible`) | sure |
| 4023 | BuildSiteValid | hook B | `FUN_0060d12a`: no object on the footprint (other than the site, an object 240 under an object 66 of the same owner, or the gate chain) is one that placement can never coexist with (`FUN_0062e5d2` ≠ 2), nor a building foundation with HP > 1 (unit slot 22) | likely |
| 4030 | BuildingNotPaidFor | hook B | the site's paid flag `+0x338` is clear and the owner cannot afford its tech now (`EEPlayer` slot 21 with producer 32, the Citizen) | sure |
| 4031 | GoalIsBuild | hook B | not a repair (+0x5a == 0), or the site is a Granary (52) or Improved Granary (698) | sure |
| 4036 | CannotAffordRepair | hook B | repair goal, and the owner cannot pay for one action (`EEPlayer` slot 28 with the site, `u`, and the amount `FUN_0060bf56(u, preview)`) | sure |
| 4037 | RepairIsSpecialUnit | hook B | the site is a gate (unit class 25), `FUN_00414bea(gate)` is false and the gate is not in action 15001 Closed (`FUN_0060c927`) **[likely: an open gate]** | sure |
| 4024 | BuildingInBuildQueue | citizen switch | build queue count `u+0x68` ≥ 1 and `FUN_005ede39` finds one: it **pops** entries from the front until one is still in the world (`+0x2b`). **Side effects** when found: a new `B` (player-initiated = 1) **replaces** `head` (`FUN_005f05bd(goal, 0, 0)`), and the action is set to MoveToRepairSite 8017 (`FUN_005efcf0`, without entry); the transition then sets it again and runs the entry | sure |
| 4032 | BuildQueueEmpty | citizen switch | `u+0x68` == 0 | sure |
| 4033 | SmartTaskNotAssigned | citizen switch | `head` non-null (the name is the script's; when the entry assigned a task it already left TaskSmartCitizen) | sure |
| 5011 | GoalIsRepairSite | citizen switch | `order` is type 4 | sure |
| 5000 | TakingLightDamage | base switch | last-seen HP `u+0x29c` > HP `u+0x3c`. UpdateUnit refreshes `u+0x29c` after this unit's evaluation each tick (`notes/units.md` §3.2), so it means "hit since this unit's last update" | sure |
| 5013 | OwnerIsHuman | base switch | `owner+0x9b8` ≠ 0 | sure (meaning [likely]) |
| 5014 | OwnerIsComputer | base switch | `owner+0x9b4` ≠ 0 (the computer-player object) | sure |

---

## 4. Actions: the table and the entries

### 4.1 The effective table after includes **[sure]**

Read in order: `Gather.tai`, the citizen's own blocks, `Generic Attack`, the citizen's
GetNextMoveWaypoint block, `Generic Movement`, `Generic Death`, merged by the rule in `crates/tai`
(dumped with that crate's loader). The citizen's `ShouldMoveToNextAutoWaypoint` line is replaced
in place by Generic Movement's identical one; `anyof(BuildingDestroyed, BuildingRepaired)` has
two conditions, so it is appended, never replaced. Rows for actions identical to the land table
(`notes/actions.md` §3.1: the attack family, PrepareToMove, Advance, RepathAroundObstacle,
GetNextAutoWaypoint, TurnToUnitFacing, RtICL, ReturnToInitialContactLocation,
FindUnexploredArea, the container actions, death) are not repeated. `Repaired` =
`allof(BuildingRepaired, GoalIsBuild, BuildQueueEmpty) → TaskSmartCitizen`, `Done` =
`anyof(BuildingDestroyed, BuildingRepaired) → Idle` (the order of the two names varies; it does
not matter).

| Action (id) | Transitions, in order |
| --- | --- |
| Idle 5000 | BuildingInBuildQueue → MoveToRepairSite; TakingLightDamage → FleeDanger; CanISeeEnemy → CheckRange |
| ReacquireGoal 5001 | GoalIsWaitingArea → CheckForOpenPosition; GoalIsStorage → CheckStorageAccessibility; GoalIsResource → HasResourceGoal; GoalIsRepairSite → CheckRepairSiteAccessibility; then the land rows (BlockedByWall, GoalIsUnit, GoalIsAttackLocation, GoalIsLocation, GoalIsExplore, GoalIsLoadContainer, UnitHasGoal / RtICL) |
| GetNextMoveWaypoint 9000 | anyof(EnemyUnitDestroyed, CeaseFire) → RtICL; allof(GoalIsAttackLocation, LocationInWeaponRange) → FaceLocation; allof(AttackerIsRangedUnit, UnitInWeaponRange) → FaceEnemyUnit; EnemyUnitMoved → CheckRange; **allof(GoalIsResource, ResourceTargetIsTree, ResourceInRange) → GatherResource; allof(GoalIsStorage, StorageInRange) → AddResourceToStorage**; ShouldMoveToNextAutoWaypoint → GetNextAutoWaypoint; **allof(GoalIsRepairSite, NextWaypointRetrieved) → CheckBuildSiteVisibility; allof(GoalIsWaitingArea, CanUseThisTileAsWaitingArea) → MoveToWaitingArea**; allof(GoalIsLoadContainer, NextWaypointRetrieved) → GetContainerProgress; NextWaypointRetrieved → LookForEnemies / TurnToUnitFacing |
| GatherResource 4004 | ResourceDepleted → CheckResourceCapacity; ResourceCapacityFilled → NotifyWaitingCitizen; ResourceInRange / PrepareToMove; TakingLightDamage → FleeDanger |
| AddResourceToStorage 4005 | StorageDestroyed → FindNewStorage; ResourceCapacityEmpty → CheckPreviousResource |
| FindNewResource 4006 | NewResourceFound → MoveToWaitingArea / FindStorage |
| FindNewStorage 4007, FindStorage 4021 | ResourceCapacityEmpty → Idle; StorageFound → MoveToStorage / Idle |
| CheckResourceCapacity 4010 | ResourceCapacityFilled → FindStorage / FindNewResource |
| CheckPreviousResource 4016 | ResourceDepleted → FindNewResource / MoveToWaitingArea |
| CheckStorageAccessibility 4020 | StorageDestroyed → FindNewStorage; StorageInRange → AddResourceToStorage / FindNewStorage |
| CheckResourceAccessibility 4022 | ResourceAccessible → GatherResource / FindNewResource |
| MoveToWaitingArea 4023 | ResourceCapacityFilled → MoveToStorage; ResourceTargetIsTree → MoveToResource; WaitingAreaInRange → CheckForOpenPosition / PrepareToMove |
| NotifyWaitingCitizen 4024 | StorageDestroyed → FindNewStorage / FindStorage |
| CheckForOpenPosition 4025 | WaitingAreaInRange / MoveToWaitingArea; OpenPositionAvailable → MoveToResource / WaitForOpenPosition |
| WaitForOpenPosition 4026 | ImAFarmer → FindFarm; ResourceDepleted → CheckResourceCapacity; WaitingAreaInRange / MoveToWaitingArea |
| HasResourceGoal 4027 | ResourceTargetIsTree → CheckResourceAccessibility; ResourceDepleted → FindNewResource; ResourceInRange → GatherResource / MoveToWaitingArea |
| FindFarm 4029 | FarmNotFound → WaitForOpenPosition |
| MoveToResource 8008 | ResourceInRange → GatherResource / PrepareToMove |
| MoveToStorage 8009 | StorageDestroyed → FindNewStorage; StorageInRange → AddResourceToStorage / PrepareToMove |
| MoveToRepairSite 8017 | Repaired; Done; RepairSiteInRange / PrepareToMove; BuildSiteValid → WaitForBuildSiteToClear / ConvertToLocationGoal |
| CheckBuildSiteVisibility 4013 | Repaired; Done; BuildSiteVisible → CheckBuildSiteValidity / Advance |
| CheckBuildSiteValidity 4014 | Repaired; Done; BuildSiteValid → Advance / CheckOwner |
| CheckOwner 5003 | OwnerIsHuman → ConvertToLocationGoal; OwnerIsComputer → WaitForBuildSiteToClear |
| ConvertToLocationGoal 4019 | GoalIsLocation → PrepareToMove |
| CheckRepairSiteAccessibility 4017 | Repaired; Done; RepairIsSpecialUnit → ChangeTargetForSpecialRepair; RepairSiteInRange / Idle; BuildSiteValid → WaitForBuildSiteToClear / CheckOwner; NextWaypointRetrieved / PrepareToMove |
| WaitForBuildSiteToClear 4012 | Repaired; Done; RepairIsSpecialUnit → ChangeTargetForSpecialRepair; BuildSiteClear → RepairBuilding |
| RepairBuilding 4002 | Repaired; Done; anyof(CannotAffordRepair, BuildingNotPaidFor) → InsufficientResources; allof(TakingLightDamage, OwnerIsComputer) → UnderAttack |
| InsufficientResources 4030 | AlwaysTrue → Idle |
| ChangeTargetForSpecialRepair 4031 | AlwaysTrue → MoveToRepairSite |
| TaskSmartCitizen 4028 | SmartTaskNotAssigned → Idle |
| FleeDanger 8019 | (no transitions; the entry always switches, §4.3) |

Two consequences of the order: a woodcutter stops walking at the first waypoint where its tree
is in range, while other gatherers walk to the path's end and arrive through TurnToUnitFacing →
ReacquireGoal; and CheckRepairSiteAccessibility's last line can only take its false target
(it has no true target), so with waypoints left it does nothing and the next line is never
reached **[sure]**.

### 4.2 Entry code (`EEUCBasicCitizen::virtual_29` 005fec13) **[sure unless marked]**

The citizen's entry routes by action:

- **Goal hook only** (`head` slot 16, no `FUN_005e974d`, **no time stamp on the goal**):
  RepairBuilding 4002, GatherResource 4004, AddResourceToStorage 4005, FindNewResource 4006,
  WaitForBuildSiteToClear 4012, ConvertToLocationGoal 4019, MoveToWaitingArea 4023,
  NotifyWaitingCitizen 4024, CheckForOpenPosition 4025, WaitForOpenPosition 4026, FindFarm 4029,
  MoveToResource 8008, MoveToStorage 8009, MoveToRepairSite 8017. Nothing happens without a
  `head`.
- **TaskSmartCitizen 4028**: the goal hook only when the owner's player slot 29 is true (human,
  `notes/actions.md` §2.1).
- **FindNewStorage 4007, FindStorage 4021**: with a `head`, its hook. Without one, if the
  citizen carries something, search for a drop site (`FUN_005ff597(u, action == 4007)`, §6.2) and
  install a new `G` with that storage, no resource, not player-initiated (replacing).
- **Dying 6000, ResourcesRotting 6001**: drop the load (`u+0x40 ← 0`), then the base entry.
- **Idle 5000**: clear the build-time display `u+0x27c`, then the base entry.
- Everything else, including InsufficientResources 4030 and ChangeTargetForSpecialRepair 4031
  (which the base sends to the goal hook with the stamp), the base entry (`notes/actions.md`
  §3.2). The base's TurnToUnitFacing and Advance entries use animation 2 instead of 0xd for a
  citizen that carries something and whose class has no resource amount of its own.

Gather goal hook (slot 16, 006105ab, read from the disassembly):

| Action | Function | Entry |
| --- | --- | --- |
| GatherResource 4004 | `FUN_0061029e` | animation: fishing boat 0xb; a living animal or unit (unit class 5/6, HP > 0) 0xb, dead 10; food: Farm 6, other 10; wood 3; stone, gold, iron 9. Load type `u+0x38` ← the resource's type (the load is **not** cleared here). Face the resource (not boats; `FUN_005f0b9c`: a target under two tiles with a body and a model at its `attack` tag's point at the last frame of animation 5, `graphic+0x164`, through its transformation, so a carcass where it lies; without them at its position; a larger one at the centre of its middle tile. The port took the position of every small one until 2026-12-20: neoee-31, tick 2191). Countdown `u+0x2b8` ← the gather period (§5.2). Stop moving (`FUN_005e9770`), reset the goal's attempt counter (slot 23), physics action 6, zero the rotation velocities `+0x17c..+0x184`. |
| AddResourceToStorage 4005 | `FUN_0062f4d3(u, G.sto)` | credit the load (`notes/economy.md` §2.4, with the correction in §8), then reset the attempt counter |
| FindNewResource 4006 | `FUN_0060fcb8` | §6.1: search for a resource like the old one; `G.res` ← the result (may be null) |
| FindNewStorage 4007, FindStorage 4021 | `FUN_0060fdca` | computer owners first try to plant a new Settlement instead (`FUN_0048b367`, §6.6); otherwise `G.sto` ← `FUN_005ff597(u, action == 4007)` (null when none) |
| MoveToWaitingArea 4023 | `FUN_00610bb6` | §4.4 |
| NotifyWaitingCitizen 4024 | `FUN_00610e1a` | unless the resource is a tree or an animal (family 17), give up the worker place (`FUN_005f007a(0)`, which wakes a waiting citizen, §6.4); reset the attempt counter; leave resource mode (+0x40 ← 0) |
| WaitForOpenPosition 4026 | `FUN_00611946` | no resource, or a computer owner at a Farm: **Idle**. Fish (object 315): search for other fish around it (`FUN_005fef27`, rings `round(LOS × 5)`); a different one → `G.res` ← it and **MoveToWaitingArea**. Otherwise physics action 4, face the resource, idle animation 7 or 8 (**one `URandom` draw**, 7 if `< 0.5` or a high shooter), leave resource mode. |
| FindFarm 4029 | `FUN_0060fd4b` | §6.5 |
| MoveToResource 8008 | `FUN_006106f9` | a load of another type is **thrown away** (`u+0x40 ← 0`). A tree with no free approach point (`FUN_0063286b`) in a forest of more than one tree: look along the line from the nearest friendly wood drop site in LOS (or the citizen) to the tree for the first tree of the same forest that has an approach point, and retarget to it (read in the disassembly and ported, `game::behavior::forests`: the forest is the tree tile's kind 4 path area, an `EEAIForest` of more than one tile; the drop site the last of the owner's wood drop sites within the citizen's sight of the tree's tile, `FUN_00636262`, a destroyed one too until it is deleted; the line `TraceTilesAlongLine_004ea51e`; a candidate needs `CanGatherTarget` and `HasFreeApproachPoint_005ffe43`; no worker place is taken either way). Otherwise (and not an animal) take a worker place on the resource (`FUN_005f007a(res)`). Physics action 0; resource mode. |
| MoveToStorage 8009 | `FUN_00610a3d` | physics action 0. Unless the resource is a Farm: every **unfinished** Town Center (35) or Settlement (43) of the owner with HP > 0 within the citizen's LOS (`FUN_00636262`, visited last to first) gets a new `B` pushed in front with **keep**, becomes `G.sto`, and the current action's entry is re-run (class slot 29, which finds no MoveToStorage hook on `B`). Storage mode. Ported: `behavior::diversion` (units in reversed unit order, not the cell lists). |

So a citizen carrying goods past an unfinished Town Center or Settlement stops to build it and
then delivers there **[likely]**.

Build goal hook (`EEUGBuildRepair::virtual_16` 0060c987):

| Action | Function | Entry |
| --- | --- | --- |
| RepairBuilding 4002 | `FUN_0060cb04` | show the site's tech as the citizen's current item (`FUN_005f077c`); face the site; animation 1. If carrying, the site is alive, finished and accepts the load (`FUN_005e911a`): **deliver it there** (`FUN_0062f4d3`). Countdown `u+0x2b8` ← 1000 ms for a finished site, else the work period `stats+0x134`. Display `u+0x27c` ← `round((max − hp)/max × node time)` (1 under the instant-build cheat `owner+0xb41`). Stop, physics action 6, zero rotation velocities. |
| WaitForBuildSiteToClear 4012 | `FUN_0060dab4` | physics action 3, zero rotation velocities, animation 7; unless a Farm, ask the units on the footprint to move (`FUN_0060d4d0`, §4.5) |
| ConvertToLocationGoal 4019 | `FUN_0060c129` | if the site (outermost) is still a foundation not begun (unit slot 22) and alive: remove it (unit slot 24) and **refund** its cost, types 2..6 (`notes/economy.md` §3.4). Then a location goal (not player-initiated, no-engage) at the goal point (or the site's position) **replaces** `head`. |
| TaskSmartCitizen 4028 | `FUN_0060d36c` (owner slot 29 only) | §6.7 |
| InsufficientResources 4030 | `FUN_0060ca22` | a player message at the site's tile: string 10042 for a build, 31810 for a repair (`FUN_0055eda6`, a kind-2 event for the goal's player `+0x38`) **[sure]**; ported: `game::alerts`, shown by the app's `world_alerts` |
| ChangeTargetForSpecialRepair 4031 | `FUN_0060c0f5` | a gate: retarget the goal (slot 27) to the part `FUN_006311a8` picks (ported, `game::chains`; `notes/actions.md` 7.1) |
| MoveToRepairSite 8017 | (inline) | physics action 0 |

### 4.3 FleeDanger 8019 (class slot 16, `EEUnitClass::virtual_16` 00620687) **[sure]**

Reached from Idle and GatherResource when hit. The nearest threat is `FUN_0062fe01(u)`; none →
**Idle**. Distance: player slot 0 (`owner+0x45c == 0`) a random 1 or 2 tiles (`FUN_005531c2(1,
2)`, **one draw**); otherwise `round(LOS × 1.5)`. Direction: the octant away from the threat,
then the next octants in numeric order, at most 7 (below), until the point's tile passes `FUN_0062c7c8`. Found: a
location goal there replaces `head` (keep only when `head` is an explore goal) and the unit
enters **PrepareToMove**; not found: Idle. Because the gather goal is not kept, **a citizen that
flees forgets what it was gathering** **[likely]**. (Unlike RunFromAttacker, this does not use
the recorded attacker `u+0x1dc`.)

Read in full and ported (`crates/game/src/behavior/flee.rs`) **[sure]** unless marked:

- **Ties between threats** go to the one the walk meets first: a step back along the list, then
  one forward, each unit there a step, the patrol points (object 223) among them. Until
  2026-12-23 the port kept the points off its list, and a unit between two tigers equally near
  ran from the other one (`--orders raids --seed 2005`, tick 4,369).
- **The threat** (`FindNearestThreat_0062fe01`): every unit on the world's complex-unit list
  (`DAT_00918318`) that is not a projectile (`+0x1c0 == 0`) and whose current goal is an
  `EEUGAttackUnit` on this unit or an `EEUGGather` whose resource (`goal+0x38`) is this unit (so
  animals flee hunters); no hit-point test, but a dead unit has no goal (`EEComplexUnit::Kill`
  005ed43f clears `+0x1f0`), so its body threatens nobody. Until 2026-12-22 the port let a dying
  attacker's kept goal count, and a pull-back ran from it (hunt seed 10004, tick 3131). A unit
  made or rebuilt in the tick is on no list until the tick's end, and the one it replaced is dead:
  towers an epoch rebuilt threaten nobody that tick **[sure: NeoEE, mixed game 5098, tick 10,145]**. Distance is squared tiles from the unit's tile to
  the threat's nearest footprint tile (`FUN_0061680d`), strict `<`. The walk starts at the unit
  and alternates one step back, one step forward along the list, which is **kept sorted by tile
  x** (`EEWorld::ResortUnit` 005310b3, through `RTSUnit::Link` 00628d34): ties go to the unit
  nearest in that order, the one behind first. **[gap]** The order within one column depends on
  how units moved; the port takes slot order.
- **The direction** (`FUN_0062f451`, disassembled): `a = UMArcTan2(ux − tx, ty − uy)`; for
  `a > π/8`, `trunc((a − π/8)·4/π)`; for `a < −π/8`, `trunc(5 − (a + π/8)·4/π)`, 8 becoming 3;
  else 4 (`DAT_00833b20` = π/8, `DAT_00833b1c` = 4/π, `DAT_00825acc` = 5). Octant 4 is +y, 0 is
  −x+y, 1 −x, 2 −x−y, 3 −y, 7 +x−y, 6 +x, 5 +x+y (`OffsetTileInDirection_00632e7c`).
- **The turn** (`RandomOctantAround_00632ffc`, spread `s` = 0 for nature, 1 otherwise): **two
  draws**, `rand(0, 2s + 1) + 4 − s` octants (3 to 6) and `rand(0, 1)` for the side, round the
  ring 0, 1, 2, 3, 7, 6, 5, 4 (`EETurnDirection`).
- **The search**: the unit's point moved whole tiles along the octant (`EEMoveInDirection`
  00632f73, keeping its place within the tile), then the next octant **in numeric order**,
  `(d + 1) mod 8`. The counter reaches 8 before an eighth point is tested, so at most **seven**
  octants are tried. The distance is an integer: `rand(1, 2)`, drawn before the turn, or
  `round(LOS × 1.5)` of the per-player LOS. The tile test lets an airplane or an animal of the
  air (`class+0x5d4` bit 0, class slot 23 answering no) through before it looks at the tile
  (0062c7ff), so one runs off the map; a helicopter is asked for a tile of the map its class
  passes. Until 2026-12-23 the port passed such a tile over for the next octant **[sure: NeoEE,
  battle 9003, tick 10,788]**: an airplane at (55.041447, 7.138893) hit by a missile tower ran
  to (65.041443, −2.861107), in the port to (45.041447, 17.138893).
- RunFromAttacker (slot 38) uses the recorded attacker `u+0x1dc` whenever it is set, alive or
  not, and clears it on every path; with neither attacker nor threat it calls slot 16, which
  finds none either and goes Idle without drawing.

### 4.4 MoveToWaitingArea's entry (`FUN_00610bb6`) **[sure]**

1. A tree (class `+0x619`): nothing (the next evaluation's ResourceTargetIsTree goes to
   MoveToResource). The physics action stays the last one written: after Idle, 3, so the
   citizen stands a tick and a turn left over decays (`UpdateStop` 0054de35). The port wrote the
   walk here until 2026-12-21 (`lan9`, `notes/private/playtest.md` item 7).
2. Physics action 0.
3. An animal or fish (family 17 or 18): alive and the class has InitialAttackState
   (`FUN_00622017(2016)` **[likely]**): push an `EEUGAttackUnit` on it (player-initiated as the
   gather goal) with **keep** and enter **InitialAttackState**; so hunting is a normal attack
   (`notes/actions.md` §5.1) and the gather goal resumes (slot 21 → MoveToWaitingArea) when the
   attack goal ends. Dead, or no attack: **MoveToResource**.
4. Anything else: find a waiting spot (`FUN_0060fe7e`, §6.3); none → **Idle**. Otherwise give up
   any worker place, and let `D²` be the citizen's squared distance to the resource's center
   (tile + size/2). If OpenPositionAvailable fails, or `D² > 36` (6 tiles) and the waiting spot
   is no farther from the center than the citizen: switch to waiting mode and stay (the
   transitions then walk to the spot). Else **MoveToResource**.

### 4.5 Clearing a build site (4021, 4023, `FUN_0060d4d0`) **[sure unless marked]**

The two site tests and the clearing read the site's **tiles** (`ListFootprintTiles_00635629`:
the footprint, x outer and y inner from the anchor; a gate chain's anchor tile a part; an
Airport's reaches four footprints along the side `FUN_00600e64` picks with an `atan2` from the
map's centre) and each tile's **object list** (`notes/world.md` 3.3.1, newest first;
`CollectUnitsOnTiles_0063646b` keeps a unit once per tile it covers).

- **BuildSiteValid** (`0060d12a`): passing over the site, an object 0xf0 of the goal's player
  under an Airport (0x42) and the gate's chain, a unit the placement classifier (`FUN_0062e5d2`,
  ordered flag clear) gives 2, or a foundation not yet begun (unit slot 22) with more than 1
  HP, makes it false. Slot 22 is read from the binary's vtables: `EEComplexUnit` (00831494)
  holds 005f3487, `mov al, [ecx+0x345]; ret`, and `EEUnit` (00831fd8) 004b129f, which returns
  false; `+0x345` is set by slot 25 when a foundation is laid and cleared when it begins (5.3).
- **BuildSiteClear** (`0060ced6`): a Farm is clear. Otherwise, tile by tile, the staying units
  (`GetTileBlockers_00629759`, classifier 2) must be none, the site alone, or an object 0xf0
  alone under an Airport; then the movers (`EEGetMovableTileUnits` 006297c1, classifier 1) must
  be none. A tile that fails is still clear when a unit its test found belongs to the gate's
  chain. The loop's only exit is the tile count (disassembled, 0060cf6f to 0060d106), so the
  **last tile's verdict** is the answer. A projectile in flight over the tile is on its list and
  is a mover (hit points, physics action 0), an enemy's arrow too, so it holds the builder in
  WaitForBuildSiteToClear until it has flown on; one spent there (0 HP) is not in the way
  (`World::projectiles_in_way`, probed in NeoEE, game 98007, tick 11,851).
- **Ground once used is free again.** The classifier only sees what a tile lists. A felled tree
  or an empty mine stays listed until it is deleted at the tick's end (`DeleteQueuedUnits`
  0055f947), when `EEPlayer::virtual_14` (00559db2) takes it off its tiles, so a building or a
  trigger's unit fits there from then on (`World::never_in_the_way`; until 2026-12-20 the port
  refused that ground for good).
- **Clearing** (the 4021 hook, when not clear and not a Farm): `FUN_0060d4d0` calls
  `MoveUnitsOffSite_0063892e(site, class, owner, tile, 0)`. For each tile, each object on its
  list: a complex unit that is not a foundation waiting to begin; unless it is an animal without
  attack (family 0x11, stats `+0xd8` = 0) or forced, it must be the owner's or one the owner is
  not at war with (`owner+0x9e4`) and in Idle (5000), WaitForOpenPosition (4026) or
  GatherResource (4004); and a flier (class `+0x5fd`) must be on the ground (body `+0x15c` at
  most the tile's height). It is asked off **that tile** through unit slot 31.
- **Unit slot 31** (`EEComplexUnit::virtual_31` 005ed8c3, `(player, class, x, y, forced)`): only
  in those three actions, with stats `+0xac` above 0, and the player's own, at peace with it, an
  animal without attack or forced. In WaitForOpenPosition it looks for another waiting spot
  (`FindWaitingSpot` 0060fe7e) and on finding one enters MoveToWaitingArea (4023). Otherwise
  the ring `n + 1` tiles round `(x, y)`, `n` the building's footprint side, is listed column by
  column from the lowest x (the end columns whole, low y first; the others their low end then
  their high end), `8n + 8` tiles; shuffled by `RandomShuffle_0042f21c` (one synchronized draw
  per tile after the first) and taken **from the back** until `IsTilePassableForUnit_0062c7c8`
  passes. The unit gets a location goal (`EEUGLocation` 00614ce6, not player-initiated) to the
  tile's centre, pushed with keep when it was gathering, and enters PrepareToMove (8000).

Every tick a builder waits in WaitForBuildSiteToClear the hook runs again, so each idle unit on
the site draws its ring once and walks off. **The port**: `game::behavior::clearing`, an Airport's four footprints along its runway with
them (`airports::runway_layout`, section 4.6); it takes a flier as aloft whatever its height
**[gap]**. The difference is narrow: a flier is asked only from Idle, WaitForOpenPosition or
GatherResource, and an airplane Idle on the map (placed, it idles, `gates::initial_action`)
stands at the ground's height in the port; so it is a flier idle above the ground, which needs
the fliers' heights the port does not keep (`Unit::z` follows the ground).

### 4.6 Which way an Airport's runway runs (`FacingTowardMapCentre_00600e64`) **[sure]**

Read from the binary (00600e64..00600f4b). With `n` the map's side and `c = n · 0.5` (an
`f32`), an airport anchored on the tile `(x, y)` with both at `n / 2` gets layout 2. Otherwise
the level vector `(c − x, c − y, 0)`, each component stored, is normalized
(`GEVector::Normalize`) and `a = UMArcTan2(−vx, vy)` is compared unrounded with the `f32`
bounds: `−π/4 ≤ a ≤ π/4` gives 0 (+y), `−3π/4 ≤ a ≤ −π/4` gives 2 (+x), `π/4 ≤ a ≤ 3π/4`
gives 3 (−x), anything else 1 (−y). So the runway points toward the map's centre. The layout
is the airport's `+0x26c`, set by `EEUCBuilding::InitializeUnit` (0060135e) together with its
orientation (0, π, −π/2, π/2); a takeoff's ground run follows it (`FUN_005fdfb4` +y,
`FUN_005fe072` −y, `FUN_005fdef6` +x, `FUN_005fe130` −x), LaunchNextAirplane (0060147b) faces
the airplane along it, and the footprint listing (`ListFootprintTiles_00635629`) reaches
`4n` tiles of the footprint side `n` along it: `y..y+4n`, `y−3n..y+n`, `x..x+4n` or
`x−3n..x+n`, counted in unsigned words, so a start below 0 lists nothing. The placement ghost
(`FUN_005f4dda`) lays the runway pieces (object 0xf0) the same way. The port:
`game::behavior::airports::runway_layout`.

---

## 5. Per-tick work

### 5.1 UpdateUnit **[sure]**

`EEUCLandCitizen::UpdateUnit` (006054d6) is `EEUCLand::UpdateUnit` (`notes/actions.md` §3.3)
with three differences: it does not test `u+0x200`; the shot release runs only in actions
2001, 2002 and WaitForReload 2021 (not FaceLocation); and it ends with `FUN_006055bb` (when
`u+0x27c == 0` and `FUN_0049290c`, `FUN_005ef9ff` **[gap: what a citizen starts there]**) and
`EEUCBasicCitizen::UpdateUnit` (005ffd95), the action timer:

```
if timer > 0:  rest = timer − ms_per_tick (at least 1 ms);  timer = max(rest, 0)
if timer == 0 and action is RepairBuilding 4002 or GatherResource 4004:
    head slot 29 (one gather or build action), which re-arms timer to a period P
    if P > 0: timer = P − overshoot  if P > overshoot, else 1        (overshoot = −rest)
```

A timer that was already 0 fires on the next tick with no overshoot. The entries set the
first period, so the first action lands one full period after the entry.

The timer runs last in the update, after the transitions, the physics step and the animation
step: the tick that enters GatherResource or RepairBuilding already counts its milliseconds off,
an action lands at the end of the tick its timer runs out (so a site's hit points rise before
that tick's checksum), and the gather's animation switch comes after the tick's animation step.
Port: `World::citizen_work`, called from `World::unit_turn` after `animation_turn` (before
2026-12-14 it ran inside `World::behave`, before the transitions, a tick late).

### 5.2 One gather action (`EEUGGather::virtual_29` 00611801) **[sure]**

With `G.res` set:

1. A Farm, or a resource with HP 0: animals and units switch to animation 10; take **1** from
   the resource (`FUN_0061724d`: amount −1; at 0 a simple resource, unit class 1, is removed
   from the map and queued for deletion), add **1** to the load (`FUN_0061624b`), record the
   resource as the last gathered (`u+0x1f4`).
2. Otherwise **strike** it: resource slot 28 (`TakeDamage`) with `round(stats attack)`; animals
   and units switch animation (11 while alive, 10 dead). Nothing is gathered this action.
3. A tree: `FUN_00617841` (§7).
4. Re-arm: slot `FUN_00636c96(res)` gives the time `stats+0x110 + 4·slot`; stone is used as is,
   anything else times the game variant's gather factor, rounded to nearest.

Food slots (`FUN_00636c96`, resolving `notes/economy.md` §8's open question): unit `+8` is the
complex-unit world node (`notes/units.md` §1.2), so simple resources (forage bushes) use slot 5
(5200 ms for a Citizen), complex ones that are buildings (class slot 21: Farms) slot 6 (4600 ms),
and other complex ones (animals, fish) slot 4 (3500 ms) **[likely]**.

Nothing in the action checks capacity: the transitions do (GatherResource tests
ResourceCapacityFilled before every later action, so the load stops at capacity) **[likely]**.

### 5.3 One build or repair action (`EEUGBuildRepair::virtual_29` 0060d7a5) **[sure]**

With `B.site` set (outermost part), while its HP is below max and `DAT_00918ea0` is clear
(the cinematic flag: `StartCinematic` 005a1cda sets it, `FinishCinematic_005a1c33` clears it;
the port's `World::cinematic`, set by `crate::triggers`, saved):

1. If this goal is not yet counted, `site+0x274 += 1`. (The port derives the count from the goals
   that count themselves, `World::builders_counted`: `+0x274` goes up only here and down only
   in BuildingRepaired and the goal's destructor 0060bc04, so the two agree, but for a building
   rebuilt by a tech or a new owner: `CopyFrom` (005ea047) gives the new unit the old one's
   count, and a builder whose goal ends before the tick's end repoints it lowers the old one's.
   The new one counts it for good, `Unit::builders_kept`: a site is then never taken up again by
   a computer player's repair pass, 0046d7ed, and is built slower.) **[sure: a mixed game, tick
   7,561, a tower an epoch rebuilt under two builders]** So does the gate a computer player makes
   of its finished line: BuildingRepaired finishes the last piece (0060be90), which makes the gate
   there and then, and only afterwards takes the builder off the piece (0060be9f). When that
   piece is the gate's middle, the gate's head has copied a count of one, for good.
   (`World::builders_carried`, also for a building won over **[read in the code only]**.)
   **[sure: deathmatch 1111, gate made at tick 4,355; NeoEE's 005ea04d copies 1 there]** A gate's builder that names another part
   than the head stays counted too: this step raises the head's count, up `+0x1cc`, while the
   destructor 0060bc04 lowers the named part's, which is 0 (BuildingRepaired 0060bd19 does lower
   the head's). Each one that leaves so slows the gate's later repairs
   (`World::builder_moved`). **[sure: gates game 924, tick 7,041, 80 points where one builder
   gives 160]**
   A gate made over a wall piece somebody works on takes that piece's count to the part made of
   it (005ea047), and the builder, whose goal then names the part, never counts itself again. So
   but for the middle piece, the head's, the gate counts nobody while it is repaired, and `n` is
   0 below. **[read in the code; that a part takes the count: party game 8005, a post of
   05000211's gate]**
2. `a = FUN_0060bf56(u, 0)`:
   - `n` = `site+0x274` (in preview, at least 1; in the action itself 0 stays 0: a repair of
     `3/2`, and one hit point for an unfinished site); instant-build cheat: the missing HP.
   - Unfinished site: `T = 3/(n+2) × node_time × site stats+0x94`,
     `a = ceil(work_period × max_hp / T / n)`, at most `max_hp`.
   - Finished site (repair): `a = ceil(3/(n+2) × ceil(repair_rate × 0.01 × max_hp))`.
   - At least 1, at most the missing HP.
   - The goal's first call stores `a` (+0x54) and counts the builder (+0x58); the **second**
     returns `2a − a_first` (once, +0x59); later calls return `a`. This is the smoothing
     `notes/economy.md` §3.2 left unread: it corrects the first action, computed before this
     builder was counted. (Preview calls, from CannotAffordRepair, change nothing.)
     A saved game keeps all three words, and a loaded builder makes the correction whatever hit
     points the site has by then (`World::work_of`). **[sure: a Temple begun before a save took
     8 where the port, which took the correction for made, gave 14; with it 3,000 ticks agree]**
3. A Farm with exactly 1 HP and not paid: mark it paid and charge its cost (`EEPlayer` slot 45,
   producer 32, factor 1).
4. Repair goals only proceed when the owner can pay for `a` (`EEPlayer` slot 28); builds always.
   `hp ← min(max, hp + a)`. When the site is a foundation not yet begun (unit slot 22) and the new
   HP is at least 2, construction **begins**: a Wonder (tech node kind 4) owned by someone else
   than the local player prints string 30478 (0x770e, "%s has started constructing the %s wonder.") with the owner's and
   the class's names on the chat log (a game message; `main::wonder_lines`) and, for everyone, plays sound 0x3be (`crate::alerts`, `WonderLine`); `FUN_0055cd84`, which only
   logs a warning when the player's record for the class has no `+0x154`; unit slot 25(0);
   `FUN_004ceef4`, which posts the interface thread's message 0x409 (player, class, 1:
   `TSThread::Post`, the unit buttons' refresh, as `notes/neoee_join.md` reads 0x409), nothing
   the simulation reads; the same for every chained part (each set to 2 HP), `FUN_005ec237`. The
   walk (0060d980) asks no part whether it lives, so an Airport's runway piece deleted before the
   first builder came is a body with 2 hit points until it goes (`World::begin_parts`; NeoEE,
   mixed game 5053, tick 9,024).
5. Repair goals then pay `a / max_hp` of the cost (`EEPlayer` slot 45).
6. Display `u+0x27c ← round((max − hp)/max × node_time × stats+0x94)`.

**A negative step in play [sure].** Of one builder's `a`, `n` builders' is `(n + 2) / 3n` on a site
and `3 / (n + 2)` in a repair, so the second action is negative once five or more builders work
where the first was alone. The port applies it. Left alone a site cannot fall to 0 by it, since a
builder's first two actions add `2a`; damage between them does it. Nothing here asks what the
building is, so any may be left at 0 or below while it is under fire and nearly gone: a foundation,
or a gate. Another finished building costs something to repair, and a negative amount is as a rule
refused (00556854). Nothing then kills it **[sure]**: `TakeDamage` (006172bc) returns when the hit
points are under 1, `Delete` (004b7ed0) asks for more than 0, nobody aims at it, and no tech
converts it (005ba59d). `Kill` (005ed46b) itself passes over one at exactly 0, and so never reaches the parts chained
after it (005ed61d), and ends one below. It
stands, lets everyone through (005ec317), and its hit points count on below 0. BuildingDestroyed
(2001, 0060d4fd) is true at exactly 0 alone, so builders give it up there and go on below it, where
a later step may raise it again. The port does the same (`Unit::spent`, and `Unit::sunk` for how far
below 0).

Then, in every case (also with full HP), re-arm: 1000 ms for a finished site, else the work
period `stats+0x134`.

### 5.4 Completion, inside BuildingRepaired (`FUN_0060bd19`) **[sure]**

When the outermost site's HP has reached its max, every evaluation of BuildingRepaired (it is
tested twice per evaluation in most build actions) does:

- If the site is not yet finished (`+0x340` clear), with `owner` the builder's player: the
  owner's tech tree (`owner+0x9d4`) slot 4, `EETechTree::ResearchTech` 005bc4b6, with the site
  class's tech (`class+0x4e0`), the call `AddUnit` makes for a unit added finished, so a counting
  building counts toward the next epoch **[sure]**; a debug log (`LogUnitButtonsWarning_0055cd08`,
  no state); `SetConstructionFinished_005eff65(1, 1, 1)`, which sets `+0x340` on the site and its
  chained parts and calls the owner's `OnUnitGained`; computer owners
  `AIOnBuildingSiteFinished_00498017(site)` (walls and gates); the made sound (class `+0x6c`)
  for the local player; an interface flag. **The port**: `World::finish_construction`.
- Clear the citizen's current item and `u+0x27c`.
- Only if `head` is this goal by now (and then the condition is true; a builder the finish moved
  off the ground has lost it, 0060be48 being read after 0060bdb8): every chained part to full HP; a
  mining building (unit class 24) is set to GatherResource and entered (it starts producing,
  `notes/economy.md` §2.5); the builder is uncounted (`site+0x274 −= 1`, +0x58 cleared).

So a building is completed by a builder's **condition**, not by the action that added the last
hit points. `notes/economy.md` §3.2's "on completion (`EEUGBuildRepair::virtual_29`)" describes
step 4 of §5.3, which is the start of construction.

---

## 6. Searches

### 6.1 A new resource (`FUN_005ff50c` → `FUN_005fef27`) **[sure unless marked]**

Called by FindNewResource with the old resource as the model and its type (or the load type if
there is none):

- Rings: `round(LOS × 5)` (`stats+0xa4`, `DAT_00825acc` = 5.0); a Citizen (LOS 3) searches 15.
- Center: the old resource when `head` is a gather goal whose resource is in the citizen's
  connectivity zone (`FUN_004256be`); if that finds nothing, the citizen itself.
- Ring `k` (0-based) is the square of tiles around the center's footprint grown by `k` (the
  footprint is `class+0x58c` tiles; `FUN_00630c3b`, `FUN_00631236`): the side tiles, then all
  four corners (the corner call passes 1, so no corner is left out between walls). The ring is
  **shuffled** with `std::random_shuffle` (`FUN_0042f21c` → `FUN_0042f243` → `FUN_0042f275`):
  for `k` from 1, element `k` is swapped with the draw `FUN_0042f2cc` = `FUN_005531c2(0, k)`,
  **one synchronized draw per tile after the first, tiles off the map included** **[sure]**.
  The shuffled ring is walked front to back, and each tile's object list in turn. A citizen
  searching 15 rings around a one-tile center draws `Σ (8d − 1)` = 945 times.
- A candidate (searcher of unit class 6): not the center, of the same kind
  (`FUN_005fee64`: type 1 matches anything; food matches only like food: Farm with Farm, animal
  or fish (families 17, 18) with animal or fish, Forage Bush (55) with Forage Bush; other types
  match by resource type; families 17 need the flag, which both callers set), on the map, in the
  citizen's zone, and with an approach point that is not its own tile (`FUN_005ff7ef`).
  `CanGatherTarget` (00616255, called with the searcher as `this`) also requires the searcher
  to have a carry capacity, the tile to be explored by its owner, the candidate to have an
  amount left of a type 2 to 6, a Farm to be the searcher's own, finished and at full HP, and
  the candidate not to be a citizen or a boat; a living resource of another owner passes on a
  per-player flag at `player+0x9e4` **[gap: that flag]**.
- Score: the squared distance from the candidate to the center (tile corners, integers, for
  simple units; positions for complex ones), truncated, **+400** if the approach point is in a
  different region (`FUN_005f84d8`) than the citizen; a dead animal (family 17, HP 0) scores 0.
  The lowest score below `2·rings²` wins; ties keep the earlier; a 0 ends the search before the
  next ring (after the ring it was found in). Every ring is searched otherwise, so the search
  draws for every ring even after a find.

Fishing boats (other unit classes) take resources of unit class 4 of the type, without the zone
penalty or the dead-animal rule.

The region is `GetRegionId_005f84d8`: the `+0x7a` of the path area `GetRegionAtPoint_00425f16`
finds, 0 where none lies, asked for the citizen's tile (`+0x1c`, `+0x20`) and for the approach
point floored (`fistp`, less one when above), the 400 added at 005ff366 before the dead animal's
0 overrides it (read from the disassembly, 005ff2e9 to 005ff366). Each tile's objects are its
list, newest first (`notes/world.md` 3.3.1), so of two candidates at one score on one tile the
later listed wins.

The port (`crates/game/src/behavior/search.rs`) does all of this: the zones (`crate::zones`),
the penalty with the path areas as the regions (`World::region_penalty`, `World::region_at`),
and each tile's covering candidates walked by descending listing stamp (`Unit::listed`).

### 6.2 A drop site (`FUN_005ff597(u, new)`) **[sure: read in the disassembly, 005ff597 to 005ff7d0]**

1. With a gather goal, FindStorage (`new` = 0) excludes the goal's storage from the walk
   below and starts with it as the best when it has hit points; FindNewStorage (`new` = 1,
   and `EEUGGather::GetDestination`'s replacement) starts with none and excludes none.
2. If the goal's resource is a Farm: the granaries next to it (`FUN_0062fb49`: Granary 52 or
   Improved Granary 698 of the same owner on the tiles at offsets `{−s, 0, s}²`, `s` the farm's
   size), in turn. A granary that does not accept the load (`FUN_005e911a`, called on the
   granary: its resource type `+0x38` is 1 or the load's) makes the citizen **drop its load**
   (`u+0x40 ← 0`) and take the granary's type (`u+0x38`). A granary with hit points and
   finished (`+0x340`) becomes the best when within `d² ≤ 20` of the farm
   (`DistanceToUnit_00489d06` from the granary, `DAT_00831664` = 20.0), and the walk below is
   skipped. With a best already, the granary's distance from the citizen is first compared
   with itself rounded to `f32` (005ff684: the unrounded value `fcomp`ed with its stored copy,
   `jbe` passing it over): it goes on only when the rounding went down.
3. A citizen (unit class 6) given no granary walks **the owner's whole unit list**
   (`owner+0x450`, in list order): complex units with hit points of a drop-site class
   (`IsDropSiteClass_00404aee`: object 0xc2, or a building, class slot 21, that is not a Farm,
   a Dock 0x24 or object 0x41 and whose resource type is 1 to 6), not the excluded storage,
   accepting the load (`FUN_005e911a`) and finished. A candidate replaces the best when the
   best's squared distance (`UnitSquaredDistance2D_00406d5e`, unrounded) is above the
   candidate's (`DistanceToUnit_00489d06`) rounded to `f32`; so the earlier of two at the
   same distance stays. Any other gatherer (a fishing boat) walks the same list for Docks
   (36) and object 65 only, with no drop-site class test and whatever step 2 found.

There is **no distance limit** in the walk. The distances are `dx² + dy²` between positions
(`+0x13c`, `+0x14c`) on the stack (`00489d06` uses the target's tile when it is simple).

The port: `game::behavior::drop_sites` (`World::find_drop_site`), from FindStorage and
FindNewStorage (`FUN_0060fdca`, `new` for action 4007) and the gather goal's destination.
It walks the owner's list in the original's order (`game::owner_lists`, `notes/units.md`
2.2), so of two drop sites at exactly the same distance the earlier in the list is kept.

### 6.3 A waiting spot (`FUN_0060fe7e`) **[sure: read in the disassembly]**

The candidate tiles (below) are sorted with the library's `std::sort` by the comparator
`FUN_0060f5ea`, which holds the citizen's position and answers whether the first tile's squared
distance from it is **greater** (`FUN_005e045c` to the tile's corner, `x` and `y` as floats,
stored to `f32`), so farthest first; the loop then takes them from the back (`VectorBack`
00452d96, the pop 0044ca3a), nearest first. A tile is tried at once when its sub-sector
(`GetSubsectorAtTile_0042c52f`) is the resource tile's, when it is the citizen's own tile, or
when the resource's sub-sector lists it among its neighbours (`FUN_0041e7c3` on `+0x30..+0x34`)
and the citizen's class allows its path kind (class slot 10, `BuildTileAllowanceTable`
0061e60c, into a 17-byte table read at the sub-sector's `+0x54`); tried, it is the spot when the
map has the tile and the citizen fits on it (`FUN_0062bfca(u, class, x, y, 1, x, y, 1, &point)`),
the point found and the tile's height (`RTSTile+0x10`) stored as the goal's spot (`+0x20..+0x28`);
a tried tile that does not fit is dropped. Every other tile is kept, in visiting order, and when
no tried tile fits they are tried in that order. `FUN_0062bfca` here is the free-spot test with
the tile as its own footprint (size 1, the squared flag): the first point of the tile's offset
table that every object listed on the tile leaves room at; it tests no terrain. The port:
`World::find_waiting_spot` and `World::fits_on` (`game::behavior::places`, through
`World::room_on`), keeping the point and the height (`Unit::spot`, saved since version 132).

What the spot's point is for **[sure]**: GetDestination (0060f76d) answers it, all three floats,
in waiting mode, and stores nothing at `+0x2c` there; the goal's raw point (slot 10, 00610545)
is the spot only when the goal holds no storage (`+0x40` clear), else the point its last other
mode stored, which the path's end snaps to when it lies on that tile. CheckPathReachesTarget
(00611065) measures the path's end against the spot within 1.0, the spot's height dropped when
the end's height is 0 (`DAT_00824e64`), as the port's waypoints' are; MoveToWaitingArea's entry
(00610bb6) compares the spot's distance from the resource's centre with the citizen's.

The candidate tiles are `FUN_00636734(resource)` **[sure]**: the ring around the resource's
footprint grown by one tile (`(x − 1, y − 1)`, size + 2, so the second ring), corners between
two walls left out, the corners listed first (`FUN_0041ddd5` inserts them at the start of the
side tiles, 006367da to 006367f2; the emulator's list for a gold mine in seed 20006 is so), which
decides between equally near tiles: the later in the list is taken; keeping the tiles on the map whose objects are all citizens or boats or let
the resource's owner pass (object slot 18 true and slot 22 false). The fallback takes the first
the citizen fits on, as above. CanUseThisTileAsWaitingArea (`FUN_0060fa29`) uses the same list:
the citizen within `d² ≤ 16` of the resource (`DistanceToUnit_00489d06` against
`DAT_00831b74`), standing on one of them, and fitting there.

### 6.4 Worker places (`FUN_00610e56`, `FUN_005f007a`) **[sure]**

The game keeps, per resource, the number of citizens holding a place on it, **every player's
together**: one map at `DAT_00918300+0x9a8` (`FUN_0052e5f7` reads, `FUN_0052e772` adds,
`FUN_0052e0aa` removes; all fifteen calls pass `0x918300` itself, never a player). So six citizens
of three players at a mine leave no place for a seventh (NeoEE's 0x06000005 waits so at tick 596
of hunt seed 30005). The port counted each player's apart until 2026-12-22. A citizen
holds at most one place (`u+0x1f8`). Places:

- A Farm: 1.
- Otherwise: 2 per tile along the sides of the footprint ring and 1 per corner tile
  (`FUN_00630c3b` → `FUN_00630b90`, `FUN_00631425` → `FUN_00631236` with 0), minus 1 per tile
  off the map and per object on a ring tile that is not a citizen or boat and does not let the
  citizen pass (object slot 18), capped at the game rule `DAT_00917bb8+0x278`. That offset is
  `28 × 22 + 0x10`: **`dbworld` row 22's integer, 6 in the user's install** **[sure]** (the
  same row the computer players' `FUN_0048c204` reads as gatherers per site). So a one-tile
  resource in the open has twelve ring places, capped at six.
- The side tiles come row by row (left of the footprint, then right), then column by column
  (above, then below). With 0, `FUN_00631236` leaves out a corner when both ring tiles beside
  it hold a wall (`FUN_006310f1`: some object with class `+0x612`) **[sure]**.

OpenPositionAvailable is true when that count is below the places. MoveToResource takes a
place on anything but an animal (and not when it had to retarget a blocked tree);
NotifyWaitingCitizen gives it up for anything but a tree or an animal, so a woodcutter keeps its
place while it walks to the drop site and back. A woodcutter's MoveToResource entry therefore
gives up and retakes the same place on every trip. `ClearGoalQueue` (005e9664),
`AdvanceGoalQueue` (005eae25), `Kill` (005ed43f, after entering Dying) and the gather command
give the place up too, and a loaded game takes every saved place again
(`ResolveReferences` 005e6024) **[sure]**. A goal pushed in place of another
(`PushUnitGoal_005f05bd`) does not **[sure: 005f007a's eleven callers]**: a citizen ordered to
patrol, to drop off with nothing to deliver, to a resource outside its zone, aboard a transport
or a building, or by smart farming, still counts on its resource until its queue next advances
or is cleared, so nobody takes its turn before then (`World::push_goal`). Until 2026-12-20 the
port gave the place up at the push.

Waking (`FUN_00630e9c`) **[sure]**: giving a place up on a resource still in the world
(`+0x2b`), by a citizen with an action other than WaitForOpenPosition, **draws once**
(`URandom::Generate`, rounded to nearest: 0 or 1). The units standing on the waiting tiles
(`FUN_00636734`, §6.3; `FUN_0063646b` collects each tile's objects in tile order, the newest
first, whatever they are: trees, buildings and the dead with the citizens) are
scrambled by that 0 or 1 (`FUN_0040cfc7`, `notes/computer_players.md` 5.6.1), and the first in
WaitForOpenPosition 4026 whose gather goal's resource is this one is set to MoveToResource and
entered. A patrol's point is on its tile's list at the place it was made, behind the units that came
after it, and moves the others' places (`World::points_on`): until 2026-12-22 the port put it first,
and woke the other of two farmers waiting beside a building of the town's hull (LAN games 422, 421
and 430). A resource used up is valid until the end of its tick: its deletion (0055f947, unit
slot 1 006178f3, 0061637d, 00628b8e) clears `+0x2b`, so the citizens who give their places on
it up later wake nobody and draw nothing (`World::resource_listed`; until 2026-12-20 the port
drew once for each). A citizen waits, then, only where it can be woken: on the second ring. A waiter can
still hold an older place (MoveToWaitingArea's entry gives it up, 00610c6a, but not for a tree or
without a waiting tile); entering MoveToResource it gives that one up, which wakes a citizen
waiting there, and so on (`World::wake_waiter`). A killed unit gives its place up last, after
the dying action's entry and its explosion (005ed66a), so the waking draws after theirs; a unit
given to another player wakes its waiter only when the old unit is killed, after the new one's
entry.

### 6.5 Farms

A Farm holds **one** farmer: OpenPositionAvailable gives a Farm one place (§6.4), so a second
farmer sent to a worked farm waits for it. Being a farmer (ImAFarmer, the gather goal's
resource is object 42) is what lets the waiter look elsewhere **[sure]**.

- **FindFarm** (`EEUGGather::EnterFindFarm` 0060fd4b) **[sure]**: the granaries next to the
  goal's farm are collected (`FindAdjacentGranaries_0062fb49`), and each is searched in turn
  (`FindFarmInRings_0062fc5f` with "free only") until one gives a farm. The step counter the
  searches advance is **one variable shared by all of them**, starting at 1, so a second
  granary is searched only from where the first one's search stopped; since the first search
  runs to the last step when it finds nothing, the later granaries are in practice never
  searched **[sure: read from the code; the consequence follows from it]**. The farm found
  goes to `AssignFarmGoal_00629ce5`.
- **The granaries next to a farm** (0062fb49) **[sure]**: with `s` the farm's footprint and
  `(x, y)` its anchor tile (`+0x1c/+0x20`), the tiles `(x + i·s, y + j·s)` for `i, j` in
  −1, 0, 1, column by column, the farm's own tile only when it is itself a granary; every
  object on those tiles (`FUN_0063646b`, tile order) that is a Granary (52) or Improved
  Granary (698) of the farm's owner is kept, duplicates included.
- **The search from a granary** (0062fc5f) **[sure]**: the last step is `max(g, 3)² − 1`,
  `g` the footprint of the class at `DAT_00941970` (object 52, the Granary; `FUN_00635ac6`),
  so 8. Step `k` names one tile, the granary's anchor plus a fixed offset (`FUN_00636c0e`):
  1 `(−2, 2)`, 2 `(0, 2)`, 3 `(2, 2)`, 4 `(−2, 0)`, 5 `(2, 0)`, 6 `(−2, −2)`, 7 `(0, −2)`,
  8 `(2, −2)`, anything else `(0, 0)`. These are the eight farm squares around a two-tile
  granary; despite the function's name there are no rings. The objects on the step's tile are
  walked in order; a complex unit that is a Farm with HP > 0 and the granary's owner is taken
  when "free only" is off, or when it is finished (`+0x340`) with no worker place held on it
  (`FUN_0052e5f7`), or unfinished with no builder counted (`site+0x274`). The first step with a
  find ends the search; the counter is left one past the last step searched.
- **The assignment** (00629ce5) **[sure]**: a farm unfinished, or below its maximum HP, gives a
  new `B` (not player-initiated) and MoveToRepairSite; anything else a new `G` on the farm with
  no storage (not player-initiated) and MoveToResource. Either replaces the goals; the action is
  set and entered.
- With none, FarmNotFound (always true) sends the citizen back to WaitForOpenPosition, whose
  ImAFarmer sends it to FindFarm again: a farmer with no free farm alternates between the two
  actions every evaluation, and each WaitForOpenPosition entry draws `URandom` once
  **[likely]**.
- **Gathering a farm** **[sure]**: a farm is never struck (§5.2); every action takes one food
  from its 300000. It never runs out in practice, so farms are not replanted when they empty:
  replanting is the player's Replant Farms order (`EEMReplantFarms`, `notes/command_panel.md`
  §3.8), which lays unpaid farms around a granary. Those are built by a farmer waiting at the
  granary (the search above takes unfinished farms nobody builds), or by the granary's builder
  (below), and paid at their first build action (§5.3).
- Placing a Granary (`EEMBuildUnit::Execute`) also queues nearby farms for the builders (§7.3):
  the same search with "free only", the counter carried from call to call, so it lists at most
  one farm a step, in step order.
- `EEMSmartFarmers` (004be8b4, message 0x8f: the granary's id at 5, a flag at 9 that `Execute`
  never reads) **[sure unless marked]**: the selection becomes a group of its citizens and
  fishing boats with hit points that take commands (`FUN_005de807`: unit class 6 or 22, `+0x335`);
  with a member at all, the free farms around the granary are listed once (`FindFarmInRings` with
  "free", the step carried from 1). Then each member in turn:
  - farming (its order goal an `EEUGGather` on object 42) a farm with granaries beside it
    (`FindAdjacentGranaries_0062fb49`): when this granary is among them and takes the member's
    load type (`BuildingAcceptsResource`), the member gives its place up and enters
    MoveToStorage (8009) under its own goal; otherwise its farm is assigned to it afresh
    (`AssignFarmGoal_00629ce5`);
  - anyone else re-sorts the list (`CompareUnitsForTargeting_004be721`, about the member's tile
    **[likely: the point's register is not shown]**: unfinished farms, `+0x340` clear, before
    finished; unpaid, `+0x338` clear, before paid; farther before nearer) and takes the last,
    the nearest finished, paid farm, through `AssignFarmGoal`; with none left, a member carrying
    a load the granary takes gets `EEUGGather(no resource, the granary)`, the player's, and
    MoveToStorage, and any other a location goal at the granary's anchor, the player's, and
    PrepareToMove.
  - Last, `EEPlayer` slot 35 with a member drawn by `FUN_005531c2`: the acknowledgement, a
    synchronized draw the port does not make, as for its other orders **[gap]**.

  `AssignFarmGoal`'s test reads `+0x340` as "finished", so that byte is the construction-done
  flag, not area effects **[likely: corrects `notes/units.md`'s guess]**. The port
  (`World::order_smart_farmers`, `behavior::farms`) takes the message per member: the first
  member's action lists the farms (`SmartFarms`, keyed by tick, player and granary, never saved:
  it lives within the tick), the others take from it; the library's insertion sort for so few
  keeps equals in order, and so does the port's. `EEMReplantFarms` (004bb625) lays unpaid farms
  around the selected granaries (`notes/command_panel.md` §3.8).

### 6.6 Computer players' settlements (`FUN_0048b367`) **[sure]**

When a computer player's citizen looks for a drop site and the AI allows it (several AI settings,
and Settlement 43 affordable): if the resource is farther than the AI's distance from the best
existing drop site, the citizen places a Settlement near the resource (wood needs a forest of at
least 5 tiles) and goes to build it (`B` pushed with keep, MoveToRepairSite). Human players never
do this. The tests in order are in `computer_players.md` 4.1.1; ported in
`game::computer::planting`.

### 6.7 Smart citizens: TaskSmartCitizen (`FUN_0060d36c`) **[sure unless marked]**

Entered after finishing a build with an empty build queue (Repaired), only for owners whose
player slot 29 (human) is true (`EnterAction` 0060c987):

| Finished site | Next task |
| --- | --- |
| Farm worked by nobody (`GetResourceWorkerCount_0052e5f7` is 0) | a new `G` on it (no storage, not the player's), MoveToResource |
| a Farm someone works, Granary / Improved Granary | (granaries only) deliver the load if accepted (`BuildingAcceptsResource` 005e911a, `DeliverResources` 0062f4d3); then `TendNextFarm` (`FUN_0060c52e`, below) |
| a wall piece (unit set 9, class `+0x612`) that is not a guard tower (class `+0x61e`: objects 47 and 461 to 466, set by `EEUnitClass::EEUnitClass` 0061c35b) | the nearest of the citizen's owner's repair sites (below) whose tile is under squared distance 100 from the citizen's tile, the first of equals (`EEPlayer::NearestRepairSite_00556490`), a new `B` for the site's owner, MoveToRepairSite |
| a building that is no drop site | `FindNearbyUnfinishedBuilding_0060c407`, below |
| a drop site | deliver the load if accepted; then, only if the build goal was player-initiated, `FindResourceNearDropSite_0060c634`, below |

**Repair sites** (`EEPlayer+0x8a4`: a unit vector with its own find, `+0x8ac` its first
element, saved with the player as unit ids) **[sure, read from the disassembly]**. Ghidra drops
the `this` of every call on it; the disassembly shows `lea ecx, [player+0x8a4]` or `[+0x8a8]` at
only these places: `AddRepairSite_005553f2` (append once, with a reference) is called by the
wall builder `EEBuildWall_00629ddb` (`EEMBuildWall::Execute` 004b420a) for each piece it lays as
a foundation (one hit point) that is a wall and not a guard tower, on the piece's owner (0062a031),
and by `EEPlayer::ReplaceUnitsInGroups` (00558fa5) for a replacement that is a wall and
unfinished; `RemoveRepairSite_00559fa6` (find and erase, the rest kept in order) is called by
`OnUnitGained` (00555ce7) for any wall, so a piece leaves when it is finished, and by
`OnUnitKilled` (0055c397) for a wall that dies unfinished; the player's constructor, destructor,
save and load are the rest. So the list holds the unfinished wall pieces laid by wall orders,
and a person's citizen who finishes one goes on to the nearest other within ten tiles. The port:
`game::repair_sites`; the computer players' wall laying (`computer::walls`, standing in for
`EEMBuildWall`) lists its pieces; a person's wall order is §7.6.

`IsDropSiteClass_00404aee`: object 194 always; otherwise the class must be a building (class
slot 21), not object 42 (Farm), 36 (Dock) or 65 (Navy Yard), and take a resource type
(`class+0x568`) from 1 to 6.

`TendNextFarm` (0060c52e): `FindAdjacentGranaries_0062fb49` on the finished building (itself
included when it is a granary); for each granary `FindFarmInRings_0062fc5f(granary, free, &step)`
is called until it finds nothing, with **one step counter from 1 for all granaries, never reset**,
so a second granary is searched only past the first's last step. The farms found are sorted by
`std::sort` (`FUN_0060db17`, MSVC 6's `_Sort_0`: insertion sort for up to 16, which is stable;
the counter lists at most eight farms for a two-tile granary) with `FUN_0060ba70`: `a` before
`b` when `a`'s corner is farther from the citizen's tile (squared, integers, `FUN_00409914`).
The last, the nearest, goes to `AssignFarmGoal_00629ce5`, which sets and enters its action.

`FindNearbyUnfinishedBuilding_0060c407`: the units around the finished site's corner tile as a
point, radius 4.0 (`DAT_008319e8`), through `FUN_00636262`: with a whole-tile point the
fraction test (0.25 to 0.75, strict) fails, so the tiles are `corner − 4 ..= corner + 3` each
way, and a unit counts when its own corner lies in them (`FUN_0046996e`, the map's cell lists,
each tile's list read last to first, then sorted and made unique when a unit wider than a tile
is among them, `FUN_00411bd1`). The first that is unfinished (`+0x340` clear), not the site,
with hit points, a building (class slot 21), paid (`+0x338`) and of the citizen's owner gets a
new `B` (not the player's), MoveToRepairSite.

`FindResourceNearDropSite_0060c634`: `FUN_005fef27(citizen, site, no model, 6 rings, kind 1,
set-aside list, no forest animals)`; when it finds nothing it is called once more, which draws
the ring shuffles again. While a resource is found: if it is neither a tree (class `+0x619`)
nor an animal of `dbanimals` (class `+0x5d0`, the animal record's index, 1000 for any other
class, from `EEAnimal::Find` 004cfad2) and its owner's worker count has reached `dbworld` row
22 (`GetRecord28_0059e3c5(…, 0x16)+0x10`, six), it is put on the set-aside list, which the
search skips, and the search is made again; otherwise it is taken. When nothing is found and the
set-aside list is not empty, the list is shuffled (`random_shuffle` 00478f04, one synchronized
draw per element after the first) and its first is taken. The taken resource gets a new `G`
with the drop site as storage (not the player's), MoveToWaitingArea 4023.

When nothing is assigned the action stays TaskSmartCitizen and SmartTaskNotAssigned → Idle.

The port (`game::behavior::smart`, `World::tend_next_farm`, `game::repair_sites`) does all
of this; it visits the units around the site in unit order rather than the cell lists' order
**[port]**. "An animal of `dbanimals`" is `Class::animal`, marked from the records
(`game::classes::mark_animals`); the port first read it as the forest animals' family or a sea
animal (unit class 27), which also takes objects 374 and 375, named by no record, whose workers
the original holds to six (`crates/game/tests/users_animals.rs`).

---

### 6.8 Approach points: where a citizen stands beside its target **[sure unless marked]**

Two routines pick the point a citizen walks to beside a resource, drop site or building, rather
than the target's tile. Ported in `crates/game/src/behavior/approach.rs`.

**The free tile** (`FindApproachPoint_005ff7ef`; `HasFreeApproachPoint_005ffe43` floors it),
asked by ResourceAccessible (4026) and the resource search (§6.1):

1. The candidates: when the head goal is a gather goal in resource mode whose resource is a Farm
   (object 42), that Farm's own tiles, x outer and y inner; otherwise the side tiles of the ring
   round the footprint (`EEGetSquareRing` 00630b90: left and right of each row, then below and
   above each column).
2. Dropped: tiles off the map, of the cliff class (9), or holding a blocking object
   (`TileHasBlockingUnit_005ffd43`: any object on the tile's list but a Farm or object 0xdf,
   of unit class other than 0, that is a simple object or not a foundation still to begin
   (slot 22). Other citizens count, so a citizen's own tile is never a free tile. So does a
   projectile, in flight or spent on the ground until its remains go **[sure: probed in NeoEE,
   live game q1, tick 11831; `World::projectiles_on`]**).
3. When the citizen has a goal that is not a gather goal, and the target's corner tile is water
   (class 1 or 10) or no tile is left, the list is replaced by the ring's corners with the wall
   test (`EEGetRingCorners` 00631236 clears its list first), dropped as above and, when the
   target is in water, also the water corners.
4. A build goal whose site is a wall (class `+0x612`) drops tiles that already hold a unit of the
   site's object id (goal `+0x4c`).
5. The tile nearest the citizen's tile by integer squared distance, the first on ties: its
   centre (`+0.5`). With none, the target's corner tile itself, which is why 005ffe43 compares
   the floored point with that corner.

**The ring's wall test** (`EEGetBlockRing` 00630c57, `EEGetRingCorners` 00631236): the corner
`(x−1, y+size)` is left out when `(x−1, y+size−1)` and `(x, size+1)` both hold walls; the second
tile's row is the footprint's size plus one, not `y+size`. The port keeps that row. A tile holds
a wall when a unit of its list has the wall flag (`BothTilesHoldWalls_006310f1`, `class+0x612`);
until 2026-12-12 the port took any building for one, so a corner between two houses was lost.

**The standing point** for a resource that cannot move (`FindResourceApproachPoint_0063286b`;
a resource whose stats record has a maximum speed above 0 goes to `FUN_0063234d`, eight points
round its position, `notes/combat.md` 2.1.2, ported in `game::behavior::moving_spot`) and for a drop site or building
(`FindSiteApproachPoint_00632a11`):

1. `FUN_0062c344`: the ring round the target with every corner (class slot 17; resources and
   buildings use the base `EEUnitClass::GetSurroundingTiles` 00620a1c, an Airport a longer ring,
   00601041), sorted with the library's `std::sort` (`SortByDistance_00639427`: insertion up to
   16 elements, else median-of-three partitions, the left part recursed and the right looped,
   a depth budget of the length halved each round and a heap sort once spent, then insertion)
   by `LessByDistance` (00628fea over `0060a845`: `(y − ty)² + (x − tx)²` from the unit's
   position to the tile's integer corner, on the x87 stack, stored to `f32`). Then the target's
   own corner tile goes in front when its class is not a path obstacle (`+0x606`) or narrower
   than 0.6 (`DAT_008257cc`), is not a tree (`+0x619`) and is not a Farm.
2. For a resource only: a stable sort puts the tiles of the citizen's region first
   (`FUN_0063a54b` with `FUN_00629086`, regions by `GetRegionAtPoint_00425f16`'s `+0x7a`), and
   unless the citizen is a fishing boat (unit class 22), tiles whose path area's group differs
   from the citizen's tile's are dropped (`GetAreaBodyId_00425f9f` with kind `2 − (class
   +0x5d4 & 4 ? 1 : 0)`: `+0x84` for the classes with bit 2, `+0x86` for the rest).
3. `HasUsableApproachTile_0062c697`: the first tile the unit may stand on
   (`IsTilePassableForUnit_0062c7c8`), whose area is none, or the target's adjacent land area
   (`FindAdjacentLandArea_00620b3a`, only for a complex target: walking the target's ring from
   the end, the first land, non-cliff tile of the unit's own area; the area of the last tile
   looked at), or touches it for a class with bit 2; that has room (below); and from which the
   target's tile is not behind a wall (`IsLineOfFireClearToLocation_00637d65` true rejects, the
   flag being clear in both callers; **not ported**).
4. Room on a tile (`FUN_0062bfca`): the mover's radius `r` (class `+0x474`, at most 1 for the
   table) picks a row of `FUN_0062a886` by the tile's place `(dx, dy)` from the target's corner:
   a start inside the tile, a step and a count (`floor(1/r)`, one, or for the default row the
   truncated `1/r` squared). Each point is tried in turn; it has room when every object on the
   tile's list passes: a Farm always; a "wide" object (no hit points, a building, radius ≥ 1.5,
   the mover itself, or neither blocking nor a path obstacle) unless it is a tree, or (not the
   mover) it does not let the mover pass (slot 18), is a complex foundation still to begin, or is
   object 0xf0; any other when `0.1·r + d² ≥ ((r_o + r)/2)²` (`r_o` 1 for a tree). With no
   object on the tile, a point a member of the mover's active group has claimed is refused
   (`FUN_005df185`; **not ported**, the port keeps no group claims). The next point: along the
   step while `y + step_y ≤ 1`, the x restarting and y taking `step_x` when x passes 1; else y
   back to its start and x moved by `step_y`; both wrapped into the tile. Both sums are compared
   with 1 before they are stored (`fcom` at 0062c244 and 0062c268), so a mover of radius 0.4
   tries 0.2 and 0.6 and never the tile's far edge, which 0.6 + 0.4 would round to.

**A carcass whose graphic is gone.** The points round a resource that can move, the gather reach
(00631634, 00631777) and the facing (005f0b9c) take a dead target's `attack` tag point only when
its graphic has its base model (`+0x26c`), else its position. A queued gather may name an animal
long deleted. Its class gave a media reference back with each deletion (0061637d, 0055c0a2,
00628285), and the last one releases the graphic, which clears `+0x26c` (`FUN_004d343b`, 004d35bd):
from then on the citizen goes to where the animal stood, until a new unit of a class that shows
the graphic loads it again. Seen in NeoEE by a probe of 006323ff and 00632459 (party game 8001,
tick 34,047; the paths parted at 34,130). Ported: `World::graphic_of`, which has no graphic for a
deleted unit when `World::graphic_held` says it is gone.

**Who asks.** `EEUGGather::GetDestination` (0060f76d), by mode: waiting, the spot; resource,
a Farm's tile nearest the granary it delivers to (Granary 52 or Improved Granary 698, by its
anchor tile) or else the citizen (the footprint sorted by integer squared distance,
`FUN_00611a76`), plus 0.5; another resource, the standing point, a tree (resource type 3) or a
moving resource with none being pushed on a list and replaced by `FindNewResource_005ff50c`
with that list; storage, the standing point, a drop site with none replaced by
`FindDropSite_005ff597(u, 1)`; no storage, the citizen's tile corner. A static non-tree
resource with no point, or no new resource, leaves the caller's point. The point is kept at
goal `+0x2c..+0x34` and claimed for the unit's active group. The goal is made standing on its point
(`EEUGGather::EEUGGather` 0060f6a4: both `+0x20` and `+0x2c` the centre of its resource's tile,
else its storage's, at the ground's height), so a goal that waits behind another, or was pushed
back by an attack, keeps its own standing point, and a waiting goal with a storage (slot 10,
00610545) answers that one when it comes up, not the point the goal before it stood at. The port
keeps it beside each waiting goal (`goal_queues::Standing`, save version 283) and the head's as
the unit's `approach`; the height the goal was made with is not kept **[gap]**. `EEUGBuildRepair::GetDestination`
(0060bec0): the site's standing point, else the site's position.

**The storage tests.** StorageInRange (4010, `0061137e`): `d²(unit, storage) ≤ r² × √2`, `r`
the storage's inner radius, the square taken before the scaling. The path test
(`FUN_006113bd`, from `CheckPathReachesTarget_00611065`): `d²(storage, last point) ≤ (r × √2)²`.
Both on the x87 stack, `√2` the `f32` at `DAT_0082c5bc`.

**[port]** The port walks to tile centres, so its path's last point is the standing point only
when the search ends on that point's tile; the resource reach of a path (`FUN_00631777`) is still
tested by adjacency (`crate::behavior::reach`).

## 7. Orders

All of them dispatch through `EEActiveGroup` and `FUN_005dd463`; members without
"accepts commands" (`u+0x335`) are skipped. Every command ends by drawing `FUN_005531c2(0,
members − 1)` and passing that member to the player's slot 35 **[guess: the acknowledgement
voice]**: a **synchronized draw on every command**.

### 7.1 Gather (`EEMGatherResource::Execute` 004b6cbe, group action 4004) **[sure]**

**A refused member leaves the walk crooked** **[sure, disassembled; seen in NeoEE, hunt seed
81006]**. `DispatchGoal` counts the group once and reads member 0, 1, 2 and so on with no look at
the vector's end (0055d81b), while a member refused at once enters Idle and leaves the group. So
the member after it is passed over and keeps its old goal, and the last turns go to the last unit
again: five citizens a to e sent to a full bush take the order as a, c, e, e, e. Every branch
walks so (attack, gather, drop-off, explore, heal, patrol, attack ground); the port's walk is
`crate::dispatch_walk`.

Requires a resource with amount > 0. The group goal is `EEUGGather(resource, no storage,
player-initiated = 1)`. Per member (`FUN_005dd463`, group action 0xfa4):

- Not in the resource's zone: a location goal on the resource's tile (player-initiated,
  no-engage) replaces the queue (appended when shift-queued onto a goal), **PrepareToMove**
  (`World::gather_outside_zone`, `notes/movement.md` 2.1.4).
- Already gathering that resource: nothing.
- Otherwise (shift with a goal: append a clone instead): give up the worker place unless the
  old resource is a tree or animal, a clone of the goal replaces the queue, **MoveToWaitingArea**
  is entered.

### 7.2 Drop off at a building (group action 4011, same dispatcher) **[sure]**

A member carrying something the building accepts keeps (or gets a clone of) its gather goal
with that building as storage and enters **MoveToStorage**; one with nothing to deliver walks
there (location goal, PrepareToMove).
The walk's tile is the building's footprint tile nearest the member
(`NearestFootprintTile_0061680d`), its whole coordinates the goal's point (`FUN_00614ce6`); the
carrier keeps its own gather goal with the building as storage (`FUN_0061135d`) after giving up
its worker place (`FUN_005f007a(0)`), or takes the group's copy. Changing the storage or the resource
in place leaves `+0x04` (slot 18, §2.1) as the last path set it, so a citizen whose path fell
short and who is then told to drop off goes Idle on its next turn (party 8204, tick 18,705). The message is
`EEMDropoffResource` (0x61, `Execute` 004b586f), the right click's on one's own drop site
(`notes/interface.md` 7.3). The port: `game::behavior::dropoff` (`Action::DropOff`, its wire and
save tags, the original's 0x61 both ways) **[sure]**.

### 7.3 Build (`EEMBuildUnit::Execute` 004b3d85) and repair (`EEMRepairUnit::Execute` 004bb27c) **[likely]**

Both go through the citizen's **build queue**, not straight into a goal:

- Without shift, `FUN_005e8a3b(site)` **[sure]**: when `head` is a build goal its site is
  pushed onto the **front** of the queue; then auto-waypoint goals are skipped, goal queue 0 is
  advanced (`AdvanceGoalQueue(0)`), and the citizen is set to Idle and its entry run (which
  advances the goal queue a second time, `notes/actions.md` §3.2); then the new site is taken
  out of the queue if it was there and pushed onto the front. So the queue reads: new site,
  the site the citizen was on, then the rest. Idle's first transition, BuildingInBuildQueue,
  then pops it into a player-initiated `B` and MoveToRepairSite on the next evaluation. The
  repair order sets Idle and runs its entry once more after the call.
- With shift, `FUN_005e8b19(site)` appends it (if absent); for EEMBuildUnit a member whose
  `head` is not a build goal is also set Idle.
- A Granary also collects the nearby farms (`FUN_0062fc5f` repeatedly), sorts them from the tile
  of the builders' leader (`StdSort_004c1114`, 004b3f89: finished farms first, then paid ones,
  then the nearest, `World::sort_granary_farms`) **[sure]** and appends farm `i` to
  member `i`'s queue; with more members than farms each extra member gets a random farm
  (`FUN_005531c2(0, farms − 1)`, **a draw per extra member**).
- Placement, payment and the 1-HP foundation are as in `notes/economy.md` §3.1.
- **Emptying the queue** **[sure]**: `FUN_005e95d2` releases every entry. It is called by the
  move order (`EEMPathTo::Execute`, for every member, through `FUN_005dd27c`), the stop order
  (`EEMStopActiveGroup::Execute`), a change of owner (`ChangeUnitOwner_00638670`),
  `EEComplexUnit::ResetToIdle_005f0c73` and the end of a Time Warp. Gathering and attacking do
  not empty it, so a citizen sent to gather keeps its queued sites and returns to them the next
  time it goes Idle **[likely: follows from the callers; not watched in the game]**.
- **The build goal's hooks** (`EEUGBuildRepair::EnterAction` 0060c987,
  `EvaluateCondition` 0060d4fd) **[sure]** are as §3.2 and §4.2 give them. The entry hook
  routes RepairBuilding 4002, WaitForBuildSiteToClear 4012, ConvertToLocationGoal 4019,
  TaskSmartCitizen 4028 (owner slot 29 only), InsufficientResources 4030 and
  ChangeTargetForSpecialRepair 4031, and in MoveToRepairSite 8017 only clears physics action
  `+0x264`. InsufficientResources' entry (0060ca22) only flashes a minimap message for the
  owner (string 10042 for a build, 31810 for a repair) and changes nothing the simulation
  reads.

#### In the port

`crates/game/src/behavior/builds.rs` keeps the queue on the unit (`Unit::builds`, eight sites,
and the rest in the world's `game::build_spill`; the original's deque is unbounded) and saves and
checksums it. Build and repair
orders put the site first and send the citizen Idle; the queue is emptied by move and stop
orders and a change of owner. A person's build order (`game::build_order`) carries Shift, which
appends the site, and lists the granary's farms with a draw for each member past them. The build
goal's conditions answer BuildingDestroyed, BuildingRepaired, BuildSiteVisible,
BuildingNotPaidFor (the site's paid flag, `Unit::unpaid`), GoalIsBuild (with
the repair flag kept in the goal), CannotAffordRepair, GoalIsRepairSite, BuildQueueEmpty,
BuildingInBuildQueue and SmartTaskNotAssigned; TaskSmartCitizen's entry (0060d36c) is
`game::behavior::smart`. The site tests are ported too: BuildSiteClear and BuildSiteValid
(0060ced6, 0060d12a) in `game::behavior::clearing`, RepairSiteInRange (0060bc54) in
`game::behavior::reach`, and RepairIsSpecialUnit (0060c927), a gate's door that is not closed, in
`game::chains`.
RepairBuilding's entry faces the site, delivers an accepted load to a finished site, and arms
the countdown (1000 ms for a finished site), so the first action lands one period after it.
`crates/game/src/behavior/farms.rs` ports §6.5's search, with a granary's anchor read as its
footprint's corner as the replant reads it **[likely]** and a farm's builders read as the units
working on it now.

### 7.4 What a build looks like

Idle → (BuildingInBuildQueue) MoveToRepairSite → PrepareToMove → walk; at each waypoint
`allof(GoalIsRepairSite, NextWaypointRetrieved)` → CheckBuildSiteVisibility: once within LOS,
CheckBuildSiteValidity; a valid site → Advance (keep walking). At the path end, ReacquireGoal →
GoalIsRepairSite → CheckRepairSiteAccessibility → in range and valid → WaitForBuildSiteToClear
→ BuildSiteClear → RepairBuilding, which works until Repaired (empty queue → TaskSmartCitizen)
or Done (Idle, which takes the next queued site). An invalid site sends a human's citizen to
ConvertToLocationGoal (the foundation is cancelled and refunded if not begun, and the citizen
walks to where it was) and a computer's to wait for it to clear.

On a long walk the head goal is an auto waypoint and the build goal the order behind it.
GoalIsRepairSite reads the order, so the site is looked for at every point of the path; and as
BuildSiteVisible is the build goal's hook, its answer for an order behind waypoints is the 2 that
drops them (`notes/actions.md` 4): the builder makes straight for a site as soon as it sees it.

### 7.5 What a gathering trip looks like (a tree)

MoveToWaitingArea (nothing) → MoveToResource (take a worker place) → out of range → PrepareToMove
→ walk; at a waypoint in range → GatherResource: every period one wood, 15 times (carry 15) →
ResourceCapacityFilled → NotifyWaitingCitizen → (storage absent: StorageDestroyed) FindNewStorage
→ StorageFound → MoveToStorage → walk → in range → AddResourceToStorage (credit) →
ResourceCapacityEmpty → CheckPreviousResource → tree not depleted → MoveToWaitingArea → … A felled
tree that runs out leads through ResourceDepleted to FindNewResource and the ring search (§6.1).

### 7.6 A wall (`EEMBuildWall::Execute` 004b420a, message 0x59) **[sure, read from the disassembly]**

The person's wall placement (UI mode 6, `EEUIBuildWall`) sends it after its second click
(`QueueBuildWallMessage_00401934`, only when the local player can pay for one piece: slot 21
with the class's tech, 0x20, 1, 1, 3, 0; `EEMBuildWall::EEMBuildWall_00401a8e`): the start and
end points (`+0x10`, `+0x18`, two `f32` each), the wall tech (`+0x20`) and the player
(`+0x24`). `Execute`, on that player:

1. Nothing when its selection (`+0x9bc`) has no leader (`GetGroupLeader_004039d7`).
2. A new active group of the player's (`EEActiveGroup::EEActiveGroup` 005db37c, 0xb8 bytes),
   built from the selection with no kind (`BuildFromSelection_005dd18b(selection, 0, 0)`: the
   selection sorted first when dirty (005f95d3, `notes/movement.md` 4.1.5), then each selected
   unit in the world, `+0x2b`, with hit points, in order; each leaves the group it was in),
   pushed on the player's groups (`+0x844`), then `KeepOnlyWorkerUnitsInGroup_005de807`:
   it keeps members that take commands (`+0x335`), have hit points and are of unit class 6 or
   22. With no leader left, nothing more.
3. The class: `GetTechTreeNode_004019a1` on the player's tree (`+0x9d4`) with the tech, the
   node's `+8` then `+0x6c`, the class table `DAT_009418a0`. Then `EEBuildWall_00629ddb(start,
   end, class, player, 1, 0, &pieces)`: the points truncated to tiles (`_ftol` in
   `FUN_006357bf`), and with the fifth argument set each tile first asks slot 21 (the class's
   tech `+0x4e0`, 0x20, 1, 1, 3, 0) and only then the placement test
   (`CanPlaceBuilding_00638d2a`, its last flag 0, so a tile the player has not explored
   is refused); a piece is made as a foundation (class slot
   12, `+0x30`, with the flag), shaped (`EEShapeWall` 00638628), given one hit point
   (`SetHitPoints_00616f30(1)`), remembered by its owner when the tile's counter for it is 1
   (`CreateDoppelgangerForUnit_0040e70f`: unseen), paid for (slot 45 `+0xb4`, the tech's node,
   0x20, 1.0), put on the owner's repair sites when a wall and no guard tower
   (`AddRepairSite_005553f2`), its paid flag (`+0x338`) set, and appended to `pieces`. A tile
   the player cannot pay for, or the test refuses, reshapes a standing piece as in the editor
   (`notes/scenario-editor.md` 3.6).
4. With members: one drawn (`FUN_005531c2(0, n − 1)`, synchronized) and passed to the player's
   slot 35 (`+0x8c`), the acknowledgement.
5. With pieces: `FUN_00629859(group, &pieces)` shares them. With `n` pieces and `m` members the
   step is `⌈(n − 2) / (m − 1)⌉` for two members or more (`fild`/`fidiv`, stored as `f32`,
   `fistp`, then one more while below the quotient), else 0. Member 0 takes piece 0, the last
   member piece `n − 1`, each other the running sum of the steps (back to 0 at `n`). While some
   piece has no member (`EEHasZeroCount` 00629829), each member in turn takes one more: member
   0 the next, the last the one before, each other its last plus its count so far when that is
   even, minus it when odd; below 0 adds `n`, at or past `n` takes `n` away once. Each take is
   `AppendToBuildQueue_005e8b19` (a piece already queued is skipped), and a member whose head
   goal (`+0x1f0`) is not of type 4 goes into a `std::map` by id. Last, in id order, each such
   member runs `AdvanceGoalQueue(0)`, `SetAction(5000)` and its class's entry (slot 29), so
   Idle's BuildingInBuildQueue takes its queue; a member already building, or with no goal,
   carries on and reaches its queue when it next goes Idle.

So a wall's pieces are not ordered by build orders at all: each citizen's queue holds its share,
and every piece goes on the repair sites, where TaskSmartCitizen (§6.7) finds the rest. The port:
`game::wall_orders` (the order, the share), `World::build_wall_as` in `game::wall_lines` (the
foundation path), `Action::BuildWall` (one per selected unit, first and last marked, the last
running it), `lockstep::original_orders` and `original_encode` (0x59 read and written with the
selection), and the app's wall placement (`main::wall_click`). The original's queue has no
bound; the port keeps eight sites in the unit and the rest in a shared pool
(`game::build_spill`) **[port]**. Checked 2026-11-28 against `AppendToBuildQueue` (005e8b19),
`PutSiteFirstInBuildQueue` (005e8a3b), `PopBuildQueue` (005ede39) and `ClearBuildTargets`
(005e95d2): each unit's sites, its own then its entries in the pool, stay one sequence in the
deque's order through every operation, so sites are taken as the original takes them; only a
full pool (twice the longest wall's pieces) would lose one. A site may wait twice: putting one
first pushes the current goal's site without looking at the queue, so a site queued with Shift
while it is built, then ordered again without, is there twice. Each removal takes the first copy,
and a pop takes a killed site until the tick's end deletes it (`+0x2b`).

A computer player's wall manager executes the same message on the citizens it picks
(`BuildWallLine` 00497c3f, `notes/computer_players.md` 3.3.1), and sorts them the same way: a
woman (class 480, the smaller scale) starts at the line's first piece before a man (class 32)
picked ahead of her, as NeoEE does (seed 20002 of `cargo oracle hunt`, tick 2442). The points
need not lie on the map: the wall builder lists the whole line and the placement test refuses
its tiles off the map (and the edge tiles, whose neighbours are off it), so only the tiles on
it are laid.

---

## 8. Random draws and side effects

Synchronized draws (`URandom`, directly or through `FUN_005531c2`) the citizen machine makes,
beyond those in `notes/actions.md` (Idle entry, ObstacleDetected, RunFromAttacker) **[sure]**:

| Where | Draws |
| --- | --- |
| WaitForOpenPosition entry | 1 (idle animation), unless it went Idle or the resource is fish |
| FleeDanger entry, player slot 0 | 1 (distance 1–2) |
| Every tree gather action (`FUN_00617841`), when the forest region's timer (`region+0x7c`) has expired and the region has more than one tree | 2 (`[0,2]` and `[1,2]` for citizens and boats), then for each object `FUN_0042c935` places, up to 11 attempts of 2 draws, then 1 for the next time `clock + [125000, 275000]` ms. The objects are created through `DAT_00941dbc` and flagged `+0x344` **[guess: ambient birds startled from the forest]** |
| Every command (§7) | 1 (the acknowledging member) |
| Giving up a worker place on a resource still in the world, not from WaitForOpenPosition (§6.4) | 1 (which waiter wakes) |
| Every ring of a resource search (§6.1), FindNewResource and the fish case of WaitForOpenPosition | one per ring tile after the first |
| EEMBuildUnit of a Granary | 1 per member beyond the number of farms |

Conditions with side effects (run whenever evaluated, even when their transition does not fire):
BuildingInBuildQueue (pops the build queue, replaces `head`, sets the action), BuildingRepaired
(completes the building, uncounts the builder, starts a mining building), BuildSiteClear (asks
units to move off), ResourceInRange (turns to face the resource). Entries that change action
themselves (MoveToWaitingArea, WaitForOpenPosition, FindFarm, MoveToStorage, TaskSmartCitizen,
FleeDanger) run another entry inside the first. GetDestination (path planning in PrepareToMove)
can replace the goal's resource or storage (§2.1).

---

## 9. Compared with `notes/economy.md` and the port

`notes/economy.md` describes the original. This table was written against the port's first,
simplified gatherer and builder (`Order::Gather` and `Order::Build` in `crates/game/src/units.rs`),
which units without a unit script ran. Since 2026-12-14 that path is gone: every gatherer and
builder runs its script (`behavior::citizens`, `behavior::builds`, `behavior::dropoff`), so its
"Port now" column records history where the scripted port has since followed the original.
Differences found:

| Topic | Original (this note) | `notes/economy.md` | Port now |
| --- | --- | --- | --- |
| Gather goal type | type 6; type 4 is build/repair | — (`notes/actions.md` §1.1 guessed 4) | — |
| Mining garrison bonus distance | squared distance from the **building** to the last resource ≤ 20, so about 4.5 tiles (`FUN_00489d06` has no square root) | "within 20 tiles" | modeled: `Unit::last_gathered`, set by every take and cleared by death, measured from the building for mined loads and farm food alike |
| Food slot | forage bushes slot 5, animals and fish slot 4, Farms slot 6 (§5.2) | open question | slot 5 for every food when the class has it (Citizen: 5200 ms for farms and animals too) |
| Variant gather factor | ×1.66 in Standard (stone exempt) | same | not applied (`gather_milliseconds` from dbobjects) |
| Hunting | the citizen attacks the animal through an attack goal and InitialAttackState, then gathers the carcass; the per-action strike only covers what is left | first gather action strikes | strikes inside the gather action |
| Trees | a tree is a simple unit; the first action strikes it while it has HP, later ones take wood | same | same |
| Mixed loads | thrown away on MoveToResource to another type; a granary that does not accept the load also clears it; GatherResource's entry (0061029e) only retypes it | — | as the original in the citizen's script (`behavior::places`, `behavior::citizens` start_gathering) |
| Drop-site choice | nearest finished accepting building in the owner's list, ties to the earlier; farms prefer an adjacent granary within √20; old storage kept on ties | nearest accepting building | nearest accepting non-foundation building; no farm/granary rule |
| Drop-off range | `d ≤ inner radius × √2` from the building's position | — | `d ≤ size/2 + 1 + outer radii` |
| Gather range | `0.71·(0.071 + R + r)`, trees with R = 1; Farms by standing on them | — | 1 tile + outer radii |
| After a drop-off | back to the same resource; when it runs out, ring search up to `round(LOS×5)` tiles around it, like kind only, +400 across regions | — | the ring search with its shuffles; no zones or regions |
| Worker places | per-resource limits (ring tiles, game cap, 1 for farms), waiting spots and a queue of waiters | — | ported (`behavior::places`); the waiting spot is the point `FUN_0062bfca` fits the citizen at, with its tile's height |
| Fleeing | hit while idle or gathering → FleeDanger (drops the gather goal) | — | none |
| Build progress | as economy.md, plus the second-action correction `2a − a_first` | correction unread | no correction |
| Builder count `n` | counted once per goal on its first action (`site+0x274`), uncounted on completion only (a builder that leaves early stays counted) **[likely]** | builders on the site | live count of units ordered to build the site |
| Construction start / completion | foundation "begins" at 2 HP (Wonder message, unit slot 25); completion happens in BuildingRepaired | completion in `virtual_29` | the foundation flag clears when HP reaches max |
| Farm payment | on the first action at 1 HP | same | at placement (stated as an assumption) |
| First build action | one full work period after RepairBuilding's entry | same | same |
| Repair | 1000 ms period, pays `a/max` of the cost per action, stops when unaffordable | per-action cost | not modeled |
| Orders | build/repair through the citizen build queue and Idle; smart tasking after a build | §3.1 step 3 | through the build queue (one member, no Shift); no smart tasking |
| Farm search | a waiting farmer searches the eight farm squares of the first granary next to its farm for a free farm (§6.5) | — | ported (`behavior::farms`) |
| Farms struck | never: every action takes food | — | never (it struck a farm's hit points before) |

---

## 10. Gaps

- `EEUGGather` slot 18's caller (when `+0x04` is computed) and `FUN_00631777` (path end reaches
  the resource).
- The limit `FUN_0059e3c5(…, 0x16)` used by smart tasking. (The worker cap is `dbworld` row
  22, §6.4.)
- The line-of-fire rejection of a standing tile
  (`IsLineOfFireClearToLocation_00637d65`, ported as `game::line_of_fire`, not yet asked by
  the approach code), §6.8.
- The word behind `ResourceAccessible`'s `[res+0x14]+4`; class flag `+0x61e`;
  `FUN_00404aee` (drop-site class test); `DAT_00918ea0`; the flag `player+0x9e4` that lets a
  citizen gather another owner's living resource.
- `FUN_006055bb`'s use of `FUN_005ef9ff` for citizens; what `FUN_0042c935` creates.
- What `+0x1c/+0x20` holds for a building of more than one tile (anchor corner or the tile of
  its centre): the farm squares (§6.5) and the replant both start from it.
- Whether a building can complete with no builder (`SetConstructionFinished_005eff65` does set
  `+0x340`, read since) (from `EEUCBuilding::UpdateUnit`).

## 11. The port compared, function by function (sweep of 2026-12-21)

Read against the machine code or the decompilation. "Different" rows are fixed, each in its own
commit with a test. A row says what was compared, not that the original was run.

| Address | Port | Verdict | Evidence |
| --- | --- | --- | --- |
| 0060fdca FindNewStorage, 0061029e FindStorage | `citizens.rs` `storage_for`, `set_gather` | different | `SetStorage(0)` comes first, so with no drop site the goal is left with none; the port kept the old one |
| 00610e56 places held, 00636734 waiting tiles | `places.rs` `obstacles`, `waiting_tiles` | different | Both read the tiles' live lists through unit slot 18; the mover is the resource's complex part, and an unbegun foundation refuses a waiter; places are counted unsigned (0061102e `jb`) |
| 006106f9 for a woken waiter, 005f007a | `places.rs` `wake_waiter` | different | The entry writes physics Walk |
| 005f3487 foundation not begun | `approach.rs` | different | Reads the byte `+0x345`, not 1 hit point |
| 00611946 WaitForOpenPosition | `physics.rs` `waits_at_fish` | different | At a lone fish (object 315) it writes no physics |
| 0062fb49 adjacent granaries | `farms.rs` `object_on` | different | No test of life: a dead granary still listed counts |
| 0060bd19, 0060be48 BuildingRepaired | `citizens.rs` `finish_site` | different | Yes only when the goal is the head goal (`+0x1f0`), so a builder on auto waypoints walks on |
| 0062f4d3 DeliverResources | `citizens.rs` `credit_load`, `deliver_to` | different | 0062f6de: the building's owner is paid, not the citizen's |
| 006105ab, 00610bb6, 00610a3d, 00610e1a, 0060fd4b, 0060fcb8 | `citizens.rs`, `diversion.rs`, `forests.rs` | same | Each action's entry on a gather goal, by its switch |
| 005fef27, 005ff50c, 005fee64, 00616255 | `search.rs` | same | The next resource |
| 005ff597 | `drop_sites.rs` | same | |
| 006111be, 00611065, 0061137e, 0060bc54 | `reach.rs` | same | |
| 005ffd95, 00611801, 0061724d, 0061624b | `citizens.rs` | same | The work timer and one gather action |
| 00617841, 0042c935, 0041da0d | `forests.rs` | same | A felled tree and what replaces it, by reading; lan13's tick 3833 is not confirmed by a recording |
| 0060c987, 0060cb04, 0060dab4, 0060c129, 0060d7a5, 0060bf56, 0060d4fd | `citizens.rs`, `units.rs` | same | Build and repair, a negative step too (section 5.3) |
| 0060ced6, 0060d12a, 0062e5d2, 00629759, 006297c1, 0063892e | `clearing.rs` | same | |
| 0060d36c, 0060c634, 0060c407, 00556490 | `smart.rs`, `repair_sites.rs` | same | |
| 005ffb75, 005fec13, 00611420 | `conditions.rs`, `citizens.rs` | same | |
| 0062fc5f, 00636c0e, 00629ce5, 0060c52e, 004be8b4, 004be721, 0060ba70 | `farms.rs` | same | The squares, the shared step, both sorts; a finished farm is always paid (005eff65), so the extra rank never decides |
| 0055be2c, 00556ed1 PayCost | `citizens.rs` `pay_unchecked`, `pay_for_farm` | same | No floor; the one-resource branch only when affordable |
| 00624df8, 005ef9ff, 006055bb, 005e94c1 | `units.rs` `count_down_production`, `start_next_production`, `rally.rs` | same | Order, retries of 1000 and 5000 ms, the draw at 0.5, the refund without the item under way |
| 00614484, 005e8830, 00614615, 00613b1a, 006136fc | `garrison.rs`, `behavior/garrisons.rs` | same | Delivery before the count is asked; refusal enters Idle |
| 0062f192, 0062f2e5, 006147b0 | `chains.rs` `replaced_health`, `garrison.rs` `upgrade_garrison` | different | The new health is stored as an `f32` before `fistp` (0062f1c8, 0062f1e7), so a half goes to the even number |
| 006637b3, 00664e0b, 006636ad, 00663677, 00664b52, 00664a89 | `areas.rs` | same | Healing around buildings |
| 00664214, 006643a1, 006645b5 | `building_morale.rs` | same | Houses counted by footprint corner |
| 005549d1, 00555ce7, 0055c397 | `units.rs`, `town_list.rs` | same | Population, a fortress's occupants out of it (00601e04, 00601e22), and the citizen producers' toggles |
| 005bc4b6, 005bf335 the tree's slot 4 over the node's slot 6 | `units.rs` `research_class_tech`, `research.rs` `finish_research` | different | A disabled tech, one of kind 3 or 5, or one not available in the tree asked answers 9: nothing researched or counted |
| 005bde0f, 005bd9b8, 005bd685, 005bc417 | `research.rs` | same | An epoch's own research, the counter toward the next, the halved time |
| 005ba67e, attributes 1 to 6, 9 to 11, 16 to 21 | `research.rs` `change_stat` | same | An unfinished building keeps its hit points; units waiting for the tick's end are rescaled too |
| 005ba072, 005ba59d, 005baedd | `research.rs` `apply_effect` | same | Effects run in the event's order; a free research goes through the node's slot 6; a conversion leaves out the dead and a chain's later parts |
| 006022e3 a gate's head | `chains.rs` `build_gate` | different | The product stored before `fistp` (006027c4) |
| 005f1463 a new graphic's frame (005ba0d2 kind 6) | `media.rs` `keep_place` | different | The share stays on the stack, the product is stored (005f14df) |
| 00638c1b, 00638cbf hit points of a Wonder, a civilization or a variant | `wonders.rs` `apply_hit_points` | different | Both sums stored before `fistp` (00638c84, 00638d10) |
| 00521acb a pick's cost | `civilization_record.rs` `base_cost` | different | The product stored (00521af6) |
| 005ba67e attribute 4, 005b80ff, 00669b64, 0055c0e0 | `research.rs` `replace_class`, `attributes.rs` `class_sight` | different | The sight loops walk the player's list (`+0x450`), which lacks a unit made this tick |
| 005ba67e attribute 38, 005c52e3, 005c5737, 005c5879, 005c53a4 | `research.rs` `tribute_tax`, the app's `tributes.rs` | different | The person pays a tribute tax |
| 005ba67e's other attributes, 005ba0d2 kinds 8, 9, 10, 19 | `research.rs` `change_stat`, `apply_effect` | same | 39 sets a flag nothing reads |
| 004b6cbe, 005dd463's 0xfa4 gather order | `selection_orders.rs`, `dispatch_goal.rs`, `air_dispatch.rs` | same | A second click on one resource does nothing; a tree or animal keeps its place at the order |

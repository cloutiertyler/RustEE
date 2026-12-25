# Garrisons

How citizens garrison in buildings, read from `Empire Earth.exe`. Addresses are functions or
data in that build. Tags: **[sure]** read in code and data, **[likely]** read but one step
inferred, **[guess]**, **[gap]** not found.

## 0. The model in one paragraph

A garrison is not a container of units. It is an **upgrade counter**. A building with
`garrison_capacity` (dbobjects `0x338`, class `+0x550`) above zero accepts citizens. Each one
that enters is **killed on the spot** (removed from the map, then unit slot 24 Kill without an
animation) and its population is added to two integers on the building. When the count reaches
capacity, the building **replaces itself with the next building in its line** (Settlement →
Town Center → Capitol, Granary → Improved Granary), and the new building inherits the count.
Nobody ever comes out: there is no unload, no ejection, no healing and no extra arrows **[sure
for every reader of the count listed in §5]**.

## 1. Data **[sure]**

| dbobjects | Class | Meaning |
| --- | --- | --- |
| `0x338` garrison_capacity | `+0x550` | room, in population units |
| `0x33c` (new) | `+0x5b0` | starting count (`FUN_005ecd26`): the previous tier's capacity |
| `0x340` (new) | `+0x4e4` | upgrade tech id (`FUN_00614203`, `FUN_004019a1`) |
| byte `0x381` (new) | `+0x605` | may garrison (`EEMLoadGarrison::Execute`, condition 12002) |
| `0x1ac` population | `+0x558` | what one occupant uses up (class slot 27 at 00605692 returns it) |
| `0x194` tile_size | `+0x58c` | sets the entry range (§2.3) |
| `0x360` | | the garrison gather bonus rate (`notes/economy.md` §2.4) |

| Record | capacity `0x338` | start `0x33c` | upgrade tech `0x340` | bonus `0x360` |
| --- | --- | --- | --- | --- |
| 43 Settlement | 5 | 0 | 1307 | 0.05 |
| 35 Town Center | 15 | 5 | 1308 | 0.025 |
| 41 Capitol | 50 | 15 | -1 | 0.015 |
| 52 Granary | 8 | 0 | 1309 | 0.03 |
| 698 Granary Improved | 8 | 8 | -1 | |
| 395 Single Player Settlement | 10 | 0 | | |

All six use the behavior group "Land Garrison" (dbobjects `0xec`, script `land garrison.tai`).
Towers and the Fortress have capacity 0: they do not garrison (the Fortress carries units as a
transport, `transport_capacity` 0x1b0, through `EEUCTransport`, not this). Byte `0x381` is set
only on Citizen (32) and Female Citizen (480).

## 2. Loading

### 2.1 The command **[sure]**

Garrison button: command 24, mode 7 (`notes/command_panel.md` §3.5). The mode handler
`FUN_00658fc2` on a click on a unit: if the target has capacity, is finished (`+0x340` nonzero
**[guess: "built"]**), has the same owner as the first selected unit, and is not full
(`+0x284 < +0x550`), it sends **`EEMLoadGarrison` (0x7b)**: `+0x10` container id (u32),
`+0x14` the first selected unit's id (u32), `+0x18` a byte, 0. Otherwise it shows feedback
string 0x7c3a (has capacity) or 0x7c41 (does not). A right click with citizens selected on an
own building with capacity builds the same goal (`notes/actions.md` §5.4).

`EEMLoadGarrison::Execute` (004b8fef), on the sending player's selection (`player+0x9bc`):

1. The container must exist, be complex, be alive, and have capacity > 0. There is **no
   owner or alliance check here** [likely: only the interface checks the owner].
2. Each selected unit other than the container, alive, is sorted: class `+0x605` set → the
   loaders; else → the others.
3. Loaders: if the container's current goal is not already a load-garrison goal (type 12), a
   new `EEUGLoadGarrison` (0x74 bytes, ctor `FUN_00614120` → base `FUN_00613080`) is made with
   the container and the loaders, pushed on the container's goal queue 0, and the container's
   action set to **PickedUpLoadableUnits 12003** (8000 PrepareToMove if its max velocity
   `stats+0xac` is above 0; never for buildings); else the loaders are added to the existing
   goal (`FUN_00613277`, no duplicates). If the goal's **accepting** byte `+0x70` is set, every
   loader gets a clone of the goal in queue 0 and action 8000 PrepareToMove; if not, nothing
   is ordered and string 0x7c3a is shown.
   The message only pushes: a citizen keeps its worker place until its queue next advances. A
   trigger's order (005b1f5b) advances both queues first and sends the building into 8000 with
   the player's goal; a computer player's (`GarrisonIdleCitizens` 0046cbe6, `ChooseRally`
   0046e19f) empties the citizen's, sends the building into WaitForGarrisonCost 12008 and never
   asks the accepting byte. The message's and the trigger's goal is deleted unpushed when it
   accepts nobody (`game::behavior::loads::First`).
4. Others: split into up to four movement groups (`FUN_005dd2d8` kinds 1..4), each given a
   location goal to the container's tile (`FUN_00614ce6`) and walked there. They do not enter.
   Ported in `World::walk_to_garrison` (`game::group_load`), run by the order's last member.

### 2.2 Who is accepted **[sure]** (`FUN_00614203`, from `Activate`)

The goal looks up the container's upgrade tech (class `+0x4e4`). In the user's data each of the three techs (1307, 1308, 1309) has an event with one effect of **kind 22**, object → target object: 43 → 35, 35 → 41, 52 → 698 **[sure, from the data]**. With no tech: accepting only for
object 41 (Capitol) and 698 (Improved Granary), with the target `+0x6c` = capacity and upgrade
class `+0x68` = 0. With a tech: `+0x68` is the object id it builds (through the tech's effect
record), and accepting (`+0x70` = 1, `+0x6c` = capacity) only if that object's own tech node
answers yes to its slot 1 [likely: "available to this player", for example the epoch reached].
So a Settlement accepts citizens only when the Town Center is available. Ported in `World::garrison_upgrade`
(`game::garrison`), the no-tech refusal included: a last tier other than the Capitol and the
Improved Granary takes nobody.

### 2.3 Walking there and entering **[sure unless marked]**

Goal fields: `+0x50` container, `+0x24..` the passenger set, `+0x44/+0x48` rendezvous point
(f32), `+0x54..+0x60` the container's tile twice, `+0x64` range², `+0x68` upgrade object,
`+0x6c` target count, `+0x70` accepting. `ComputeLoadRange` (0061416e): range =
max(tile_size × 1.2, 2.0), squared (`DAT_0082bc0c` = 1.2, `DAT_00825784` = 2.0).
`ComputeRendezvousPoint` (006141b6): the container's tile, adjusted by `FUN_005ec443`.

The passenger runs the generic movement and load-container script: PrepareToMove → walk;
`ReacquireLoadContainer` 12009 → condition **ContainerInRange 12002** (`EEUGLoadGarrison`
hook 00614615): passenger ≠ container, container alive, passenger in the goal's set, its
squared distance ≤ range² and `FUN_00637d65` finds nothing in between [guess], class `+0x605`
set, and the container not in action 12007. Then **LoadIntoContainer 12000**
(`EEUGLoadContainer::EnterAction` 006136fc) calls `TryLoadUnit` (00614484):

1. The passenger must be in the goal's set (`FUN_00664fda`); it is removed from the
   container's goal set (`FUN_00613a4c`).
2. If it carries resources the building accepts (`+0x40 > 0`, `FUN_005e911a`), they are
   delivered first (`FUN_0062f4d3`, with the garrison bonus of `notes/economy.md` §2.4).
3. **Refusal**: if the count already equals the goal's target `+0x6c`, or `FUN_005e8830` finds
   no room, a living passenger goes Idle 5000 and stays outside.
4. Else it plays sound 0x86 at the container and succeeds.

`FUN_005e8830` (container, passenger) is the entry **[sure]**: if `capacity − count ≥
population`, then `+0x284 += population`, `+0x288 += class slot 27` (also population),
`FUN_005ef8a8` takes the passenger off the map (each unit it carries too: players' focus
references cleared, model moved to (−10000, −10000), deactivated, goals set Idle), the
per-unit statistics record `+0x14` = 7 [guess: "garrisoned" fate], then **Kill(0, 0, 0)**:
not animated, so action Dead 6003 at once, the owner notified (player slot 49) but no death
statistics. The citizen is gone, and so is its population (`EEPlayer::virtual_2` sums live
units only). The passenger's condition **LoadableUnitLoaded 12007** is "container alive and
I am dead".

The entry runs among the transitions of the passenger's own turn (`TickUnit_00547e0e`), so its
class's update still follows (006054d6), dead as it is, and slot 47 (0062462b) steps the animation
once. `FUN_005ef8a8` ran Idle's entry, which starts a held idle part of the way through its delay;
when that delay ends with this very tick, the dead citizen draws for its next idle
(the port: `World::gone_animation`, as for any unit gone with no body).

## 3. The upgrade **[sure]**

Container side (`land garrison.tai` over `load container.tai`): ReacquireGoal asks
**GoalIsLoadGarrison 12010** (goal type 12) and **GarrisonCostMet 12009** (`count == +0x6c`):
both → action **GarrisonUpgrade 12007**, else **WaitForGarrisonCost 12008**, which waits for
12009. `EEUGLoadGarrison::EnterAction` (00614408, not split out by Ghidra) runs `FUN_006147b0`
on 12007: if `+0x68` names a class, `FUN_0062f192(container, owner, class)` replaces it:
a new unit at the same place (`FUN_0062f2e5`, unit slot 2 copies state), hit points at the
same fraction of the new maximum (at least 1), group memberships moved, the old one killed
without animation. The copy (`FUN_005e979b` → `FUN_00638bee`) carries the count over exactly
(the new building started at its `0x33c`, and the difference is added). On the Capitol and
Improved Granary `+0x68` is 0, so GarrisonUpgrade does nothing and the state goes Idle.

### 3.1 The building's script, as the port runs it (`game::behavior::garrisons`) **[sure unless marked]**

The goal's hooks come first, as every goal's do. Conditions (`EEUGLoadGarrison::EvaluateCondition`
00614615 over `EEUGLoadContainer::EvaluateCondition` 00613b1a; the room is the goal's slot 34,
006143d7, `class+0x550 − +0x284`; the shortfall slot 33, 006143ca, `+0x6c − +0x284`):
GoalIsLoadContainer (12000) and GoalIsLoadGarrison (12010) are the goal's type 12;
ContainerIsFull (12003) is room < 1; NoMoreLoadableUnitsToPickUp (12006) is room 0 or an empty
set; MoreLoadableUnitsToPickUp (12013) the reverse; ExtraLoadableUnitsBumped (12008) is a
shortfall of 0; GarrisonCostMet (12009) is `+0x6c == +0x284`; NoMoreWaypoints (9006) is false;
UnitFacingNotRequired and CompletedUnitFacing (9014, 9015) are true; LoadableUnitLoaded (12007)
is "container alive and I am dead". The rendezvous conditions (12011, 12012: within 1.0,
`DAT_008254dc`, of `+0x54` for the container, `+0x5c` for a passenger) are not reached by the
garrison's table, whose ReacquireGoal takes either branch first.

Entries: the base entry (0061ad41) calls the goal's hook for 12000 to 12008 and 12010 to 12012
(12009 has none). The garrison's hook (00614408, not split out by Ghidra): 12007 upgrades
(`UpgradeContainer_006147b0`), 12008 does nothing, the rest go to `EEUGLoadContainer::
EnterAction` (006136fc): BumpExtraLoadableUnits (12006, `FUN_0061329c`) empties the set when no
room is left (`FUN_00613419`); 12010, 12011 and a type-7 ReacquireGoal stand (physics 3) and,
unless an idle animation (7 or 8) plays, start 7 below a half of one synchronized draw (or for a
high shooter), else 8; 12000 tries the load (`TryLoadUnit`); 12012 leaves the set; the others
nothing. `Activate` (0061459e) sets PrepareToMove, which a building enters with no code.

So, ordered (`EEMLoadGarrison::Execute`), the building enters PickedUpLoadableUnits and waits
there until full; then BumpExtraLoadableUnits, TurnToUnitFacing (physics 5 and animation 0xd,
the goal not a location), ReacquireGoal and GarrisonUpgrade follow a tick apart, and the new
tier, which `EEComplexUnit::CopyFrom` (005e979b) gives the old one's action and goals, goes on to
Idle at its next update (GoalIsLoadContainer), whose entry empties the queue: NeoEE's dump of an
upgraded Settlement shows it in 12007 with the goal, and a tick later in 5000 with none.
The goal's count `+0x6c` is the room when the building takes citizens and
0 when it does not; its upgrade class `+0x68` comes from the tech either way (`FUN_00614203`),
and no citizen is sent while it takes none. The port changes the class in place rather than
making a new unit **[port]**. A citizen whose script has the passenger actions holds the goal's
clone and runs
them, the hook answering as above (`game::behavior::loads`, `notes/movement.md` 5.2.1); one
whose script lacks them walks and enters the port's way, so the bump frees it at once rather
than at its next waypoint (ContainerHasLostGoal) **[port]**. `TryLoadUnit` (00614484) first
drops off what a citizen carries when the building takes it (`FUN_005e911a` on the building:
its resource type 1 or the load's; `FUN_0062f4d3`, with the garrison bonus), whether or not it
then gets in; ported (`World::enter_garrison`, 2026-11-28). Refused, it goes Idle with the
entry's draws, and a citizen given another order stays in the set but enters nothing: only the
script's LoadIntoContainer loads. Its queue cleared or advanced (slot 19, 00613992) takes it out
of the set. Until 2026-12-20 the port left the refused standing in LoadIntoContainer, and let a
building swallow a citizen sent elsewhere that came near it. A world given
no scripts upgrades on the entry that fills the count, as before.

### 3.2 Which building a goal names, and whose count **[sure as read; no recorded game has it]**

Every goal of type 12 has a container (`+0x50`) and a count (`+0x6c`) of its own, and `Clone`
(006142e8) copies both. They are made together (006143ea with `SetUpAcceptance_00614203`: the
count is the room, or stays what it was when nobody is taken), and made again only by a swap
(006146f2) that puts a new building of the same owner in the container's place.

- **A citizen's clone** is refused at the count of its own order (`TryLoadUnit` 00614484). If the
  building's goal has gone since and its next tier became available on the way, the count still
  stands: the citizen is turned away from a building that holds just so many.
- **A building made in another's place** has the old one's goal by `CopyFrom`, and 006146f2 leaves a
  goal alone whose holder is the new building itself (0061475c). So its goal names the old one, dead
  and empty, and 12003, 12006, 12008, 12009, 12013 and the upgrade (12007) all ask that one. As a
  rule the goal goes at the next turn. A building that a trigger filled twice in one pass keeps the
  second: it waits for the old one to fill, and a citizen sent there takes a clone that names the
  dead one and goes Idle at once.
- **A body** takes the goal from attribute 9 of a trigger too: a dynamic object's bodies are passed
  (005b1c37) and 005b8823 asks for no hit points. It is raised as its next tier at its next turn
  (`notes/computer_players.md`).

- **A rally into a garrison** is a clone of the container's own goal as the click finds or makes it
  (004be00d), so it keeps that goal's count and the building it names, and each unit trained takes
  both along. A swap makes the count again as for any goal.
- **A goal whose container is replaced** while a garrison heads its holder's rally (queue 1) stays on
  the old container, and the rally advances instead (0061472f to 0061474f), whichever queue the goal
  is in and whoever owns the new building.
- **A named building already gone** still has its tile and class: the point a citizen walks to
  (006132b4 asks 0062c315 and 0062c697 of the object, not whether it lives) is searched round it as
  round a standing one. An upgrade of one (006147b0) makes a second building of the next tier on its
  tile, with 1 hit point and no goals, in the action the kill left the old one (Dead, 6003).
- **A citizen sent on from one garrison to another** is in both sets: the second order pushes its
  goal (005f05bd), and nothing takes the citizen out of the first. A load puts it back in every set
  that lists it (`RepairPointers` 006139e8, 0061321d).

The port: `behavior::Target::Garrison`, `behavior::OwnSet`, `rally::Rally::Garrison`,
`World::garrison_named`.

## 4. Unloading, destruction, conversion

- **No unload.** Nothing lowers the count but a trigger (below) and reset. The Unload
  Transport button (command 2) is transport-only (container kind 0x10/0x11/0x12/0x1d,
  `FUN_00404b37`), as is the icon bar's `EEMImmediateCargoUnload` (0x95), though its `Execute`
  lets any holder try (`FUN_005eeeb8`; `notes/interface.md` 7.1) **[sure]**.
- **Destroyed**: Kill clears `+0x284/+0x288` (`FUN_005eb0c4`); nobody is ejected or hurt
  **[sure]**.
- **Converted**: conversion replaces the unit (`FUN_00638670` → `FUN_0062f2e5` with the same
  class and the new owner), so the count goes to the new owner [likely].
- **Triggers**: unit attribute 9 reads the count (or its percentage of capacity,
  `FUN_005b6fa0`) and sets, adds or subtracts it, clamped to [0, capacity]
  (`FUN_005b8823`); reaching capacity there queues a load-garrison goal and action 12008, so
  the upgrade follows **[sure]**.
- **Computer players** (`EECPCivilizationManager`, `FUN_0046ca7e` from `FUN_0046e51e` and
  `FUN_0046e817` on timers) order idle citizens of the same area into a Town Center or other
  garrison building, and add any room left over to the count directly without citizens
  [likely; the area test is not traced].

- **A rally into the building itself lasts through a load** **[sure: a player's late game saved by
  NeoEE]**. The click's container branch (004be00d) comes before its test for the building itself,
  so a Capitol rallied on itself holds a garrison goal naming itself in goal queue 1. The goal's
  `RepairPointers` (006139e8) looks the container up by its id alone, so the goal is kept and each
  citizen trained goes in as it comes out. The port: `restore::rally_of`.
- **A unit trained for a garrison joins its set** **[sure: read, and seen in NeoEE]**. As it takes the
  rally's clone it is added to the set of the load goal at the container's `+0x1ec` (00625301 to
  0062532d, `AddUnitToSetIfAbsent` 0061321d). A citizen trained by the building itself is inside the
  loading distance as it comes out, and goes in within the same tick. The port:
  `World::join_rally_garrison`.
- **A garrison rebuilt while it rallies into itself keeps its goal on the unit it was** **[sure: read,
  and seen in NeoEE]**. `ReplaceUnit` (006146f2) follows the new unit only for another holder
  (0061475c), so the goal keeps its pointer to the killed unit, whose object stays with its
  position, and its point. A unit whose class cannot garrison walks to that position (00625334 to
  00625345: every garrison goal says yes at slot 0x70, 006159d7); a new unit comes out toward the
  point. A save names the old unit, which a load does not find, and the goal is dropped
  (00613a35). The port: `World::fallen_rally`, `World::rally_host`. **[gap]**: a rally behind a
  walk whose container became another player's is not followed to where it stood.

## 5. Effects while inside

Readers of unit `+0x284`: load and add (005e8830, 005e88c6), reset (005ecd26, 005eb0c4), copy
(00638bee), the goal (00614484, 00614615, 006143c7 "until target", 006143d7 "room left"),
triggers, the computer player, the status bar (006549c1, 00655e96: stat 15, icon 44), save
and restore, and the delivery bonus (`FUN_0062f4d3`). So the **gathering bonus**
(`notes/economy.md` §2.4) is the only effect **[sure]**; no healing, protection, extra
attacks or immunity, since no combat, heal or calamity code reads the count and no occupant
exists **[likely: absence]**. Occupants leave the population and see nothing **[sure]**.

## 6. Saved state **[sure]**

Per container (`EEComplexUnit::Save` 005e6c29): the count as an **f32 fraction** of
capacity (0 when either is below 1), then `+0x288` as i32. Restore (005e5f13, missed by the
decompiler) sets count = round(fraction × capacity + 1e-5), and 1 if that is 0 but the
fraction was not. Per goal (`EEUGLoadGarrison::Save` 006145c2): the container goal fields
(`FUN_00613a5c`: container id, passenger ids, range², …), then `+0x6c`, `+0x68` (i32), `+0x70`
(u8): the scenario format's "container, i32, i32, u8". Nothing is saved per occupant.

Scenario units at tile −10000 are therefore **not garrison occupants** (carried units,
airport aircraft or held units) [likely].

## 7. For the port

Per unit a `garrison` count (`+0x284`; `+0x288` matters only for saves); per class the values
in §1. A load-garrison target on the container (target count, upgrade class, accepting) and on
each citizen (walk into range, then enter or go idle). Entering removes the citizen with no
corpse; reaching the target replaces the building. `Unit::held` is not involved.

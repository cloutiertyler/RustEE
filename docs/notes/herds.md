# Herds

How the original keeps wild animals in herds (`EEHerd`, `Empire Earth\AI Thread\EEHerd.cpp`,
functions 0049c61c..004a0131; the player's side in `EEPlayer`). Ported in `game::herds`.
Herds draw from the synchronized generator as they form and every second they update, so a
random map's checksum depends on them from the start.

## 1. The records

`dbanimals` (14 records, loaded by `FUN_004cf22e` into `EEAnimal`s, 0x8c bytes) gives each
animal kind its herd sizes, breeding, growth, roaming margin and timers. The loader multiplies
every seconds field by 1000. The record offsets and the `EEAnimal` fields they fill are in
`schemas/dbanimals.tsv`; the ones the herd code reads **[sure]**:

| Record | `EEAnimal` | Read by |
| --- | --- | --- |
| 0x70, 0x74 | +0x40, +0x44 herd size range | constructor 0049c73c: `+0xf0 = U(min, max)` |
| 0x78, 0x7c, 0x80 | +0x85 breeds, +0x48/+0x4c birth wait | constructor (absolute, not added to the clock), births 0049eb14 (added) |
| 0xa0, 0xa4 | +0x50/+0x54 hunt timer | calm state 0049f5ef, states 7 and 9 |
| 0xa8, 0xac | +0x58/+0x5c roaming margin, tiles | `EEHerd::AddPoint` 0049d502: `U((max − min) / 2, max)` |
| 0xb0, 0xb4 | +0x60/+0x64 wander wait | 0049c882, 0049d5f7: unit `+0x310 = now + U(min, max)` |
| 0xb9 | +0x86 stalks other herds (the wolf) | 0049f5ef, 004a005f, 0049ca4a |
| 0xc0, 0xc4, 0xc8 | +0x30 newborn size, +0x34 growth step, +0x6c growth wait | 0049eb14, 0049df8a |
| 0xcc | +0x68 join distance | constructor: `+0xe8` = its square |
| 0xd0, 0xd4 | +0x70/+0x74 calm after an attack | 0049f4fb |
| 0xdc, 0xe0 | +0x78/+0x7c stalk check | 0049f5ef |

A class's animal kind (`class+0x5d0`) is the record index for its object, 1000 for none
(`EEUnitClass::EEUnitClass` 0061c35b through `EEAnimal::Find` 004cfad2). A unit is a **herd
animal** (`IsHerdAnimal_0049e237`) when its family (`class+0x4c4`) is 0x11 or 0x12, a record
names its object, and it stands on the map. Fish (object 315) have no record: no herds.

## 2. The herd

`EEHerd` (0xfc bytes) is an `EEAIArea`: a sparse point set at `+0x04` (its count at `+0x1c`),
the hull at `+0x20` with its box at `+0x34..+0x40`. Its own fields **[sure unless marked]**:
`+0x74` the members' vector, `+0x84..+0x90` the roaming rectangle (y max, x min, x max, y min,
the layout `FUN_004164ef` extends), `+0x9c/+0xa0` the threat's last tile, `+0xa4` the record,
`+0xac` the owner, `+0xb0` the leader, `+0xb4` the threat or prey, `+0xbc` the kind, `+0xc4`
the state, `+0xcc` the next birth, `+0xd0` the stalk check, `+0xd4` next due, `+0xdc/+0xe0` the
hunt timers, `+0xe8` join distance squared, `+0xec` members growing, `+0xf0` size, `+0xf4` the
area (`FUN_00412f4c`), `+0xf6` the herd id (counter `DAT_00918e68`), `+0xf8` breeds, `+0xf9`
active. On the unit: `+0x200` its herd, `+0x1e4` its mother, `+0x240` size factor, `+0x310`
next wander, `+0x314` next growth.

## 3. Forming

When the scenario editor plays its map (`RestartLoadedGame_0065f4c6`, after the continents,
before the towns; message 0x415, which only the editor's load thread posts, 00562fc9) player 0
alone runs `RegisterHerds` (00556d0d, serials only, as after a load, `computer_players.md` 6.3) and `AssignHerds` (005560c3): its herd
animals in no herd, gathered walking its unit list (`+0x450`, `notes/units.md` 2.2), are taken
**from the back** through `JoinOrCreateHerd_00554bfd`. In play the unit-added hook (0055c315)
calls the same for each new unit once the game has started (`DAT_00918e94` byte 3). It is
called inside `AddUnit` (at 0055c361), one unit at a time in player order, so an animal's draws
come before those of any unit a later player adds at the same tick's end
(`World::join_added_animal`). The port's test play gathers them so since 2026-12-25
(`World::start_loaded_game`). A game started on a scenario or a save gathers nothing: an animal
its file has in no herd stays in none **[sure: `cargo oracle`, 2026-12-23, a campaign scenario
with loose animals started with no draw for them]**.

`JoinOrCreateHerd`: walk the owner's herds from the back; each that accepts (`FUN_0049efdb`)
is a candidate; one already holding the unit ends it. One candidate takes it; of several, the
last (from the back) holding the unit's mother, else `U(0, n − 1)`. With none, a new herd:
`++herd id`, constructor (draws: the birth time when it breeds, then the size), and it keeps
the herd only if `FUN_0049c882` adds the unit.

`FUN_0049efdb` accepts: same owner, herd animal, same kind, fewer members than `+0xf0`; then an
empty point set accepts at once; otherwise the unit's area must be the herd's (or the herd's 0),
and the tile inside the hull (`FUN_0040dda4`) or within the join distance of the hull's nearest
point (`EEAIArea::GetClosestHullPoint` 004113e2 → `U2DPolygon<>::virtual_5` 0041553f).

`FUN_0049c882` adds: (a herd with points skips the accept test) a young unit counts as growing;
the herd's area becomes the unit's; the unit is pushed; `+0xf9` is the body's `+0x160`; the
unit's next wander is `now + U(+0x60, +0x64)` (with no world object, the old value plus the
minimum, no draw); then, when the unit is grown or the rectangle is under 5 on both axes, the
members' tiles go to slot 2, `EEHerd::AddPoint` (0049d502): the set is created afresh from them
and the hull rebuilt; with the loading flag down or the rectangle small, the rectangle is the
hull's box widened by `U((max − min)/2, max)` on every side, held at 0 below but not at the map's
edge; last `UpdateLeader` (0049d43e: most hit points, the first on a tie). A unit with `+0x344`
puts the herd in state 10.

## 4. Updating

`EEPlayer::UpdateUpkeep` (0055c802) walks its herds from the back after its timed-event
managers and before the air traffic: each due (`+0xd4 ≤ now`) and active one runs
`UpdateTimedEvents_0049e158`; then a herd in state 11 has its units killed (`KillHerdUnits`
00557535). `UpdateTimedEvents`: with `+0xec` set, recount the young and grow each due
(`GrowHerdAnimal_0049df8a`: size + step, at most 1, `SetSizeFactor`, next growth now + wait;
grown, released by its mother); then the state's handler, whose return (1000, 2000 for state 2)
is added to now for `+0xd4`.

The calm state (`FUN_0049f5ef`), when active: each member from the back, not frozen, on the map,
in Idle 5000 or Circle 1008, past its `+0x310` and with no mother, wanders (`FUN_0049d5f7`). A
breeding herd under its size past `+0xcc` gives birth (`FUN_0049eb14`). Kind 11 (dolphin) at
`+0xdc`: `URandom::Generate ≤ 0.45` and prey found (`FUN_0049cc37`) → state 7; then
`+0xdc = now + U(+0x50, +0x54)`. Kind 10 (shark) the same with `+0xe0`, `FUN_0049d216`, state 9.
A stalker (`+0x86`) at `+0xd0`: `FUN_0049e022` finding prey → state 2; `+0xd0 = now + U(+0x78,
+0x7c)`.

**Wandering** (`FUN_0049d5f7`): up to 15 tiles `GetRandomTile` (x then y, `U(0, span)` from the
rectangle's low corner) until `FUN_0049cbb1` lets the unit stand there (its class on the tile's
kind, every object on it, and no herd mate but its mother or calf); the last tile drawn stands
either way. On the map and in the unit's own area: a point `tile + U(0.01, 0.99)` on each axis
(`DAT_0082780c`, `DAT_00827b34`), a location goal there and PrepareToMove
(`IssueUnitGoalAndAction_0049de9d`), and `+0x310 = now + U(+0x60, +0x64)`. If the goal was given,
each held calf from the back of her vector `+0xb8`, which is sorted by rising size, so the first
born first: one larger than 0.79 tries five tiles in the 3×3 round the mother's tile, not taken
by an earlier calf, and takes the first the mother may stand on (`FUN_0049cbb1` is handed her, at
0049d96a, so a tile another of her calves stands on will do and her own will not); each calf
draws its point, is sent, and its wait draw is written to the **mother's** `+0x310`.

### 4.1 Births **[sure unless marked]**

After the wander loop, the calm state of a breeding herd (`+0xf8`) with fewer members than
`+0xf0` and its birth time past (`+0xcc < now`, strict) runs `FUN_0049eb14(now)`:

1. **The mother** (`FUN_0049da90`): one `URandom::Generate`. At or under 0.065
   (`DAT_00827b38`), the last member (from the back) on the map, not frozen (`+0x33b`), that
   keeps one or two calves (its `+0xb8` vector) is the mother. Otherwise, from the back, each
   grown member (`+0x240 == 1.0`) on the map and not frozen: one with no calf is the mother at
   once; one with calves becomes the candidate **before** its count is compared with the fewest
   seen, so the front-most such member wins, not the one with fewest **[likely: as decompiled;
   the store precedes the test]**. With the fewest above two, there is no mother.
2. **The calf**: the record's class (`DAT_009418a0[animal+0x38]`, `FUN_004cfac7`) creates it
   through `EEUnitClass::CreateUnitAtTile` (slot 12, 0061ed60) on the mother's tile, at its
   centre (`+0.5`), for her player. `EEComplexUnit::Initialize_005ed24b` runs `Reset(…, 1)`,
   which draws the bob phase (`+0x220`, not the facing): `URandom::Generate × 2π`
   (`_DAT_00828018`) **[sure]**; the calf keeps the facing it was made with,
   π, and is made tilted as the ground under it (0061ee95: `TerrainTiltAngleAlongY` and
   `AlongX` for the class's flags `+0x5f3` and `+0x5f4`), which goes into its transformation
   and its own pitch and roll (`+0x18c`, `+0x190`). A bird climbs from that pitch, and its first
   `ChooseSteeringOrder` (005fd12f) measures its first waypoint in that tilted frame: NeoEE's
   `neoee-31` parts at tick 3969 with a bird born level, two ticks late on its way. Then
   `SetSizeFactor(newborn)`, next growth `+0x314 = now + 4000`, scan countdown `+0x2ac =
   class+0x564`, and `FUN_005e85f1(mother, calf)`: the calf's `+0x1e4` is the mother
   (`FUN_005f34f8`) and the mother's `+0xb8` vector takes it (kept sorted).
3. Whether or not a calf was made, the next birth is `now + U(+0x48, +0x4c)`.

`CreateUnitAtTile` only queues the calf: the world places it and its owner adds it at the same
tick's end (`FlushQueuedPlacements` 0053b8ac, then `RTSPlayer::AddPendingUnits` 0055f8bb), where
`EEPlayer::AddUnit` (005549d1) calls the player's slot 48
(`EEPlayer::OnBuildingCompleted` 0055c315, misnamed: the unit-added hook). While the game is
under way (`DAT_00918e94` byte 3, not `DAT_00918e98`), the hook runs `JoinOrCreateHerd` for the
unit, so the calf (with its mother, its size factor and its next growth already set) joins a
herd then: its next wander is drawn, and as it is not grown the point set is rebuilt only while
the rectangle is small. Any animal created in play (a trigger's) takes the same path. This note
had the join at the next tick's start until 2026-12-20, taking `FlushPendingUnitQueues_0053066a`
for the queue; that one only moves units on and off the active list. NeoEE's `neoee-29` shows it:
the eagles a citizen's first wood startled at tick 462 founded their herds before that tick's
checksum, eight draws the port made a tick late.

### 4.2 The herd states **[sure for the reading]**

`UpdateTimedEvents_0049e158` runs state 0 (calm, `FUN_0049f5ef`), 2 (stalking,
`FUN_0049fc11`, due again in 2000 ms), 3 (attacking, `FUN_0049f4fb`), 4 (nothing,
`FUN_0049f4f3`), 7 (dolphins following, `FUN_0049f333`), 9 (sharks circling, `FUN_0049f405`) and
10 (leaving the map, `FUN_0049f83d`, which sets state 11 once every member has a location
goal off its continent); others return 1000.

- **The wolves** (`+0x86`, the wolf alone). The stalk check `+0xd0` starts at 0, so a wolf herd
  looks for prey at its first calm update. `FUN_0049e022` clears `+0xb4`, gathers the player's
  herds from the back (`FUN_004a0007`) that are another herd of another kind whose record does
  not stalk, in the same area (`FUN_004a005f`; no distance limit), and walks the gathered list
  from its end, so in list order: the least `EEAIArea::GetHullDistanceSquared` (0041135b, the
  candidate's hull against the wolves') wins, a later one on a tie (`<=`), with 0.0 standing for
  "none yet" so a distance of 0 is replaced by the next. It stalks **its first member**: the
  loop over its members computes each distance and discards it (`fstp st(0)` at 0049e126, read
  in the disassembly) **[sure]**. Found, the herd enters state 2 and the stalk time is drawn as
  usual.
  - The hull distance (`U2DPolygon<>::virtual_6` 00415b36): for each vertex `i` of the
    candidate's hull from the last, the wolves' nearest vertex `j` (`GetNearestVertexIndex`
    00415e90: from the last, strictly nearer) and their squared distance go into an ordered map
    keyed by the distance, so the least, the first inserted on a tie, wins; then the wolves'
    hull point nearest vertex `i` and the candidate's nearest vertex `j` (slot 5) are measured,
    and the nearer pair (`<=` keeping vertex `i`) gives the distance, ints squared and summed
    as a float (`IntPointSquaredDistanceFloat_0041210d`) **[sure for the structure; slot 5's
    point is the port's [likely] nearest hull point]**.
  - `FUN_0049f0c3(prey)` copies the members, lays a circle formation (`CreateFormation_004d7cfc(6)`,
    `EEFCircle`) centred on the prey's position (slot 0x5c, with its height) with its least
    radius `+0x6c` drawn `U(1.25, 2.75)` (`FUN_005531a8`, `DAT_00827588`, `DAT_00827b2c`), and
    `EEFCircle::LayoutPositions` (004d7235) pushes a position per member, the members walked
    from the last: radius `n·r/2π` on the stack (`r` the largest outer collision sphere from
    0.5, `1/2π` = `0x3e22f983` at 0082758c), raised to `+0x6c` when not above it; step
    `2·(π/n)` stored at each step (π = `0x40490fdb` at `+0x60`); a `GETransformation` set to
    the step (`SetOrientationYPR`), turned once more by the step (`Rotate`: `turn · old`,
    `Apply` 100468a9) before every position but the first, applied to `(0, radius, 0)` and added
    to the centre (`GE3DPoint::operator+=`); a lone member stands at the centre. Then, while
    members and positions remain, the **last** position goes to the member nearest it
    (`GE3DPoint::DistanceToSquared` with heights, `(dz² + dy²) + dx²`; members from the last,
    strict `<` against a stored best with −1.0 for none, `DAT_00827b3c`), which is erased and
    takes a location goal there (`EEUGLocation`) and PrepareToMove (8000); the position is
    popped. Last, `+0xb4` takes the prey and `+0x9c` its tile **[sure]**.
  - State 2 (`FUN_0049fc11`, due again in 2000 ms): a prey still living (`+0x3c > 0`) whose
    tile has changed is surrounded again; once `+0xd0` has come every member attacks it
    (`FUN_0049cb32`) and the herd enters state 3. A dead prey is let go, the members' wander
    times cleared (`FUN_0049eea6(n, 1)`), and the herd is calm.
  - State 3 (`FUN_0049f4fb`): while the prey lives, each member from the last with no current
    goal (`+0x1f0`) takes `EEUGAttackUnit(prey)` and InitialAttackState (0x7e0). Once it is dead,
    `RandomIndex_004605b6` draws a member, `FUN_0049eea6(that, 1)` clears the others' wander
    times, the stalk time is set to `U(+0x70, +0x74)` (not added to now) and the herd is calm.
  - `FUN_0049eea6(index, 1)` shuffles a copy of the members with the synchronized
    `std::random_shuffle` (`FUN_004738af` → 00478f04 → `RandomShuffleRange_0047956d`: for `i`
    from 1, swap with `U(0, i)`), erases the copy's `index` when it is inside, and sets every
    remaining member's `+0x310` to 0, so the kept member is a random one **[sure]**.
- **The dolphins** (kind 11) follow a ship with more than one waypoint in their water area
  (`FUN_0049cc37`): a random one is picked, a circle formation of drawn radius laid round it, and
  each member sent; state 7 repeats while the ship moves. **The sharks** (kind 10,
  `TargetFirstPreyInArea_0049d216`) pick a random prey in the area (`EEHerd::GetPrey`), draw
  `U(2, 5)` and circle it (`FUN_0049cfbb`), state 9 redoing it as the prey moves. In full
  **[sure, read from the code]**:
  - The prey list (`FUN_0049fd8e`, filter `FUN_0049ff2c` then `FUN_0049ff5f`) walks the map's
    region table (`+0x181724`) over the area's box (`EEAIArea+0x34`): cells x outer, y inner,
    each from its last unit back, a unit kept when its tile is in the box, it moves on water
    (`class+0x5d4` bit 2), stands on the map, lives, and stands in the herd's area
    (`FUN_0041e111`; area 0 takes any). The filter's byte 2 picks the kind: 0 (the dolphins)
    a unit not of unit class 10 or 27 whose owner is a player (`+0x45c` above 0), 1 (the
    sharks) one of object 0x6c, 0x6d or 0xd3 (`class+0x4b8`); byte 3 (the dolphins) asks
    for more than one waypoint left (`+0x8c`). The callers pass 0 as the fourth argument, so
    the list is not sorted or deduplicated. The pick is `RandomIndex_004605b6`, `U(0, n − 1)`.
  - The dolphins (`FUN_0049cc37`) keep their ship while it is on the map, has more than one
    waypoint left and lives; else, in a water area (`+0xd8` 2), they draw another and keep
    its tile. With a ship: the circle round its position with least radius `U(1.25, 2.75)`;
    each member from the last, on the map and not frozen: within squared distance 9.0
    (`DAT_008278e4`; positions `+0x13c`, `+0x14c`, `FUN_00406d5e`, unrounded) of the ship, a
    location goal at its waypoint `U(1, 7)` ahead, no more than it has left (`FUN_005e80be`:
    the deque's start plus that, which for the full count is one past its end), with no-engage
    1 and no facing; farther, at a circle position drawn `U(0, n − 1)` (`FUN_0049ffdf`) with
    its facing (`+0x10`) asked for. Each goal replaces the member's (`0049de9d(…, 0, 8000)`).
  - The sharks (`FUN_0049d216`): in a water area, the old prey let go, one drawn, its tile
    kept, then `FUN_0049cfbb(tile, U(2, 5))`: the centre the tile's middle (`+0.5`), its
    height half the tile's vertex height (`map+0x17b594`) when that is below 0
    (`DAT_00824e64`, 0.0) and the tile exists (`FUN_004039ac`); when the tile is on the map
    and in the herd's area, the ring with least radius the drawn integer, and every member
    from the last on the map and not frozen has every position, from the last, pushed in
    front of its goals with the head kept behind (`0049de9d(…, 1, 8000)`): it swims the
    ring.
  - The calm state starts them: the chance (`≤ 0.45`, `DAT_008254d8`), then the search; a
    search that found a prey enters state 7 or 9 and keeps the prey's tile; the timer is
    drawn either way. The sharks' turn is skipped when the dolphins' turn changed the state.
  - State 7 (`FUN_0049f333`) carries on only while the ship lives **and the time `+0xdc` has
    come** (`now < +0xdc` gives up); state 9 (`FUN_0049f405`) only while the fish lives **and
    the time `+0xe0` has not**. Giving up (from 7 always; from 9 only when a new circle
    fails) lets the prey go, clears every member's wander time (`FUN_0049eea6(n, 1)`), calms
    the herd and draws the timer from now. A state 9 herd whose fish died or whose time came
    does nothing and stays in state 9.

### 4.3 The scripts' herd conditions and actions **[sure]**

`land animal.tai` asks, when a member is under attack, `allof(IsBaby, HasParentalVengance)`
and `anyof(HasGroupFlee, HasGroupAttack)`. In `EEUnitClass::virtual_39` (0061b677): IsBaby
(19004) is `+0x240 < 1`, IsAdult (19005) its negation; HasGroupAttack (19006), HasGroupFlee
(19007) and HasParentalVengance (19008) read the herd's record `+0x81`, `+0x82`, `+0x80`
(`dbanimals` 0xbc, 0xbd, 0xbb), false for a unit in no herd, and 19008 also needs `class+0x510`
at least 1. The entries (`EnterAction`): AnimalRetaliation (2022) runs `FUN_0049ca4a` for a unit
in a herd: a kind that does not stalk runs (class slot 16, FleeDanger); a stalker runs when
`URandom::Generate < 0.75` (`DAT_008257b0`), else turns alone on its attacker
(`FUN_0049cb32`) when its class deals damage and the family table lets it hurt the attacker;
`+0x1dc` is cleared. AnimalParentalVengance (2023) runs `FUN_0049dee8(unit, 1)`: the whole herd
attacks the attacker under the same test **[likely: the vector's source is hidden by the
decompiler]**. Only the wolf has HasGroupAttack in the data; no kind has the other two.

## 5. Leaving

`EEPlayer::OnUnitKilled` (0055c397) calls `RemoveUnitFromHerd` (00559cfa): for a herd animal,
every herd of the player from the back that holds it runs `EEHerd::RemoveUnit_0049e57f` (the
member erased, the leader cleared if it was the unit, the remaining members' tiles collected,
and only when none remain, with the game not ending (`DAT_00918e99`), slot 2 with the empty
list: an empty set and the margin's draw); a herd whose set is then empty (`+0x1c == 0`) is
deleted. While members remain the set keeps the dead unit's tile.

### 5.1 Leaving the map (state 10) **[sure, read 2026-11-28 from the disassembly]**

A herd enters state 10 when it takes a member whose complex part has `+0x344` raised
(`FUN_0049c882`, last of all): the eagles a tree's gathering startles
(`SpawnAmbientObjectsNearTile_0042c935`, `notes/movement.md` 2.1.3). The state (`FUN_0049f83d`)
walks the members from the back. A member whose position (`+0x13c`, `+0x14c`, each floored:
`ROUND`, one less when it rounded up) is off the map (`FUN_004039ac`: no cell of the grid, off
the square or outside the map's diamond) is counted. One
on the map is passed over when a location goal of its queue 0 (`+0x90`, walked from the back,
`__RTDynamicCast` from `EEUnitGoal` to `EEUGLocation`) aims off the map (the goal's `+0x20`,
`+0x24` floored). Any other is sent off: `FUN_00426168(4, generator)` gathers the continent
manager's areas of kind 4 (edge) from the last and, when there is one, draws one
(`FUN_0063323f(0, n − 1)`: the synchronized generator, `DAT_00919774+0x18`, the same as
`FUN_005531c2`'s); its random point (slot 8, `EEAIArea::GetRandomPoint` 004115b4) is grown by
ten tiles on every side (`InflateRect_0041da0d(10, 0)`, no clamp), and the first corner off the
map, in the order (low x, low y), (high x, low y), (high x, high y), (low x, high y), is the
target, else (−10000, −10000). The member takes a location goal at the target's centre (`+0.5`,
height 0, `FUN_00614c86`) and PrepareToMove (`IssueUnitGoalAndAction_0049de9d` with 8000); a
goal it does not take is deleted. When the count of members off the map equals the members, the
herd turns to state 11 (killed by the upkeep, `KillHerdUnits` 00557535: each member from the
back through slot 0x60). The state waits 1000 ms. Ported in `game::herd_leaving`; the port holds
the goal's tile to the map and keeps its point exact **[port]**. State 11's kills are ported
(`World::kill_herd_units`, from `World::update_herds` after each herd's due update, due or not):
the members are copied and each from the back killed through slot 0x60 with no flags, no body
(`World::strand`'s kill), which takes it out of the herd **[sure, read 2026-11-28 from the
disassembly 00557535..00557582]**. The port's herds do not reach state 11 yet, as its units do
not leave the map **[gap]**. How the original's leave it (read 2026-11-28, `port/sectors4`): the
herds that leave are eagles (unit class 28), which move on `EEPMAirAnimal::UpdateMovement`
(0054a5ae): with no waypoint left (`+0x8c < 1`) its target is one tile straight ahead at the
cruise altitude, so the bird never stops and flies on past its last waypoint; and the position
commit (`FUN_0063854f`) keeps the point off the map and sets the unit on the map's nearest tile
(`notes/movement.md` 6.2, read 2026-12-03, `port/pathareas10`). So an eagle sent toward a corner
off the map flies off it, and its herd counts it off by its position. The port flies air
animals as airplanes since `port/sweep3` and off the map since `port/pathareas10`
(`game::off_map`).

**The air animal model, read for its port (2026-11-28, `port/sectors6`)** **[sure unless
marked]**: `EEPMAirAnimal` (vtable 0082cbf8) derives from `EEPMAirplane` (0082cf4c) and differs
in these slots: 1 `UpdateMovement` (0054a5ae), 7 `UpdateYaw` (00550f41), 9 `GetSpeedChange`
(0054a8f6), 12 (0054aa07, the airplane's crash 0054b540), 14 (0054aa13, the airplane's does
nothing), 19 the stop (0054aa1f, the airplane's 0054bc24), 22 and 23 the shown pitch and roll
(0054a9df, 0054a9f3), and 26, 28 and 29 (00550ab2, 00550df6, 00550dea). `UpdateMovement`
carries the bird along a base first (`FUN_0054ba1e`, the airplane's), sets for an air class
(`class+0x28` 2) the speed `+0x174` from stats `+0x98`, scaled by `(z / class+0x418) × 0.5 + 0.5`
below that height, then aims: with no waypoint left (`+0x8c < 1`) at the point one tile ahead
along its orientation at the cruise altitude (`+0x210`), with its distance; else at the top
waypoint at that altitude, at distance 0 when nearer than `DAT_00825508`. Then slot 7 gives the
yaw, slot 5 (005481a6) the pitch, slot 8 (0054858e) the speed (`SetSpeed`), and the step moves
the point by speed × `dt` along the new orientation (`FUN_0063854f` commits it), and the class's
slot 0x88 sets `+0x33f`. Slot 7: with `+0x268` (the bank order) 5 the common yaw
(`EEPhysicsModel::UpdateYaw` 005484d9); otherwise the yaw is `atan2(−x, y)` of the orientation's
forward axis plus `dt` times the turn rate `+0x17c` moved by stats `+0xb0` × `dt` toward
`−stats+0xb4` (bank 0) or `+stats+0xb4` (any other), held there: the bird circles. Not ported:
the port moves air animals on the land model **[gap]**.

## 6. The port and what is left

`game::herds` ports sections 3, 4 (growth, the calm state's wandering and its timer draws) and
5, `game::stalking` the wolves' states (4.2), with the herds in storage the builder lends (`World::set_animals`), saved and hashed;
`game::births` ports births (4.1) and the pending-add list's herd joins; `behavior::animals`
ports the conditions and actions of 4.3. The start runs `World::assign_herds(0)` from
`game::original::load` (a file at time 0), the app's generated games and `cargo randommap`.
Marked stand-ins and gaps:

- The members' herd state lives in the herd's member records (and, between a birth and the next
  tick's start, in the pending list), not on the unit. A mother's calves are counted from them;
  the order of her `+0xb8` vector (sorted by the original) is taken as their ids', over every
  herd: a calf born where its mother's herd takes no one, because she has left the herd's area,
  joins another and still follows her (73014 at tick 5331, 2026-12-22).
- The wander goal holds the drawn point (the tile loaded as an integer plus the unrounded draw,
  stored: 0049d737, 0049d9bd), and the path's last leg aims at it once the path's nearest
  waypoint is its tile (`SnapLastWaypoint`, `notes/movement.md` 1.7); a longer walk ends on
  the tile's centre, as the original's does.
- `FUN_0049cbb1`'s tile test is `World::may_stand` and the herd-mate rule **[likely]**; the
  hull's nearest point is `U2DPolygon<>::virtual_5` (0041553f) as read from the disassembly: the
  foot on each edge's line beside the nearest vertex (cosine not below 0), truncated by `_ftol`
  (00415461), the second edge's foot kept when the first's stored squared distance is 0 or more
  (`herds::closest_on_hull`) **[sure]**.
- `game::stalking` ports the wolves' states 2 and 3 with their search, circle and wander
  clearing (4.2). The circle's positions are computed bit for bit and each member's location
  goal holds its position: the path goes to the position's tile (held to the map, as the path
  request holds it) and its last leg to the position, as the wanderers' do; a position off the
  map never snaps. The goal keeps the position's height (`World::send_to_point`).
- `game::sea_hunts` ports the dolphins' and sharks' states 7 and 9 with their prey lists
  (above). **[port]** A dolphin sent to the waypoint one past the path's end takes the path's
  last; a waypoint's height is 0 **[likely]**; the circles' goals, the wolves' too,
  carry the position's facing (towards the centre: formation 6, mode 1, `004d744a`) and the
  no-engage byte (1 for the dolphins alone). A wolf's wander goal may fight on the way (its
  no-engage byte is `+0x86 == 0`, 0049d791), and every goal a herd makes is marked a
  player's (`+0x1c`).
- State 11's kills (`KillHerdUnits`, `game::herd_leaving`), `SetSizeFactor`'s scaling of the
  body (`World::set_size_factor`) and the family table in the animals' damage test
  (`behavior::animals`, `World::avenges`) are ported. A file's own herds are loaded (7).

## 7. A file's herds

`EEPlayer::Load` step 20 (`notes/scenario-players-format.md` 2) is each player's herd list
`+0x7e0`: a count, then per herd a fresh `EEHerd` (`EEHerd_0049c690`, which `Reset` 0049d31b
leaves active) read by `EEPlayerLoadObjectList_0049e277` **[sure]**, in file order: the record
`+0xa4` (an index), the owner `+0xac` (an index), the leader `+0xb0` and the threat `+0xb4` (ids,
-1 none), the rectangle (`LoadRect4_00417206`: x min `+0x88`, y min `+0x90`, x max `+0x8c`, y
max `+0x84`), the id `+0xf6`, a float `+0xb8`, breeds `+0xf8`, the kind `+0xbc`, `+0xc0`, the
state `+0xc4`, the next birth `+0xcc`, `+0xe4`, next due `+0xd4`, `+0xd8`, the join distance
squared `+0xe8`, the size `+0xf0`, the area `+0xf4`, the stalk check `+0xd0`, two points
(`+0x94` and the threat's tile `+0x9c` **[likely: the target is in ECX]**), the member ids into
`+0x78`, and `+0xe0`, `+0xdc`, `+0xc8`.

`EEHerd::RestoreAfterLoad_0049e6df` puts it together once every unit exists **[sure]**: the
owner and the record become pointers and `+0xe8` the record's `+0x68` squared; the members,
from the back, are looked up (-1 or missing dropped; a found one's `+0x200` is the herd); with
members, a record that is not the first member's kind is replaced by that kind's; the leader
and threat are looked up; the area is the first member's; the members' tiles go to `AddPoint`
(0049d502), which remakes the rectangle, with its draw, only when the loading flag is down or
the file's rectangle is under 5 tiles both ways, and ends with `UpdateLeader`; last the members
under size 1.0 are counted (`CollectMembersBelowThreshold_0049ddb9`). A member's own fields come
with its unit's record (`EEComplexUnit::Restore` 005e191d): the mother `+0x1e4`, the size
`+0x240`, next growth `+0x314` and next wander `+0x310`.

**The port** (`game::herd_load`, from `original::load` before the start's `AssignHerds`, which
leaves the loaded members in their herds): as read. `rebuild_herd_points` now asks the loading
flag as `AddPoint` does. **[port]** At most eight members a herd are kept, a size factor outside
(0, 1] is grown, the world's last herd id is the highest loaded (`DAT_00918e68` is not in the
players' chunk), and a herd left with no member is dropped.

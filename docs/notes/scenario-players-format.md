# Chunk 5 (EEPPlayerHelper): players and units

Format version: every campaign file has header minor 231 (0xe7); every version branch below is
the one taken for 231 (the loaders' "param_2 != 0 or version >= N" branch, usually the last
one). Little-endian throughout. Proof: `scratchpad/u5.py` (run `scratchpad/run5.py`) parses
chunk 5 of all 37 campaign files to the last byte.

Primitive reads (FSFile vtable): `u8`/`bool` = +0x3c/+0x48/+0x4c, `u16` = +0x50/+0x54,
`u32`/`i32` = +0x58/+0x5c, `f32` = +0x44, raw bytes = +0x60.
`str` = `u32 n` then `n` bytes, the last of which is a NUL (UString::Load and
UWideString::Load read the same thing; the "wide" string is multibyte, not UTF-16).
`pt3` = 3 x f32 (GE3DPoint/GEVector/GEOrientation::Load). `pt2i` = 2 x i32 (FUN_00417198).
`rect4` = 4 x i32 (FUN_00417206). `xform` = 16 x f32 (GETransformation::Load).
`list<T>` = `u32 n` then n x T.

## 1. Helper header (EEPPlayerHelper::Restore, 0053efc5)

| type | meaning |
| --- | --- |
| u32 | player count; 17 in every file (index 0 is the world/Gaia player) |
| u32 | (helper+0x1c) number of players in use, world included (3..14) |
| u32 | (helper+0x18) 1 in every file; probably the local player index (`mLocalPlayerIndex`) |

Then `count` players, each: `u32 kind`, then the player's Load (vtable slot 6):
kind 0 = EEPlayer (EEPlayer::Load, 005575f3), kind 1 = EEComputerPlayer
(EEComputerPlayer::Load, 004321de = EEPlayer::Load then section 4). Kind 3 asserts.
Files: 74 kind-0 players (the world plus the human), 555 kind-1.

## 2. EEPlayer::Load (005575f3, final branch)

1. 10 x u32 (player+0xa44); zero in every file.
2. `u32 n_upgrades` (574 in every file), `u32` (16 in every file, unused).
3. n_upgrades x unit-class upgrade (FUN_00627c45 -> FUN_00627452):
   `u32 class_id` (dbobjects position), `str name` (empty: n=1, one NUL),
   16 x i32 levels (raw 0x40 bytes), `u32` (read then zeroed).
4. RTSPlayer::Load (0055fc01):
   - u8 (player+0x466), u8 (player+0x465)
   - u32 next unit serial (+0x458; the checksum calls it RTSPlayer-UniqueID). **[sure]**
     `RTSPlayer::AddUnit` (0055f8fb) gives a new unit the id `number << 24 | serial` and
     advances it modulo 2^24, except when restoring. In every campaign player it is above
     every serial the player uses.
   - u32 player number (+0x45c; equals the player's index)
   - color: 3 x f32 RGB in 0..1 (GEColor::Load)
   - `str` player name ("World", "Duke of Wellington", ...)
   - u32 unit count (+0x460; equals the units that follow, in all 629 players)
   - 128 hash buckets: `u32 n`, then n units (section 3). A unit sits in bucket
     `unit_id % 128`.
   - u8 (+0x467)
5. u32 next-goal-id counter (global DAT_009424d8; only meaningful from the last player).
6. `bool has_tech_tree`; if set, EETechTree load (005bc1f2):
   `u32 epoch count` (14, asserted <= 14), `u32` (+0x4f0),
   `list<{u32 tech id, bool, bool, bool}>` (researched/available flags),
   3 x u32 epochs (+0x4e4 current epoch, +0x4e8, +0x4ec: e.g. 8,8,8 at Waterloo,
   10,10,10 in WWII; the world has 0,0,13), 14 x u32 (FUN_005bda10, one per epoch).
7. u32 (+0xb0c); `list<i32>` resource stockpile (+0xaf0; 7 entries in every file, slots 0-1
   zero; e.g. Wellington 0,0,2500,3000,600,1500,1500). Slot-to-resource order unverified.
8. `list<group>` (FUN_005529cd): `u32`, `list<u32>` unit ids, `u8`.
9. Player statistics (EEPlayerStatistics::virtual_1, 0055de34; object at player+0x4a8):
   `str` ("Human"), u32, `u32 rows` (31), per row: u32, u8, `list<{u32,u32}>`.
10. u32 (+0xb10), u32 (+0xb14) (population-like counters).
11. 17 x {u32 diplomatic stance toward player i (0 self/allied, 1 hostile), u8}.
12. `u32 n` (2) air traffic controls (EEAirTrafficControl::virtual_1, 005435df):
    `list<{u32 key, list<{u32,u32}>}>`, i32, i32.
13. Selected group (EESelectedGroup::virtual_7, 005f94b3 -> EEGroup::virtual_7, 005f667d):
    u32, `list<u32>` unit ids, u32.
14. u32 (+0xa28), u32, u8 (+0xb3f), u32 (+0x9e0).
15. Civilization (FUN_00521b50; object built by FUN_0052198c): `list<u32>`, u32 (+0x34),
    u32 (+0x38), u8, u8, `str` civilization name ("French", or empty).
16. 20 saved groups (EESavedGroup slot 7 = thunk at 005f90c8 to EEGroup::virtual_7):
    each u32, `list<u32>`.
17. `str` (UString::Load; same civilization name).
18. Queued improvements: `list<{u32 key, f32, list<u32>}>` (FUN_0047bc46 for the list).
19. `list<u32>`.
20. `list<obj>` (FUN_0049e277): 4 x u32, rect4, u16, f32, u8, 7 x u32, 2 x i32, u16, u32,
    pt2i, pt2i, `list<u32>`, 3 x u32.
21. `u32 a`, `u32 b`, then a x b x u32 (+0xab8, rows of 5).
22. u32 (+0xa30).
23. Player events (FUN_0055f047 -> EEPPlayerEvent::virtual_1, 0055e9ee):
    `list<{i32, i32, i32, f32, u8, i32, i32, i32}>`.
24. f32, f32, 4 x u8.
25. `list<{u32, pt2i, u32, i32}>` (FUN_00553b72).
26. `list<u32>`.

## 3. A unit (EEPlayer::virtual_12, 00558cdd)

1. `u32 class_id`: index into the unit-class table DAT_009418a0 = dbobjects position.
2. `bool present`. If 0, nothing more follows (1865 entries, all class 223 "PathPoint").
3. `bool complex`. 1 -> EEComplexUnit::Restore, 0 -> EEUnit::Restore (the class factory
   creates one or the other; no other RTSUnit overrides slot 7).

RTSUnit::Restore (00628d9e), 15 bytes:
`i32 tile_x`, `i32 tile_y` (RTSUnit-TileX/TileY; -10000,-10000 = off map, e.g. garrisoned:
190 complex units), `u32 unit_id` (RTSUnit-UnitID = owner << 24 | serial), u8 (+0x28),
u8 (always 0, cleared on load), u8 (+0x2b). The three bytes are 0,0,1 in every unit.

EEUnit::Restore (00616dd5) adds 16 bytes: u32 (+0x38; 0..6), `f32 hit-point ratio`
(EEUnit::Save writes hp / class max hp; 1.0 for 115534 of 115694), i32 (+0x40; 0, 300, 400,
500, 100000...), u32 (placeholder, written as 0).

EEComplexUnit::Restore (005e191d, from label LAB_005e5047) = EEUnit::Restore, then:
1. `list<i32>`, `list<u32>`, `list<u32>` (unit-id sets; the third is the occupant list `+0x6c`,
   the units this one carries, read from the disassembly at 005e511d).
2. `list<{pt3, f32, f32}>` (waypoints).
3. pt3 position (0,0,0 in every scenario: placement is by tile), xform, u8 (+0x342),
   f32 scale, u32 animation frame, pt3, pt3 (two orientations), i32, i32 (passed to setters FUN_005e7cb7/FUN_005e7cc2),
   u32 (+0x1c0, a unit-class id or 0/-1), u32, 4 x u32 (+0x1cc..+0x1d8; `+0x1d8` is the holder,
   the transport or airport carrying it), u32.
4. `list<f32>` (count stored at +0x2f4).
5. 4 x f32, u32, 4 x u32, f32, f32, 3 x u32, f32, 6 x u32, 2 x f32, 2 x u32, 5 x u32
   (+0x210 .. +0x304; see the function for the field order: the animation `+0x260` at byte 20,
   the reload timer `+0x2a0` at 60, the carried animation milliseconds `+0x2fc` at 104).
6. (LAB_005e5734) u32 (+0x300), u16 (+0x330), 8 x u8 (+0x33b, +0x334, +0x335, the animation hold
   +0x337, +0x33f, +0x33e, +0x336, +0x340), f32 (+0x218), u8 (+0x33a), u32 (+0x1f8), u32, u32.
7. u32 (+0x1dc, the last attacker), u32 (+0x1e0, a reference whose loss strands the unit,
   `notes/players.md` 9.5), f32, u32, u8, u32.
8. u32 (+0x1fc), 2 x f32 (FUN_005e7b7d), u8, color 3 x f32, u8, u8, u32, f32.
9. `u32 n` goal queues (FUN_005f5bad), each: `list<goal>`, u32, u32, u8.
10. u32 (+700), u32 (+0x2c0), u32 (+0x200), u32 (+0x1e4).
11. `list<u32>`.
12. f32, u8, u8, 4 x u32, `u8 flag`, pt2i (FUN_00417198, read whatever the flag),
    i32, i32, f32 (the mana `+0x2d0` over its maximum), i32 (the mana countdown `+0x2cc`), u8, pt3 (via SetX/SetY/SetZ), f32, u32, u16, u32, u8.
13. `list<u32>`, u32, u32, pt3, u32.

A goal (FUN_0062841c chooses the class by type; Restore is vtable slot 17):
`u8 type`; for every type except 15, EEUnitGoal::Restore (006285c3): u32, u8, u32, u8, u32,
u32 (18 bytes); then the type's own fields:

| type | class | own fields |
| --- | --- | --- |
| 1 | EEUGLocation (0061512f) | pt3, u8, f32, u8, u8, u8 |
| 2 | EEUGAttackUnit (0060b38a) | u32, u32, i32, i32 |
| 3 | vtable 00829620 (0060abf7) | pt3 |
| 4 | EEUGBuildRepair (0060ca61) | u32, u8, u8, i32, u8 |
| 6 | EEUGGather (00610679) | u32, u32, u8, pt3, u8, pt3 |
| 7 | EEUGLoadTransport (00614a55 -> FUN_0061382c) | container |
| 8 | EEUGUnloadTransport (00615d7a) | u32, i32, i32, pt2i, pt2i |
| 9 | EEUGPatrol (0061580a) | u32, u32, u8 |
| 10 | EEUGExplore (0060f3fd) | `list<pt2i>`, pt2i, u8, u8, u32 |
| 11 | EEUGCastCalamity (0060e8da) | u32, u32, i32, i32, i32 |
| 12 | EEUGLoadGarrison (00614437) | container, i32, i32, u8 |
| 15 | EEUGHealUnit (00612d04) | no base: `u8 flag`, if set u32, u32 |

An unload goal's two points are the first cargo tile (the shore, `+0x2c`) and then the
destination (the water, `+0x24`), in that order (`Restore` 00615de8 and 00615df5, `Save` 00615f7f
and 00615f88; the decompilation hides which is which); a container's are the container's tile
(`+0x54`) and then the loadable unit's (`+0x5c`).

container (FUN_0061382c) = u32, `list<u32>`, f32, pt3, pt2i, pt2i. Types 5, 13, 14 create
nothing (the original then calls through a null object) and are refused. Only types 1 (31) and
6 (14) occur in the campaign. `scenario::players::goal` reads every type and reports the front
of queue 0 as the unit's goal; `notes/saved-games-format.md` 4 says which word is each target.

## 4. EEComputerPlayer::Load (004321de, final branch) after EEPlayer::Load

1. Combat manager (player+0xb8c; FUN_004708a1):
   - Personnel (EECPPersonnel::virtual_1, 00482d0a): `list<{u32,u32}>`;
     `list<{i32 key, request}>` with request (FUN_00481d95) = `list<{u32,u32,u32,u8}>`, f32,
     i32, u16, i32, pt2i, u32, u32; u32; `list<u32>`.
   - Attack groups (FUN_004513d3): `list<attack group>`, i32. Attack group
     (EECPAttackGroup::virtual_1, 00455a2f): AG task (EECPAGTask::virtual_1 at +0x28);
     `list<{i32 kind, sub-group Load (vtable slot 62)}>`; `list<AG order>` (FUN_00441d0b);
     u32, u16, u8.
     AG base (FUN_0047c5f9) = pt2i, u32, i32, u32 (20 bytes).
     AG task = base, u32, u32, f32, i32, i32, u8, u8. AG order = base, u32, u32, u32, i32,
     i32, u32, u8, i32.
     Sub-group (EECPAttackSubGroup::Load, 0045cfea): `list<{i32 kind, unit}>` (unit Load is
     vtable slot 14 of the EECPAttackSubGroupUnit made by FUN_00455442, 00463d6d in every
     subclass: 71 bytes, `notes/saved-games-format.md` 8; empty in every campaign file, present
     in the user's saved games),
     `list<{pt2i, u32}>`, rect4, AG base, AG base, AG task, i32, i32, f32, 8 x u32, i32, u32,
     i32, 4 x u8, i32, i32.
     Kinds 0/5/8/other (EECPASGLand::Load, 0044aa6b) add: AG base, AG base, u32, i32, u8,
     pt2i, pt2i, `list<{pt2i, u32}>`. Kinds 1/6/7 (Sea, Submarine) and 2 (Air) add nothing;
     3/4 (Sea/Air transport) add EECPASGTransport::Load (00450bf5): `u32` carried sub-group
     id, `i32` (in the user's saved games).
   - Military aid (FUN_0047648f): u32, u8, `u32 n` x {`u8 present`, if set package
     (FUN_00480d08): `list<u32>`, pt2i, u32, f32, i32, i32, u32, u32, u32}, u32,
     `list<u32>`, u32.
   - u32, u32, u8, u8; `i32 n` x task (+0x14) and `i32 n` x task (+0x24), the attack groups'
     task record (EECPAGTask::Load, 0044203e), each list from its last task to its first: what
     Modify AI Military Target listed (`notes/computer_players.md` 6.3), none in any of the
     user's files; u8;
     `i32 n` x u32; `i32 n` x {i32, i32, i32}.
2. Civilization manager (player+0xb90; FUN_0046d4a7):
   FUN_0048c5b2: 7 x `list<u32>`, 7 x i32, 7 x u32, 9 x u8, 4 x u32.
   FUN_00467d18: 14 x `list<{u32, pt2i}>`, pt2i, u32.
   FUN_00485d95: `list<i32>`, 14 x `list<i32>`, u32, i32, u8.
   FUN_0048f8d6: 14 x `list<{u32 class, u32, u16, i32}>`, `list<{u32,u32}>`, i32, u8.
   Then 4 x u8, u32, u8, u32, u8, u8, u8, u32, u32, u32.
   FUN_00499178: `list<{u32,u32}>`, `list<u32>`, 3 x pt2i, f32, f32, u32, u8, u32.
   Then u32, u32, u8.
3. Exploration manager (player+0xb98; EECPExplorationManager::virtual_2, 0047afa9):
   `list<u32>` (FUN_0047bc46), u8, u8, `list<u32>`.
4. u32, u32, u32, 4 x u8, u32, u8.
5. `list<{list<u32>, u32, u8}>` (FUN_004887b3).
6. 155 scalars, in this order (b = u8, f = f32, i = i32, I = u32):
   `bfiffifiiiiifiiiiiiiiiffiifiiiiffffffffffffffffiffiiiiiiiiiiiiiiiiiiiffffiffiffiiiiiiiiiiiiiiifffiiiiiiiiiiiiibbbbbbbbbIiiiiiiiiiiiiiiIiiiiiiiifffIfffI`
   (AI tuning values set in FUN_00431697: timers, thresholds). 570 bytes; read from the
   loader's disassembly, it begins with `+0xefa` (b) and holds the cost reduction on medium
   `+0xbb4` (f) at byte 1, the Cheat toggle `+0xefb` (b) at 438, the difficulty `+0xba4` at 446
   and the reductions on easy and hard `+0xd48`, `+0xd4c` (i) at 474 and 478
   (`scenario::players::Computer`, `notes/computer_players.md` 4.2.1).
7. `list<{u32, i32}>`.
8. 34 scalars: `ibiiiiiiiiiiiiiiiiiiiiiiiifiIIIiii`.

Read and written field for field by `scenario::players_fields` and `scenario::computer_fields`
(`notes/saved-games-format.md` 6). The 155-scalar string in item 6 above is off by one word
somewhere after byte 478: the block is 570 bytes, a byte, 109 words, nine bytes (`+0xefb`, the
Cheat toggle, second) and 31 words, which every computer player in the user's files confirms.

## Coverage

Exercised by data: everything above except the two combat-manager task lists and goal
types 2, 3, 4, 7-12, 15 in the campaigns (decoded from the code, unverified; read since their
layouts are each a few fixed fields and one list); the user's 52 saved games add attack
sub-group members and transport sub-groups, and every players chunk among them reads to its
last byte. A reader should reject the rest with an error rather than guess.

## 5. Adding a unit and writing a new map (the port's editor)

**How the original's editor places a unit [sure].** `EESEAPlaceUnit::Execute` (005994ef) builds
each queued unit through its class: the unit-class table `DAT_009418a0[class]`, vtable slot
`+0x34`, with the owner and a transformation (tilted along the terrain when the class's byte
`+0x5f3` is set, `TerrainTiltAngleAlongY_0051216a`); gates (class field `+0x4b8` = 0x167) take
their tile from the position instead. Buildings that report as such (class slot `+0x54`) are
finished at once (`SetConstructionFinished_005eff65`). The id comes from `RTSPlayer::AddUnit`
(above). Saving then writes whatever the constructor built **[likely: the constructor's
defaults were not read]**.

**What the port does instead.** The editor's new units are fresh entries (section 6). For a
copy of a unit (the editor's Copy and `cargo scenario add`), `scenario::players::add_unit`
copies the entry of a unit of the same class already in the chunk (on the map if one is, then
the shortest entry, so an idle unit with no goals or waypoints), and sets the tile, the id from
the owner's counter (which it advances), hit points 1.0, and for a complex unit the translation
(slots 3 and 7 of the transformation, in tiles: the campaign units stand at `tile + 0.5`
**[sure, from the data]**). The entry goes last in bucket `id % 128`; the bucket count and the
player's unit count grow by one. A class with no unit in the scenario is refused.
**[gap]** Anything else a complex entry holds that names the copied unit (its own unit-id
sets, goals) is copied as it is; the shortest entry keeps that to empty lists in the campaigns.
The population-like counters of step 10 (+0xb10, +0xb14) are not updated, as nothing yet says
what they count.

**A new map [likely].** The port writes a header, a flat map chunk and a players chunk of 17
`EEPlayer`s that own nothing (no upgrades, no tech tree, empty lists), every chunk packed
(`scenario::blank`). Player 1 is "Human" and the others "Computer", each in the colour table's
colour of its slot, as the game the original starts its editor on sets them up
(`EEUIManager::StartScenarioEditor` 0065c75d: strings 0x5048 and 0x7621, colour `i` for slot `i`)
**[sure]**. The map chunk is as `crates/scenario/src/map.rs` reads it: tiles
recording 17 players, heights 0, terrain bytes `(terrain, 0)`, each vertex's colour byte the
terrain type's palette entry picked by the mesh fractal (`notes/rendering.md` 8.2.1), then the
mesh seed, the terrain as default, a zero word and colour set 0 (every campaign map ends
`seed, 17, 0, 0` **[sure]**, the default terrain being 17 there). The header keeps the values
every campaign file agrees on (format 0/231, the slot words 4 and the slot's last flag 1, the
options' words 0, 1, 5 and 8 as 1, 1, 13 and 3) and allows victory. **[gap]** The original
also writes the checksum, generic, camera, trigger, effects, environment, world, physics and
calamity chunks, and 574 upgrades and a tech tree per player; whether it loads a file without
them is untested. The port's readers and the simulation need only the map and the players.

## 6. A fresh entry (`scenario::fresh`)

What the editor saves for a unit its class just made (`EESEAPlaceUnit::Execute` 005994ef,
`EEUnitClass::CreateUnit` 0061eb9d), read field by field from `RTSUnit::Save` 00628e8e,
`EEUnit::Save` 00616ebf and `EEComplexUnit::Save` 005e6c29 against the constructor 005e8394,
`EEComplexUnit::Initialize` 005ed24b, `Reset` 005ecd26 (with its randomize flag) and the class's
`InitializeUnit` **[sure unless marked]**:

- A simple unit (37 bytes): the tile, the id, the bytes 0, 0, 1, `+0x38` the resource type for a
  resource or a building (else 0), hit points 1.0, `+0x40` the class's resource amount when
  `+0x38` is set, a zero word.
- A complex unit: four empty lists; position 0; the transformation; `+0x342` 0; the model scale
  (`class+0x42c`); the animation frame; two zero orientations; `+0x1a4`, `+0x1a8` −10000; no
  class at `+0x1c0`; five −1 references; the action 5000 (idle); the turret angles (one 0.0 per
  turret of the graphic); then the state words of steps 5 to 8 (the bob phase `+0x220` drawn
  `URandom × 2π`, production 100000, the idle animation 7 or 8 with its carried milliseconds,
  the reload `stats+0x138`, transport room `class+0x54c`, a building's `+0x290` 1000, the heal
  interval `class+0x4a4`, ammunition `class+0x5a0`, the stance byte `class+0x613`, the garrison
  over its capacity, colour 1, 1, 1, the −10000 points); the goal queues, each empty (13
  bytes): 4 for the Airport, 2 for objects 0x7e and 0x7f and unit classes 2 and 3, else 1
  (`EEUnitClass_cpp_00620eed`); mana 1.0 when the class has mana and its countdown; cloaked
  (`class+0x60e`, or a gate); the default stance's place in the behaviour table; the list
  `+0xcc` of three zeros; the water mode (2 or 3 for classes that may swim, by movement kind).

With one queue and no turret the entry is 561 bytes, the commonest complex entry of the
campaigns (5838 of them; 574, two queues, is the next, 14406), which is the evidence that the
campaigns' idle units are such entries. The port fills the class's fields from the rules and
`dbobjects`, and the unit's own (animation, frame, carried milliseconds, mana countdown, place)
from the world that made it. **[gap]** The speed floor (`stats+0xbc`), the bob phase (the port's
factory draws it but keeps no field) and the turret count are written 0; a building's animation
comes from the placement preview (`+0x290` of the ghost), not read.

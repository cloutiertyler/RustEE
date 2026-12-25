# Empire Earth random maps: design notes from the decompilation

Scope: how the base game builds a random map, as input for a faithful port. The work is split
across two binaries:

- `Empire Earth.exe` (class `EERandomMap`, `C:\sssi development\Empire Earth\Random Map\
  EERandomMap.cpp`, functions 0066ae3b..0066f59d) owns the driver, the retry loop, the
  hand-off to the real map (`EEMap`/`GETerrainMesh`), terrain painting and unit creation.
- `Default.dll` (decompiled in `decomp/src/default/`, names in `named/src/default/`) is a
  plug-in. It reads the `.rmv` script and does the geometry: land and water, heights, start
  positions, resources and forests. EXE addresses are written `FUN_00xxxxxx` or by their
  derived name. DLL addresses are written `FUN_1000xxxx`.

The behavior described here was read from the code. The constants come from `.rdata` in
`binaries/Empire Earth.exe` and `binaries/Default.dll`. Random-generator call targets were
checked in the disassembly, because Ghidra drops `ECX`. Scripts are the user's own files in
`game/installed/Empire Earth/Data/Random Map Scripts/`; they are summarized below, not copied.

Confidence tags: **[sure]** means read directly and consistent across several functions.
**[likely]** means there is one clear reading. **[guess]** means plausible but not confirmed,
and **[gap]** means not found.

---

## 1. Shape of the system

Random maps are **data driven**. The EXE does not hard-code a map type.

- At startup, `EERandomMap_cpp_0066d6ac` (Initialize) enumerates plug-ins of type `'rmap'`
  (`PIMModule::GetModule`, `sType = 0x726d6170`). It then scans
  `Data\Random Map Scripts\*.rmv`. A top-level script becomes a selectable map type when its
  `UseMapGenerator "<name>"` names a loaded plug-in. Its display name is the string resource
  given by `StringTableID`. The generator list is `sRandomMapGenerators` (`DAT_00943524`, with
  0x38-byte entries; the plug-in name is at `+0x2c`). **[sure]**
- The base game ships one plug-in, `Default.dll`. Its `PIMGetType` returns `pamr`, which is
  `'rmap'` read little-endian. It exports `EERMPIM*` entry points (§4). **[sure]**
- The seven shipped map types all use the `"Default"` generator: Continental, Highlands,
  Large Islands, Mediterranean, Plains, Small Islands and Tournament Islands (string ids
  27000..27006). **[sure, from the files]**
- Each top-level script includes common files: climate, conditions, terrain painting,
  initial units and forests. It then includes a per-size file such as
  `Continental\Continental Medium`. The per-size files set the numbers, usually again per
  player count. **[sure, from the files]**

`db\dbrandommap.dat` is read by `FUN_004d4647`, but its records are discarded
(`schemas/dbrandommap.terrain_band.tsv`). Terrain painting comes from the scripts' own
`DeclareRandomMapTerrain` and `RandomMapTerrainRange` keywords. **[likely: that table is
legacy]**

## 2. Entry point, inputs and seeds

### 2.1 Who calls it

`EEGameState_cpp_0052599b` builds the `EEMap` when a game starts. When the game settings say
"random map" (`settings+0x3d8 == 0`), it calls
`EERandomMap_cpp_0066d402(settings, …, playerIndexOfViewer, settings+0x3a8 (script name),
seed, map, &cameraStart)`. **[sure]**

The seed is `DAT_0091977c + 0x54`, the game's map seed:

- **Multiplayer:** `EEMStartLoading::Execute` (004bee57) copies the seed in the message
  (`+0x14`) into both the synchronized `URandom` (`DAT_00919774 + 0x18`) and the map seed.
  Every peer therefore starts from the same integer. **[sure]**
- **Scenario editor's "create random map":** `FUN_00593a23` reads the seed from an edit box,
  or draws one as `URandomIntegers::Generate(0, 1000000)` on a local generator. **[sure]**

### 2.2 Inputs

| Input | Where | Notes |
| --- | --- | --- |
| map type | the `.rmv` name (`settings+0x3a8`), matched case-insensitively to `sRandomMapGenerators` | **[sure]** |
| map size | `settings+0x3dc`, from 0 to 5 | gives the side length (§3) **[sure]** |
| player count | the player vector at `this+0x408`, minus one for gaia | becomes `$PlayerCount` (`S+0x258`) **[sure]** |
| start epoch | `settings+0x3e0` | becomes `$StartEpoch` (`S+0x254`) **[sure]** |
| teams | the players' diplomacy table (`player+0x9e4`) | `EERandomMap_cpp_0066c616` groups players into teams **[likely]** |
| seed | described above | |

No "resource level" input was found in the generator. Starting resources are handled
elsewhere (`dbstartingresources`). **[likely]**

### 2.3 Random generators: none of them is the game's synchronized one

Every generator is the engine's `URandom`, a linear congruential generator **[sure]**
(`URandom::URandom` 100020cc, `Generate` 10002117, `NextInSeries` 10002167,
`URandomIntegers::Generate` 10002196 in `Low-Level Engine.dll`):

```
state = (214013 * state + 2531011) mod 2^31        (u32 wrapping multiply-add, then mod)
NextInSeries() = state
Generate()     = state / 2^31 as f32               (computed in x87 extended, stored f32)
URandomIntegers::Generate(lo, hi) = round(Generate() * (hi + 1 - lo) + lo), where hi+1 → hi
URandom(0) seeds state = 1; any other seed is used as is.
```

`EERandomMap` holds a settings struct **S** at `this+4`, which is what the DLL receives.
`EERandomMap_cpp_0066dc35` stores the one map seed in three places **[sure]**:

| Generator | Location | Used for |
| --- | --- | --- |
| **R0** (`URandom`) | `S+0x00` | float draws: `Generate`, and `NextInSeries / 2^31` |
| **R1** (`URandomIntegers`) | `S+0x10` | integer draws (`Generate(lo,hi)`), and the retry seed |
| **RF** | local to `U2DFractal::ComputeFractal` (engine 1005f6da), seeded from `S+0x3b0` (= seed) on every call | the height fractal and the terrain-region fractal |

The map therefore depends only on the seed, the script files and the inputs above. It never
touches the in-game synchronized `URandom`. Generation happens before the first tick, so it
does not disturb the lockstep stream either. **[sure]**

### 2.4 Retries

`EERandomMap_cpp_0066d402` runs up to **11 attempts**, the loop `while !ok && attempts <= 10`.
**[sure]** Each attempt:

1. Constructs a fresh `EERandomMap` (ctor 0066ae3b, which resolves the plug-in's exports).
2. Runs `EERandomMap::CreateRandomMap` (0066c48f).
3. Runs the playability check `EERandomMap_cpp_0066b631` (§5.9).
4. Draws the next seed from that attempt's **R1**:
   `seed = fistp(R1.Generate() * 2000001.0f)`, with 2000001 turned into 2000000. Rounding is
   to nearest under the default x87 mode, of the product stored as `f32`; the draw itself is not
   stored before the product (0066d55b..0066d573), which matters for about 4 draws in 100. The disassembly at 0066d556 shows
   `lea ecx,[esi+0x14]`, which is R1. **[sure]**

The new seed is used only if the check failed. The map object is destroyed and rebuilt, so all
state is reset except the seed. The last attempt is kept even if it fails. **[likely]**

A failed attempt does not run to the end. `EERandomMap::RunGenerationStages_0066b434` runs the
check itself after the heights reach the mesh (stage 13) and returns 9 at once when it fails,
before painting, resources, forests and units (stages 14 to 19). The next seed is therefore
drawn from R1 as the land, flat and height stages left it, and the last attempt, if it fails,
leaves the map with heights but no painting or objects. **[sure]** (0066b434: the check's
result guards the whole tail of the function.)

`CreateRandomMap` returns a camera start: the viewer's start position plus 0.5, and the base
height of the tile under that point. With no viewer, it returns `((N + 1)·0.5, (N + 1)·0.5)`
and the base height of tile `(N/2, N/2)`. The viewer (1-based) indexes the record vector,
which keeps the players' order (§5.3), so the camera opens over the viewer's own start.
**[sure]** (0066c48f; ported as `random_map::units::camera`.)

## 3. Map sizes and types

Sizes come from `FUN_00524e1f`, and are square **[sure]**. They do not depend on player
count.

| Size | `settings+0x3dc` | width = height (tiles) | `$MapSize` | DLL working grid |
| --- | --- | --- | --- | --- |
| Tiny | 0 | 42 | `TinyMap` | 128 |
| Small | 1 | 58 | `SmallMap` | 128 |
| Medium | 2 | 75 | `MediumMap` | 256 |
| Large | 3 | 105 | `LargeMap` | 256 |
| Huge | 4 | 160 | `HugeMap` | 512 |
| Gigantic | 5 | 220 | `GiganticMap` | 512 |

The script size class is recomputed from the width with thresholds <43, <59, <76, <106,
<161 and <221 (`EERandomMap_cpp_0066dc35`). **[sure]**

The real map is the diamond inside an `N × N` grid with `N = width + height` (see
`notes/world.md` §1.2). The DLL works on a **power-of-two** grid of side `G`
(`EERandomMap_cpp_0066e07e`, stored at `S+0x380`). `G` is the smallest of 64, 128, 256, 512
and 1024 that exceeds `2·width`. It has `G+1` vertices per side. **[sure]**
`EERandomMap::CreateValidMap` (0066c836) marks the cells that are real mesh vertices in the
allowed-cell grid `S+0xf0`. Nothing is generated outside it. **[sure]**

### 3.1 Tiles, border lines and the allowed grid **[sure]**

Three predicates, each from the code, all ported in `random_map::positions::Shape`:

- **A tile exists** (`FUN_005182e2`): row `y` holds `x` from `H − 1 − y` (falling to 0, held
  two rows, rising) to `H + y` (rising to `N − 1`, held two rows, falling): the closed diamond
  `x + y ≥ H − 1`, `x + y ≤ 2W + H − 1`, `y − x ≤ H`, `x − y ≤ H`. The four edge lines hold
  tiles. `Shape::on_map`. The land budget's base `S+0x3b8` is their count (`FUN_00513ae5`:
  `N² − 2(round(0.5·(H − 1)·H) + round(0.5·(W − 1)·W))`).
- **The border lines** themselves are refused by the pathing modifiers and by the random map's
  starting units, walls and herd animals (`PlaceStartingUnitsAndWalls_0066b921`,
  `PlaceWall_0066c8ea`). `Shape::on_border`.
- **The allowed grid** `S+0xf0` (`CreateValidMap` 0066c836) marks the mesh's vertices: vertex row
  `y` from `GETerrainMesh::CreateFlatMesh`, one wider than the tile rows and held three rows at
  each edge, which are exactly the corners of the existing tiles, reaching column and row `N`.
  Everything the plug-in tests (land growth, the push, resources, cliffs cells, footprints,
  ambient boxes) reads this grid. `Shape::allowed`; the port keeps the plug-in's grids `N + 1`
  a side (`Shape::cells`), the tile grids `N`.

The port first used the open diamond (edge lines excluded) for all three, about `2N` tiles off
on every map.

Player counts from 2 to 16 are expressible (`Is2Players`..`Is16Players`). The size files cover
the counts the designers tested; for example Continental's comment lists Tiny for 2 players
and Small for 2 to 4. **[sure, from the files]**

## 4. Order of work

`FUN_0066f4a6` performs the set-up. `EERandomMap_cpp_0066b434` performs the stages and calls
the DLL through function pointers at `this+0x3d4..0x3fc`. A non-zero result aborts the run.
`FUN_006620a1` calls between stages only advance the progress bar. **[sure]**

Set-up, in order:
1. `EERandomMap_cpp_0066dc35` seeds R0, R1 and RF. It sets `$MapSize`, `$PlayerCount` and
   `$StartEpoch`, and builds name-to-id tables for units (flag `+0x5f9`), terrains and cliffs,
   so the script can name them.
2. **`EERMPIMSetRandomMapValues`** (DLL `FUN_1000c268`) parses the script into S. Script
   draws happen here, in script order (§5.1).
3. `EERandomMap_cpp_0066e07e` sizes the grids and computes the placement rings (§5.2).
4. `EERandomMap::CreateValidMap` marks the allowed cells.
5. `EERandomMap_cpp_0066c616` builds the team list.

Generation stages, in order:

| # | Stage | Code | Draws |
| --- | --- | --- | --- |
| 1 | player start positions | DLL `EERMPIMGeneratePlayerPositions` → `FUN_10002438` | R0 |
| 2 | neutral land centres | `EERMPIMGenerateNeutralPositions` → `FUN_10002173` | R0 |
| 3 | land/water map | `EERMPIMCreatePlayerLandWaterMap` → `FUN_1000149a` | R0, R1 (interleaved) |
| 4 | (stub, returns 0) | `EERMPIMCreateNeutralLandWaterMap` | none |
| 5 | the water list fish draw from | EXE `EERandomMap_cpp_0066b369` | none **[likely]** (§5.11) |
| 6 | flat areas | `EERMPIMCreateFlatMap` → `FUN_1000115e` | R0, R1 |
| 7 | height map | `EERMPIMCreateHeightMap` → `FUN_1000a301` | RF, R0 |
| 8 | shallows | `EERMPIMGenerateShallows` → `FUN_10002c87` | R1 |
| 9 | filter, only if `FilterHeightMap` (`S+0x3cd`, default on; every shipped script turns it off) | `EERandomMap_cpp_0066cc8c` → `EERMPIMFilterHeightMap` → `FUN_1000a38a` | none |
| 10 | spike smoothing and coast clamp | EXE `EERandomMap_cpp_0066cca2` | none |
| 11 | cliff texture, then the cliff painter | `FUN_00513923(CliffTexture)` → `FUN_00512fb0` | none |
| 12 | heights into the mesh, water and shorelines | `FUN_0066f59d` | none |
| 13 | playability check, failing with code 9 | `EERandomMap_cpp_0066b631` | none |
| 14 | terrain painting and ambient objects | `EERandomMap::PaintTiles` 0066eb76 | RF (new), R0 |
| 15 | cliff painter again, then start-area reservation | `FUN_00512fb0`, `EERandomMap_cpp_0066e482` | none |
| 16 | resources and herds | `EERMPIMGenerateResources` → `FUN_10002bc6` | R1, R0 |
| 17 | forests | `EERMPIMCreateTrees` → `FUN_10001b86` | R0, R1 |
| 18 | starting units and walls | EXE `EERandomMap_cpp_0066b921` | R0 |
| 19 | create resource objects | EXE `FUN_0066f0d5` | R1, R0 |
| 20 | store `MapCharacteristics` (`S+0x3c4`) in the map at `+0x181730` | `EERandomMap_cpp_0066b434` | none |

All iteration is over `std::vector`s and grids in index order. There are no hash containers.
Ties go to the lowest index, because comparisons are strict `<`. Distances are computed on the
x87 in extended precision and stored as `f32`. **[sure]**

## 5. The stages

### 5.1 Script language (DLL `FUN_1000c268`, keyword table `FUN_1000c6d0`, dispatch `FUN_1000dfb6`, conditions `FUN_1000fb67`)

- **Lines.** Each line holds a keyword and its arguments. Comments start with `//`. **[sure]**
- **Directives.** `#define (NAME, value)`, `#if`/`#elif`/`#else`/`#endif` and
  `#include "relative\path"`. Includes are relative to the scripts directory and use no
  extension. Include guards use `NOTDEFINED(X)`. **[sure]** The first `#define` of a name
  stands: a later one is ignored, because the reader puts it in a `std::map` with `insert`
  (`FUN_1000dbb8`; `FUN_00404c22` in `rmvparse`) **[sure]**. Two shipped scripts define a name
  twice with different values. Plains Gigantic sets `kConvergentSampleSize` 5 and
  `kConvergentThreshold` 8 at its top and others in each player count's part, and it and Plains
  Huge ask for two berries a player in the first two epochs and then for one. The port let the
  last one stand until 2026-12-22, so every Plains map at Gigantic, and those at Huge starting
  in the first two epochs, differed from NeoEE's.
- **What the reader passes over**, as NeoEE's own scripts need (the port refused or misread each
  until 2026-12-22). A line whose keyword is unknown does nothing (`FUN_1000fece` returns 0)
  **[sure]**. An include that does not open is left out (`FUN_1000de77` reads on when `fopen`
  fails) **[sure]**. A path takes either slash, as Windows does. A block still open at the end
  of the text just ends **[likely: nothing in `FUN_1000de77` looks at the stack after the last
  line]**. An integer keyword's number stops at its point (`sscanf("%d")`, `FUN_1000baed`), so
  `kMinIntElevation -0.5` is 0 **[sure]**.
- **Conditions.** `DEFINED`, `NOTDEFINED`, `EQ`, `NE`, `LT`, `LE`, `GT`, `GE`, AND, OR, NOT
  and `PERCENT(n)`. The operator ids are [sure]; the spelled names of the logical ones are
  [likely].
- **Predefined symbols.** `$MapSize`, `$PlayerCount` and `$StartEpoch`, the size and epoch
  names, `IslandMap`, `WaterlessMap`, `true` and `false` (`FUN_1000d40c`). **[likely]**
- **Random values, all drawn at parse time in source order and only in taken branches**
  **[sure for the draws; likely for "only taken branches"]**:
  - `PERCENT(n)`: no draw when n is 0 or 100. Otherwise the condition is true when
    `R1.Generate(0, 99) <= n-1`. An `#if PERCENT(55) … #elif PERCENT(45)` chain makes two
    draws when the first test fails. This is how `Map Climate` picks grass, winter or desert.
  - `Between(a, b)`: for an integer attribute, `R1.Generate(a, b)`. For a float attribute,
    `a + (b - a) * R0.NextInSeries() / 2^31`.
  - `OneOf(v1, …)`: `R1.Generate(0, count-1)`.
- **Names that name nothing.** A numeric keyword whose argument is neither a number, a
  `Between`, nor a known name (an undefined `#define`) is logged as an unknown keyword
  (`FUN_1000bbce`, the branch where the keyword lookup returns 0) and its argument is left at
  the reader's sentinel: `FUN_1000b94e` (integers) and `FUN_1000c15f` (floats) set the slot to
  `0xBAADF00D` before each token, so the keyword takes −1163005939, or the same bits read as a
  float (`0xCE8AA420`, −1163005952) for a float keyword. **[sure]** This happens in the shipped
  data: Plains Gigantic for 9 to 16 players, and Continental and Mediterranean Tiny for 11, do
  not define `kMinimumStartPositionToMapEdge`, `kOuterPushFromMapCenter` and
  `kInnerPushFromMapCenter`, which the top-level scripts use. A push of −1.16e9 moves every
  record a billion tiles away, every try fails (subtracting 1.0 does not change an `f32` that
  large), and the records keep their relaxed positions (§5.3). **[sure]**
- **Normalization.** After parsing, every elevation attribute is normalized to
  `(v - MinIntElevation) / (MaxIntElevation - MinIntElevation)`. Heights are in [0, 1] from
  then on, and sea level is `L = -Min / (Max - Min)`. **[sure]**

The settings offsets of every keyword are recorded with the DLL readers' findings. The ones an
implementation needs are cited in the sections below.

### 5.2 Rings (EXE `EERandomMap_cpp_0066e07e`) **[sure]**

- **Usable radius.** Let `P` be the largest absolute value in the start-area rectangle
  `S+0x220..0x22c` (§5.9). Then `R = (N - P) · 0.35355339`, where the constant is 1/(2√2): the
  diamond's half-diagonal. `R` is never stored: it stays on the x87 stack, and only its products with
  the four fractions are rounded to `f32` (0066e40c..0066e448). Rounding `R` first moves a bound by
  one unit in the last place for some `N`, `P` and fraction, and the relaxation of the neutral
  centres (§5.4) can grow that into whole tiles. Until 2026-12-21 the port did so, and built another
  map than NeoEE from some seeds: the player starts agreed and the land did not (`lan2` and `lan12`
  in `notes/private/playtest.md`, whose checksums after tick 0 now equal NeoEE's).
- **Centre.** The centre is `(N/2, N/2)`.
- **Player ring** (`S+0x230`): from `R·PlayerInnerRadius` to `R·PlayerOuterRadius`.
- **Neutral ring** (`S+0x240`): from `R·NeutralInnerRadius` to `R·NeutralOuterRadius`.

Continental Medium for 2 players, for example, uses 0.65..0.85 for players and 0.2..0.5 for
neutrals.

### 5.3 Player start positions (DLL `FUN_10002438`)

1. **Records.** The DLL makes one 0x3c-byte record per player, in the players' own order (ids
   from 1 up; step 4 writes each member's point into the record of its id). The vector is
   at `S+0xe0` (begin `+0xe4`). Each record holds an id at `+0x2c`, a position at
   `+0x20/+0x24`, a team at `+0x30`, `neutral` at `+0x38`, `outer` at `+0x39` and `pushed`
   at `+0x3a`. **[sure]**
2. **Scatter** (`FUN_1000b0fc`). For each record in order: radius
   `r = inner + (outer - inner)·R0.NextInSeries()/2^31` (uniform in radius, not area), then
   angle `R0.Generate()·2π`. The position is the centre plus `(0, r)` rotated by that angle.
   **[sure]**
3. **Relaxation**, with no draws **[sure]**:
   - A step (`FUN_1000b1f0`) takes the closest pair by *squared* distance (`FUN_1000af40`, the
     first i<j), moves `a` by `+v` and `b` by `−v`, `v` the normalized `a − b`, and returns a
     point to the ring along its normalized offset when its squared distance from the centre
     is above `round(outer²)` or below `round(inner²)` (each square stored, then rounded).
   - Batches of `ConvergentSampleSize` steps sum the closest squared distance after each step
     until a batch's mean differs by less than `ConvergentThreshold` from the last (the first
     from 0), or `MaxLoopCount` batches pass (`FUN_1000ae2c`, which returns the mean).
   - Then, from 0, keep stepping while the closest squared distance is at most that mean, at
     most `MaxLoopCount` steps (`FUN_1000ad52`; the disassembly at 1000ad5e ends the loop on
     `ja` past the mean or on the count, which Ghidra's condition reads otherwise). Outer
     neutrals relax the same way against the fixed players (`FUN_1000aeb3`, `FUN_1000ad9b`)
     **[sure]**: the closest pair (`FUN_1000afa8`) takes each outer neutral `i` in order, every
     later neutral and then every player, first on ties; the step (`FUN_1000b419`) moves `i` by
     `+v` and then, unless the pair's other point is a player (found by address in the player
     list), the other by `−v`, with the same ring return as above. Ported
     (`positions::relax` with the players fixed).
4. **Team assignment** (`FUN_1000263c`), deterministic **[sure]**. The team list comes from
   `EERandomMap::BuildTeamList_0066c616`: in player order, each player not yet on a team starts
   one, and every later player toward whom it is allied (its stance `player+0x9e4` toward the
   other's id is 0) joins it **[sure]**. Only the chain follows this team order
   (`random_map::catalog::team_list`); the records, and every later stage that goes "per player",
   keep the players' order (`Starts::order`; until 2026-12-21 the port grouped them by team, which
   differs only when teams interleave, as in players 1 and 3 against 2).

   - For each candidate start point `c`, a walker starts at `c + (0.01, 0)` (`DAT_10017138`)
     and gives each team, in order, its size's worth of nearest remaining points
     (`DistanceToSquared`, first of equals), adding each squared hop (stored `f32`); after each
     team, while points remain, the squared distance to the nearest one is taken back off
     without moving, so hops between teams are free **[sure]**.
   - Keep the cheapest walk (strict `<` from `FLT_MAX`) and give chain j to team j. Team
     members therefore end up adjacent on the ring.
5. **Team spread** (`FUN_100034e8`) **[sure]**, every team of two or more, whatever the
   setting: each member's radius (`GetMagnitude`) and angle `UMArcTan2(−dx, dy)`, kept
   relative to a running mean (the first member's angle, then moved by each later member's
   wrapped difference over its count, earlier relative angles moved back by the same,
   `FUN_10003aad` wrapping into `[−π, π]`); an exchange sort by relative angle; gaps above the
   limit closed from the middle member outward; then each member placed again at the mean plus
   its angle, `(0, r)` turned by `SetOrientationYPR`. The limit is the script's degrees times
   `DAT_10017308` (π/180 as an `f32`); unset, 360 unconverted (`DAT_100172b0`).
6. **Push** (`FUN_10003ae0`). Move each record outward from the map centre by
   `OuterPushFromMapCenter` (outer records) or `InnerPushFromMapCenter` (inner records).
   - Accept the rounded position if it is inside the grid, allowed, and its box of half-size
     `MinimumStartPositionToMapEdge + WaterBorder` is allowed at all four corners. Players also
     add the start-area half-size.
   - Otherwise reduce the push by 1.0. It may go negative, which pulls toward the centre. Try
     up to `MaxLoopCount` times, and keep the old position if every try fails.
   - An accepted record takes the **rounded** position: the starts are whole tiles
     (`pfVar1 = (float)uVar3`). **[sure]**
   - The players' margin is `round(max(|maxX − minX|, |minY − maxY|))` of the start box
     (§5.9) plus `MinimumStartPositionToMapEdge + WaterBorder`, both integers; neutrals use
     only the latter. Records already pushed (`+0x3a`) are skipped. **[sure]**

   The direction **[sure]** (disassembly 10003c26..10003cbc) is `GEVector::Normalize` of the
   offset from the centre `(W, H)`, each difference stored: the reciprocal of the double root
   times each component, stored (a zero vector within 1e−4). A try's point is
   `round(f32(ux·push + x))`, `round(f32(y + f32(uy·push)))`; it must be inside the working
   grid (`G`, unsigned), allowed, and `FUN_10013628` must find the four corners `x − m`,
   `x + 1 + m` by `y − m`, `y + 1 + m` allowed: the tile's box widened by the margin, one more
   on the high sides than the port first read.

There is no explicit fairness rule. Equal treatment comes from the common ring, the
relaxation, and the per-player resource rules in §5.10. **[sure]**

### 5.4 Neutral land centres (DLL `FUN_10002173`) **[sure, except where noted]**

`NumOuterNeutrals` and `NumInnerNeutrals` are extra land-growth seeds. They are not players.

- **Outer neutrals** are scattered on the *player* ring. They are relaxed against each other
  and against the fixed player points (`FUN_1000aeb3`, `FUN_1000ad9b`). Their team is −15.
- **Inner neutrals** are scattered on the *neutral* ring and relaxed among themselves. Their
  team is −16.
- Both are then pushed as in §5.3, without the player start-area margin.

All draws come from R0, continuing the same sequence. Each kind is relaxed only when it has two
records or more (`FUN_10002173` tests the count before relaxing). **[sure]**

The relaxation (step `FUN_1000b419`, `FUN_1000b1f0`) is sensitive to the last bit. Moving one
scattered outer neutral by one unit in the last place changed the final whole-tile centres for some
of the fifteen in `lan2`, `lan3`, `lan8`, `lan12` and neoee-31, and for none in `lan9`, `lan11`,
`lan13` and neoee-29, so every store in the scatter counts. The scatter's angle is one: the draw's
quotient times 2π is stored once, after the product (1000b18e..1000b1b0).

### 5.5 Land and water (DLL `FUN_1000149a`, factory `FUN_10006fd5`)

- **Budget** **[sure]**:
  - Total land `T = round((PercentLand + LandfillPercentage) · cells)`, where `cells` is
    `S+0x3b8`.
  - Each player gets `round(T·((1 − OuterNeutralPercentLand) − InnerNeutralPercentLand) /
    players)`, the share stored, the quotient stored then rounded (`FUN_1000149a` at 10001547).
  - Each inner neutral gets `round(T·InnerNeutralPercentLand / NumInner)`; outer neutrals
    likewise. (The port first truncated these.)
  - **A kind with no records has no share** **[sure]**: the settings reader's tail
    (`FUN_1000c268`) clears `InnerNeutralPercentLand` (`S+0x28c`) when `NumInnerNeutrals`
    (`S+0x394`) is 0, and `OuterNeutralPercentLand` (`S+0x2b8`) when `NumOuterNeutrals` (`S+0x398`)
    is 0, so the players take it. Small Islands Huge for 6 players sets 0 outer neutrals with a
    12% share: the players' islands are a sixth of half the land (about 1,700 tiles), as the
    user's saves show, not of 38%. The flat budget (`FUN_1000115e`) reads the same cleared
    shares. Ported (`land::neutral_shares`).
- **Clumps.** Each record grows `LandClumps` clumps of about `tiles/clumps` cells, with its own
  `LandChaos`. **[sure]**
- **Acceptance.** A cell must be allowed and unowned. With `WaterBorder > 0`, one more check
  applies **[sure]**:
  - draw `R0.Generate()`;
  - compute `d = round((0.75 + 0.25u)·WaterBorder)`;
  - reject the cell unless the box `FUN_10013628` reads, corners `x − d` and `x + 1 + d` (and
    likewise in `y`), lies on the allowed grid (the port first tested corners at `±d`).

  This draw happens for every candidate cell.
- **Rivers (the island variant).** The land factory `FUN_10006fd5` builds an `EELandClumps`
  (`FUN_10008f5a`) when `RiverWidth` (`S+0x3b4`) is 0 and an `EEIslandClumps` (`FUN_10008b0a`,
  vtable 100171ec) otherwise. Large Islands, Small Islands and Tournament Islands set it, to
  values from 2 to 19 by size and player count, so this is the shipped island maps' land.
  **[sure]** (The old reading that no script used it was wrong.)
  - *Clump circles.* `S+0x1a4` holds one list per record, sized to the record's clump count
    when its clump object is built and zeroed, of `{x, y, radius}` (12 bytes). When a clump
    starts (`EELandClumps::virtual_4`, slot 4) its entry becomes the start point with radius
    0. Every cell the record takes (`EELandClumps::virtual_8`, slot 8) widens the current
    clump's radius to the cell's distance from its centre if that is larger (`FUN_100092e6`:
    compare squared, then `sqrt` in double precision, stored as `f32`). Clumps not yet started
    sit at the origin with radius 0. **[sure]**
  - *Acceptance.* The island class overrides only slot 2, the candidate test (10008b80, which
    Ghidra folded into its neighbour): the cell must first pass the land test
    (`EELandClumps::virtual_2`: free, and the `WaterBorder` draw), and then `FUN_10008bb2` must
    find no clump nearby. That draws a gap `R1.Generate(lo, W)` as an integer, with
    `lo = 3W/4` (integer division) when `W > 1` and 1 otherwise, and refuses the cell when
    `dist²(cell, centre) ≤ (gap + radius)²` for any clump of any other record. With
    `TeamGrowth` (`S+0x3cc`) the test skips records of the same team instead of only the
    record itself. The gap is drawn once per candidate that passed the land test, before the
    search. **[sure]** (disassembly at 10008b80..10008c40.)
  - Since a clump's circle covers its cells, two records' cells always end more than
    `3W/4` apart: the islands are separated by water at least that wide.
- **The clump machinery (2026-11-27)** **[sure: disassembly of `Default.dll` 10007272..100092e6;
  ported in `random_map::clumps` for the land and flat stages]**. One clump object per record
  (`EEClumps`, vtable 10017190; land `EELandClumps` 10017218, islands `EEIslandClumps` 100171ec,
  flat `EEFlatClumps` 100171c0). The driver (`FUN_1000149a`) gives each record `per = share /
  clumps` (integer) cells per clump and a size `round(f32(sqrt(per)))` (CRT double root,
  stored), builds the object and calls its init (`FUN_100079a4`) with the record's `f32` point:
  every clump's target is `per`, clump 0's point is the record's point, and the heading is
  aimed at once (the fallback below), so the init already draws R0 and, through slot 2, R1.
  Records are built and aimed in record order before any growth; a record's island circles
  exist (at the origin) only once its object is built.
  - **One call per record per round** (`FUN_1000788f`; at most `MaxIterationsClumpGrowth²`
    rounds, until a round in which no call did anything): a clump with nothing taken starts
    (slot 4, `FUN_10009019`: the floors of its point must pass slot 2, which draws; the frontier
    is cleared, the cell taken, a player's clump 0 stamps its start box; the circle is written
    either way), and a refused start ends the record. A full clump (`owned == target`) ends the
    record if it was the last, else gets up to `MaxLoopCount` marches (slot 7), each failure
    followed by the fallback aim. With the frontier empty, slot 9 (`FUN_100081bd`) ends the
    clump at what it holds and appends a clump with the rest of the target (and a circle at
    the origin). Otherwise up to `MaxIterationsClumpGrowth` growth tries until one takes a
    cell. Every failure ends the record, still counting as progress that round.
  - **A growth try** (`FUN_100073a5`): `R1.Generate(0, n − 1)` for the frontier entry, then
    `R1.Generate(0, 3)` for the first direction, in the order `(x, y + 1)`, `(x + 1, y)`,
    `(x, y − 1)`, `(x − 1, y)` (`x` is the point's first coordinate, the grids' row); the first
    cell slot 2 accepts is taken; after four refusals the entry is erased, order kept, and the
    try fails. (The port first tried `x` first and counted an erase as progress.)
  - **Taking a cell** (slot 8, `FUN_10008084`): counted, pushed on the frontier only when a
    neighbour is free, then each taken neighbour left with no free neighbour is erased from the
    frontier (`FUN_10008104`). The land class writes the owner after this (`FUN_10009265`), so
    its pruning never fires; the flat class marks first, so its does.
  - **Fallback aim** (`FUN_10007e4a`): the heading cleared; up to `MaxLoopCount` tries, each
    turning `(f32(size + 1), 0, 0)` by `u·2π − π` (`u = R0.NextInSeries/2^31` on the stack, the
    angle stored) through `SetOrientationYPR(angle, 0, 0)` and `Apply(GEVector)`; the turned
    vector is the heading, and the first whose cell (floors of point plus heading) passes slot
    2 and has a free neighbour ends the search, the heading normalized. Its result is ignored.
  - **March** (`FUN_10007b74`, slot 7): the heading times the clump's size, once; up to
    `MaxLoopCount` tries, each turning it by `(u·2π − π)·chaos`; the walk starts at the rounded
    point plus the turned vector and steps along the turned vector's larger axis
    (`round(1.99999·n)`: 1 or 2 cells; ties take the second axis), at most `MaxLoopCount` steps,
    stopping when it heads out below 0 or past `2·side`; the first cell passing slot 2 with a
    free neighbour (`FUN_10007b42`) becomes clump `index + 1`'s point and the turned vector,
    normalized, the heading.
  - **Growth to completion** (`FUN_1000779b`, flat): each clump starts (a refusal ends the
    record), then up to `MaxIterationsClumpGrowth · per` tries while short, an emptied frontier
    moving the rest to a new clump; then the march as above.
  - **The flat class** (1000894b, 10007ad5, 10007a9d, 1000881c): free and taken read the flat
    grid alone (water is free); slot 2 also needs the record's own land (`FUN_1001372f`); the
    stamp flattens every allowed, not yet flat cell of the box, whoever's land it is. The flat
    budget's player share `(1 − outer) − inner` is stored first (100011e7).
- **Integer draws** **[sure]**: `URandomIntegers::Generate` (`lle` 10002196) multiplies
  `Generate()`'s quotient as it leaves the divide (`URandom::Generate` 10002117 ends in `fdivp`
  with no store: the exact 31-bit quotient) by `hi + 1 − lo`, adds `lo`, **stores `f32`**, then
  rounds. The port first rounded the quotient to `f32` and skipped the store; with frontiers
  thousands long that changed about one pick in two thousand, enough to move every coast.
  Fixed in `rts_engine::random::Random::integer`, which only the map generators and the cliff
  painter use. `Random::generate` still rounds the quotient to `f32` (`notes/parity.md` 5.4
  reads a store that the disassembly does not show), right only where a caller stores it; the
  heights' perturbation and the water border now take the quotient unstored.
- **The start box on the first clump.** `EELandClumps::virtual_4` also claims, for a player's
  first clump only (`this+0x88 == 0` and not neutral), every free allowed cell of the box from
  `floor(x + S+0x224)` to `floor(x + S+0x228) + 1` and from `floor(y + S+0x220)` to
  `floor(y + S+0x22c) + 1` around the start, through slot 6 (free) and slot 8 (take), with no
  draws. Then the clump's circle is written, from the start with radius 0, so the stamp does
  not widen it. So the start-area rectangle (§5.9) is land from the start. **[sure]** Ported
  (`random_map::land`'s `stamp`): the taken cells join the frontier and the share, which the
  stamp may exceed **[likely]**.
- **Result.** The owner grid `S+0xc0` holds the record id + 1 for players, the id + 0x400 for
  neutrals, and 0 for water. **[sure]**

#### 5.5.1 The original has no limits; the port's must refuse, not cut (2026-12-22)

The plug-in keeps every list in a `std::vector`: a clump object's frontier (`this+0x54`), its
clumps, the records, the objects, the placed units. The port's lists have fixed sizes, and some
once cut a map short without a word, so that everything drawn later differed from NeoEE's:

- **The frontier** held 4096 cells, which a record of a Huge map outgrows. A cell joins a
  frontier once, so the map's cells bound it: the records share 16 maps' worth now
  (`land::FRONTIER_MAPS`).
- **The records:** each neutral kind was held to `(64 - players) / 2`. The Huge Mediterranean
  script asks for 40 outer neutrals and the Gigantic one for 56. There is room for 96 records now.
- **A statement's count** of resources was held at 64 (5.11.1).
- **Chaos** was held to 8 either way. One shipped script writes 100, for a kind it gives no
  records. It is used as it stands now.
- **Starting units** (2048) and **herd animals** (1024) past the bound were dropped. No shipped
  script is known to reach either; both hold more now.

A list that fills up, and a script asking for more than a bound (`pipeline::within_limits`), now
refuse the map with `Error::TooLarge` (`tests/users_maps.rs` builds the largest shipped maps,
`tests/stages.rs` the refusals).

### 5.6 Flat areas (DLL `FUN_1000115e`) **[sure, except where noted]**

This is the same clump machinery with `PercentFlat`, `FlatChaos` and `FlatClumps` per class.
- The budget is `round(cells·PercentLand)·share·PercentFlat / count`.
- Unlike land, each record grows to completion before the next starts.
- A player's first clump also stamps the start-area rectangle around its centre, the land
  stage's box on the record's own land (`EEFlatClumps::virtual_4` 1000881c). **[sure]**
- Records grow in record order (the players' order). **[sure]**
- The result goes into the flat byte grid `S+0xa0`.

### 5.7 Heights (DLL `FUN_1000a301`; `HMUFractal::GenerateFractalValue` at 1000a121)

This is diamond-square on the wrapping `G`-sized grid (engine `U2DFractal::ComputeFractal`).
The order is the engine's (`lle` 1005f6da) **[sure]**: at each level, the diamond pass with the
second coordinate outermost and the first within, then the square pass in the same loops, each
square giving its midpoint `(x, y + h)` (mean of `(x − h, y + h)`, `(x, y + s)`, `(x + h, y + h)`,
`(x, y)`) and then `(x + h, y)` (mean of `(x + h, y − h)`, `(x + s, y)`, `(x, y)`,
`(x + h, y + h)`), each sum on the stack times 0.25 and passed as `f32`; the generator's state is
the seed itself. (The port first ran the square pass row by row, which drew RF for other cells.)
The mesh step (`ApplyHeightsToMesh_0066f59d`) keeps `(Max − Min)·h + Min`, its clamp, its snap
and the height scale's product on the stack and stores once.
- Corner [0][0] starts at `InitialElevation`.
- Each level runs the diamond pass, then the square pass, as the step halves.
- Each new cell gets a value from the mean of its four neighbours. **[sure]**

The DLL overrides the value function **[sure for the draws; likely for exact clamps]**:

| Cell | Value | Draws |
| --- | --- | --- |
| flat (`S+0xa0` set) | `FlatElevation` | none |
| water touching land (an owned cell among `(x − 1..=x, y − 1..=y)`, `FUN_100136a3`: its loops stop before `x + 1` and `y + 1`; the port first read the 3×3) | `threshold − 0.5·scale`: half a step under the sea | none |
| land | the mean, reflected above the threshold if below it (`(threshold − mean) + threshold`), **minus** `(c − 2c·u)·ElevationScale·(step/G)`, clamped to [threshold, 1] | one RF draw |
| other water | the mean capped at `threshold − scale`. When `CoastalToDeeperWaterPercentage > 0`, an `R0.Generate() <= pct` draw **lowers** the cap one step more, to `threshold − 2·scale`. Then **plus** the same perturbation, clamped to [0, cap]. | one R0 draw (if pct > 0), then one RF draw |

Here `c` is `HeightMapChaos`, `u = RF.Generate()`, `scale = 1/(Max−Min)` and `threshold` is
`LandElevationThreshold` normalized. **[sure]** (disassembly of `Default.dll` 1000a121..1000a2fe,
2026-11-27; Ghidra exports only a label there.) The coast value is `fld scale; fmul 0.5`
(`DAT_10017144`) then `fsubr threshold`, stored; the open-water cap is `threshold − scale`,
stored, and `fsub scale` again when the draw is not above the percentage; land ends in `fsubr
mean`, water in `fadd mean`. The chain from the draw to the clamp stays on the x87 stack and is
stored once as `f32`. Correction: this table first read the coast as half a step above the sea,
the draw as raising the cap to the threshold, and land as adding the perturbation. With every
shipped script's `CoastalToDeeperWaterPercentage` of 1.0, every open-water cell draws and is held
two steps under the sea, and only the coast's half step lies between; that is what makes the
shallows a band one tile wide (§5.8.1). Because flat and coastal cells skip their draw, the RF
sequence depends on the land and flat maps. Heights must be generated after both.
`HeightMapSmoothness` is not used by the DLL; the EXE's cleanup reads it as its spike
threshold (§5.8). **[sure]**

### 5.8 Shallows, filter and the EXE's cleanup

- **Shallows** (`FUN_10002c87`) run only when `GenerateShallows` is set and
  `MaxShallowConnectionsPerPlayer > 0`. All shipped scripts seen set it to false; NeoEE's
  `_Vicious Isthmi`, `_zTropic Island`, `_zRandom Land` and a branch of `_Uniquely Random` set it
  to true. **Not ported [gap]**, so those maps differ (§6.1).
  - For each record, draw one point from its cell list (`R1.Generate(0, n−1)`).
  - Connect the points nearest-first, up to the maximum number of connections.
  - Carve a `ShallowsWidth`-wide path at `ShallowsElevation`.

  **[likely]**
- **Filter** (`FUN_1000a38a`, reached through `EERandomMap_cpp_0066cc8c` →
  `EERMPIMFilterHeightMap`). It is skipped unless `FilterHeightMap` (keyword 10000, `S+0x3cd`,
  default true, set to `value > 0`) is on. When it is off, `0066cc8c` returns 0 (it clears
  `eax` first), so generation carries on. **All seven shipped base-game scripts set
  `FilterHeightMap false`** under a "debug flags" comment, so the shipped maps never run this
  filter. **[sure]** The filter has no draws, ignores the allowed mask, works on the whole
  `G × G` height grid `h[x][y]` in place, and never wraps. A neighbour outside `[0, G)` is
  simply left out. Write `s = 1/(Max − Min)` (one integer elevation step, normalized) and
  `L = −Min/(Max − Min)`. **[sure]**
  - *Visiting order.* The filter makes two passes, and each pass walks diagonals. A cell on
    or above the main diagonal (`x ≤ y`) is visited together with its mirror `(y, x)`: first
    the cell, then the mirror. On the main diagonal the two are the same cell, so it is
    processed twice in a row.
    - In pass 1, the diagonal `d = y − x` runs from `G − 1` down to 0, and `x` runs from 0
      upward along each diagonal. The sweep starts at the corners `(0, G−1)` and `(G−1, 0)`
      and moves in to the main diagonal.
    - In pass 2, the diagonal `d = x − y` runs from 0 up to `G − 1`, and `y` runs from 0
      upward. It visits `(y+d, y)` and then its mirror `(y, y+d)`. The sweep starts at the
      main diagonal and moves out to the two corners.

    **[sure]**
  - *Neighbours.* Each visited cell is compared with three neighbours that its pass has
    already visited. There are two patterns. Pattern A is `(x−1, y)`, `(x−1, y+1)` and
    `(x, y+1)`. Pattern B is `(x, y−1)`, `(x+1, y−1)` and `(x+1, y)`.
    - Pass 1 uses pattern A for `x ≤ y` and pattern B for the mirrors.
    - Pass 2 uses pattern A for `x ≥ y` and pattern B for the mirrors.

    **[sure]**
  - *Limit.* For each compared neighbour `n`, if `h − n > s`, then `h = n + s`. So the
    result is `h ≤ min(compared neighbours) + s`. A cell may sit at most one elevation step
    above its lowest swept neighbour. The filter only ever lowers a cell; it never fills a
    pit. **[sure]** The arithmetic is x87 and the result is stored as `f32`. **[likely]**
  - *Sea-level snap.* The snap runs after the limit. It counts the compared neighbours
    strictly above `L` (`a`) and strictly below `L` (`b`); a neighbour exactly at `L` counts
    in neither. The counts use the neighbour values as they were read. **[sure]**

    | `a` | `b` | Effect |
    | --- | --- | --- |
    | 0 | > 0 | `h = min(h, L)` |
    | > 0 | 0 | `h = max(h, L)` |
    | > 0 | > 0 | `h = L`, and every compared neighbour above `L` is also written as `L` |
    | 0 | 0 | unchanged |

    In effect, a cell between land and water, together with its land neighbours, is
    flattened to sea level, which gives a flat beach band. Then `h` is written back. The
    function logs `CMUFilterHeightMap time` through the import at `PTR_10017060`; that log
    does not affect the result. **[sure]**
- **EXE cleanup** (`EERandomMap_cpp_0066cca2`). This runs **always**, whatever
  `FilterHeightMap` says. It has no draws. Its offsets are `this + 4 = S`: `this+0x2f8` is
  `S+0x2f4` (Max), `this+0x304` is `S+0x300` (Min), `this+0x384` is `G`, `this+0xb8` is the
  height grid and `this+0xf8` is the allowed grid. **[sure]**
  - **Pass 1, the spike filter.** It works in place, with `x` in the outer loop and `y` in
    the inner loop, both over `0..G−1`. **[sure]** (The port first swept `y` outer and summed
    the neighbours `y` major; both follow the original since 2026-11-27.)
    - It visits only allowed vertices. For each one, `0066f521` sums the heights of the
      in-bounds, allowed 8-neighbours, in this order:
      `(x−1,y−1)`, `(x−1,y)`, `(x−1,y+1)`, `(x,y−1)`, `(x,y+1)`, `(x+1,y−1)`, `(x+1,y)`,
      `(x+1,y+1)`. It adds into an `f32` and counts the neighbours. The mean is that sum
      divided by the count, stored as `f32`. Neighbours visited earlier in the sweep
      contribute their new values. **[sure]**
    - The threshold `S+0x2e8` is **`HeightMapSmoothness`** (keyword 106). It is not
      normalized, and its default is 0.2 (`DAT_100172f4`, set in the settings constructor).
      **[sure]**
    - The test compares the world-height gap `|(h·R + Min)·k − (mean·R + Min)·k|`, with
      `R = Max − Min` and `k` the map height scale `map+0x1816d8`, against
      `HeightMapSmoothness · k`. The vertex becomes the mean when the gap is greater than
      or equal to the threshold. Because `k` cancels, this is the same as
      `|h − mean|·(Max − Min) ≥ HeightMapSmoothness`, measured in integer elevation units.
      **[sure]** (disassembly 0066ce62..0066cea4: `fcompp`, then `jb` skips the
      replacement)
    - A vertex with no allowed neighbour gets a mean of 0/0, which is NaN. The comparison
      is then unordered, so `jb` is taken and the vertex is kept. **[sure]**
    - **All shipped scripts set `HeightMapSmoothness 0`**, so the test always passes. Every
      allowed vertex with at least one allowed neighbour is replaced by the mean of its
      neighbours: a full in-place averaging sweep (Gauss–Seidel order). **[sure]**
  - **Map-edge lift.** This step is in the same loop, right after the spike test on the
    same vertex. Vertex `(x, y)` is a corner of tiles `(x, y)`, `(x−1, y)`, `(x−1, y−1)` and
    `(x, y−1)`, which are read from `map+0x1816d4` through `FUN_004039ac`. A tile outside
    `N` or off the diamond is null (`notes/world.md`). Unless all four tiles are real, the
    vertex is raised to at least `L` (`if h < L then h = L`). So vertices on the diamond's
    boundary never sit below sea level. **[sure for the code; likely for the reading]**
  - **Pass 2, the coast clamp.** This is a second in-place sweep in the same `x`-then-`y`
    order. It handles each allowed vertex `(x, y)` whose tile `(x, y)` is real, and looks at
    that tile's four corners `(x,y)`, `(x,y+1)`, `(x+1,y)` and `(x+1,y+1)`. **[sure]**
    - A corner counts as *above* when `h > L`. Otherwise it counts as *at or below*: the
      code tests `h < L + 0.0001` (`DAT_00827ac0`), which is always true once `h ≤ L`.
    - If the tile has at least one corner above and at least one at or below, every corner
      with `h < L` is raised to `L`. Otherwise the tile is left alone.

    **[sure]** This means the old reading, "forced down to at most `L`", was wrong: corners
    are only ever raised. Together with the mesh rule below (a tile is water when its lowest
    corner is below 0), a tile with any land corner ends with its lowest corner at sea level
    and is not water. Water tiles are the ones whose four corners were all at or below `L`.
    The `(−0.25, 0)` snap in the mesh step absorbs the rounding when `L` is converted back to
    a height. **[likely]**
- **Sea level in the cleanup** is `L = −(Min / (Max − Min))`, the quotient stored once
  (`0066cca2`'s head), not `(0 − Min)` times the stored step. **[sure]**
- **Into the mesh** (`FUN_0066f59d`) **[sure]**:
  - Each vertex gets `z = clamp((float)(Max − Min)·h + (float)Min, Min, Max)`, the product and
    sum on the x87 stack and stored once: at `h = L` that leaves a remainder, 1.7e−7 world units
    after the height scale with Min −10 and Max 7, which the user's saves hold on every vertex the
    cleanup raised to sea level. Values in (−0.25, 0) snap
    to 0. The result is multiplied by the map's height scale (`map+0x1816d8`) and written with
    `GETerrainMesh::SetZ`.
  - Vertices below 0 get the water color set.
  - Each tile's base height is the **minimum of its four corners**, and the tile is water if
    that minimum is below 0.
  - Then `ComputeVertexNormal` and `ComputeShorelines` run.

#### 5.8.1 The shallows, measured against the user's saved games **[sure for the numbers]**

The shipped scripts never run the shallows stage, so shallow water (tile class 10: lowest
corner under the sea but above `−0.75` elevation steps, fewer than three corners dry;
`notes/world.md` 3.1) comes only from the heights. Measured 2026-11-27 on the user's 52 saved
games (`game/saves/original`, named by index only): every one is a random map (header word 1 is
0, word 3 the size); the map type is not recorded. Eleven have sea, on six distinct maps; three
of those maps have islands: two six-player Huge maps with eleven and twelve islands of about
1,700 tiles (35% and 39% land: Small Islands by their land and island counts) and a five-player
Medium map of two team islands. On the two Huge maps, of the water tiles beside land (diagonals
counted) 385 of 2,370 and 343 of 2,130 are shallow, one in six; one tile further out 10 of
2,368 and 3 of 2,167; further out none. On the Medium map 188 of 930 beside land, 8 one tile
out. The players' own islands hold few: 0 to 18 shallow tiles of about 105 along each coast,
two players with none at all; the shallows gather on the neutral islands.

The port's generator painted a band several tiles wide instead (Small Islands, Huge, six
players: a third of the water beside land shallow, and hundreds of shallow tiles three to five
tiles out at sea), and on Large Islands few beside land (seed 7, small, three players: 22 of
362), because of
the three misreadings corrected in §5.7: open water capped at the sea let the fractal raise
patches to just under it, and the coast at half a step above the sea moved the shoreline. With
them fixed, the same Small Islands maps show 16% to 20% beside land, under 1% one tile out and
none further, with eleven or twelve islands and 35% land, as in the saves
(`crates/random_map/tests/users_shallows.rs`, which keeps the numbers only); Large Islands seed 7
has 54 of 240 beside land and none further.

### 5.9 Playability check (`EERandomMap_cpp_0066b631`) **[sure, except where noted]**

An attempt fails when either of these holds:
- a tile in any player's start-area rectangle is missing or under water (base height < 0);
- two players' starts are closer than **6.0** tiles.

The rectangle `S+0x220..0x22c` is a per-player offset box: `S+0x220` the lowest y,
`S+0x224` the lowest x, `S+0x228` the highest x, `S+0x22c` the highest y. The check reads the
tiles from `floor(x + minX)` to `floor(x + maxX)` and `floor(y + minY)` to `floor(y + maxY)`,
but the row counter is set once before the column loop, so only the first column is read; a
negative first row or column, compared unsigned, reads nothing. The distance test compares
squared distances with 36. **[sure]** (0066b631; ported in `random_map::pipeline`.)

**Where the rectangle comes from [sure].** The tail of the settings reader (`FUN_1000c268`)
fills it after parsing, from 0 on all four sides:
- each fixed `PlaceUnit` or `PlaceWorldUnit` entry (`S+0x164`, ring flag `+0x15` and absolute
  flag `+0x16` clear) takes in `(dx, dy)` and, when the unit's footprint `s` (the EXE's unit
  table `+0x14`, `max(1, class+0x58c)`) is 2 or more, `(dx + s, dy + s)`;
- each `PlaceWall` box (`S+0x174`, 20 bytes: x0, y0, x1, y1, unit) is folded in with two bugs:
  when its low x lowers the minimum the maximum is not raised, and its y range is compared with
  the x bounds, never the y ones.

Ported as `random_map::catalog::StartBox`. On the shipped scripts (a capitol, `dbobjects`
tile size 2, at `(−0.5, −0.5)`; citizens from `(−1, −2)` to `(2, 1)`), the box is `x −1..2`,
`y −2..1.5`: the rings shrink by 2 tiles' worth (`P = 2`) and a player keeps
`round(3.5) = 4` more tiles from the edge, where the port used to guess a half-size of 4
(`P = 8`, margin 4) and checked a 9 × 9 box.

### 5.10 Terrain painting (`EERandomMap::PaintTiles` 0066eb76)

- **Fractal.** `U2DFractal(G, 0.0, TerrainChaos, seed)` is a second, independent fractal from
  a fresh copy of the seed. **[sure]**
- **Land tiles** (base ≥ 0) **[sure]**:
  - compute `v = round(f(x, y)·100)·0.01`, the product `f·100` stored as `f32` before the
    `fistp` (0066ec3f) and `v` stored too; the region bounds are `lo·0.01` stored the same way
    (keyword 1000, `FUN_1000dfb6`), so the test is the integer percentage's;
  - find the first `TerrainRegion(lo, hi, terrain)` with `lo ≤ v ≤ hi` in script order,
    falling back to the first region;
  - take the declared terrain's variant for the tile's elevation band (`FUN_00672665`): the
    band is `floor(floor(base / k) + 10)`, read unsigned and capped at 30, `base` the tile's
    base height (its lowest corner, world units) and `k` the map's height scale, divided as
    `f32` (the `fdiv` at 0066ed78). A level below −10 therefore reads band 30. **[sure]**
  - the bands come from the DLL's keywords 1003 and 1004: `DeclareRandomMapTerrain (id, name)`
    appends a 0x80-byte entry, the id then 31 bands all set to the terrain, unless the id is
    already declared (the first declaration stands); `RandomMapTerrainRange (id, low, high,
    name)` overwrites bands `low + 10` to `high + 10` of the first entry with that id, when
    both are below 31 (unsigned) and `low ≤ high`; later ranges overwrite earlier ones.
    **[sure]**
  - set it with `FUN_00512d13`.
- **Water tiles** (base below 0) are painted the same way, but their level is the tile's
  **highest** corner read from the mesh's vertex rows (`map+0x17b594`), or `−k` when that corner
  is at or above 0, over `k` (0066ef69..0066f02b). So a coast tile reads band 9 (level −1).
  **[sure]**
- **What a tile shows.** `PaintTileTerrain_00512d13(x, y, t)` gives tile `(x, y)` its terrain's
  class and writes the four mesh terrain entries `(x − 1, y − 1)` to `(x, y)` that are tiles of
  the map; the saves hold these entries. So entry `(x, y)` shows the last tile painted over it:
  in the painter's order (all dry tiles, then all water tiles, `x` outer) the last water tile of
  `(x..x + 1, y..y + 1)`, else `(x + 1, y + 1)`; the cliff painter's faces and the objects'
  repaints (§5.13) write entries the same way afterwards. **[sure: the island save's 51,520
  tiles all match]** Ported as `random_map::paint::show` and `Cliff::from`.
- **Their ids.** Stage 14 makes the ambient objects as it paints, before stages 18 and 19, so
  they take the world's first ids (**[sure]**: NeoEE's saves `neoee-29-end`, `neoee-30-tick40`;
  the port gave them the last until 2026-12-20).
- **Their classes** are those of the terrain the tile had when each was placed. A resource placed
  later may repaint the tile (`ResourceTerrainTexture`, as in NeoEE's `_Small Oases`), so
  `random_map::paint::Placed` keeps the terrain's record.
- **Ambient objects** (`EERandomMap::PlaceAmbientObjectsOnTile_0066ea64`, called for every
  tile the painter paints, so for on-map tiles of a terrain the game knows) **[sure]**:
  - the terrain's object list (`terrain+0x70`, built by `FUN_004d54a0` from the three
    `dbterrain` object ranges whose ends are both set and in order) must not be empty
    (`FUN_0042e347` counts it), and the tile must not be occupied (`S+0xd4`);
  - draw `u = R0.Generate()` (`ECX = this+4`, R0), the quotient as the divide leaves it
    (`lle` 10002117 ends in `fdivp`); continue only if `u ≤ chance · 0.01` (`fcompp`), the
    chance being `terrain+0x7c`, `dbterrain` `object_chance_percent` (0xa4);
  - `00672758` on the allowed grid (`S+0xf0`) must return 0, which it does when the four
    cells `(x−1, y−1)`, `(x−1, y+2)`, `(x+2, y−1)` and `(x+2, y+2)` are all inside and allowed
    (its old name, "footprint unoccupied", reads it backwards);
  - then `round(f32(R1.Generate() · count))` (`ECX = this+0x14`: the generator **R1**; the
    product `fimul` of the unstored quotient, stored, 0066eb11), `count` turned into `count − 1`,
    picks the object;
  - the object is created for gaia and the tile is marked occupied in `S+0xd4`, the grid the
    DLL's resource test reads (`FUN_100140e6`), so resources avoid ambient objects.

  The painter visits tiles with `x` outer and `y` inner over the working grid, first every dry
  tile (base height at or above 0), then every water tile, so all dry tiles draw before any
  water tile. A tile draws R0 once, and R1 once more when it gets an object.

**Ported** (`random_map::paint`, run between the heights and the objects): the fractal is
`random_map::fractal`, the same `U2DFractal` the terrain colours use, at the working grid's
side; the percentage rounds to nearest even; the elevation compared with each
`RandomMapTerrainRange` is the band of the tile's base height over the height scale, as above **[sure]** (it was the
vertex height rounded, and the first matching range, before). `cargo randommap`
resolves each painted name against `dbterrain` with case, spaces and dashes ignored and builds
the world with it. Across the shipped maps, at least nine tiles in ten of a playable map take a
terrain and every map has more than one. The ambient objects are ported
(`random_map::paint::place_ambients`, through `pipeline::generate_map_with_ambients`): the
caller gives each terrain's chance and list length from `dbterrain`, and `cargo randommap`
turns each pick into the list's `dbobjects` class and spawns it for gaia. The painter's own
tile order is kept for the draws; a tile counts as dry when its lowest corner is at or above
0, as the mesh decides water. **[likely]**

`EERandomMap::ReserveStartAreas_0066e482` (stage 15) then marks the occupied grid
(`S+0xd0`, the one the DLL's resource test reads at `S+0xd4`) **[sure]**:
- per player record in order, every `PlaceUnit`-family entry, the ring forms too, as a
  footprint-sized block from `floor(start + (a, b))` (`MarkGridRectangleOccupied_00672821`:
  `[x, x + s) × [y, y + s)`, cells off the grid skipped), so a ring entry reserves the block
  at its radii read as an offset;
- per player, every `PlaceWall` line from `start + (x0, y0) + 0.5` to `start + (x1, y1) + 0.5`
  (`EERandomMap::MarkWallLineOccupied_0066e88b`: the line's tiles as `PlaceWall` finds them,
  each existing one occupied and given to neutral land, owner `0x400`);
- every tile of class 9 (cliff) on the working grid.

Ported as `random_map::units::reserve`, without the wall line's owner write.

### 5.11 Resources (DLL `FUN_10002bc6`)

The resource type ids are 0 Stone, 1 Gold, 2 Tree, 3 Berry, 4 Animal, 5 Fish and 6 Steel
(`Iron` aliases it). The EXE turns them into objects 38 *Res - Stone Mine*, 50 *Gold Mine*,
55 *Forage Bush*, 315 *Fish* and 224 *Iron*; trees and animals come from lists
(`FUN_0066f0d5`). **[sure]**

For t = 0..6 in order, the DLL places every player's `ResourcePerPlayer[t]` (players in record
order), then the neutral `ResourcePerNeutralLand[t]`. Then come `PlaceResourceInRing` entries,
then herds. **[sure]**

- **Valid tile** (`FUN_100140e6`) **[sure]**. The tile must:
  - not be any record's centre;
  - be unoccupied;
  - have a height between the land threshold and `MaxResourceElevation` (`MaxTreeElevation`
    for trees);
  - be at least `ResourceToEdgeDistance` from the edge;
  - have no water within `ResourceToWaterDistance`;
  - have no cliff within 1 tile.

  Fish instead need deep water, at least 2 height steps below the threshold.
- **Per-player placement** (`FUN_10014b19`), up to `MaxLoopCount` tries **[sure]**:
  - draw `R1.Generate(0, n−1)` over the player's own land cells, or the water list for fish;
  - accept if the tile is valid, its distance to *this player's start* is between `a` and
    `b` of `ResourcePlacementLimit(t, a, b)`, and it is at least `ResourceSeperation` from
    every placed point;
  - otherwise remember the candidate closest to the distance band. If no try succeeds, place
    the remembered one, ignoring separation.

  This band is the main fairness rule: every player's gold sits 8 to 9 tiles from their start
  on Continental Medium, for example.
- **The valid tile, exactly** (`FUN_100140e6`, read 2026-11-27) **[sure]**: a record's centre is
  the floor of its position (not rounded); trees test `MaxTreeElevation` (`S+0x2a0`) and others
  `MaxResourceElevation` (`S+0x29c`), refusing a height above it, then accepting from the land
  threshold (`S+0x294`) up; the edge test is `FUN_10013628`'s widened tile box on the allowed
  grid; the water test (`FUN_100134b4`) refuses any allowed cell with owner 0 in the box
  `x ± ResourceToWaterDistance`, bounds clamped as unsigned (owners, not heights, as the port
  first had it); then no plug-in cliff cell within one.
- **The water list** (`S+0x134`, which the DLL reads for fish and never writes) is the EXE's
  stage 5, `EERandomMap_cpp_0066b369`: after the land stage, every cell, `x` outer and `y`
  inner, whose tile exists, which is allowed, and whose owner (`S+0xc0`, `FUN_006725e1`) is 0.
  **[likely: Ghidra lost the list's address in the clear and append calls; it is the only
  writer that fits]** Ported in `random_map::resources::cells_of`.
- **Neutral placement** (`FUN_10015299`, `FUN_1001533d`) **[sure]**:
  - A global order of neutral records is built once (`FUN_10015a2c`). It starts at
    `R1.Generate(0, n−1)`, then alternates inner and outer, each pick being the farthest from
    the previous.
  - The farthest choice is noisy: every time a candidate beats the best so far, one
    `R0.NextInSeries` scales it by `1 − 0.5u`. The number of draws therefore depends on the
    data.
  - Placements take `order[cursor++ % len]`. The cursor is shared across types and herds.
- **Committing** (`FUN_10014e36`) **[sure]**:
  - Trees draw `R1.Generate(0, forests−1)` for a forest type.
  - The DLL appends `{x, y, t, extra}` to the object list (`S+0x120`) and marks a 4×4 block
    occupied.
  - Except for fish, it marks a 0.75-wide corridor to the nearest point of the record's list.
- **`PlaceResourceInRing(t, min, max)`** (`FUN_1001568e`), per player, up to `MaxLoopCount`
  tries **[sure]**:
  - angle `R0.NextInSeries/2^31·2π − π`, then radius
    `min + (max − min)·R0.NextInSeries/2^31`;
  - the point is the start plus `(r·cos a, r·cos(π/2 − a))`.

  The fallback scores squared distance against the *unsquared* band, which is a bug to keep.
- **Herds** (`FUN_100143ad`, `DefineHerd(id, unit, size, min, max)`) **[sure]**:
  - **Herd choice.** A random herd set draws `R1.Generate(0, set−1)` per player, so players
    can get different animals.
  - **Per-player site** (`FUN_10014934`). Up to `MaxLoopCount` tries, each with angle and
    radius from two `R0.Generate`. The site needs a free, cliff-free patch of half-size
    `round(√size·0.5) + 1`.
  - **Neutral site.** One herd per entry, from the shared order, with `R1` over the area's
    cells.
  - **Animals** (`FUN_10013c13`, `FUN_10013db2`). Place `min(size, free tiles)` animals.
    Each one:
    - draws `R1.Generate(0, n−1)` for a tile, which is then removed with order kept;
    - draws `R0.NextInSeries` for its facing (`u·2π − π`), `R0.NextInSeries` for x jitter and
      `R0.Generate` for y jitter, each `(u − 0.5)·0.75` added to the cell;
    - is **not** an object: it is appended to the placed-unit list (`S+0x160`) as a world unit
      with its facing, its jittered point, the herd's unit and the absolute flag `+0x16`, which
      the EXE creates in the last pass of stage 18 (§5.13) **[sure]**;
    - marks the 4 × 4 block from `floor(cell − 2)` occupied (`FUN_1001376f`) and a corridor
      to its record's nearest cell (`FUN_100137d2`, `random_map::corridors`) **[sure]**.

#### 5.11.1 The resource stage exactly (2026-11-27) **[sure: the island save's 12 stone, 22 gold, 6 forage, 22 iron, 90 fish and 32 herd animals all match]**

Read in the disassembly of `FUN_10002bc6`, `FUN_10014aad`, `FUN_10014b19`, `FUN_1001506d`,
`FUN_10014e36`, `FUN_100137d2`, `FUN_1001533d`, `FUN_100155cc`, `FUN_10015a2c`, `FUN_1001568e`,
`FUN_100143ad`, `FUN_10014934`, `FUN_10014634`, `FUN_100147a7`, `FUN_10013c13`, `FUN_10013db2`,
`FUN_100151f9`, and the engine's `GE2DPoint::InterpolateTo` (10025325). Ported in
`random_map::{placing, corridors, herds}`. Corrections to the reading above:

- **A record's cells are its land in the order taken.** `record+4` is the clump object's list
  (`this+0x20`), which every take (slot 8, `FUN_10008084`) appends to, copied to the record
  after the growth (`FUN_1000149a`, `FUN_10003d7c`); `record+0x34` its count. The R1 picks index
  that list, not the grid. The land stage records each cell's place (`Buffers::taken`).
- **Distances are squared** (`GE2DPoint::DistanceToSquared`, the import at 10017068), and so are
  the bands: keyword 806 stores `a·a` and `b·b` as integers (`S+0x68 + 8t`), compared as
  unsigned values loaded to `f32`. Unset rules take the reset's defaults (`FUN_1000ff4d`): a
  separation of 3, edge and water distances of 3, 2000 tries, elevation ceilings of 20
  (normalized, then raised to the land threshold), bands 0 to `u32::MAX`. Every elevation the
  reader normalizes is `(v − Min) · (1 / (Max − Min))`, the reciprocal unrounded on the stack
  (1000c2c6..1000c367); the stored step (`S+0x26c`) in its place is one unit in the last place off
  for some elevations (0 with Min −10 and Max 14).
- **One list per record** (`FUN_10002bc6`): the record's centre, then every point committed for
  it except fish, herd animals' cell centres included. A candidate is accepted
  (`FUN_1001506d`) unless a centre is the cell itself, its own player's centre is outside the
  squared band, or a listed point is nearer than the separation squared (stored `f32`).
- **Fallback** (players, `FUN_10014b19`): a valid candidate not accepted scores
  `|d² − bound|`, the bound the band's low end when `d²` is below it, else its high end (so a
  candidate inside the band scores its distance to the high end); the first scored, then a
  strictly better one, is committed when no try was accepted. Neutral records keep instead the
  candidate farther from the centre (`FUN_100155cc`, a tie to the newer one) and accept fish at
  the first valid cell (`FUN_1001533d`).
- **Committing** (`FUN_10014e36`): a tree draws its forest type with R1 (`AvailableForests`
  index); the object joins the list; the 4 × 4 block from `floor(point − 2)` is occupied
  (`FUN_1001376f`); except for fish, the **corridor** (`FUN_100137d2`) to the nearest point of
  the record's list (its centre first, a later point winning a tie): the direction turned a
  quarter (`SetOrientationYPR(π/2, 0, 0)`), normalized and scaled by `0.75 · 0.5`, then, for each
  point of `InterpolateTo(point, nearest, 1)`, every cell of the line across it from
  `p + side` to `p − side` at step 1 occupied; then the point is listed.
- **Counts have no limit.** The loops of `FUN_10014aad` and `FUN_1001533d` run to the script's
  number. The shipped scripts ask for up to 110 neutral fish (`kFishPerNeutral` over 64 only on
  the larger Tournament Islands and Mediterranean maps). The port held every count at 64 until
  2026-12-22, so on such a map it stopped placing fish early and everything after it (steel, herds,
  forests, starting units) came from other draws **[sure: the emulated NeoEE's draws of a large
  two-player Tournament Islands map, seed 212219988, go on with fish where the port's ended]**.
- **Fish** (`FUN_100151f9`): unoccupied, more than `2·step` under the threshold (the bound on the
  stack, strictly), `(x + 1, y)`, `(x, y + 1)` and `(x + 1, y + 1)` inside the tile grid and
  allowed, and the box of 1 allowed.
- **The neutral order** (`FUN_10015a2c`) is built at each type's neutral pass while it holds
  none, even for a count of 0: the neutral records with land, inner (`+0x39` clear) and outer
  apart in record order; the first an R1 pick among the inner ones (the outer when there are
  none); then passes alternate kinds, each taking the farthest remaining record of its kind by
  **squared** distance, a candidate that beats the best (from −1) drawing R0 `NextInSeries` and
  scoring `d² − u·d²·0.5`.
- **Rings** (`FUN_1001568e`): for each player record, for each statement in order; the point
  `start + (r·cos a, r·cos(π/2 − a))` kept unrounded, its floored cell allowed and valid; the
  fallback's bound the ring's unsquared ends against `d²`.
- **Herds** (`FUN_100143ad`): keywords 809 to 812 build one list in script order (`S+0x200`):
  `HerdPerPlayer(id, n)` and `HerdPerNeutral(id, n)` add `n` entries naming a herd,
  `RandomHerdPerPlayer n` and `RandomHerdPerNeutral n` `n` entries drawing from the random set
  with R1 (per player record, or once). A player's site (`FUN_10014934`): angle `u·2π − π` and
  radius `u·(max − min) + min` from two `R0.Generate`, the floors of
  `start + (r·cos a, r·cos(π/2 − a))`, both at least 0. A neutral entry takes the next record
  of the shared order and draws sites with R1 from its cells (`FUN_10014634`). The site test
  (`FUN_100147a7`): no centre, the box of `h = round(√size·0.5) + 1` allowed and unoccupied
  (`FUN_1001356e`), the height within the resource ceiling and above the sea, the edge box of
  `max(h, edge)` allowed, no water within `max(h, water)`, and `4h² − cliffs ≥ size` with the
  cliff cells of the box of `h` (`FUN_10014307`). The animals (`FUN_10013c13`) take the box's
  allowed, unoccupied, cliff-free cells clamped to the tile grid, each from R1 (erased), and
  (`FUN_10013db2`) draw facing and x jitter from `NextInSeries` and y jitter from `Generate`,
  occupy the block from `floor(centre − 2)`, keep a corridor and join the record's list.

### 5.12 Forests (DLL `FUN_10001b86`)

**Read exactly (2026-11-27)** **[sure: the island save's 1,582 trees all match]**, in the
disassembly of `FUN_10001b86`, `FUN_100099aa` (the tree clump class, vtable 1001724c, slots
10009b41 and 10009bf7), `FUN_10009b9d` and `FUN_1000b045`; ported in `random_map::forests`. The
list below this paragraph was a first reading and is wrong in its seed cells, budget and
growth:

- **Budget.** `L = round(f32(cells · PercentLand))`; a player grows
  `round(f32(L · ((1 − outer) − inner) · PlayerTreePercentage / players))` trees, an inner
  neutral `round(f32(L · inner · InnerNeutralTreePercentage / inner neutrals))`, an outer one
  likewise; divided (unsigned) by `ForestsPerPlayer · MaxClumpsPerForest`, at least 1: a clump's
  trees, its size `round(f32(√n))`.
- **Seeds** are the record's land clump points that took cells (`record+0x10`, filled by the
  land driver after the growth), used in turn at stride `n/F + 1` (more points than forests),
  `F/n + 1` (fewer) or 1, modulo `n`. A record with none grows no forest.
- **Per forest:** the clump object's constructor picks the type, `round(f32(u · n))` with `u`
  R1's quotient (`n` taken as `n − 1`); R0's quotient gives the angle `u · 2π`; up to
  `MaxTreeLoopCount` tries (`FUN_1000b045`) draw a radius `u · (2r − r) + r` from R0, turn
  `(0, radius, 0)` by the angle, add the seed, and advance the angle by 0.0175 (`DAT_10017284`);
  the point **rounded** to the nearest cell must be allowed and pass the tree test. With a site
  the clump object is initialized there (aimed) and grown to completion (`FUN_1000779b`) with
  the base clump machinery over the occupied grid: slot 2 wants an allowed cell at least
  `ForestFreeRadius` (squared) from every player's start that passes the tree test, slot 8 lists
  the tree and the base marks the cell occupied first.

The first reading:

- **Budget.** Per record:
  `land share × PlayerTreePercentage` (or the inner or outer tree percentage) `/ count`.
  Trees per clump: `budget / (ForestsPerPlayer · MaxClumpsPerForest)`, at least 1. **[sure]**
- **Seed cells.** Each forest's seed cell is chosen from the record's cell list at stride
  `floor(n/F)+1`, with no randomness. **[sure]**
- **Per forest, in order** **[sure]**:
  1. One `Generate` on the R1 object picks the forest type (`FUN_100099aa`).
  2. One `R0.Generate` sets the start angle.
  3. Up to `MaxTreeLoopCount` tries, each one `R0.Generate` for a radius in
     `[ForestFreeRadius, 2·ForestFreeRadius]`, with the angle advancing 1° per try.
  4. Grow the clump with the §5.5 machinery (R1 frontier and direction, R0 new clumps), with
     `ForestChaosLevel` as chaos.
- **Tree cells.** A tree cell must be at least `ForestFreeRadius` from every player start and
  pass the tree validity test. **[likely]**
- **Output.** Each tree is `{x, y, 2, forestType}` in the object list.

### 5.13 Starting units, walls and objects (EXE)

The placed-unit list (`S+0x164`) holds 24-byte entries: facing `+0` (degrees·0.01745329 in the
script, π when absent), `a` `+4`, `b` `+8`, the unit's index in the EXE's name table `+0xc`,
world `+0x14`, ring `+0x15`, absolute `+0x16`. Keywords 900 (`PlaceUnit`), 902
(`PlaceWorldUnit`), 903 (`PlaceUnitInRing`) and 904 (`PlaceWorldUnitInRing`) set the world
and ring flags; only herd animals (§5.11) set the absolute flag. **[sure]** (DLL dispatch
`FUN_1000dfb6`, cases 0x384..0x388.)

- **Starting units** (`EERandomMap::PlaceStartingUnitsAndWalls_0066b921`), per player record
  in record order (neutral records skipped), per entry in list order **[sure]**:
  - entries with the absolute flag are skipped here, and so is a unit the class table lacks;
  - **count cap**: a land citizen (`__RTDynamicCast` to `EEUCLandCitizen`) adds one to a
    count, and past the player's starting-citizen count (`player+0xa6c`, the lobby block's
    citizens `+0x2c`) the unit is skipped, before any draw;
  - **fixed**: at exactly `start + (a, b)` (no rounding, no footprint, no mark);
  - **ring**: up to `MaxLoopCount` tries, each with angle `R0.NextInSeries/2^31·2π − π` and
    radius `(max − min)·R0.NextInSeries/2^31 + min`, the point `start + (r·cos a, r·cos(π/2
    − a))`, floored to a tile that must exist, not lie on the diamond's four border lines
    (`x + y = H − 1`, `y − x = H`, `x + y = 2W + H − 1`, `x − y = H`), be of a tile class the
    unit may enter (`class+0x5d6`; a submerged tile's class is water by stage 18, whatever
    terrain it shows, since `PaintTileTerrain_00512d13` puts every painted class through the
    tile's depth rule, slot 5 00516e8c, over the heights stage 12 gave the mesh; the port read
    the terrain alone until 2026-12-20, which put hippopotamuses in the sea and made 15 herds
    where NeoEE's save of the same map has 10, `neoee-29`), fit its footprint (`UnitFootprintFits_006726b2`: every cell
    from `x − s` to `x + s` and `y − s` to `y + s`, `s` the tile size, bounds clamped as
    unsigned, allowed and unoccupied) and have `FootprintUnoccupied_00672758(x, y, 1)` answer 0
    (its four corners two out allowed). The footprint is then marked and the unit stands at
    the tile's centre. When every try fails the point is `(−1, −1)`, which no tile has;
  - the unit is created (class slot 15, floats) for the world (world flag) or the player when
    its tile exists off the border lines;
  - the point names the footprint's low tile: `EEComplexUnit::Initialize_005ed24b` takes the
    tile from it, then moves a complex unit of more than one tile on by `size * 0.5 - 0.5`, so
    a Capitol (2 by 2) placed at (67.5, 31.5) stands at (68, 32) **[sure]**. The port stood it at
    the point until 2026-12-20, half a tile off its blocked tiles, and it pushed citizens who
    passed its corner (`neoee-29`, tick 280);
  - no building levels the ground under it: `FlattenGroundUnderBuilding_0061d80b` returns at
    once while `DAT_009183bc` (`EEWorld+0xbc`) is null, and the generated map is put there only
    by `SetMap_0053229a`, from `SetUpGame_0052e7c8`, after `CreateGame_0052599b` has generated
    it. The end of `neoee-29` still holds the generated heights under its Town Centers. The
    port levelled them until 2026-12-20, and a citizen walking past one climbed and braked
    differently (the recording's first difference, tick 259). Whether a game started after
    another in one run finds the pointer null again was not read **[likely]**;
  - a created non-complex unit with a resource type 2 to 6 and an amount repaints its tile
    with the matching `ResourceTerrainTexture` (food → berry, wood → tree, stone, gold, iron);
    a complex one is finished.
  - Then each `PlaceWall` (`S+0x174`) whose unit is a wall (`class+0x612`) is laid from
    `floor(start) + (x0, y0) + 0.5` to `floor(start) + (x1, y1) + 0.5` for the player.
  - **Last pass**: every entry with the absolute flag (the herds' animals) at `(a, b)` for the
    world, when its tile exists off the border lines.
- **Walls** (`EERandomMap::PlaceWall_0066c8ea`) **[sure, except where noted]**: the line's
  points at step 1.0 (`GE2DPoint::InterpolateTo`: from the start along the unit direction
  while the parameter is below the end's, then the end), each truncated (`_ftol`); then
  `EEDropDiagonalCorners` (walking back from the end, a tile whose neighbour two ahead is
  exactly `(+1, +1)` from it loses the tile between) and `EEDropRepeatedTiles`. Tiles that are
  missing, cliffs or on the border lines are dropped; each remaining tile with no unit on it
  and of a class other than 1 (deep water) or 10 takes a wall piece (slot 14, the tile form)
  facing π, finished and shaped. **[likely]** for the port's "no unit on it", which looks only
  at units the generator placed before.
- **Resource objects** (`CreateRandomMapResourceObjects_0066f0d5`) walk the DLL's object list
  in order **[sure]**:
  - Stone, gold, berry, fish and iron become fixed object ids.
  - Trees pick a unit within the forest with `URandomIntegers::Generate(0, n−1)`.
  - Animals pick from `AvailableAnimals` the same way (none when the list is empty), and,
    once created, draw a facing angle `R0.NextInSeries/2^31·2π − π`. Other objects face π.
  - Every pick is drawn before the tile is tested. The object is created (slot 14, on the
    tile) only when the class exists and the tile exists and is not a cliff (class 9).
  - A created object repaints its tile: a tree with its forest's terrain (`DefineForest`'s
    second argument), stone, gold, berry and iron with their `ResourceTerrainTexture`; animals
    and fish do not.

  The `URandomIntegers` calls here are taken to be R1. **[likely]** No shipped script places
  `Animal` resources (every `kAnimalPer*` is 0).

**Ported** (`random_map::units`, `random_map::objects`): everything above but the wall line's
owner write and the corridors; the cliff tests read the cliff painter's tiles (§5.14). The generator
reads units and tiles through `random_map::catalog::Catalog`, which the app and `cargo
randommap` build from `dbobjects` (footprint, passability, unit class 6 for land citizens,
unit class 1 with an amount for resources), unit set 9 (walls) and `dbterrain`'s tile
classes.

### 5.14 Cliffs (EXE `PaintCliffs_00512fb0`, `SetCliffTexture_00513923`) **[sure]**

Two cliff tests run, one in each module, on different data.

**The plug-in's test** (`FUN_10013fbd`, counted over a box by `FUN_10014307`) is a cell of its
own normalized height grid `S+0xb4` (after the EXE's cleanup) whose four corners `(x, y)` to
`(x + 1, y + 1)` are allowed and whose heights span **more than** one elevation step `S+0x26c`
(`1/(Max − Min)`, the step fish are measured in). The span is taken on the x87 from the stored
heights. A resource's tile (`FUN_100140e6`, its last test) needs no such cell in the box from
`(x − 1, y − 1)` to `(x + 1, y + 1)`, the box's bounds clamped as unsigned values (a low bound
past the grid or below 0 reads 0, a high one the last row). The herd site (`4·r² − cliffs <
size` fails) and the animals' free tiles also count them. Ported in
`random_map::resources::Placement::{cliff_cell, cliffs_near}`, which the resource, tree and
herd tiles' validity and the herd site's own count (`random_map::herds::site_fits`) read.

**The EXE's painter** works on the mesh in world units, with `k` the map's height scale
(`map+0x1816d8`), over the tiles `x` outer, `y` inner:

1. *Faces.* A 32 × 32 table of `dbterrain` positions is drawn first: a `URandom` is built with
   seed 0 (state 1) and its state word then cleared (`and [ebp−0x58], 0` at 0051301a), so the
   1024 draws, row after row, come from state 0, each `URandomIntegers::Generate(0, last −
   first) + first` of the cliff record (`dbcliffterrain` `terrain_first`, `terrain_last`; the
   record is the one `CliffTexture` names, `S+0x3c8`, default −1). With two faces a draw is the
   first a quarter of the time.
2. *Cliff tiles.* A tile whose highest corner is at least `k` and whose corners span at least
   `1.5k − 0.0001` (`DAT_0082c4fc`, `DAT_00827ac0`, stored as `f32`) gets tile class 9 through
   `EETile::virtual_5`, and the four mesh terrain entries from `(x − 1, y − 1)` to `(x, y)` that
   exist take a face: the mean of the four corner normals of the entry's tile (each the
   engine's quantized vector, summed, times 0.25; x and y stored) is dotted with `(0, −1, 1)/√2`
   and then `(1, 0, 1)/√2`; within 0.075 (`DAT_0082c564`) of the first direction the entry takes
   the first face, of the second the last face, else table entry `(x mod 32)·32 + y mod 32`.
   The colour sets of the tiles around are then rewritten (`FUN_00512dfb`, display only).
3. *Enclosed tiles.* A second sweep makes class 9 of every tile not yet 9 whose own entry is a
   face (counting 1) and whose entries `(x − 1, y)`, `(x, y − 1)`, `(x − 1, y − 1)`, each missing
   or a face, add up to more than 2. So the whole edge of the diamond toward `(0, 0)` is cliff.

Both sweeps give class 9 through the tile's depth rule (slot 5, `EETile::ComputeTileClass`
00516e8c), like every painted class, so a tile with a corner under water and fewer than three at
or above it, or a corner in deep water, comes out as water (class 10 or 1) though it shows a
face. Stage 15 then does not reserve it, and an object may stand there **[sure]**. The port kept
it a cliff until 2026-12-22, so it refused a fish at (205, 171) that NeoEE places on a Huge
Mediterranean map of five players (seed 909160016).

The normals are `GETerrainMesh::ComputeVertexNormal` (10038fde): with `h` the vertex and each
neighbour outside its mesh row read as `h`, `d = (h(x−1, y−1) − h(x+1, y+1))·√½` and
`e = h(x−1, y+1) − h(x+1, y−1)`, the vector `(h(x−1, y) − h(x+1, y) + d + e√½, d + h(x, y−1) −
h(x, y+1) − e√½, 5)`, then `GEVector::GetQuantizedVersion` (10047b6c): the first cube face, in
the order +z, +y, +x, −x, −y, −z, whose plane `±1` the ray meets at `t = ±1/component > 0`
(stored), within the face, gives row and column `round((c·t + 1)·0.5·40)` of the 6 × 41 × 41
table (`model::quantized_normal`).

The painter runs twice (§4): at stage 11, before the heights reach the mesh (flat on a first
attempt, so nothing; a failed attempt's mesh on a retry, whose marks painting then overwrites
wherever it paints), and at stage 15 after painting, which gave every painted tile its
terrain's class and every entry it covers its terrain. The tile class is what the simulation
reads (and checksums, `RTSTile` `+4`); the faces are what the tiles show.

**Checked against the user's saved games** (`crates/random_map/tests/users_cliffs.rs`): painting
each save's own heights with the record whose faces it shows gives every face it holds, and
the same face, in all 52 (e.g. 1,932 faces on one gigantic map, 383 on a large one), except
entries on or beside a band of the engine's edge tiles the generator's diamond leaves out
(below). Ported as `random_map::cliffs`; the generator paints after stage 14, the stages after
read cliffs through the tile class, and the app shows a cliff tile with its face (or the
record's first face) so its class reads 9. The face of an entry whose tile is not a cliff is not
shown: the port's map takes a tile's class from its terrain.

**Cliffs without faces are the original's.** Two paths give a tile class 9 with no face in its
own entry, and the original shows such a tile with its painted terrain: the second sweep counts
entries off the map as faces, so the edge of the diamond toward `(0, 0)` becomes cliff even on a
map with no other cliff (a tiny Continental map with seed 7 has 42 such tiles and no face at
all); and `PaintTileTerrain_00512d13` writes the class of its own tile only, so a resource's
repaint of a neighbour takes a cliff's entry away and leaves its class. The port's app, which
reads the class from the terrain, gives those tiles the first face of the record the painter
used (`Generated::cliff_faces`), not a face found elsewhere on the map, which may not exist.

**Settled (2026-11-27):** the generator's diamond is the engine's (§3.1 below); the saves'
tiles and vertices match it exactly (`crates/random_map/tests/users_shape.rs`).

## 6. Golden maps: the user's saves **[sure for the method; one save's land and heights match]**

A saved game records neither the map seed nor the map type. The seed comes back from the
synchronized generator: a multiplayer host sends `rand()` (0 to 32767) as both the map seed and
the generator's state (`EEMStartLoading::Execute` 004bee57; `notes/parity.md` 5.4), and the LCG
is invertible modulo 2^31 (214013 is odd), so stepping a save's state back draw by draw reaches
it. One save, written at physics tick 0, gives a seed 702 draws back (no other candidate under
32768 within 18,000 draws); a save of another game at tick 15 gives one 788 draws back. So
loading a random-map game draws about 700 times from the synchronized generator before the
first tick, none of them the map's (the map uses its own three generators, §2.3): unit creation
is the likely drawer **[guess]**, and the port's loading does not yet make those draws.

The header's word 3 is the size and word 4 the start epoch (`FUN_0052501a`: `+0x3dc`,
`+0x3e0`); the players chunk gives the players and their stances, hence the teams.
`cargo randommap compare SAVE [TYPE [SEED]]` generates every map type (or one) from the
recovered seed and reports heights, water, terrain and units against the save;
`cargo randommap search SAVE TYPE...` scores every possible seed by how near each type's starts
fall to the save's players' unit centres. As of 2026-11-27 no type matches the tick-0 save: its
two teams stand in two tight arcs about 20 degrees per member, which the port's starts do not
yet reproduce: searched over all 32768 seeds for five map types, the nearest starts still lie
44 tiles or more from the save's per player on average, so the remaining difference is in the
start stage itself (the outer neutrals' relaxation, `FUN_1000b419`, is unread, and the pushes
and the spread's limit for these settings are unconfirmed), not the seed. Until a map matches, the golden test checks what does: every save's tiles and
vertices are the generator's diamond (`users_shape.rs`).

**Update (2026-11-27): the start stage matches a save.** The tick-15 save of a six-player Huge
island game (two teams of three) gives seed 28315, 788 draws back; Small Islands from that seed
places all six starts where the save's players stand (each within two tiles of their units'
centre, the offset the starting units' layout gives), so scatter, relaxation, chain, team spread
and push are right for those settings. The tick-0 save (five players, Huge, start epoch 6) still
matches no map type from seed 23448: either it is not a multiplayer host's seed (a single-player
start sends the clock, `notes/parity.md` 5.4) or its type's settings differ; it is not used as a
golden map. On the island save, after the land budget and sea-level fixes above, the players'
islands are the save's size (about 1,700 tiles each, against 1,300 before) and every generated
neutral centre lies on the save's land, but the five neutral islands grow elsewhere (the save's
are nearer the centre, one split in two), so heights and terrain still differ: the remaining gap
is in the land growth with two clumps (`InnerNeutralLandClumps` drawn 2), the second clump's
heading and march (`FUN_10007b74`, `FUN_10007e4a`) and the island gap test, not in the
positions. `cargo randommap compare` prints each side's land masses and whether the save has
land under each neutral centre; `cargo randommap census SAVE` counts a save's units by owner and
object, complex units apart.

**Update (2026-11-27, later): the island save is a golden map for land and heights.** With the
clump machinery read whole (§5.5), the engine's integer draw, the heights' fractal order and
2×2 coast test (§5.7), the mesh step's single store and the saves' height scale, Small Islands
from seed 28315 gives the six-player save's heights bit for bit on all 52,161 vertices, its
land and water on every tile (the twelve land masses, the neutral split in two included), and
every starting unit the save still holds on its tile. `the_island_save_is_a_golden_map`
(`tools/xtask/src/randommap_golden.rs`, skipped without `game/`) holds that. Still different:
the terrain painting (10,776 of 51,520 tiles, spread over every terrain pair, so the painter's
own draws or regions, §5.10, are next) and the objects (resources, forests, herds, ambients)
that follow it. The tick-0 five-player save still matches no type.

Next steps, in order: the terrain painter (`EERandomMap::PaintTiles` 0066eb76: check its RF
and R0 draws for unstored `Generate` quotients, as the heights had, and its region order);
then the objects (resources, forests, herds, ambients), whose `generate()` sites in
`random_map` (`paint`, `positions`, `forests`, `herds`, `pipeline`) each need the disassembly
read for whether the quotient is stored; then the corridors, the lobby's citizen count and the
herd site's own cliff count (§9). `cargo randommap compare` with `EE_RANDOMMAP_DIFF=1` prints
the land difference map, corner heights, terrain pairs and per-player units for this work.

**Update (2026-11-27, latest): the island save is golden for everything it holds.** With the
painter's water rule and mesh entries (§5.10), the resource stage read exactly (§5.11.1), the
herds and the forests (§5.12), the generated map equals the six-player save on every vertex,
every tile's terrain (51,520) and every unit it holds at tick 15 (1,923: starting units, stone,
gold, forage, iron, fish, herd animals, 1,582 trees, ambient objects). The port places one
object the save lacks: an ambient log on a computer player's capitol tile, which the game's
building creation presumably removes **[gap: not read]**. The same game's late autosaves still
hold the generated heights and terrain on every tile.

**Other saves (2026-11-27).** `cargo randommap compare` over the user's earliest saves of each
game finds three more golden maps from their recovered seeds (all three generated in one
attempt): a six-player Huge Small Islands save at tick 420 (terrain on every tile, heights on all
but 2 vertices, units moved by play), a four-player Large Highlands save at tick 2730 (heights on
all but 16 vertices, terrain on all but 2,573 tiles), and a three-player Medium Mediterranean save
at tick 13650 (terrain on every tile, heights on all but 12 vertices). The heights a few vertices
off lie under buildings made in play (a starting Town Center levels nothing, 5.13). The five-player tick-0 save
still matches no type from its seed, nor does the other three-player save or the long five-player
game, whose seeds lie too far back to recover. `the_saves_are_golden_maps` holds all four.

**Highlands' trees (2026-11-27, later).** The 2,573 tiles were whole forests the port never
grew: the object list held 2,048 objects, and the four-player Large Highlands map's forests
(99 trees for each player, 105 for each of 26 outer neutrals, 87 for each inner one) ran
past it at the twenty-first record, so every later tree was dropped. The plug-in's list
(`S+0x120`, appended by `FUN_10009c40` from `FUN_10014e36` and the tree clumps) grows without
a limit; every object occupies its own cell before the next is placed, so the port's bound is
now the gigantic map's `441 × 441` cells (`random_map::resources::OBJECTS_MAX`). The save's
terrain then matches on every tile and every tree it holds; what differs is moved by play.

**The loading's synchronized draws, as far as read (2026-11-27)** **[sure for the sites; the
count is short]**. Before the first tick a fresh random-map game draws from the synchronized
generator (`[0x919774]+0x18`) at:

1. each computer player's creation in `CreateGame_0052599b`, in slot order, before the map: the
   defense commander's constructor (00474556, reached from the computer player's constructor
   0042f57a through 00431697 and the combat manager 0046f0e7) draws its replenish timer,
   `FUN_005531c2(+0xd8c, +0xd88)` (the generator checked at 004745a6). Human players draw none.
   The port makes these draws for a generated game (`World::construct_computer_players`,
   `game::create_game`, 2026-11-28), with the commander's look and first replenish they set;
2. every complex unit the map's stages 18 and 19 create (starting units, herd animals in stage
   18's last pass, fish through `EEUCSeaAnimal`'s `CreateUnitAtTile` 006087d4): the facing in
   `EEComplexUnit::Reset` (005ece5a), then Idle's entry (0061ad41) the idle pair `u < 0.5` and
   the hold `FUN_005531c2(0, delay)`, buildings only when `class+0x510 > 0`. The citizens are
   placed by name: no Citizen or Female Citizen coin;
3. the 0x2d's draw.

Ruled out: the map's own draws (`esi+4`, `esi+0x14`), the creation effects (their own
generator, `0x8d2638`), the unit pool's preallocation (`Reset(1, 0)`, no facing), and, because
the byte `DAT_00918e94+3` that lets units join towns and herds is down while a fresh game loads
(only a restarted or loaded game raises it), towns, patrol points and herds before the tick
**[likely]**. **Corrected 2026-12-14** (`notes/players.md` 9.13): the start message's handler
(0x407) raises the byte before the load begins, so a random map's towns, patrol points and herds
form as its units are made and added, with their draws. On the tick-0 save (162 complex units, 20 of them buildings) this gives 450 to 491
of the 702 draws; 211 to 252 are unplaced **[gap]**. Open: whether a save at tick 0 already
holds the first tick's draws (each unit's first transitions draw, ObstacleDetected at every
evaluation), when player slot 8 first builds towns in play, whether a start-epoch tech
(`SetUpAtGameStart` 005bc173 → `ReplaceUnitWithClass` 0062f192) remakes units, and which slots
are computers. The draw tracer of `notes/parity.md` 7.12 on a fresh random-map start would
settle it. **What such a run needs** (to arrange on the PC with NeoEE):

1. A fresh multiplayer random-map game hosted by the original (NeoEE or base 1.13), the same
   settings as a save we already match: Small Islands, Huge, six players in two teams of three
   (slots 1 to 3 against 4 to 6), start epoch as the save's (header word 4), and the lobby's
   other options (resources, citizens, game variant) written down; computer players named by
   slot, so it is known which slots are computers.
2. The map seed the host sends (`EEMStartLoading::Execute` 004bee57, `+0x14`), logged or read
   from the start message, so no search is needed.
3. A breakpoint or logging hook on the synchronized generator's `NextInSeries` and `Generate`
   (`lle` 10002167 and 10002117 with `ecx` = `[0x919774]+0x18`), from the start message until
   physics tick 1, writing for every draw its return address (the caller in the EXE), the state
   after, and a running count; the map's own generators (`esi+4`, `esi+0x14`, RF) excluded by
   `ecx`.
4. The same hook left running through the first five ticks, so draws inside the first tick
   are told from loading's.
5. A save written at tick 0 of that game, for the port's compare, and the unit list at tick 0
   (`cargo randommap census`).
 None of these draws is ported yet: the port's skirmish spawns units without them.

### 6.1 Against NeoEE in the emulator (2026-12-22) **[measured]**

`cargo oracle hunt` runs NeoEE itself, emulated, beside the port on the same agreed game and
compares the checksum after every tick. The seven standard types at the six sizes with 2 to 8
people (people only, nobody giving an order), one seed a cell:

| Type | Tiny | Small | Medium | Large | Huge | Gigantic |
| --- | --- | --- | --- | --- | --- | --- |
| Continental | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Highlands | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Large Islands | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Mediterranean | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Plains | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Small Islands | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |
| Tournament Islands | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 | 7 of 7 |

All 294 agreed at tick 0, the map itself, and through 3,000 ticks. One seed a cell leaves rare
branches untried: a second set of seeds follows below.

A second set at tick 0 only, Small, Medium and Large with 2 to 6 people: four seeds for each of
the 105 combinations of type, size and people, and 32 more games. All 452 agreed: 301 of them
before the changes the scripts below needed, 151 after. After those changes 40 cells sampled
from the table above also agreed at tick 0.

**NeoEE's other 28 scripts** (its installer adds them; not among the shipped files), Small and
Medium with 2 to 4 people, one seed each, at tick 0. The same map as NeoEE's in all six games
(those of `_Neo Continental` and `_New Plains` before the last changes, not run again since):
`_Dryterranean`, `_Drytinental`, `_Large Oases`, `_Small Oases`, `_Neo 1v1 Map Pool`,
`_Neo Continental`, `_Neo DuPlains`, `_Neo Large Islands`, `_Neo Mediterranean`, `_Neo Plains`,
`_Neo Savannah`, `_New Plains`, `_No Resources`, `_Tortured Rivers`, `_Tunisia Oasis`,
`_Twisted For Grens`, `_Z`, `_zContinents-DrOrange`, `_zzPerfect Island3` and
`_zzPerfect Island4`. In `_zRandom Islands` three agreed and in the other three the emulated
NeoEE itself stopped while loading (a bad memory access at 00513041; whether a real
NeoEE does is not known). The rest **[gap]**, which the port's rooms refuse
(`won::room::NOT_ALIKE`):

| Script | Same | What is known |
| --- | --- | --- |
| `_Vicious Isthmi` | 0 | it turns on the shallows stage, not ported (§5.8); that this is the cause is inferred |
| `_zTropic Island` | 2 of 6 | the same |
| `_Uniquely Random` | 5 of 6 | one of its branches turns the shallows on; the cause is inferred |
| `_X` | 2 of 6 | some trees stand elsewhere; the cause is not known |
| `_zRandom Land` | 5 of 6 | 8 of 116 units stand elsewhere; one of its branches turns the shallows on, and that this is the cause is inferred |
| `_zBG_Death Gulch` | 5 of 6 | the original lists four more dropped points, one a person; the cause is not known |
| `_Tweek My CA Micro` | 0 | its lowest and highest elevations are both 1, which the port refuses to read, probably for that; not compared |

## 7. Data the generator reads

- **The scripts.** They carry all numbers: sizes per player count, percentages, radii, counts,
  forests, herds, terrains and unit lists. The port must read `.rmv` exactly as the DLL does,
  including draw order. **[sure]**
- **Unit, terrain and cliff names**, from the loaded databases (`dbobjects` names with spaces
  and dashes normalized, `dbterrain`, `dbcliffterrain`). They are resolved by the tables
  `EERandomMap_cpp_0066dc35` builds. Exact normalization is **[gap]**.
- **Per-terrain ambient chance and list** (`terrain+0x7c`, `+0x70`), from `dbterrain`:
  `object_chance_percent` and the three object ranges in `schemas/dbterrain.terrain.tsv`.
- **`dbrandommap.dat`**: not used (§1).

## 8. Implications for the port

What a faithful first version needs:

1. **`URandom` exactly as above** (u32 multiply-add then `mod 2^31`, seed 0 → 1), with three
   instances (R0, R1, RF) seeded with the map seed. f32 results must match x87
   extended-then-store. `round` means x87 round-to-nearest-even.
2. **An `.rmv` reader** in a deterministic crate, probably `scenario` or a new `random_map`
   crate marked deterministic:
   - include resolution through a caller-provided file source;
   - `#if` and friends;
   - `Between`, `OneOf` and `PERCENT` drawing from R0 or R1 **at parse time, in order**.

   Draw-order errors here change everything downstream.
3. **The stage order of §4 and every draw**, including the data-dependent ones:
   - the `WaterBorder` draw per candidate cell;
   - noisy farthest-point picks;
   - skipped fractal draws on flat and coastal cells;
   - R0 draws in water height cells.
4. **The retry loop** (11 attempts, next seed from R1, the 6-tile and land checks).
5. **Map sizes** (42..220) and the power-of-two working grid with its diamond mask.

What can wait:

- the shallows, since every shipped script sets `GenerateShallows false` (the island variant
  is needed: §5.5);
- the scenario editor's random-map action (`EESEACreateRandomMap`).

What to verify before trusting it:

- **Golden maps.** Generate maps in the original at known seeds, sizes and types, and compare
  heights, terrain indices and object lists. `cargo minimap` can render both.
- **Exact clamps.** The clamps in §5.7 and §5.8 and the box-loop quirk in §5.9 are [likely].
  They only matter for exact equality, but exact equality is the point.

## 9. Gaps

- Settled: stage 5 is the water list (§5.11) **[likely]**, and the start-area rectangle is
  filled by the settings reader's tail (§5.9) **[sure]**.
- Settled: the cliff painter and the cliff texture (§5.14).
- **[gap]** The lobby's default starting-citizen count (`+0x2c` of the player block; 0 in
  `InitPlayerBlock_0052478b`, one-based in the combo).
- **[gap]** Relaxation step `FUN_1000b419`, and the `Normalize` vectors Ghidra lost in
  `FUN_10003ae0` and the clump-heading code.
- **Settled on the data:** script unit names match `dbobjects` names when spaces and case are
  ignored (`Tree01[Maple]` is `Tree 01 [Maple]`, `Res-Goat` is `Res - Goat`): all 33 unit names
  the shipped scripts use match this way. Terrain names (`Grass-Sparse`) belong to `dbterrain`.
- **[gap]** Whether `EE-AOC.exe` (the expansion) changes any of this. Only the base game was
  read.

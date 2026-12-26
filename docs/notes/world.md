# Empire Earth world state: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) represents and advances the map, as input for the
`world` milestone. Addresses are in the base-game EXE; `FUN_x` names are unnamed functions in
`named/src/empire-earth/`. Engine functions (`GETerrainMesh::*`, `NE*`) are real exported names
from `Low-Level Engine.dll` (`decomp/src/low-level-engine/`). Constants were read from
`binaries/Empire Earth.exe` .rdata. Everything below is a description of behavior, not code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed.

---

## 1. The map in memory

### 1.1 Class layout

The simulation's map is one object: `EEMap` derives from `RTSMap`, and `RTSMap` *embeds* the
engine's `GETerrainMesh` by value. There is no separate simulation heightfield: the renderer's
mesh is the source of truth for elevation and for per-tile terrain/water bytes, and the game
reads it directly by offset. The global `DAT_009183bc` points at the one `EEMap`.

| Object | Where | Notes |
| --- | --- | --- |
| `RTSMap` | ctor `RTSMap::RTSMap` 00517664 | vtable 0082c5f8; size ≈ 0x181708 bytes, almost all of it the embedded mesh |
| `GETerrainMesh` | at `RTSMap + 0x1c` | engine offsets + 0x1c = RTSMap offsets (engine `0x17b578` vertex rows ↔ RTSMap `0x17b594`) |
| `RTSTile` / `EETile` | one heap object per on-map tile | vtables 0082c634 / 0082c574 |
| `EEMap` | ctor `FUN_005112d5`, create `FUN_005119db` | adds region tables, an LCG, cliff/terrain choices |

### 1.2 Geometry: a rotated rectangle in a square grid **[sure]**

`FUN_005182e2(width, height, player_count, make_tiles)` (RTSMap create; called by
`FUN_005119db` and by `RTSMap::Restore` 00518b88) builds the map:

- Grid side `N = width + height`. Tiles are addressed `(x, y)` with `0 <= x, y < N`; the tile
  pointer table is `N*N` entries, row-major by `y` (`index = y*N + x`).
- Only a diamond inside that square is on the map: row `y` spans `x` from `height-1-y` to
  `height+y` (clamped to the grid), widening to the full grid and then narrowing again. Off-map
  entries are null pointers; every lookup (`FUN_00425632`, `FUN_005185ca`, the LOS stampers)
  bounds-checks against `N` and treats null as "no tile".
- So the playable area is a `width × height` rectangle rotated 45°. The four edges are the lines
  `x+y = height-1`, `x+y = 2*width+height-1`, `y-x = height`, `x-y = height`; the pathing
  modifiers (`EEAIPathGoalModifierSea::IsTilePassable` 004135b5 and siblings) refuse any tile on
  those edge lines.
- The mesh is created with `GETerrainMesh::CreateFlatMesh(width, height)` (engine 10039...):
  `N` tile rows and `N+1` vertex rows, each row a `{first_x, count, pointer}` triple (12 bytes)
  with its own span, matching the diamond (vertex rows are one wider).

### 1.3 RTSMap fields (byte offsets) **[sure unless marked]**

| Offset | Width | Meaning | Evidence |
| --- | --- | --- | --- |
| 0x04 | 1 | flag from ctor | ctor |
| 0x14 | 4 | terrain critical section | ctor (`mTerrainCriticalSection` assert) |
| 0x1c | ~0x181694 | embedded `GETerrainMesh` | ctor, `FUN_005119db` |
| 0x17b594 | 4 | mesh vertex rows (12-byte `{first_x, count, vertices}`) | `FUN_00517c10`, engine `GetZ` |
| 0x17b598 | 4 | mesh tile rows (same shape, 4-byte tile records) | `FUN_00517f1d`, `FUN_00513941` |
| 0x17c6e8 / 0x17c6ec | 4 | vertex row count (`N+1`) / tile row count (`N`) | engine `CreateFlatMesh` |
| 0x1816b0.. | 0x14 | vector of color-patch records `ApplyColorPatches` (00518435) would apply to the mesh; always empty: only the constructor and destructor touch it besides | every immediate from `1816ac` to `1816bc` in `.text` **[sure]** |
| 0x1816d4 | 4 | `RTSTile*[N*N]` | everywhere |
| 0x1816d8 | f32 | map elevation scale, always `1/√6 = 0.408248` (`DAT_0082c550`); also copied to global `DAT_009130e4` | ctor, `FUN_005112d5` |
| 0x1816dc / 0x1816e0 | f32 | 84.0 / 42.0, set at create | `FUN_005182e2` **[guess: 2:1 isometric tile size in pixels]** |
| 0x1816e4 / 0x1816e8 | 4 | scratch extents used by the elevation smoother | `FUN_005177a0` ff. |
| 0x1816ec | 4 | `height - 1` | create |
| 0x1816f0 | 4 | `2*width + height - 1` | create |
| 0x1816f4 | 4 | `height` (saved) | create, `RTSMap::Save` |
| 0x1816f8 | 4 | `width` (saved) | create, `RTSMap::Save` |
| 0x1816fc | 4 | `N = width + height` | create |
| 0x181700 | 4 | player slot count (sizes per-tile visibility) | create, `RTSMap::Save` |
| 0x181704 | 1 | "created" flag | create |

`EEMap` adds (from `FUN_005112d5`, `FUN_005119db`, dbcliffterrain schema): an `FSPersistent`
sub-object at 0x181708, an MSVC-style LCG (`214013`, `2531011`, mask `0x80000000`) at
0x18170c–0x18171c, `RTSRegionTable<EEEffect*>` (`EEEffectsTable`, cell 10) at 0x181720,
`RTSRegionTable<pair<ulong,long>>` (cell 3) at 0x181724, a default terrain id at 0x181734 and
the map's cliff set at 0x181740.

### 1.4 Per-vertex data (in the mesh) **[sure]**

Vertex = 12 bytes (`GETMPointRow::Initialize`): `+0 f32 z`, `+4 GEVector*` (quantized normal),
`+8 u8` color-table index. Elevation lives **per vertex**, not per tile. `GETerrainMesh::SetZ`
also tracks the global min/max z (mesh `+0x17b588/0x17b58c`).

### 1.5 Per-tile data

Two places hold per-tile state.

**Mesh tile record** (4 bytes, `GETMTileRow::Initialize`):

| Byte | Meaning | Evidence |
| --- | --- | --- |
| 0–1 | u16 reference count used for fog drawing for the local player (0 = never seen; first sight sets 2; then +1 per source) | `GETerrainMesh::ReferenceTile`, LOS stampers `FUN_005f8554` |
| 2 | terrain index (dbterrain `slot`, via terrain object +0x40) | `FUN_00513941` |
| 3 | underwater flag: 1 when the tile's lowest corner is below 0 | `FUN_00517f1d` |

**`RTSTile` / `EETile` object** (one per on-map tile; layouts.tsv: `RTSTile` fields end at
0x15, `EETile` adds 0x1c/0x20):

| Offset | Width | Meaning | Evidence |
| --- | --- | --- | --- |
| 0x00 | 4 | vtable | |
| 0x04 | 4 | **tile class** used for passability (0..11, see §3) | `EETile::virtual_5` 00516e8c, debug print "Tile Terrain Type has value %d" in `RTSTile::virtual_3` |
| 0x08 | 4 | head of a singly linked list of objects on the tile (node: `+4` unit, `+8` next) | `FUN_00519fc1`, `FUN_0051a037`, pathing modifiers |
| 0x0c | 4 | pointer to per-player visibility counters, one u16 per player slot, two per u32 word | `FUN_0051979c`, `FUN_00519e26`, `FUN_00519f4f` |
| 0x10 | f32 | lowest of the tile's four corner heights | `FUN_00517f1d` |
| 0x14 | i8 | signed byte read by pathing through `FUN_00425632`; a unit field (+0x2e0) selects whether 0/negative/nonzero blocks. Written by the map analysis (`FUN_00426577`): on water, negative on shore tiles and positive one tile out; on land, ten for each tree around (`notes/movement.md` 2.1.2) | **[sure]** |
| 0x1c..0x20 | vector | `EETile` "doppelganger" list (unit ids printed by `EETile::virtual_3`) | **[likely]** |

Save format: `RTSMap::Save` 00519136 writes width, height, player count, then each tile (by
`y`, then `x`) via the tile's slot-4 save (tile class, visibility words), then
`GETerrainMesh::Save`. Restore mirrors it. The labels `RTSTile-Elevation`,
`RTSTile-TerrainIndex` and the `RTSVisibleMap-*` strings are static UString initializers; no
`RTSVisibleMap` class has RTTI, so treat those as vestigial **[likely]**.

### 1.6 Spatial buckets: `RTSRegionTable<T>` **[sure]**

Ctor 005139e8 / 00513c7d: given the map and a cell size `k` (in tiles), it allocates
`ceil(N/k)²` cells of 16 bytes (a list header each). Fields: `+4` cells, `+8 k`, `+0xc k²`,
`+0x10/+0x14` cells per side. Instances: cell 3 for `pair<ulong,long>` (unit id + something),
cell 10 for effects, and an `RTSRegionTable<EEComplexUnit*>` RTTI type exists too. These are
the proximity-query index, not terrain.

### 1.7 The elevation brush

`x` is the vertex column, `y` the vertex row; tile `(x, y)` has corners `(x..x+1, y..y+1)`.
Every vertex access below is skipped (or returns "unchanged") when outside the mesh's rows.

**Inputs [sure].** A dab at tile `(cx, cy)` with brush radius `r` (editor `+0xd4/+0xd8/+0xdc`)
queues the tile rectangle `x0 = cx−r, x1 = cx+r, y0 = cy−r, y1 = cy+r` through
`EESEAPaintElevation::PaintArea` 00598362 (it only queues when some vertex in the rectangle is
not equal to the raw level integer, a loose test). The action holds a signed level byte at
`+0x34`; the right-drag picker accepts levels −24..40 **[sure]**, the left button takes it from
slider 0x9d (position − 24) or control 0xa2 **[likely]**. `Execute` 00598165 picks a mode from
two radio controls and calls `FUN_00518cb8(rect, target, inner, slope, ramp, set)`:

| Control | Mode | `target` | `inner` | `slope` | `ramp` | `set` |
| --- | --- | --- | --- | --- | --- | --- |
| 0x96 | Paint Hills (0x7701) **[sure]** | `level·s/2` (`DAT_0082fd34` = 0x3e5105eb) | 0 | `s` (0x3ed105eb) | 1.0 | 1 |
| 0x97 | Paint Cliffs (0x7702) **[sure]** | `level·2s` (`DAT_008300b0` = 0x3f5105eb) | 0 | `4s` (0x3fd105eb) | 0.26 if `target ≥ 4s` (`DAT_008300ac`) else 0.4 | 1 |
| neither (0xa0) | Paint Cliff Paths (0x7703) **[sure]** | unused | `s` | `4s` | 1.0 | 0 |

The modes are the elevation tab's three radios (`EEUIFSEElevation` 00590734 builds 0x96, 0x97
and 0xa0 with strings 0x7701 to 0x7703; `notes/scenario-editor.md` 4.4).

**Step clamp `FUN_00518090(v, n, k)` [sure].** Brings vertex `v` within `k` of neighbour `n`.
If `k == 0`: `v` takes `n`'s height outright (no snap) and counts as changed. Otherwise
`a = f32(sqrt_f64(dx²+dy²) · k)` (`dx, dy` ∈ {0, ±1}, so 1 or √2), and if `v < n` the floor
`c = f32(n − a)` applies when `c > v`; if `v ≥ n` the ceiling `c = f32(n + a)` applies when
`c < v`. A clamped `c` with `−0.01 < c < 0.01` (strict; `DAT_0082c620`/`DAT_0082780c` =
∓0x3c23d70a) becomes exactly 0. Returns 0 (unchanged), −1 (raised) or 1 (lowered). Each write is
`GETerrainMesh::SetZ` (also widens the mesh's running min/max at `+0x17b588/+0x17b58c`, never
narrowed), then `FUN_00517f1d` on the four tiles around `v`, then, if the old height was below 0
or the new one is, `EEMap::virtual_5` (below).

**Inner pass [sure].** Rows `y = y1+1` down to `y0`, columns `x = x0` up to `x1+1`. In `set`
mode the first in-range vertex visited (normally `(x0, y1+1)`) is set to `target` with the same
SetZ/tile/colour follow-ups, unsnapped. Then each vertex is clamped with `inner`, in this order:
at `(x0, y1+1)` nothing; elsewhere on row `y1+1` against `(x−1, y)`; in column `x0` (lower rows)
against `(x, y+1)` then `(x+1, y+1)`; everywhere else against `(x−1, y+1)`, `(x−1, y)`, then
`(x, y+1)`. With `inner = 0` every copy overwrites, so the whole vertex rectangle ends equal to
`target`: the land and water brushes are flat plateaus. With `inner = s` it is a slope limit.

**Outer rings [sure].** Map fields `+0x1816e4` (left corner) and `+0x1816e8` (right corner)
are zeroed first. Ring `k = 1, 2, …` uses slope `(k·slope)·ramp`, rounded to f32, while `k < N`, and
`slope` from ring `N` on, where `N = floor(1/ramp)` (1 for ramp 1.0, 2 for 0.4, 3 for 0.26:
a gentle beach that steepens). Each side keeps its own `k` counter. Four sweeps, in order:

1. Top `FUN_005178cb`: row `y1+1+k`, `x` from `x0−k` to `x1+1+k`; the left end clamps against
   `(x+1, y−1)`, the right end against `(x−1, y−1)`, the rest against `(x, y−1)`. A change at
   the left end sets `+0x1816e4 = k`, at the right end `+0x1816e8 = k`. Stops after the first
   ring with no change; returns `top = y1 + k_last`.
2. Bottom `FUN_005177a0`: row `y0−k`, same columns, neighbours one row up (`y+1`); corner fields
   take the maximum with `k`. Returns `bottom = y0 − k_last`.
3. Left `FUN_005179f9`: column `x0−k`, `y` from `y1+1+k` down to `y0−k`, against `(x+1, y−1)`
   at the top end, `(x+1, y+1)` at the bottom end, `(x+1, y)` between. Runs while the previous
   ring changed or `k < +0x1816e4`. Returns `left = x0 − max(k_last, +0x1816e4)`.
4. Right `FUN_00517b09`: column `x1+1+k`, mirrored (`x−1`), bounded by `+0x1816e8`; returns
   `right = x1 + max(k_last, +0x1816e8)`.

Rings stop at the map edge because out-of-mesh clamps report no change; a port should still
bound `k` by the mesh size. Corners are visited by both a row sweep and a column sweep.

**Afterwards [sure].** `GETerrainMesh::ComputeVertexNormal` for vertices `x ∈ left−1..right+1`,
`y ∈ bottom−1..top+1`, then `ComputeShorelines` for the tiles in the same range (render data,
not saved). The rectangle is widened in place to `(left, right, bottom, top)` and `Execute` then
runs the de-cliffer `FUN_0051357b` on tiles `left..right × bottom..top` (a class-9 cliff tile
whose corner relief is below `1.5·s` (`DAT_0082c4fc`) is repainted with the map's default
terrain `+0x181734` and reclassified) and the cliff painter `FUN_00512fb0` on that rectangle
grown by 2, then renderer, `FUN_004fc9c7` and `FUN_00515611` **[gap: unread]**.

**Tile updates `FUN_00517f1d` [sure].** For each tile touching the vertex: tile `+0x10` = the
minimum of its four corners; mesh tile byte 3 = 1 if that minimum < 0 else 0; units on the tile
are notified (map vtable `+0x20`). `ComputeShorelines` then rewrites byte 3 of every underwater
tile in range as a mask: start 1; tile `(x−1, y+1)` dry → `|4`, `(x+1, y+1)` → `|8`,
`(x−1, y−1)` → `|2`, `(x+1, y−1)` → `|0x10`, `(x, y+1)` → `|0xc`, `(x+1, y)` → `|0x18`,
`(x, y−1)` → `|0x12`, `(x−1, y)` → `|6` (dry = in range with byte 3 = 0).

**Colour byte `EEMap::virtual_5` 0051183b [sure, choice of tile likely].** For the four tiles
around the vertex it recomputes the tile class (`EETile::ComputeTileClass`, §3.1) from the tile's
terrain. Then the vertex's u8 (mesh vertex `+8`, the shade a map chunk stores) is set: if the
vertex is at or above 0, `GETerrainMesh::SetColorSet` with the colour set of the terrain of the
tile below-left `(x−1, y−1)` (or `(x, y)` when that is off the map), index
`round_nearest((len − 1.0) · noise[x & 63][y & 63])` from the mesh's 64×64 table at `+0x17b574`;
below 0, `SetWaterColorSet`: index `trunc(mesh+0x17b580 · z · (len − 1))`, clamped to `len − 1`
when not below `len`, in the water colour set `+0x17c6c4`. So a land vertex's shade depends only
on terrain and position, and the brush rewrites it only where water is involved.

**What a saved scenario reflects [sure].** The map chunk's per-tile f32 (`RTSMap::Save` through
`RTSTile::Save`) is tile `+0x10`, the lowest corner, so a port recomputes it from the four corner
heights of every tile it touches. `GETerrainMesh::Save` writes per tile bytes 2 and 3 of the mesh
tile record (terrain index, then the water byte above: 0, or 1 plus shoreline bits; the
scenario reader's "variant" is this byte **[likely: misnamed in `crates/scenario/src/map.rs`]**)
and per vertex the height and the colour byte. Tile class, normals and the mesh min/max are
runtime only, rebuilt from these.

### 1.8 Cliffs **[sure]**

Cliffs are not stored: a map's faces (class 9) are found again from its heights each time it is
restored, so they are a function of the heights, the non-cliff terrain and the map's cliff set.

**Data.** The map chunk ends (`EEMap::Save` 005138c9) with the default terrain `+0x181734`, a
word `+0x181730`, and the cliff set `+0x181740`, a `dbcliffterrain` position (the scenario
reader called it a "colour set"; it is `Map::cliff_set` now). `EECliffTerrainTable::Load`
004d5c0a keeps one entry per record position, empty for a negative id; the first present one is
the default set `DAT_008d1fe8`. An entry holds the first and last face terrains (`+0x14`,
`+0x18`, `dbterrain` positions). A terrain's mesh index (`+0x40`) is its position: the loader
`FUN_0051371f` registers one texture per position in order.

**Restore** (`EEMap::Restore` 0051241d, format above 0.0xcb). A chunk's default terrain or cliff
set that names nothing falls back to the defaults: for the terrain `DAT_008d1fd0`, the first
`dbterrain` record with a name and a slot (`LoadTerrainRecord_004d54a0`), which is record 2 with
the game's data (the port: `scenario::map::mend_terrains`, as it reads the chunk). Every tile (x
outer, y inner) whose terrain is
unknown or has class 9 is repainted with the default terrain and given its class; every other
tile gets its terrain's class; both through `EETile::ComputeTileClass`, so the depth rule (§3.1)
still wins. The region tables are recreated empty, and the cliff painter runs over the whole map.

**The painter** `PaintCliffs_00512fb0(x0, x1, y0, y1)`, tiles `x0..x1` by `y0..y1` (exclusive),
columns outer:

1. A noise table: a local `URandom` whose state is set to 0 after construction draws 32 × 32
   terrains, `first + URandomIntegers::Generate(0, last − first)`, row after row.
2. Pass one: a tile is a face when its highest corner is at least the scale `s` and its highest
   less its lowest corner (unrounded) is at least `f32(1.5·s − 0.0001)` (`DAT_0082c4fc`,
   `DAT_00827ac0`). A face gets class 9 (through the depth rule) and paints itself and the tiles
   left of it, below it and below-left (`x−1..x` by `y−1..y`), each with the terrain its four
   corners' vertex normals choose, and the colour bytes around them (`FUN_00512dfb`, drawing
   only). The choice: the mean of the four quantized normals `n` (x summed on the stack, y
   stored after each addition, z after each but the last; times 0.25) against `A =
   normalize(0, −1, 1)` and `B = normalize(1, 0, 1)`: `1 − A·n < 0.075` (`DAT_0082c564`) takes the
   first terrain, else `1 − B·n < 0.075` the last, else the noise table's `[(x mod 32)·32 +
   y mod 32]`. Painted neighbours do not become faces.
3. Pass two: a tile not yet class 9 becomes a face when at least three of itself, `(x−1, y)`,
   `(x, y−1)` and `(x−1, y−1)` are missing (off the grid or off the diamond) or painted with a
   terrain of the set. So the first tile of every row in the diamond's lower half, whose three
   low neighbours are all off the map, is a face on any ground.

**Vertex normals** (`GETerrainMesh::ComputeVertexNormal` 10038fde): with the height differences
`a = dl − ur`, `b = d − u`, `c = ul − dr` (`d` the row below, `u` above, `l`/`r` the columns;
each stored as `f32`; a neighbour outside its mesh row counts as the vertex's own height) and
`k = √2/2`, the normal is `((l − r) + a·k + c·k, (a·k + b) − c·k, 5)`, quantized by
`GEVector::GetQuantizedVersion` 10047b6c: the line along it meets a face of the unit cube, tried
+z, +y, +x, −x, −y, −z (each only when the vector points that way and the meeting point lies in
the face), and the point is rounded to the face's 41 × 41 grid (`round((p + 1)·0.5·40)`); the
table entry there (`crates/model` `quantized_normal`) is the normal.

The port (`rts_engine::cliffs`, `game::cliffs`) restores and paints every scenario's map as it
loads; the restored terrain equals each file's, tile for tile, on all 37 campaign maps (877,660
tiles), which pins the face test, the normals, their quantization and the noise table. Its
quantization takes the meeting point as `f32(1/v)·v` **[likely to the bit]**. The editor's de-cliffer
(`EEMap::RemoveShallowCliffs_0051357b`, `rts_engine::cliffs::decliff`) and the painter after
each brush are `notes/scenario-editor.md` 4. Not ported: the random map generator's two painter runs
(stages 11 and 15, `notes/random_maps.md`).

---

## 2. Coordinates and height

**World units are tiles [sure].** `x` and `y` in world space are tile-grid coordinates: tile
`(i, j)` covers `[i, i+1) × [j, j+1)`, its center is `(i+0.5, j+0.5)` (callers pass
`tile + 0.5` to `GetMeshZ`, e.g. part-024 line ~5304), and every float→tile conversion in the
map code is a floor (`ROUND` then decrement if larger). `z` is in the same unit.

**Unit position [likely].** `RTSUnit` keeps the integer tile at `+0x1c/+0x20`
(`RTSUnit::GetShortDebugString` prints "uid %d at %d,%d"; uid is `+0x24 & 0xffffff`).
`EEComplexUnit` keeps a full `GETransformation` at `+0x130` (position read out of it with
`GE3DPoint::GE3DPoint(unit+0x130)` in `FUN_004fcdf9`) and a scalar velocity at `+0x238`. The
transformation's translation is the float position in tile units. Footprint size (tiles per
side) is unit-class `+0x58c`.

**Height lookup [sure].** `GETerrainMesh::GetMeshZ(x, y)` (engine 1003b6ac): floor to the cell,
take fractions `fx, fy`, split the cell along the diagonal from `(0,0)` to `(1,1)`, and
interpolate linearly on the triangle that contains the point: corners `(0,0),(1,0),(1,1)` when
`fy < fx`, else `(0,0),(0,1),(1,1)`. Result is piecewise-planar. `GetZ(i, j)` returns the vertex
height directly. Units on the ground take `z` from `GetMeshZ` (≈30 call sites).

**Elevation scale [sure].** The map scale is `s = 1/√6 = 0.408248`. The scenario editor's
elevation brush (`EESEAPaintElevation::Execute` 00598165 → `FUN_00518cb8`) uses steps of
`s/2 = 0.2041` per land level with a maximum slope of `s` per tile, and `2s = 0.8165` per water
level with slope `4s = 1.633`. Sea level is `z = 0` (`DAT_00824e64 = 0.0`). Heights within
`±0.01` of zero snap to zero in the smoother (`FUN_00518090`).

**Off the map [sure].** The tile of a point is the floor of each coordinate, and the lookup
answers null off the grid and in the grid's corners outside the diamond. Where a caller must have
a tile it asks `RTSMap::TileAtPosition` (005185ca), `GETerrainMesh::GetClosestTile` of the point
(`lle` 1003bad6): the point carried onto the diamond's edge (`game::closest_tile`). Every path
request does so for both of its ends (`SnapPointToMapTile_004a668a`, with half a tile added), so a
unit sent to a corner of the grid walks to the edge tile nearest it. The point's own tile is what
it asks for, also past the grid: a hero after an animal at (56.5, 84.6), off a map of 84 rows, is
led to (48, 76), not to the (49, 76) that the row held to 83 first would give (NeoEE, mixed game
320, tick 5990; `game::group_move::goal_tile`). A flight's waypoint off the
map takes its height from the nearest tile (`AddFlightWaypoint_0061d72c`), and a sub-group's leg
point off the map takes the nearest tile (`ClampLocationToMap` 0045d347). The cursor's ray has an
overload of its own (`lle` 1003b79e), asked when it meets neither ground nor water
(`EEMap::TileAtScreenPoint` 00511f4d): the tile by the edge the ray crosses; the top-down view
takes its point at height 0 instead. The port: `view::terrain_pick::tile`.

**No click orders to a missing tile [sure for the tests' maps].** The simulation does not ask
whether an order's tile exists: a wall with an end past a round map's edge crashes NeoEE
(`FUN_00636cdc` reads the missing tile at 00636e30). Its interface never sends one. A wall's two
ends are the tiles `EEPointUnitOrTileXY` (0066322b) names, kept by `EEUIBuildWall::Update`
(0063fe56) and handed on as they are (0063fdb4, `FUN_00401934`); past the map that is the nearest
tile, which is always one of the map's (`game::closest_tile`'s test), and the line between two
tiles of a diamond stays on it (`game::wall_lines`' test, every pair on five shapes of map). The
minimap's order (00403542) snaps to the nearest tile and its flare (0065e980) is not sent without
one. The port's clicks are the same: `crates/app/src/edge_orders.rs` makes each ground aim's order,
a building's footprint, a right click and a minimap order all round a real map's edge. A gate goes
on a wall piece, a scramble on the plane's own base, and a drag sends an angle, so none of those
names a clicked tile.

---

## 3. Passability

### 3.1 Tile class **[sure]**

Each tile has one class (tile `+0x04`). It comes from the painted terrain's `tile_class`
(dbterrain `+0x78`), then `EETile::virtual_5` overrides it from geometry:

- lowest corner below 0 and deeper than `0.75·s` (−0.306; the product unrounded, so 0xbe9cc471 is deep and
  0xbe9cc470 is not) → class **1** (deep water);
- lowest corner below 0 but not that deep, and fewer than 3 corners at or above 0 → class
  **10** (shallow water);
- otherwise the terrain's class.

The lowest corner is the one the tile stores (`+0x10`), not one worked out from the mesh; only the
count of dry corners reads the mesh. The two part where wet vertices were raised with the tiles
left as they were, which in play only a runway's strip does (§5.2). The class made at the map's start stays through play, but a saved game's
load makes it anew from the file's stored corners (`EEMap::Restore` 0051241d, after the tiles are
read), so such a tile is deep water after the load whatever stands on dry corners there. Seen in a
game saved at tick 12,000: stored corners of -0.42 and -0.82 under four corners at 0, refused to
land units by the original and, until 2026-12-23, passed by the port. No runway stood there any
more, so that one had is **[likely]**, not seen.

Classes seen in dbterrain: 0 grass/marsh/forest/default, 2 rock and stonework, 4 mud,
5 snow/ice, 6 grass variants and leaves, 8 pavement/asphalt, 9 cliff faces, 11 sand/beach/desert;
1 and 10 are only produced by the depth rule above.

### 3.2 Per-unit-class table **[sure]**

`EEUnitClass::EEUnitClass` 0061c35b copies 12 bytes from each dbobjects record into the unit
class at `+0x5d6`, one boolean per tile class. Source offsets in dbobjects: class 0 ← 0x2dc,
1 ← 0x2dd, 2 ← 0x2de, 3 ← 0x2df, 4 ← 0x2e2, 5 ← 0x2dc (again), 6 ← 0x2e4, 7 ← 0x2e5,
8 ← 0x2e6, 9 ← 0x2e7, 10 ← 0x2e8, 11 ← 0x2ea. Data check (dbobjects): land units allow all
classes except 1 (deep) and 9 (cliff); ships allow only 1 and 10; hovercraft allow everything
except 9; aircraft allow everything. Snow (5) reuses the grass byte. These fields are not yet in
`schemas/dbobjects.tsv`.

### 3.3 The tile test **[sure]**

`IsTilePassable` (`EEAIPathGoalModifierSea` 004135b5, `EEAIBPGModifierSea` 00413ca0,
`EEAIBPGModifierWallsDoNotBlock` 00413f4b): a tile is passable for a unit when (a) it is not on
one of the four map edge lines, (b) the unit class allows the tile's class, (c) every object on
the tile's list agrees (object vtable `+0x48`, "can this unit pass me"; the walls variant skips
objects whose class has `+0x612` set), and (d) the tile's signed byte `+0x14` is acceptable for
the unit's mode at unit `+0x2e0` (mode 0 ignores it, 2 needs it non-negative, 3 needs it zero).
Walls and buildings block by being on the tile list, not by a flag on the tile.

### 3.3.1 Objects on a tile

**The list** **[sure]**. Tile `+0x08` heads a singly linked list of nodes `{+4 unit, +8 next}`
from a shared pool: `EETile` slot 6 (00516bc1) makes a node holding a counted reference to the
unit and the old head, so additions are prepended; slot 7 (00516bf7) drops the reference and
frees the node; `FUN_00519fc1` unlinks the node for a given unit (called on the tile); and
`FUN_0051a037` tests membership. A unit caches a pointer to its anchor tile at `RTSUnit +0x14`
(`FUN_00628f47` refreshes it from `+0x1c/+0x20`; null off the map).

**Who is listed, and where** **[sure]**. Every unit placed on the map is listed; what varies by
class is which tiles. The unit class's slot 33 adds and slot 37 removes:

| Class (vtable) | Slot 33: add | Slot 37: remove | Tiles |
| --- | --- | --- | --- |
| `EEUnitClass` default (`EEUCLand`, citizens, transports, projectiles, missiles) | 00621259 | 006225d3 | the anchor tile only (`+0x14`) |
| `EEUCAirplane`, `EEUCHelicopter`, `EEUCNaval` | 0060652c | 0060665b | the anchor tile only, listing the unit's body (`+0x30`) **[likely: the same object]** |
| `EEUCSubmergedNaval` | 006089b0 | `EEUCAirplane`'s | as above |
| `EEUCBuilding` | 0060146e → `FUN_00636b26` | 00601a3e → `FUN_0063797d` | the footprint |
| `EEUCResource` | 006081eb (skipped once queued for delete, `+0x28`) | 006082d4 | the footprint |
| `EEUCAmbient` | 005feaca | 006082d4 | the footprint |

The footprint is the square of side `class+0x58c` tiles whose low corner is the anchor tile:
tiles `x .. x+n−1` by `y .. y+n−1`, anchor first, then x outer and y inner; off-map tiles are
skipped. `EEUCGate` (00832518), `EEUCFortress` (008327c0) and `EEUCNavalBuilding` (00832da8)
share the building's slots 33 and 37, and walls and farms are buildings, so all use it.
Slots 32 and 36 (`006211ec`, `00622544`) maintain the unit region table (`+0x181724`, §3.3.2),
not the tile lists. **When**: `EEUnit`'s set-tile `FUN_00616f9d(x, y, notify)`
does it all; when the tile changes and `notify` is set it calls slot 37 (remove) for the old
position, stores the new tile and its pointer, then calls slot 33 (add). Moving to −10000
(garrisoned, carried, killed and removed) therefore unlists the unit, and moving units are
relisted at every tile crossing. `FUN_005313d6` re-adds units through slot 33 after a restore.
**Order** **[sure]**: every add above calls the tile's slot 6 (`+0x18`, 00516bc1 on the game's
tile class, vtable 0082c574) with the unit and the list's head and stores what it returns as
the new head: a node whose `+8` is the old head. So a tile lists its objects newest first, the
newest being the last to arrive (00621259, 0060652c, 006089b0, `FUN_00636b26`, 005feaca,
006081eb, read 2026-11-28); `RTSTile::RemoveUnit` (00519fc1) unlinks in place.

**Can this unit pass me: unit vtable `+0x48` (slot 18)** **[sure for the logic]**. The callers
pass the moving unit (or null). Neither body looks at the mover's kind (land, sea, air), so
whatever is listed on a tile blocks ships and aircraft as much as land units, as far as the tile
test is concerned; whether aircraft paths use the tile test at all is a **[gap]**.

- *Simple objects* (`EEUnit`, vtable 00831fd8, slot 18 at 006167c7; trees, mines, ambient
  rocks are simple when class `+0x4b0` is 0): passable when the class's **blocks flag**
  `+0x600` is clear; or when hit points `+0x3c` are 0 and the class kind `+0x4b4` is not 1
  (resource); or when the object's `resource_type` (`+0x568`) is 3 (trees) and the mover's class
  has `+0x617` set. Otherwise blocking.
- *Complex units* (`EEComplexUnit::virtual_18` 005ec317), not gates: passable when `+0x600` is
  clear; or when the unit's slot 22 (005f3487, byte `+0x345`) is true, a building whose
  foundation is not yet begun (citizens.md) **[likely]**; or when hit points are below 1.
  Otherwise blocking. There is no tree exception here.
  So a building made anew in a tick (a full garrison, a tech, a change of owner: `notes/units.md`
  5.3) refuses nobody until the tick ends: the old one has no hit points and the new one is on no
  tile's list yet **[sure: NeoEE, LAN game 420 branch 3, tick 32,640]**.
- *Gates* (kind 25, hit points above 0): blocking when the outermost container (following
  `+0x1cc`) is frozen (`+0x33b`) or when `FUN_00414bea(gate)` is true (the gate's posts,
  `notes/actions.md` 7.1). Otherwise a gate whose current
  action (`+0x1e8` → `+0x24`) is not 15001 Closed is open to everyone. A closed gate passes a
  mover whose player is the gate's owner or whom the owner's stance table (`owner+0x9e4`) marks 0
  (ally or neutral), provided the gate's byte `+0x33c` is clear (**[guess]**: locked; a trigger
  effect sets and clears it); it also passes an enemy whose object id (`class+0x4b8`) is 209,
  the siege transport known as the Trojan Horse. Everything else, including a null mover, is
  blocked. A gate with no hit points falls to the complex-unit rule and passes (its `+0x600` is
  clear).

**The blocks flag** `class+0x600` is dbobjects byte `0x37c` (`EEUnitClass::EEUnitClass`
0061c35b; not yet in `schemas/dbobjects.tsv`). Data check over all 724 records: set for every
building except the farm, the airport runway and a few markers (flares, lamps, camera), for
the mining building and the fortress, for all resources but foundations, scaffolding and
waypoints (mines, forage, trees), for rock-like ambients and icebergs, and for the explosive
mine; clear for every mobile unit, gates, farms, foundations and decorative ambients (seagrass,
cattails). **[sure]** for the data; so for the port: a placed building, wall, resource or rock
blocks over its whole footprint, a farm or an unbegun foundation does not, and mobile units never
block the tile test (collision handles them, movement.md §3).

**The tree flag** `class+0x617` is dbobjects byte `0x3ac`. It is set on the helicopter classes
(attack, transport, observation balloon) and on a few land units (some infantry, a domestic
animal) **[sure: data]**, so those walk or fly through forests but not other obstacles.

**Walls** `class+0x612` is set by the class factory `EEUnitClass_cpp_0062188d` as membership of
the object id in unit set 9 (`FUN_004a7618(id, 9)`; dbunitset record 9 is the walls set)
**[likely]**. Only the computer player's wall pathing (`EEAIBPGModifierWallsDoNotBlock`) skips
walls; the same flag makes rotting skip the decay animation (actions.md) **[guess why]**.

**Reaching a blocking target** **[sure]**. Nothing exempts the target from the tile test.
Instead (a) `FUN_0061680d(mover, target)` replaces the goal with the target's footprint tile
nearest the mover (it walks only the footprint's border; a 1×1 target is its own tile), and
(b) the A* goal test (`FUN_0041cca8`, movement.md §2.2) accepts any tile within one step of a
goal tile the unit cannot enter, with the corner rule on diagonals. So a gatherer's path ends on
a free tile touching the tree or mine, and a builder's beside the site; a foundation that does
not block yet can be walked onto. Callers of `FUN_0061680d` include part-009, -017, -037, -040
and -046 (gather, build, attack and AI goals) **[likely: not each read]**.

**Mode `+0x2e0` and tile byte `+0x14`** **[sure]**. `SetWaterMode_005ea17a` has two forms. With 0
(`EEComplexUnit::Initialize_005ed24b`, and the Idle entry of a class with `class+0x5d4` bit 2) it
sets the class's own mode from `class+0x4e8`: kind 1 mode 2, kind 2 mode 3, else 0 (0 also for a
class not on water). With 1 (`PrepareToMove` 006222a8, water classes) it writes only when the unit
stands on deep or shallow water (class 1 or 10): mode 0 on a shore tile (byte negative) or for kind
0; mode 2 beside a shore (positive) for kind 2, or anywhere for kind 1; mode 3 for kind 2 in open
water. The byte is the shore value the map analysis writes (`FUN_00426577`, `notes/movement.md`
2.1.2). Every test of a tile a ship might enter reads the mode (`IsTilePassableForUnit_0062c7c8`,
the naval collisions 00550300 and 005521a8, the sea path modifiers 004135b5 and 00413ca0): a
negative byte refuses modes 2 and 3, a positive one mode 3. So a ship keeps off the shore by its
kind while sailing, but one that stands on a shore tile may leave by the shore, and a kind-2 ship
beside a shore may leave by the tiles beside it. Ported in `game::water`.

The port recounts each tile's blockers at the start of every tick, before any command or path
(`World::count_blockers`). That count is derived state, so it stays out of the checksum. It
counts every unit whose class blocks (`dbobjects` 0x37c), that is alive or a resource, not held,
and not a foundation waiting to begin (unit slot 22, the port's `begun` flag, whatever the hit
points), over its footprint. Wood resources count as trees,
which classes with 0x3ac pass **[guess: trees are the wood resources]**. A path's tiles must be
unblocked. A blocked goal is reached from a neighbouring tile by the search's existing goal
test, rather than the original's nearest footprint tile **[simplified]**. Living gate parts are
counted apart (`Map::add_gate`), and each mover asks them as the gate rule above says
(`game::chains`, `World::gate_lets_through`) in the path search and its steps.

### 3.3.2 The unit region table **[sure]**

Read from the disassembly. `EEMap+0x181724` (`FUN_005139e8(map, 3)`) cuts the map into cells of 3
tiles a side, stored column by column: cell `(cx, cy)` is the 16-byte vector at `+4 + 16·(rows·cx
+ cy)`, rows at `+0x14`, columns at `+0x10`. Class slot 32 (`006211ec`) appends a unit to the cell
of its anchor tile (`u+0x1c / 3`, `u+0x20 / 3`); slot 36 (`00622544`) finds it and erases it with
`vector::erase`, so the others keep their order. Both skip a unit with `u+8` 0 or of object 260
or 223 (`FUN_0046efcf`), but for a building, whose own slot 32 asks only `u+8`. A simple unit
(`EEUnit`: ambient objects, resources) never has a node at `u+8`, and what a cell holds is the
complex unit at `u+0x30`, so no tree and no rubble is ever in one. (The port listed them until
2026-12-21: rubble took every missile that crossed it, and ships' paths were smoothed as if trees
were units; found in "A Change of Heart", where six walkers fired at a house for 98,000 ticks.)
`SetTile` (00616f9d), on a change of tile, calls slot 36 at the old tile
unless the unit's class has tile size below 2 (`+0x58c`) and stays in the same cell on the map,
and then slot 32 at the new tile under the same condition; off the map it only erases. So a cell
lists its units in the order they last entered it.

`FindUnitsInCircle_00635f39(centre, r, list)` stores `r²` as a float, takes the tile rectangle
`floor(x − r) ..= ceil(x + r)` by `floor(y − r) ..= ceil(y + r)` (rounded to nearest and stepped
outward), and `FUN_0063a57f` divides its corners by 3 (truncating) and walks the cells x outer, y
inner, each vector from its last element back to its first, keeping a unit whose anchor tile is
inside the rectangle and whose position (`+0x13c`, `+0x14c`) is within `r²` by
`GE2DPoint::DistanceToSquared`, unrounded (`FUN_0063a71d`). A building is listed in several cells:
the five building classes' slot 32 (`AddUnitToGridCells_006368f4`) appends it to every cell its
footprint (`u+0x1c ..= u+0x1c + size − 1`, the same in y) covers, and their slot 36 (006377b0)
erases it from each. So once a unit wider than a tile (`class+0x58c` above 1) is kept, the list is
sorted by unit id, lowest first, and deduplicated (`FUN_00411bd1`: it compares `+0x24`);
`FindUnitsInCircle` asks for that (its fourth argument is 1). The port lists a building in each
cell too, on the one stamp (`game::region_cells`), and its searches take it from its anchor's
cell and sort as the original does (`regions::sort_by_id`). What looks at a whole cell meets a
building in every cell it touches: the target scan (notes/actions.md 2.2) and the ships' path
smoothing and step prices (notes/movement.md). Users: group
conversion (`ConvertTarget` 006000c6, walked from the end), the healer's search, cloak reveals and
calamities. The port: `game::regions` (a stamp per unit, `Unit::regioned`, saved, version 97). Each
cell's units are also chained in stamp order (`game::region_cells`, derived, rebuilt on load and
checked against the stamps with the other lookups), so the circle and box searches and a
projectile's cell (`FindReplacementTargetNearOldTarget_0061f6a4`) walk only the cells they cover
in the original's order, where they once scanned the spatial grid 9 tiles round and sorted.

### 3.4 Precomputed pathing structures **[likely]**

The AI/pathing side keeps its own grids: a per-tile `u16` area id (`FUN_00412f4c`: array at
`+0xf4`, dimensions `+0x128/+0x12c`) whose area records carry a land continent id (`+0x84`)
and a water body id (`+0x86`) (`FUN_00425f9f`). The out-of-sync dump prints a "Continent
Manager Checksum", so the continent manager is synchronized state. A* storages exist per goal
type (`EEAIAStar*Storage`: Terrain, PathSector, PathArea, Continent, ChokePoint, Hill), and
`EEAIPathSector` / `EEAIPathSectorRegionInformation` imply a sector hierarchy. These were not
read in depth.

### 3.5 Other geometry predicates on RTSMap **[sure]**

- `RTSMap::CountRaisedCorners` (00517c10, `Map::raised_corners`): on a tile of the map, the
  number of its four mesh heights at least `0.4` (`DAT_00825998`) above the lowest of them,
  so 0 to 3; 0 off the map. It feeds `EEShapeWall` (00638628), the goal that shapes a wall
  piece, from the random map's walls (`EERandomMap::PlaceWall_0066c8ea`) and the wall line test
  (`IsWallLineFlatEnough_006036c7`), and the placement code at 005f4a1c, 00629ddb and 00636cdc.
- `FUN_00518610(x, y)`: tile is "flat" when its corner range is at most `0.7·s = 0.286`
  (likely the building placement test).
- `FUN_0051871b(x, y, r)`: true when the tiles `round(r·√2 + 0.5)` away along ±x and ±y all
  exist (a fits-on-map check).

---

## 4. Visibility (fog of war)

### 4.1 Storage **[sure]**

Per tile, per player slot, a counter (tile `+0x0c`, u16 slot indexed by player `+0x45c`; only
the low byte is read):

| Value | Meaning |
| --- | --- |
| 0 | unexplored |
| 1 | explored, not currently visible |
| n ≥ 2 | visible, seen by `n−1` sources |

- See (`FUN_00519f4f`): 0 becomes 2 (first sight; `FUN_00559153` also fires a player stat
  event `0x18`), otherwise +1.
- Unsee (`FUN_00519e26`): −1 only while above 1, so a tile never returns to unexplored.
- Both test only the counter's low byte but add to and subtract from the whole 16 bits, and
  every reader takes the low byte. So 255 sources on one tile take it to 256, which reads as
  unexplored; unseeing leaves it, and the next sight sets it to 2. The port does the same
  (`Map::visibility` returns the low byte).
- `ResetExploredTiles` (00517e3a) resets every "explored, not visible" counter back to 0 for
  slots 1..N-1 and drops the tile's doppelgangers of those players; `EESEASaveScenario::Execute`
  calls it, so a scenario the editor saves forgets what its players explored **[sure]**. The
  editor holds every unit's sight up from the moment it opens a file (`EEWorld::RefreshUnits`
  00530bcd, slot 26 of each), so every tile a file's player had seen is at 1 by then and goes to
  0, while the world's slot keeps its 1. The port's editor rewrites the saved file's counters so
  (`scenario::explored`).
- A file's tiles carry each player's counter (`RTSTile::Restore` 00519eb8 reads them, two
  players to a word, an even player in the low half), for the map's stored player count
  (`+0x181700`). At the game's start `CreatePlayers_0052f327` calls
  `RTSMap::SeedPlayerVisibilityFromTiles` (00519022) for each player whose index is below that
  count when the world's loaded flag (`+0x4fc`) is set; `LoadSavedGameFile_0053dfe7` sets it
  on every successful load, and scenarios and saved games both come through it. The seed walks
  the tiles column by column and sets the counter of every tile whose low byte is nonzero to 1
  (`0051979c` writes the value outright), before the units, queued for the world, lay their
  sight down. So what the file's players had seen starts explored, and the units' sight is
  counted afresh on top **[sure]**. The port seeds in `rts_engine::map::Map::load`
  (`Map::seed_explored`).

The renderer keeps a second counter for the local player only, in the mesh tile record bytes
0–1 (same 0 → 2, +1 rule), touched in the same loops when the seeing player is the local player
or a shared-LOS ally; `FUN_0051426e` marks that tile for redraw **[likely]**.

Player flags: `+0x465` "world visible" (toggled by `EEMMakeWorldVisible::Execute` 004b99db),
`+0x466` LOS enabled, `+0xb3f` shared LOS (save label `EEPlayer-SharedLOSFlag`), allies at
`+0x888`. The player-level see/unsee (`FUN_00559153` / `FUN_00555ef7`) applies the change to
the player and, when shared LOS is on, to every ally that also has shared LOS.

### 4.2 Updates are event-driven, per tile crossing **[sure]**

- LOS radius is unit stats `+0xa4` (from dbobjects `line_of_sight`, clamped to 32 at class load
  and again at stamping, `DAT_008315ec = 32.0`).
- A table of 33 rings (`DAT_00941490`, 16-byte vectors; `FUN_005f84fa` constructs them empty)
  holds, for each integer radius 0..32, the `(dx, dy)` float offsets of that ring.
  `FUN_005f88cf` fills it once **[sure]**: for every whole `a` and then `b` in −32..32 it
  takes `f32(sqrt_f64(a² + b²))`, rounds it up to a whole ring `k` (floor through the x87,
  then +1 unless exact), and when `k ≤ 32` appends `(a, b)` to ring `k` (the call to
  `FUN_005f8daf` at 005f8949 with `ecx = 0x941490 + 16k`). So ring `k` holds exactly the
  offsets with `(k−1)² < a² + b² ≤ k²`, and the flag `DAT_009416a0` marks it built.
- Stamping a disk (`StampLineOfSight_005f8554`) rounds the radius to a whole number with the
  x87's current mode (round to nearest, ties to even, which the physics thread sets), clamps
  it to `round(32.0)`, and for `r ≥ 0` walks rings `0..r`, seeing `floor(center + offset)`
  **[sure]**. The disk is therefore every whole offset with `a² + b² ≤ r²` around the center's
  tile: a sight of 6.5 sees as far as 6, and 7.5 as far as 8. Ring 0 is the center's tile, so a
  radius that rounds to 0 still sees it; whether a unit with sight 0 stamps at all was not
  checked **[gap]**. The ring-delta updates (`SeeLineOfSightRingDelta_005f86f4`,
  `UnseeLineOfSightRingDelta_005f8afc`) walk the same table.
- `EEComplexUnit::virtual_29` 005f1379 is called with the old and new **tile** when a unit's
  tile changes (−10000 means none). The LOS center is `tile + 0.5·footprint`. If the move is at
  most one tile on each axis (`FUN_005f8cc4`), only the outer rings `r−1..r` are updated: tiles
  of the new disk beyond `r` from the old center are seen (`FUN_005f86f4`) and the symmetric old
  tiles are unseen (`FUN_005f8afc`); otherwise the whole old disk is unseen and the new one seen.
- `virtual_15` (stamp at a tile) and `virtual_26` (unstamp) also mark the unit's footprint tiles
  and, for buildings, use the footprint as well as the disk.

So visibility costs nothing per tick for idle units, and its state is a pure function of unit
tiles and LOS radii.

### 4.3 What a unit lays down: slots 15 and 26 **[sure]**

`EEComplexUnit::virtual_15` (005ea210, see at a tile) and `UnseeAt_005ef0e4` (slot 26) have one
shape. Both do nothing unless the unit's sight (stats `+0xa4`) is above 0, it has an owner whose
sight is on (`+0x466`), the tile is not −10000 and the global `DAT_008b0fa8` is set. Simple
units (`EEUnit`, vtable 00831fd8) have `ret 8` (00474e82) in both slots: trees, mines and rocks
never see. Otherwise, with the centre the tile plus `0.5·n` (`OffsetPointByFootprint_005ec443`;
`n` the class's tile size, 1 below 2):

1. A building (class slot 21) whose foundation is not yet begun (unit slot 22, `+0x345`) lays
   nothing down, and the rest is skipped, the wonder's part (4) too: both slots jump to their end
   (005ea2a4, 005ef175).
2. A unit with no hit points, or not finished (`+0x340` clear), sees its footprint only: each tile
   `x..x+n−1` by `y..y+n−1` (x outer) through `EEPlayer::SeeTile` / `UnseeTile`, so its owner's
   sharers see them too (`notes/players.md` 9.1). One-tile units see their tile.
3. Any other stamps the disk (`StampLineOfSight_005f8554` or its unsee `FUN_005f896f`); then a
   building's footprint is seen raw (`RTSTile::See`) by each entry of its owner's list `+0x824`
   (its items from `+0x828`: the wonder power 5 receivers, `notes/players.md` 9.1; the port's
   `World::lent_sight`), and a class of wonder power 3 (`class+0x5b4`, the
   Lighthouse) sees every water tile (mesh byte 3 set) within dbworld record 0x4a of the centre
   (`FUN_005129ce`, tiles listed by `FUN_00635288`; its unsee `FUN_00511b5b`).
4. In cases 2 and 3, a class whose tech is a wonder (kind 4, `GetUnitTypeTechNode_0040dce7`) has its
   footprint seen by every player from slot 1 (`DAT_00918378..`), each through `SeeTile`.

Where the state changes, the old sight is taken up and the new laid down:

| Event | Function | Sight |
| --- | --- | --- |
| A foundation is laid | `CreateBuildingFoundation_0062ef8a` | none: the class's create slot sets `+0x345` before placing it (the creator then tests the tile's counter at 1) |
| It begins (a build step to 2 HP) | `PartFinished_005ec237` after slot 25(0) | slot 15: its footprint |
| It is finished | `SetConstructionFinished_005eff65(1, 1, …)` | a building: slot 26 (footprint), `+0x340` set, slot 15 (disk) |
| A unit dies | `EEUnit::Kill` 00616c31 (end of `EEComplexUnit::Kill`) | while it still has hit points slot 26 (its living sight), then hit points 0, then slot 15: its body's footprint |
| The body is deleted | `EEPlayer::DeleteQueuedUnits` 0055f947 | unit slot 9 (005f34b5: `push [ecx+0x20]; push [ecx+0x1c]; call [eax+0x68]`), slot 26 at its tile: the footprint |
| A unit is made in a tick (trained, launched, or by an upgrade or a new owner from another) | `RTSPlayer::AddUnit` 0055f8fb, at the tick's end: unit slot 3 (005f3467) | nothing until then (`Initialize_005ed24b` sets its tile without telling), then slot 15. The replaced unit's kill has taken its disk up, so in between its owner sees only the body's footprint (NeoEE, game 5019, tick 11551) |
| It changes tile | `UpdateLineOfSight` 005f1379 | from −10000 slot 15; to −10000 slot 26; alive, `MoveLineOfSight_005f8cc4` from centre to centre; dead, slot 15 at the new tile then slot 26 at the old |

So a dead unit's owner goes on seeing the tiles under its body until the body is deleted, and a
finished wonder is seen by everyone.

**The port** (`game::sight`): `World::sight_mode` picks among the three, the unit's `begun` flag
standing for `+0x345` (set when a build step first takes a foundation to 2 hit points, saved
since version 89); every stamp (`World::sight`) lays down the mode's part and then the wonder's;
`World::begin_site`, `finish_construction`, `kill` and `delete_queued` change the state as the
table says, and the sharing withdrawals take in the bodies too. A loaded game has every
player's stances and shared sight before its units see (`original::restore_alliances`;
`EEPPlayerHelper::Restore` 0053efc5, then `CreatePlayers_0052f327`), so a wonder is counted for each
player once for itself and once for every ally. Its disk centre is the tile under
the unit's centre plus a half, which is the original's anchor plus `0.5·n` floored, as the disk
floors it. The Lighthouse's water (`World::lighthouse_sight`) is ported: a building class of wonder power 3
(`class+0x5b4`, `Class::wonder_power`) seeing its disk lets its owner alone (`FUN_00559241`,
`FUN_00555f97`: the last argument 0 skips the sharers) see each tile `FUN_00635288` lists round
the centre (`triggers::placement::disk`) whose mesh byte 3 is set
(`Map::is_water`; not the lowest corner's sign: a runway strip (0061f0de) raises the corners and
`+0x10` of the sea it crosses and leaves the byte, so a Lighthouse goes on seeing it: NeoEE, game
88047, tick 13,151, 1,600 tiles against 1,588 by the corners), within `dbworld` row 74 (70.0 tiles in the user's install). The `+0x828`
sharers are a hook (`World::footprint_sharers`, empty): wonder power 5 fills the list
(`AddSightSharer_005545e3`), and `port/heroes3` grants the wonder powers. Not ported: the
`+0x466` and global switches (always on for players in a game). The blocker count, the site
tests and the hit point upgrades read "not begun" from the same flag (`sight::waiting_to_begin`).

**Moves [sure].** `UpdateLineOfSight` 005f1379, for a living unit whose tile changes between two
places on the map, moves only its disk (`MoveLineOfSight_005f8cc4(old centre, new centre)`):
when the centres differ by at most 1.0 (`DAT_00827b3c`, `DAT_008254dc`) on each axis, first
`SeeLineOfSightRingDelta_005f86f4` walks rings `R − 1` and `R` round the new centre and sees
(`EEPlayer::SeeTile`, sharers included) each point `centre + offset` farther than `R` from the
old centre (`R² < d²`, the tile the point's floor), then `UnseeLineOfSightRingDelta_005f8afc`
walks the old centre's rings and unsees those farther than `R` from the new; a longer move
stamps the new disk and unstamps the old (`FUN_005f8554`, `FUN_005f896f`). Ring `k` holds the
offsets with `(k − 1)² < d² ≤ k²` and a one-tile move shifts a distance by less than 2, so the
two halves are exactly the new disk less the old and the old less the new: the counters end as a
full unsee and see would leave them, except a tile wrapped to 256 by its low byte. The port
(`Map::stamp_ring_delta`, `World::move_sight`) does the same; the other cases (no tile, dead)
still go through slots 15 and 26.

### 4.4 Remembered units: the doppelgangers **[sure unless marked]**

What a player last saw of a unit now in the fog is a doppelganger laid on the unit's tiles (the
`EETile` list at `+0x1c`), from one of two pools (`TakeDoppelgangerFromPool_0040e842`): a plain
`EEDoppelganger` (16 bytes: the unit at `+8`, the player at `+0xc`, the unit's id at `+4`) for a
simple unit one tile wide, an `EEComplexDoppelganger` (0x70 bytes) for anything with a complex
part or a footprint of two tiles or more.

- **Made** when a tile leaves a player's sight: `EEPlayer::UnseeTile` (00555ef7, and for each
  sharer) and the sharer-less `FUN_00555f97` call `CreateDoppelgangersOnUnseenTile_0040e41e`
  once the counter is below 2. For each unit on the tile's object list it is made when: the
  object is not 0xdf or 0x104; the class's `+0x626` is clear (not a scenario flare, dbunitset
  138); the kind (`+0x4b4`) is ambient (0) or resource (1), or the family (`+0x4c4`) is 0x12, or
  the class is a building (slot 21) with hit points above 0 whose site is not waiting (slot 22
  on the complex part) or is the player's own; the player has none of it on its tile
  (`FUN_0040e1b5`); and `IsUnitFootprintUnseenByPlayer_0040e5f4` holds: from the chain's head
  (`+0x30` then `+0x1cc` up), unless the head is a wonder (tech kind 4), every tile of each
  part's footprint (`+0x1d0` along) is on the map and below 2. Then each part from the head,
  with a tile and a model scale (`class+0x42c`) not 0, gets one, laid on its footprint by
  `ForEachTileUnderUnitAddDoppelganger_0040e2ab` (an Airport, object 0x42, alone, its footprint
  and its runway pieces' squares `n`, `2n`, `3n` out along its layout `+0x26c`), and for the
  local player registered with the view (`FUN_00513eea`).
- **What a complex one keeps** (`EEComplexDoppelganger::Attach` 004065dc): `+0x5c` the hit
  points, or for a resource the amount `+0x40` with the top bit set; `+0x50` the graphic (the
  foundation graphic of `FUN_0062c5c3` while the site waits: objects 0x136, 0x132, 0x133 for
  footprints of 1, 2, and 3 or 4 tiles, the civilization record's otherwise and for the Airport);
  `+0x68` and `+0x54` the animation and frame, `+0x58` the scale, the transformation, `+0x6c`
  the waiting flag, `+0x60`, `+0x64` the tile. A unit with no complex part gets an identity
  transformation at its footprint's centre on the mesh. A plain one keeps nothing: the view draws
  the unit itself, whose reference count (`+4`) the doppelganger holds.
- **Forgotten** whenever the player sees one of its tiles: `EEPlayer::SeeTile` (00559153) and
  `AddOwnSight` (00559241) call `RemovePlayerDoppelgangersOnTile_0040e85e` on every sight, which
  takes each of the player's doppelgangers on the tile off its whole footprint
  (`ForEachTileUnderUnitRemoveDoppelganger_0040ea69`) and back to its pool. `EEUnit::Kill`
  (00616c31) does the same for the owner's on its tile when a waiting site its owner remembers
  dies (`FUN_0040e257`). `RemoveAllPlayerDoppelgangers_0040e926` forgets everything of a player
  (`EEPlayer::Reset`, its destructor, `RTSMap::ResetExploredTiles_00517e3a`).
- **A foundation laid out of its owner's sight** (`CreateDoppelgangerForUnit_0040e70f`, from
  `CreateBuildingFoundation_0062ef8a`): the owner forgets its doppelgangers on the tile and gets
  one of the site alone.
- **Readers.** The view draws them; `EEPlayer::SelectUnit` will not select an enemy the player
  only remembers (`FUN_0040e1b5`); `EEE3DFarm::IsFootprintVisible_004e71fb` asks for a farm's.
  The simulation reads them in one place, a rally click on an enemy's unit out of the clicker's
  sight (004be161 to 004be1aa): any player's image of that very unit on its tile makes an attack
  goal, none a walk. The checksum does not walk them. Saved with each
  tile (`notes/saved-games-format.md` 8).
- **An image needs a sight lost.** `MarkAllTilesExplored` (005190ae: a computer player's first
  think, 0043f94c, and the reveal cheat, 00520d26) writes the counters through 0051979c and makes
  none, so a computer player remembers no building it never saw; the lobby's revealed map sees and
  unsees each tile (0052edbd, 0052edc7) and leaves one of every building out of sight. An image
  points at the unit it was made of, so a building rebuilt in the dark has none,
  and a click on the image, which names the old unit, finds nothing and leaves the rally as it was. NeoEE's list was
  empty on the Capitol's tile of mixed game 5008 at 6,601, where the port, which then took explored
  dark ground for an image, made an attack of the click. The port keeps two masks a building
  (`game::fog_images`), saved since version 306.
- **Why the port may update them once a tick** **[sure]** (read 2026-12-02): every reader of a
  doppelganger's unit (`DoppelgangerSourceField18_005f3b59`, `DoppelgangerSourceByte2B_005f3b52`,
  `EEComplexDoppelganger::GetField60_005a9c00`) is the view (`FillStaticObjectRenderRecord_00502224`,
  `BuildObjectRenderQueues_00503b83`, slot 8 `FUN_005035ad`), the minimap's markers
  (`MiniMapAddUnitMarker_00513eea`, `MiniMapRemoveUnitMarker_00514305`), the scenario's media
  release, or the saves (`EETile::Save` 00516d6b, `EEDoppelganger::Save` 005f3ca1). The tile's
  checksum (`EETile::GetChecksum` 00516c1b) does add each doppelganger's unit id (`+8`, then
  `+0x24`) to the terrain and the counters, and its out-of-sync dump prints them, but the map's
  term is behind bit 4 of the world's checksum, which the lockstep's call (flags 1) never sets
  (`notes/parity.md` 2). Making and forgetting one draws nothing. The reference it holds on its
  unit (`+4`, raised by `EEDoppelganger::Attach` 005f3b60, released by `Detach` 005f3b21 through
  `ReleaseUnitReference_004fcad3`) keeps the unit's memory alive, not its place in any list: the
  unit leaves the world's lists at its deletion whatever its references (`notes/units.md` 5.2).
  So the doppelgangers' timing is presentation only; the lockstep checksum cannot see it.

**The port** (`game::remembered`): `Memory` over caller-provided tables, which the app brings up
to date before each frame's drawing (`scene::Remembered::update`) and the scene draws (others'
memories but nature's, which the scene draws on explored tiles as it is). It sees the counters
only after the fact **[port]**: a unit whose own footprint some player saw at the last update and
sees none of now is a fall (learnt as `0040e41e`, the chain's footprint tested as `0040e5f4`); a
memory any of whose tiles its player sees is forgotten (`0040e85e`). A tile that falls and rises
again between updates leaves nothing, as in the original; one that rises and falls keeps the
older snapshot. The table holds 65,536 (the original's pools grow without bound).

### 4.4.1 Remembered units in saved games **[sure for the file, port for the saves]**

`game::remembered_saves`. An original file's doppelgangers (`EETile::Restore` 00516c5a, each
through `FUN_0040dff9`, then `EEDoppelganger::Restore` 005f3bd6 and for a complex one
`EEComplexDoppelganger::Restore` 004067a0; `RepairPointers` 005f3c09 makes the id and number a
unit and a player again) are one object laid on every tile of its footprint, so the file holds it
once a tile. `Memory::restore` keeps one memory a player and unit, the first in the file's order,
with the record's own transformation (the place from its translation, the facing from its second
column, as `original::facing` reads a unit's), graphic (`+0x50`), hit points or marked amount
(`+0x5c`), animation (`+0x68`), frame (`+0x54`), scale (`+0x58`), corner (`+0x60`, `+0x64`) and
waiting flag (`+0x6c`); a plain one follows its unit. One whose unit or player the world lacks is
dropped. The app takes them up at its first update after the world is built from the save
(`Sim::saved_doppelgangers`, `scene::Remembered::restore`); the units' sight is then learnt
afresh, so nothing falls in that first update. The port's own saves carry the memory beside the
world (`save::save_game_remembering`: the container's head gives its length; 47 bytes a memory),
read back by `load_game_remembering` after the world and triggers have loaded.

---

## 5. What changes during a game

| Change | When | Functions |
| --- | --- | --- |
| Objects entering/leaving tile lists | every placement, move, death | tile list ops `FUN_00519fc1`, footprint loops in `EEComplexUnit::virtual_15/26` |
| Visibility counters | when units change tile, are created or die | §4 |
| Vertex heights under a new building | on placement: the footprint's dry vertices are set to the lowest dry one, and the tiles' base heights updated (§5.1) | `FlattenGroundUnderBuilding_0061d80b`; an airport made in play also levels its runway strip (§5.2): `LevelAirportStrip*` 0061f2c1, 0061f3b6, 0061f4a4, 0061f59a |
| Tile base height, water flag, tile class | after any vertex change; units on the tile are notified (vtable `+0x20`) | `FUN_00517f1d`, `FUN_00518090`, `EETile::virtual_5` |
| Region tables (units, effects) | continuously | `RTSRegionTable` |

### 5.1 Ground levelled under buildings **[sure unless marked]**

`EEUnitClass::CreateUnit` (slot 13, 0061eb9d) floors the new unit's position to a tile and, for
a complex class (`+0x4b0` = 1, or object 0xdf), calls `FlattenGroundUnderBuilding_0061d80b`
(map mesh, tile `x`, tile `y`, out height) before building the unit. Its other callers are the
tile and point forms (0061ed60, 0061e7ba, 0061e99b) and the scenario editor's move
(`EESEAMoveUnit::Execute` 00597472, for a class whose slot 21 is true, except object 359). A
file's units go through `EEComplexUnit::Restore` (005e191d), which calls none of them: a
building loaded from a file levels nothing and keeps the file's height. Nor does a starting
building of a random map, made before the map is the game's (`notes/random_maps.md` 5.13).
A building made in another's place does (`ReplaceUnitForNewOwner_0062f2e5` -> slot 12, 00600d6c):
a garrison's upgrade, a tech's and a new owner all level the footprint again from the old one's
low tile, so it goes down to any vertex that a neighbour built since has lowered, while the
building keeps the height `CopyFrom` copies (NeoEE, deathmatch 1125: a Settlement's ground went
from 3ed10467 to 3ed10423 as it became a Town Center at tick 8,111; `World::rebuild_as_new`).
With `n` the class's footprint (`+0x58c`):

- Objects 52 and 698 (the granaries) only read: the mean of the `(n+1)²` vertex heights from
  `(x, y)` plus 0.01 (`DAT_00832078`) becomes their height. The ground is unchanged.
- Classes whose slot 21 is false (everything but buildings), buildings one tile wide, the Farm
  (42) and the Volcano (366) change nothing (a one-tile building other than 359 takes vertex
  `(x, y)`'s height).
- Every other building: over vertices `x..x+n` by `y..y+n` (inclusive), find the lowest height
  that is at or above 0 (sea level, `DAT_00824e64`); with none, use 0. Every vertex in that
  square at or above 0 is set to it (`GETerrainMesh::SetZ`); vertices under water keep their
  height. The tiles `x..x+n−1` by `y..y+n−1` whose lowest corner (`+0x10`) is at or above 0
  take the level too, and the building's height is the level plus 0.01.

Slot 21 (vtable `+0x54`) is "is a building": it is `return 1` (004b129c) in `EEUCBuilding`'s
vtable 008335a8 and in those of `unit_class` 24 (008325fc), the gate 25 (00832518) and the
fortress 29 (008327c0), and `return 0` (004b129f) in every other class's, the naval building
21 (00832da8) included, so docks never level the shore. The factory
(`EEUnitClass_cpp_0062188d`) builds `EEUCBuilding` for `unit_class` 2 and 19.

No vertex crosses sea level, so no tile's water byte, depth class or shoreline changes, which is
why the function calls neither `FUN_00517f1d` nor the reclassification. It does not notify the
units standing on those tiles either **[likely: nothing else is called]**. Only the tiles of the
footprint take the level in their lowest-corner field (`+0x10`); a tile beside the footprint
that shares a lowered vertex keeps its old value there. The port stores the field too
(`Tile::lowest_bits`, `Map::lowest`): taken from the file's tiles at load (`RTSTile::Restore`
00519eb8 reads it outright), set from the corners wherever a vertex changes (`FUN_00517f1d`,
`Map::restore_height`), and by `Map::flatten` and the runway strip for the tiles they cover
only, so its readers (the hill labels, `crate::continents`; the Lighthouse's water,
`crate::sight`; the runway's level; the calamity sites) read the stored value as the original
does. The port's saves keep the tiles whose stored value is not their corners' lowest (version
112); `Map::corner_lowest` is the mesh's own.

The buildings' own slots 13 and 12 (`EEUCBuilding::CreateUnit` 00600d11, `CreateUnitAtTile`
00600d6c) first raise the place by 0.001 (`DAT_00831668`; the Dock and the Navy Yard, 36 and 65,
start from 0, and 359 is left alone), which only the Farm and the Volcano keep, since every
other's height is then set as above.

Slot 12 takes the height at the middle of the tile it is given (00600dde to 00600e0c), and a
foundation's is its footprint's low tile, though the site is then centred on the whole footprint. So
a Farm laid in play stands at its low tile's height, a tile or half a tile from its centre, until
2026-12-22 the height at its centre in the port. On rough ground the two differ by some hundredths,
and a shell shot at a Farm, aimed at its height, flew another arc: the emulator's seeds 50004 (tick
1986) and 30003 (1532) parted on that shell's tile. **[sure for a foundation; a Farm converted to
another player goes through slot 12 too and is not compared]**

The port levels the ground when a building is made in play (construction sites among them, not
units restored from a file), with the footprint's low corner taken from the building's centre as
the blocker count takes it, and sets its height (`World::settled_height`); a restored building's
is its record's (`World::restore_height`). Heights are checksummed and saved. In the user's
original saves nearly every wide building stands exactly a hundredth above its low vertex
(`saved_buildings_stand_a_hundredth_above_their_ground`).

An Airport made in play is also turned along its runway (`EEUCBuilding::InitializeUnit`
0060135e): yaw 0, π, −π/2 or π/2 for layouts 0 to 3.

### 5.2 The airport's runway strip **[sure unless marked]**

`EEUnitClass::CreateUnit` (0061eb9d) and its tile form (0061ed60), which foundations
(`CreateBuildingFoundation_0062ef8a`, slot 12) and conversions (`ReplaceUnitForNewOwner_0062f2e5`)
also go through, call `PlaceAirportPieces_0061f0de` for object 0x42 (the Airport) after the new
unit is queued for the world. It reads the airport's tile (`+0x1c`, `+0x20`), its layout
(`+0x26c`, set as it was built, `FacingTowardMapCentre_00600e64`) and its class's footprint `n`
(`+0x58c`), levels a strip by layout, then creates three units of class 240 (the runway
pieces, `DAT_00941c60`, through slot 12 with the airport's player and finished flag) at `n`,
`2n` and `3n` tiles out, each chained to the one before by `SetContainer_005f0533`, and gives
each the airport's layout.

The strip functions (`LevelAirportStripPositiveY_0061f3b6` for layout 0, `_NegativeY_0061f4a4`
for 1, `_PositiveX_0061f2c1` for 2, `_NegativeX_0061f59a` otherwise) look the anchor tile up
and, when it exists, take its lowest-corner field `h` (after the airport's own levelling, §5.1).
Every vertex of the rectangle (inclusive) is set to `h` by `GETerrainMesh::SetZ`, wet or dry:

| Layout | Columns | Rows |
| --- | --- | --- |
| 0, +y | `x..x+n` | `y..y+4n` |
| 1, −y | `x..x+n` | `y−3n..y+1` |
| 2, +x | `x..x+4n` | `y..y+n` |
| 3, −x | `x−3n..x+1` | `y..y+n` |

The negative layouts stop one vertex past the anchor, not `n`. The tiles of the rectangle less
its last row and column take `h` in `+0x10`. Nothing reclassifies a tile or recomputes a
shoreline, so a strip reaching water lifts wet vertices to `h` while the tiles keep their water
classes. `SetZ` (Low-Level Engine 10006638) indexes the mesh's rows with no bounds check and
widens the mesh's running minimum and maximum (`+0x17b588`, `+0x17b58c`): a strip past the
grid's edge writes outside it in the original; the port skips those vertices.

The scenario loader places a file's airports without `0061f0de` (their pieces are units of
the file), so only airports made in play level a strip. The port does this in
`crate::runway_ground` from `World::spawn_as` for units without a given id. The runway pieces
are units of the port too (5.2.2); their own levelling, after the strip's, changes nothing
unless `h` is below sea level.

### 5.2.2 The runway pieces **[sure unless marked]**

Object 240 ("Airport Runway", `DAT_00941c60`) is a building (unit class 2) two tiles square with
99,000 hit points and a sight of 3. `PlaceAirportPieces_0061f0de` makes three through the class's
slot 12 (`CreateUnitAtTile` 0061ed60) with the airport's player, its foundation flag (slot 12's
fourth argument, which slot 25 turns into the waiting byte `+0x345`) and the unit before it as the
queue's anchor, at `n`, `2n` and `3n` tiles from the airport's tile along its layout, `n` the
Airport class's footprint. The disassembly (0061f263..0061f27b) chains them: the third piece's
`SetContainer_005f0533` names the second, the second's the first, the first's the airport, which
heads the chain. Each is given the airport's layout `+0x26c`. As factory units they draw their bob
phase (`crate::factory`), take their owner's next serials in order, and each adds its hit points
and footprint corner to the lockstep checksum.

A foundation's pieces follow it: `CreateBuildingFoundation_0062ef8a` sets the site's and each
piece's hit points to 1; the build step that begins the site (`0060d7a5`) sets each chained part
to 2 hit points, clears its waiting byte and lays its footprint's sight (`PartFinished` 005ec237)
before the site's own; `SetConstructionFinished_005eff65` walks the chain from the site (`+0x1d0`),
taking each unfinished part's footprint sight up, marking it finished, laying its disk and
gaining it for its owner; then `BuildingRepaired` (0060bd19) sets each part to its full hit
points, only if the builder asking still holds its goal: one moved off a part's ground by the
finish has lost it, and the pieces keep 2 hit points until another builder asks **[sure: NeoEE,
deathmatch 1123, tick 990]**. The finishing walk asks no part whether it lives: a piece destroyed
while the airport was a site is gained too, so its town takes its tile and the units on its ground are moved off **[sure: NeoEE,
mixed game 5066, tick 11,693]**. A deleted piece names none after it (`Invalidate` 005e91c3), so it
is the last one gained. A dead piece the builders gave hit points counts as standing wherever the
original asks for hit points alone: its sight is its disk and not its footprint (slot 15 at
005ea2aa, slot 26 at 005ef17b), and an attack on it goes on (EnemyUnitDestroyed, 0060b5cb case
0x7d3) until its Airport dies, when `EEUnit::Kill` (00616c31) takes the disk up, empties the hit
points and lays the footprint (`Unit::standing`) **[sure: NeoEE, air 9014, ticks 7,565 and
14,747]**. One deleted before the finish is part of no chain any more, so as it is gained it counts
among the units that keep its owner in the game (`+0xb14`, 00555ce7), and that second Kill takes
it off again (0055c397) and counts a loss (005ed43f) **[sure: NeoEE
ended air 9014 at tick 34,237 with that player beaten, where the port still counted one]**. An
airport changing hands kills its old pieces before the first leaves it, so the ones never counted
are not taken off either (005ed61d, 0055c397). Deleting a unit empties its hit points (0061637d).
Their death and rot are the chain's (`game::chains`). Ported: `game::runway_pieces`. Not
ported: the layout written into each piece (nothing in the simulation reads a piece's).

**An airport changing hands** **[sure unless marked]**. `ChangeUnitOwner_00638670` (a priest's
`ConvertTarget` 006000c6, a trigger's new owner 005acc11, a held unit's through `CopyFrom`'s
`FUN_00638b72`) builds the unit anew for its new owner (`ReplaceUnitForNewOwner_0062f2e5` →
the class's `CreateUnitAtTile`, slot 12): an Airport levels its strip again and lays three new
pieces for the new owner (0061f0de), foundations when the old one was waiting (slot 22's
answer **[likely]**). `CopyFrom` (005e979b) copies no `+0x1cc` or `+0x1d0`. Then the old airport
is killed with `(0, 0, 1)`: Dead at once, and `EEComplexUnit::Kill` (005ed43f) kills the unit at
`+0x1d0` with `(0, 0, 0)`, down the chain, so the old pieces go with no body. Each
leaves the old owner's towns at its own kill (00559eca), so the airport first and then the pieces
in order, after the new owner's towns have gained all four (00554f11): a town of the four alone
lays two new points as it goes **[sure: probed in NeoEE's own code]**. Being factory
units, the replacement and its pieces take the new owner's next serials in that order and each
draws its bob phase (`notes/units.md` 5.1.1). A priest's conversion makes the new unit in the
port too (`World::convert`, now as the factory does); a trigger's gives the unit to its new owner
in place, keeping its id **[port]**, so `World::set_owner` spends the replacement's serial and
draw, and an airport's old pieces fall and new ones are laid (`World::replace_runway_pieces`).

### 5.2.1 The Build command's ground test **[sure]**

`EEMBuildUnit::Execute` (004b3d85) asks `CanPlaceBuilding_00638d2a` once, of the tile its point
names, before `CreateBuildingFoundation_0062ef8a`; the test (`FUN_00638d96`, ported in
`game::placement_test`, `notes/economy.md` 3.1.1) looks at that tile alone: its own four corners
within 0.7 × the height scale (`RTSMap::IsTileFlat` 00518610) unless the class builds on
elevation. The rest of the footprint is not tested, so a building may be ordered with its
corner on flat ground and its far side on a slope. The port's `World::order_build` also used to
ask `Map::fits` of the whole footprint (one height range across all its tiles, no water or
cliff), which refused sites the original lays; it now refuses only a footprint off the grid.
Computer players lay foundations straight through `0062ef8a` on sites their own search tested
(`CanPlaceBuildingOnRect_0062e940`).

### 5.3 No terrain changes in play **[sure]**

The callers of every mesh writer the game imports were listed through the import table:
`SetZ` (`PTR_0082393c`) is called by the step clamp and the elevation brush (`FUN_00518090`,
`FUN_00518cb8`), the editor's blank map (`FUN_005957f7`), the random map generator
(`FUN_0066f59d`), building levelling (`0061d80b`) and the four strip functions above;
`ComputeShorelines` and `ComputeVertexNormal` by the brush, the blank map and the generator;
`SetColorSet` by `EEMap::UpdateVertexColor` (0051183b), `EEMap::Create` and the terrain painter
(`FUN_00512dfb`); `SetWaterColorSet` by the same colour update, the blank map and the generator;
`SetColorFromColorTableIndex` by the colour patches (`ApplyColorPatches` 00518435), whose list
nothing ever fills (§1.3); `SetGlobalWaterState` and `SetColorTable` by the texture set
registration at load (`0051371f`); `CreateFlatMesh` by `RTSMap::Create`. The tile painter
`FUN_00512d13` is called by the editor, the generator and the de-cliffer only. So no calamity,
effect or trigger changes terrain, elevation or water during a game: the only changes are
building levelling (§5.1) and the runway strip (§5.2). The water level does not change in play.

Fixed after load: terrain indices and colors, cliffs (repainted from the heights at every
restore, §1.8, so a restored game repaints them over flattened ground), and the mesh other than
the two levellings. Calamities and nuclear explosions have visual effects
(`EEE3DNuclearExplosion`, the `terrain_deformation` graphic string) but write no height.

---

## 6. The tick

### 6.1 Threads and timers **[sure]**

`RTSPhysics` (ctor `RTSPhysics_cpp_00552f30`) owns a "Physics" thread (`FUN_005532fb`,
`RTSPhysics::Main`) driven by a periodic timer. The interval is `floor(1000 / rate)` ms
(`FUN_00553663`, `DAT_008265c4 = 1000`); `RTSPhysics +0x58` holds `rate` (physics ticks per
second), `+0x54` the interval, `+0x5c` ticks run, `+0x60` ticks owed. `EEPhysics` constructs it
with a default rate of 15 (message 0x403 resets to it). The thread forces x87 precision and
round-to-nearest before every tick, counts missed timer periods into "owed", and runs **at most
two physics ticks per wake** (vtable `+0x20` = `EEPhysics::virtual_8`). The debt it keeps is the
communications ticks': while more than one waits in the queue it owes 100,000 (as many as there
are), otherwise no more than the ticks already granted, at least one. So a machine that fell
behind drops no tick and catches up at twice the speed at most. Port: a game alone owes the ticks
its clock has reached and runs two for each timer interval that passed
(`crates/app/src/sim.rs` `ticks_within`); a network game keeps the communications ticks that
arrive in a queue of its own and runs their physics ticks by the same timer, two a wake while more
than one waits (`crates/app/src/won/playing/owed.rs`).

**After a load** nothing is owed for the time it took **[sure]**: `LoadSavedGame` (0065ff88) stops
the physics and deletes the server before it reads the file and starts a new server once the
world stands, so no ticks are granted meanwhile, and the debt is at most what is granted. Port:
`Session::start_at` takes the clock as it is when the world stands (a saved game, a mission
opened or restarted), so the first frame plays only the time since. In a LAN game the clock
does not count at all: the host grants nothing before everybody has loaded, so a slow machine is
waited for with the world at its first tick, and after that the grants rule
(`won::lan::party_tests::loading`).

### 6.2 Communications ticks grant physics ticks **[sure]**

Physics ticks only run when the lockstep layer has granted them (`EEPhysics +0xb8`, "Number of
CT Physics Ticks To Process" in the OOS dump). When it is zero, `EEPhysics::virtual_8` pulls the
next communications tick from the incoming queue (`FUN_005470b0`). A file keeps the count
(`EEPhysics::Restore` 0054664b, byte 67 of the multiplayer chunk), so a game loaded from one that
owes some runs them before its first communications tick: two missions of the learning campaign
owe 15 (`World::run_owed_ticks`; `cargo scenario owed` sets the count). A communications tick is an `NEMPhysicsTick`
message (type 0x28; engine ctor `NEMPhysicsTick(uchar& pts, ulong& count, uchar& rate, bool, bool)`):

| Field | Meaning |
| --- | --- |
| `+0x0c` | number of player command messages that follow in this CT |
| `+0x10` | physics ticks (PTs) in this CT |
| `+0x11` | PT rate (ticks per second) for this CT |
| `+0x12` | generate a checksum |
| `+0x13` | dump the world (OOS diagnostics) |

Processing a CT: if asked, compute the state checksum (`EEPhysics_cpp_00545ebf`: sums over
players, units, the map, the continent manager, PT counters, command count) and send it to the
server (message 0x32, logged by `NESynchronousServer::LogChecksumResponse` on the host);
increment the CT counter; add the PT count to `+0x80` (current PT) and set `+0xb8`; set the timer
rate; then execute the CT's commands in queue order. If the queue is empty the physics thread
idles: no tick runs without a grant, which is the lockstep stall.

The server (`EEServer_cpp_004c2536` → `NESynchronousServer::NESynchronousServer(16, 350, 60, …)`)
stores PTs per CT (`GetPTsPerCT`, server `+0x1f9`) and a send interval, and retunes PT count and
rate each CT from client lag and the slowest client CPU (engine 100548xx, `GetSlowestClientCPU`).
The constructor's numbers and the tuning are in `notes/network_messages.md` 4.1 and 4.3.

### 6.3 What a physics tick does **[likely]**

`EEPhysics::virtual_8` 00546c63, per PT:

1. Advance game time: `+0x94 += +0x98`, where `+0x98` = milliseconds of game time per PT =
   `1000 · speed / rate` (`EEPhysics::virtual_3`; `speed` = `DAT_009183c0` = `0.1·setting + 0.1`,
   set in `FUN_005ad29b`). **The step size is variable**: it changes with the rate the server
   sends and with game speed.
2. Draw one random number (`URandom::Generate`) into `+0xb0`; decrement the grant.
3. Update subsystems in a fixed order: `FUN_0053066a` (world: flushes pending unit add/remove
   queues), `FUN_0054778a` (when `+0xe3`), `FUN_00547b6b`, `FUN_004a396b`, `FUN_00547742`,
   `FUN_00547a03`, `FUN_00547aad`, `FUN_004fc94e`, `FUN_0040cebd`/`FUN_004a920d` (both given
   the ms step), `FUN_0042f395`, `FUN_005a1ed2`, then victory checks (`EEPhysics_cpp_00545d2a`,
   `_00545c8f`). `notes/parity.md` 5 reads each of these steps and compares them with the
   port's order.
4. Count PTs (`+0xb4`, "Dumped on PT") and keep running averages of tick cost.

### 6.4 Implications for the port

- The original is lockstep with *variable* game-time steps per tick. The port follows it
  (6.5): the step is `1000 · speed / rate`, exactly 50 ms at rate 20 and speed 1.0.
- World state that must be checksummed: vertex heights (only change on building placement),
  per-tile class and object lists, per-player visibility counters, region tables, continent ids.
- Visibility can be stored as `u8` counters per player per tile, updated only on tile crossings,
  with ring tables up to radius 32.
- Grid: `N = width + height` square, diamond mask, `N+1` vertex rows; heights as `f32` per
  vertex in tile units, sea level 0, scale `1/√6`.

### 6.5 The game speed and the step **[sure for the code read; port as noted]**

**The step.** `EEPhysics::SetTimeStep` (005476c1, slot 3) is the only writer of the step. In
its x87 order (53 bits): `fild` the whole rate `+0x58`, divide by the speed `DAT_009183c0`,
`fst` to `+0x88` (ticks a game second) keeping the double; `fld1`, divide by it, `fst` to
`+0x8c` (`dt`, seconds a tick) keeping it; times 1000.0 (`DAT_008265c4`), `fst` to `+0x98`
(milliseconds a tick); store that `f32` again and `fistp` it to `+0xa4` (whole milliseconds,
ties to even). At rate 20 and speed 1.0 these are 20.0, 0.05f, 50.0 and 50, the port's old fixed
step. Port: `rts_engine::time::Step::new`, `Step::STANDARD`.

**The rate.** Each communications tick calls `RTSPhysics::SetRate(1.0f / rate)` (00553663)
with its rate byte: the reciprocal of the `f32` argument is stored as an `f32` (`fdiv`, `fstp
dword`) and floored into `+0x58`, which is one less than the byte for 7, 13 to 15, 26, 28, 30,
... (`notes/network_messages.md` 6.4); then it calls `SetTimeStep`. Port:
`rts_engine::time::whole_rate`, `World::set_rate`.

**The clock.** Each physics tick first adds `+0x98` to `+0x94` (one `f32` sum) and truncates
the sum, still on the x87 stack and not yet rounded, into the integer clock `+0xd0` (00546cd7
`fadd`, `fst dword`, 00546cdb `_ftol`, in `EEPhysics::Update` 00546c63). Where the rounding lifts
the sum onto a whole millisecond the integer is the one before: tick 11 at rate 44 and speed 1.5
stores 375.0 and reads 374. A step of whole milliseconds shows it only past 2^24 ms
(4.7 hours of play), where the `f32` skips some, so no recording at rate 20 does. A loaded game truncates the `f32` it read (0054664b). Every stamp and
deadline reads `+0xd0` (110 sites: the computer player, the path manager, goals, unreachable
marks, wonders and their alliance restamps, conversion, the herds' timers, the computer players' epoch catch-up). Port: `rts_engine::time::Clock`, `World::now_milliseconds`; the
port's tick counter stays beside it for the checksum's PT count.

**The ticks a file owes.** A scenario or save may hold physics ticks that were granted and not yet
run (`+0xb8`): 15 in the Learning Campaign's Advancement and Improvement and Food Gathering and
Economy, and in any file made from one of them. `EEPhysics::Update` (00546c63) runs them before
it takes the first communications tick, so no `SetRate` has come yet and they run at the rate the
file holds, 44 in these files: 34.09 ms at speed 1.5, then 36.36 once the first one's triggers
start the cinematic at 1.6. A tick granted at rate 20 would be 75 or 80 **[sure: read, and
NeoEE's own code run with `cargo oracle`, 2026-12-25: both missions and four files made from the
first agree for 2,000 ticks]**. Port: `World::set_owed_ticks`, `World::step_owed`, in a network
game and in one played alone. Until 2026-12-25 the port ran them at the game's own rate, so **a
recording made before then of a game on such a file no longer plays back the same**.

**Who reads what.**

| Field | Readers | Port |
| --- | --- | --- |
| `+0x8c` `dt` | every physics model: `UpdateMovement`, `TurnTowardTarget`, `UpdateStop`, `UpdateSpeed`, `Turn_00548266`, `DecayAngularVelocity`, `ApplyPush`, the airplanes and helicopters, missiles; the trigger clock (`UpdateTriggers` 005a1ed2: `+0x8c · 1000.0`, stored); the graphic effects | `World::time_step().seconds` passed into `motion`, `physics`, `collision`, `facing`, `turrets`, `units::advance`; `Triggers::step` |
| `+0x88` ticks a second | the stopping distances (`GetSpeedChange` 00548645, `UpdateTurn` 0054880e and the helicopter and sea-animal overrides) | `motion::stopping`, `motion::turn_stopping` |
| `+0x98` `f32` ms | blocked time `+0x248` (`ResolveStaticCollision`, `ResolveHeadOnCollision`, `ApplyPush`), the area effects' beat (`UpdateAreaEffectBeat_00547742`: `+0x9c += +0x98`, run at 2000 and take 2000 off), the healer's search timer (`CountDownSearchTimer_00600822`), upkeep, the calamity manager (`EECalamityManager::Update_004a920d` gets it as its argument) | the blocked time (`Unit::add_blocked`, ships × 0.33) and the calamities (`Calamity::advance`) sum it as it is since version 264; the conversion's second gathers `+0x8c · 1000` truncated (005fffec), one less than `+0xa4` on some steps; the area beat is `World::beat` (the clock crossing a multiple of the period, which the accumulator started with the clock gives); the healer uses `+0x98` |
| `+0xa4` whole ms | every unit's integer timers: production (`UpdateProduction_00624df8`), regeneration (`RegenerateHitPoints_00625b47`), animation (`AdvanceAnimation_0062462b`), the attack timer (`CountDownAttackTimer_005fe95c`), the target scan (`CountDownTargetScan` 005fe985), the citizens' work, the priest's mana countdown `+0x2cc` (`EEUCBasicPriest::UpdateUnit` 00600664, `World::mana_turn`), the missiles' boost (`+0x28c`, at least 1), the airplanes' flight timer | `World::step_milliseconds`; reloads stay whole ticks, `ceil(ms / step)` (`World::countdown_ticks`) |
| `DAT_009183c0` itself | the storms' and environment's next run (`ROUND(speed · interval) + now`, 00523cf6, 005241c8), the path manager's region upkeep (`ROUND(speed · 10 000.0) + now`, `FUN_004a36f3`), the trigger clock in a cinematic (`UpdateTriggers` 005a1ed2: the step's ms over the speed), the snow's flakes, the camera | `World::speed_delay` (the product on the x87, rounded ties to even) for the region upkeep; the environment's update (005241c8) stores the product as `f32` before rounding it (`game::environment`, `notes/weather.md`); `Triggers::step` divides by `World::speed` |

**Where the speed is set.**

- A random map from the lobby: `EEGameState::CreateGame_0052599b` turns the speed setting
  `+0x3d4` (0 to 3) into the game state's `+0x4dc` from `dbworld` rows 0x51 and 0x52 (1.0, 1.5,
  2.0, 2.5; any other setting reads as 1). Port: `speed::speed_of_setting`.
- A scenario or saved game: its world chunk's speed (`EEPWorldHelper::CopyToGameState`
  0053fe1f) replaces `+0x4dc`; the lobby's setting is not read again on that path, so the file
  decides (the Learning Campaign's are 1.5) **[sure: the original ran neoee-5 to -12 at the
  file's 1.5 with the room at 1.0, `notes/parity.md` 9.3]**.
- `EEWorld::SetUpGame` copies `+0x4dc` into `DAT_009183c0` and calls the speed's listener,
  `EEWorld` vtable slot 11 (00531d18: `mov ecx, [0x919774]; jmp [vtable + 0xc]`, which is
  `SetTimeStep`). Port: `original::load` sets the world's speed from the world chunk, which
  `world_builder::scenario_game` gives it for a fresh scenario too.
- In play: the keypad sends `EEMGameSpeed` (0x5f) with the new `f32` speed unless the lobby
  locked it (`EEUIEMGChangeGameSpeed` 0064a2a3); its `Execute` (slot 10, 004b6bd4) stores it in
  `DAT_009183c0` and calls the listener. It runs among the communications tick's commands, so
  it takes effect on the physics ticks that tick grants. Start Cinematic (effect kind 4) sets
  `0.1·setting + 0.1` and calls the listener; `FinishCinematic_005a1c33` restores the saved
  speed and calls it again. **The speed can change mid-game**, and the step changes with it.
- Saves carry the speed in the world chunk and `+0x88`, `+0x98`, `+0x94` in the physics chunk;
  `SetUpGame` recomputes the step from the restored rate and the chunk's speed.

**The port.**

- *The keypad* sends `Action::GameSpeed` (the `f32`'s bits; `lockstep` carries it, and the
  original's 0x5f encodes and decodes as five header bytes and the `f32`), which the world applies
  among the tick's commands (`World::order_game_speed`), so the tick it lands in already covers
  the new step. `SpeedTable::keypad_speed` is `EEUIEMGChangeGameSpeed`'s step: up while `step +
  speed ≤ fastest`, down while `slowest ≤ speed − step`, else the same speed, sent all the same.
  A speed no step takes is ignored **[port]**. The lobby's lock (`DAT_00918812`)
  makes the app's keys send nothing (`Session::speeds` is none).
- *The app* no longer paces its own speed: real time played gives the ticks due at the world's
  rate (`sim::advance`, 20 a second), and the game speed lives only in the step. A generated game
  starts at the lobby's setting (`speed_of_setting` through rows 0x51 and 0x52); a scenario at
  its world chunk's.
- *Start Cinematic* (`EESMEffect::Execute` kind 4, 005ad29b): `StartCinematic` 005a1cda keeps
  the speed when no cinematic is on (`_DAT_00918e70 = DAT_009183c0`, `Scene::restore_speed`),
  then the effect sets `0.1 · setting + 0.1` and calls the listener (`World::set_speed`).
  `FinishCinematic_005a1c33`, reached once the ended cinematic's band is open (005a21c3 at the
  end of the scenario manager's update), puts `_DAT_00918e70` back and calls the listener again.
  So a cinematic's ticks cover `step · speed` of game time while the trigger clock, divided by
  the speed, keeps 50 ms a tick: real time.
- *The area beat* is the accumulator itself (`World::area_beat_due`: `+0x9c += +0x98`, at 2000
  or more run and take 2000 off), saved by the port and read from a file's physics chunk
  (`scenario::physics::Physics::area_beat_milliseconds`, `World::resume_area_beat`); a file read
  without it starts from the clock past its last 2000 ms.

### 6.6 The active list and the owners' lists agree **[sure for the code, read 2026-11-28]**

Two lists hold a unit, and `EEPlayer::AddUnit` (005549d1) fills both: first its owner's list
(`FUN_0055f8fb` → `FUN_0055fb66`, `game::owner_lists`), for every unit it adds, then the active
deque's pending queue (`ActivateUnit` 00530896, `game::active`) for a unit on the map, in no
holder, and not of an inert class with hit points left; `ActivateUnit` itself refuses a path
point (object 0xdf). So:
- **Inert units** (houses, walls, props, path points) are on their owner's list from the start
  but off the active list until their hit points are gone or they are killed (path points
  never). The start's rebuild of the deque (00530989) leaves the same units off.
- **Units made in a tick** join both at the tick's end, every player in index order and each
  player's in the order made (`RTSPlayer::AddPendingUnits` 0055f8bb). The port's
  `World::add_pending_units` runs `list_pending` first and then the joins, as `AddUnit` does per
  unit; the two orders agree because both walk players in index order and units in the order
  made. A unit killed or held before the tick's end still joins its list but not the deque.
- **The world's own queue** (`QueueUnitForWorldAdd_0053b8e7`, flushed by
  `FlushQueuedPlacements` 0053b8ac before the players add theirs) is where a unit made in a tick
  first goes on its tiles, its region cell, the influence grid, the world's list and its
  contacts (`RelistUnitsAfterRestore_005313d6`, `notes/movement.md` 3.2, `crate::unit_list`).
  Each entry carries its maker's hint for the world's list: the training building
  (`UpdateProduction_00624df8`), the airport or the piece before (`PlaceAirportPieces_0061f0de`),
  or none (every other maker found, the owner change's and class change's rebuild
  `ReplaceUnitForNewOwner_0062f2e5` among them, which pushes 0 at 0062f308).
- **Projectiles** are complex units on the world's list too (`LaunchProjectile_0062028b` and
  `FUN_006238f3` make them through `CreateUnit`, which queues them with no hint): placed at their
  tick's end on the tile they were made on, resorted as their movement commits a new tile x
  (`EEPMProjectile::UpdateMovement` 00550695 → `FUN_0063854f` → `EEUnit::SetTile` 00616f9d or
  `CommitTransformation` 005f043b → `ResortUnit` 005310b3), kept by a ground shot's remains
  until they are dead, and gone with the tick's deletions even when they struck early in it.
  Never a target, they matter to the list's readers as neighbours: EnemyUnitInLOS asks the
  visibility of each side's first neighbour, which a projectile answers by its tile
  (`IsUnitVisibleToPlayer_00631b64`), and units placed or resorted past one of an equal key land
  on its side of it. The port gives each a place past the unit table's slots, carried by its
  shot and then its remains (`crate::unit_list`, saved since version 202).
- **Deletion** leaves the list at `DeleteQueuedUnits` (0055f947) and the deque when the unit's
  turn finds nothing left of it (`World::unit_turn`'s leave request).
- **Gap:** the town and patrol points are no units of the port's table (`game::reserved_ids`),
  so they are on no owner's list. The original's are, each in its id's bucket, so a later unit
  of the same bucket goes right after the point rather than at the list's tail; walks that tie
  on such units can order them differently **[gap]**.

### 6.7 Timers compared (2026-12-21)

Each timer's first firing and its comparison were read against the port's; all are the same.

| Timer | First firing | Compared | Port |
| --- | --- | --- | --- |
| Walls (00499e20, `+0x78`) | 30 s after the base is paired | due at or past; then 30 s, 5 min with no pair, 10 s behind an unfinished gate, 5 s with no builder | `computer::walls` |
| Next attack (0043dd2f), next epoch (0046de8c) | drawn as the game starts | due at or past | `Computers::next_attack_ms`, `epoch_delay` |
| Goal queues (005f5b43, 005f5aa2) | when started | start plus duration at or before the clock clears an airplane's queue; an airport's is only shown | `queue_one`, `rally_timers` |
| Calamities' stages (`EECalamity+0x68`) | elapsed since the cast, this tick's time added first; the hurricane adds it last | at or past the wait and the duration; the volcano strictly past both, the earthquake's end and its pulse strictly past | `game::calamity` |
| Contagion's spread (004af208) | one period after it begins | strictly past the period, which is taken off | `World::contagion` |

A unit made in a tick is on no tile's object list and no player's list until the tick's end
(0053b8e7 queues it, 0053b8ac and 0055f8bb list it), so nothing that walks those lists in the
tick meets it (`Unit::listed`).

## 7. The game's set-up and start **[sure unless marked]**

A scenario or saved game is loaded (`CreateGame_0052599b`), then set up
(`EEWorld::SetUpGame` 0052e7c8, called by `SetUpGameFromFile_004ceb70` with the loading flag
`DAT_00918e98` still up), then started (`EEUserInterface::RestartLoadedGame_0065f4c6`, which the
loader posts once the file is in, `notes/parity.md` 7.10). The set-up's passes over the players,
in its order:

1. After the pending paths are reissued (`ReissuePendingPaths_004a3136`), each player from 1:
   a player with no AI (`+0x9b4` null) runs its slot 36, `EEPlayer::RefreshTownGroups`
   (0055c7c0): every town with no patrol group, from the last, `RefreshPatrolGroup`
   (004a7054), which makes the group and its PathPoints, three draws each. Otherwise the AI's
   slot 55 (`RefreshResourceCenters` 0043d74b): the resource centres (`PickResourceCenters`
   004307a7 when there are none, else `RebuildResourceCenters` 0043fb96), the attack groups
   and resource sites refreshed, and then the AI's own slot 36, which is not the player's: at
   0043d7be (a label Ghidra did not make a function, read from the binary's vtable 008264c0)
   it loads `[[this+0xb8c]+0x54]` and jumps to `EECPPersonnel::AssignPendingUnits`
   (00482520). That walks the personnel pool only when the game's start flag
   (`DAT_00918e94`'s fourth byte, 0x918e97) is up, and `RestartLoadedGame` raises it first
   thing; so at the set-up the pool stays as it is. The flag is lowered at part-028 4716.
2. After `RebuildUnitIdMap` (00530989) and `NotifyPlayersLoaded` (00531079), each player from 0:
   `EEPlayer::RestartTowns` (00559117: every town from the last,
   `EETown::UpdateNearAdjacentAreaFlag_004a6bca`, which sets the town's `+0x98` when one of the
   water areas (kind 2) adjacent to the town's area has a point within 10 tiles of the town's
   (`EEAIArea::GetClosestPoints` 0041143b, squared distance under 101); no draw), then
   `CreatePatrolGroupsForUnits_0055c631`: each unit of the player's `+0x898` list, from the
   back, unless `+0x33b`, standing in a town with a group, gets a new `EEUGPatrol` from the
   group's point nearest it (`NearestPatrolPoint_005526e3`), action 8013; the list is emptied.
   The list holds the units whose saved patrol goal failed to resolve its point or group
   (`ResolveReferences` 005e6024 calls each goal's slot 20; `EEUGPatrol`'s, 00615867, answers 3
   then, and the unit is appended by `FUN_0055495e`).
3. Then each player's `KillStrandedUnits` (00557585, `notes/players.md` 9.5).

At the start from the editor (7.1), `RestartLoadedGame` runs `AssignTowns` for every player
from 1 (towns with no
group), so a player with no AI finds its towns grouped already, and then the same per-player
restart again, now with the start flag up: the computer players' pools go to their attack
groups (`game::computer_restart`).

The port (`game::set_up`, `World::set_up_players`, run by `game::original::load` for a file at
time 0 under the loading flag, before `game::start`): a player whose record has no computer
player's words gives its towns their points at the set-up, and the start makes points only for
the computer players' towns. The town's `+0x98` is derived with the towns the port rebuilds
(`computer::towns::Town::near_water`, `water_within_reach`): the town's area is its first
building's tile's (`+0x70`, `EETown::AddTile` 004a69e3), and the flag is whether a tile of a
water area the matrix marks beside it lies within ten tiles of one of the town's tiles (squared
distance under 0x65, the closest pair `EEAIArea::GetClosestPoints` 0041143b finds); the
original refreshes it only as tiles come and go outside a load and at the set-up, so after a
merge it can be stale **[gap: the port's is always current]**. `+0x898`'s units (a saved patrol
goal in any queue that did not resolve) get their town's patrol at the set-up, as the original
gives it: `crate::restore::patrols_at_set_up`, which `game::original::load_named` runs after
`set_up_players` and before `start_loaded_game`, still under the loading flag, finds them in
record order, idles each whose goal queue 0 failed (as `ResolveReferences` 005e6024 leaves it),
and gives every player's theirs (`World::give_town_patrol`, each player's list
from the back), so the patrols' path requests come before every request the start's computer
restarts make. No player is asked for an AI: each town's group was made as the file loaded
(0055a48b), a computer player's too **[sure]**. `crate::restore` runs before all of it, for a
scenario and a game saved in play alike, so the set-up's orders stand over the file's words.
What the original queues (`CreatePatrolGroupsForUnits_0055c631`, read 2026-11-28): for each
listed unit, from the back, a new move group (`EEGroup`, 0xb8 bytes, `FUN_005db37c`) takes the
unit, gets the `EEUGPatrol` from the nearest point (`FUN_0061549e(group, point, 1)`) as its goal
(`FUN_005dd436`), its action set to 8013 (`+0x6c`), and `FUN_005dd463` starts it; the town's
group is a port group marked `town` over the town points, which the town points count once
(`World::town_group_of`). No file of the user's data has such a unit (no record of any campaign
scenario or original save holds a patrol goal, surveyed 2026-12-03), so the test
`a_broken_patrol_takes_its_towns_at_the_set_up` (`crates/game/tests/users_campaigns.rs`) makes
one: a learning scenario's person's unit with its goal queue 0 replaced by a patrol whose point
is no unit, which loads, takes its town's patrol at the set-up, matches the file field by field
and plays on. The function has no case for a unit's action: every listed unit in a town with a
group gets the patrol **[sure]**. The port skips a unit it runs without a script (action 0),
which cannot keep a patrol goal; with the user's data none is (every action of every class's
script runs, `notes/private/campaigns.md`), so only a world built without scripts, which the original
never is, skips one.
Not ported: the computer players' centres are picked on their
first think rather than at the set-up, from the same units **[likely the same]**; the stranded
units die with the load (`game::original`), before the set-up's passes, which no building's
death would reach (a stranded unit is held). The two draws the dump put first in the start are the set-up's own
(`notes/parity.md` 7.10): `CreatePlayers_0052f327`, before every pass above, gives each player's
tree its start (`EETechTree::SetUpAtGameStart` 005bc173), whose replayed epochs reach the
player's `OnTechResearched` (slot 41, through `EETechTree::OnResearched` 005bc3b1); a computer
player's (0043dcbf) draws its land, sea and air favorites for each epoch (`RefreshForNewEpoch`
0043d330: two draws per pick that finds a class, none otherwise, and a pick that finds none
leaves the favorite as it was), without the personnel refresh since the loading flag is up.
The port: `World::loaded_epoch_researched` (`computer::new_epoch`), run by
`World::research_epoch` while a file loads, for the players in use of the computer kind; the
favorites are held in `computer::State::drawn` (saved, version 152) until the computer
players' first step takes them over. A human's hook (`EEPlayer::OnTechResearched` 0055a569)
catches up each computer player already in a lower slot, one draw each per epoch its tree
replays (`ScheduleEpochCatchUp` 00431533): `CreatePlayers` puts each player into its slot
(`FUN_0053ba03`, the world's `+0x74` array) just before that player's tree starts, so the
slots above are still empty **[likely]**. The delay drawn is never used: the catch-up can only
bring a behind computer player's epoch time nearer, and the civilization manager's first update
times the epoch afresh (`+0x79`, `Update` 0046e2c7) **[likely]**; so the port draws it between
the lent bounds or, before the computer players exist, the shipped medium table's 1 to 12
minutes (60 to 120 s for a human in epoch 9), which moves the generator alike
(`World::loaded_catch_up`, test `a_loaded_human_catches_up_the_computer_players_below_it`; no
recording has a human above a computer player, and the four replays agree as before). The
file's own saved favorites stand where a pick finds nothing: `EEComputerPlayer::Load` (004321de)
puts `+0xba8`, `+0xbac` and `+0xbb0` back before `CreatePlayers` starts the tree (the world's
loaded flag `+0x4fc` takes its slot 3 rather than `Initialize`, which would reset them to the
Clubman 20, Stone Frigate 242 and Sopwith Camel 72). The save writes the land one among the AI's
own words and the sea and air ones as the 27th and 28th of the 32 closing words, after
`+0xca4..+0xcbc`, `+0xc3c` and `+0xd3c` (`EEComputerPlayer::Save` 0043ded9, read in order)
**[sure: every computer player of the user's saves names classes there, mostly air 72 where no
air class was ever picked]**. The port reads them (`scenario::players::Computer`) and seeds the
held favorites with them (`World::load_favorites`, from `game::original`'s `start_player`)
before the replay picks. An id that names no class is left out, so the default stands where no pick
passes; the load's repair (slot 8 0043d8ed) picks again for the epoch the replay just failed to
pick for, so it finds and draws nothing and takes the same defaults **[likely]**.

### 7.1 The two path manager resets, read from the machine code (2026-12-14)

The question was whether `RestartLoadedGame`'s reset (`EEPathManager::Reset` 004a332b, called
at 0x65f58f) drops the set-up's patrol path requests. Read from `objdump -D` of the user's
`Empire Earth.exe` (`.text` disassembled though its flags say data):

- **The reset** (004a332b): the object at `+0xbc` deleted and the field cleared, `FreePaths`
  (004a0c11, the waiting searches), `FreeMachines` (004a0b92), `FreeRegions` (004a0c9c),
  `FUN_005f3651`, the node pool remade (`FUN_004a4d89(0)`, `FUN_004ec17a`,
  `InitializeBlockPool_004a4ed4(0x32, 0x32, 2)`), then the dwords `+0xc0`, `+0xc4`, `+0xcc`,
  `+0xd0`, `+0xd4` and the byte `+0xd8` set to 0. It leaves `+0xac`, the file's list of units
  whose search waited, which `ReissuePendingPaths` (004a3136) walks from the back **[sure]**.
- **`SetUpGame` resets it itself** (0052e7c8): `RestartUnits` (0052d9e8), `AnalyzeMap`
  (00427d42), the reset at 0x52ee84, `ReissuePendingPaths` at 0x52efac, and only then
  `CreatePatrolGroupsForUnits` (0055c631) at 0x52f1d5. So every load's set-up drops whatever
  searches the load and `CreatePlayers` queued, asks again for the file's waiting units, and
  then makes the patrols' requests, which this reset does not touch **[sure]**. Both loads go
  through it: a network game's (`SetUpGameFromFile_004ceb70`, the call at 0x4cec9c) and a saved
  game's (`LoadSavedGameAndSetUp_00540f79`, at 0x540fe7).
- **`RestartLoadedGame` runs on the interface thread's message 0x415** (the call at 0x661034).
  The only immediate `push 0x415` is in the wrapper at 0x661e33, called only from
  `EESELoadThread::HandleMessage` (00562f24), whose jump table at 0x562fff sends message 0x405
  to 0x562fc3: post 0x415 and set `+0x18`. The immediate `push 0x405`s are three: the wrapper
  at 0x563155, called only from `EEUIFScenarioEditor::ExitEditor` (0x58f2fb), and two that post
  to the mouse pointer's thread (`DAT_00919780`, `RTSMousePointer::RTSMousePointer` 00510fdf
  made it: 0x5358e1 in `ChangeVideoMode`, 0x660492 in the interface thread's start). No word of
  the binary holds 0x661e33, 0x563155 or 0x65f4c6. So, as far as constants show,
  `RestartLoadedGame` (and its reset) follows the scenario editor's way into play, not a
  network game's load **[sure, 2026-12-22: probes in the original's own run (`cargo oracle`) of a
  saved network game reach neither 0065f4c6 nor `AssignTowns` 0055618a]**.

So the patrol requests the port's set-up makes (`crate::set_up`, `crate::restore`
`patrols_at_set_up`) come after `SetUpGame`'s reset, as the original's do, and no
`RestartLoadedGame` reset follows them in a network game. The port's `start_loaded_game`
(`crate::start`) runs the reset, with `AssignHerds` and `AssignTowns`, only for the editor's test
play, and none of them on the loads above. What the port does not model: `SetUpGame`'s reset itself
(a search queued by the load before 0x52ee84 would be dropped) **[gap: whether the port's load
queues one before its set-up was not checked]**.

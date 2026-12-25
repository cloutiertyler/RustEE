# Chunk 6 (EEScenarioManager): triggers, conditions, effects, objects, areas

Format version: every campaign file has header major 0, minor 231 (0xe7); the branches below are
the ones taken for that version. Little-endian. Proof: `scratchpad/trig.py` parses chunk 6 of all
37 campaign files to the last byte (`python3 trig.py` prints `exact 37 of 37`).

Primitive reads (FSFile vtable): `u8` = +0x3c, `f32` = +0x44, `u32`/`i32` = +0x58/+0x5c.
`str` = `u32 n` then `n` bytes whose last byte is NUL (`UWideString::Load`; multibyte, not UTF-16;
`n = 0` never occurs here but would mean empty). `list<T>` = `u32 n`, then n x T.

Top-level reader: `EEScenarioManager::Restore` 005a3dfa (`param_2` = major, `param_3` = minor).
It first clears the manager (`FUN_0059f9a8`), which **seeds placeholders** that are *not* in the
file: condition 0 ("none", kind 0), effect 0 ("none", category 0), object 0, and two areas
(area 0 with anchor -10000,-10000 = "none", area 1 with anchor -1,-1). File records are appended
after them, so the in-memory index of file record `i` is: trigger `i`, condition `i+1`,
effect `i+1`, object `i+1`, area `i+2`. All cross references below use in-memory indices.
The save mirror is `EEScenarioManager::Save` 005a4aca.

## 1. Layout

| # | type | meaning (reader) |
| --- | --- | --- |
| 1 | `list<Trigger>` | triggers, `EESMTrigger` 0x5c bytes, ctor `FUN_005b90b2`, restore slot 0 `005b9651` |
| 2 | `list<Condition>` | `EESMCondition` 0x88, ctor `FUN_005aa5eb`, restore slot 0 `005aae82` (only in asm; Ghidra did not split it). Dropped on load if kind == 1 and object == 0 (never happens in the campaigns) |
| 3 | `list<Effect>` | `EESMEffect` 0x194, ctor `FUN_005ab2d3`, restore slot 0 `005af31f` |
| 4 | `list<Object>` | `EESMObject` 0x84, ctor `FUN_005b57c5`, restore **slot 1** `005b7b12` |
| 5 | `list<Area>` | `EESMArea` 0x6c, ctor `FUN_005a9d7b`, restore slot 0 `005aa3bc` |
| 6 | `list<Pending>` | pending (delayed) effect queue, 9 bytes each: `u32 effect`, `u32 due_ms`, `u8 cinematic`; pushed by `FUN_005a55f2` (the in-memory entry also has a `done` byte, always 0 on load). Empty in all 37 files |
| 7 | `list<Effect>` | the recorded copies (`+0x134`), same record as 3: effects a saved game runs again as it starts (`RecordEffectCopy_0059fe04`, `ApplyPendingEffects` 005a2659); a file named `.scn` has them read and dropped (`DAT_009198c8`, 0053db96). Empty in all 37 files |
| 8 | 5 x u32 | manager +0x220..+0x230: last id handed out for triggers, conditions, effects, objects, areas (every record's `id` is <= its counter) |
| 9 | f32 | +0x210 scenario clock, milliseconds (0 in 35 files) |
| 10 | f32 | +0x214 ms since last trigger pass (500.0 in every file, so the first tick evaluates) |
| 11 | 7 x str | `FUN_005b56ca`: scenario texts (see below) |
| 12 | u8 | +0x235 camera-pan-in-progress flag (0) |
| 13 | f32, f32 | +0x208, +0x20c camera pan target x, y (`FUN_005a4f23`) |
| 14 | u8 | +0x236, whether the editor's name lists put each record's id first (`[%d]`, 008af17c; `GetAreaNames` 005a3187 and its kin; the trigger screen's `ShowSelection` 0056cca4 shows it); 0 everywhere |
| 15 | u32 n, n x DialogMessage | `FUN_005a5cf2`: resizes the vector at +0x144 to n, then each element's restore slot 0 `0059f722` (`EESMDialogMessage`, 0x40). n = 0 in all files |
| 16 | str, str | localization file name (`*.lcl`) and a second string (empty everywhere) |

Item 11, in file order [guess from content]: `[0]` empty everywhere; `[1]` hints; `[2]` history;
`[3]` after-math (`<NONE>` everywhere); `[4]` introduction movie name (`<Campaign>N_Introduction`);
`[5]` briefing/instructions text; `[6]` briefing image base name (`<Campaign>_NN`). The string table
labels `0_Hints`, `1_After Math`, `2_History`, `3_Instructions` (EESMMediaStrings.cpp) name four of them.

## 2. Trigger (005b9651)

| type | field | meaning |
| --- | --- | --- |
| str | +0x04 | name |
| str | +0x18 | description |
| u8 | +0x58 | active ("starts ON"; 0 => "Trigger starts OFF") [sure: dump 0058ca8c] |
| u8 | +0x5a | looping [sure] |
| u8 | +0x59 | has fired [sure: set by evaluator] |
| u8 | +0x5b | runs during cinematics [likely] |
| u32 | +0x4c | "conditions true for N seconds" (0 = fire immediately) [sure] |
| u32 | +0x50 | clock (ms) when the conditions became true; 0 = not timing [sure] |
| u32 | +0x54 | id |
| `list<CondRef>` | +0x30 vector | `u8 not`, `u32 link`, `u32 condition` |
| `list<EffRef>` | +0x40 vector | `u32 delay_seconds`, `u32 link`, `u32 effect` |

`link`: 0 = end, 1 = AND, 2 = OR (dump prints " AND"/" OR"). `not` prints " NOT".
The loader stores a ref and, if its link is non-zero and it is the last wrapper, appends a fresh
empty wrapper (`FUN_005b9bbe`/`FUN_005b9cbc`); a well-formed list ends with link 0.
A stored condition/effect index of -1 is turned into 0.

## 3. Condition (005aae82, asm)

| type | field | meaning |
| --- | --- | --- |
| str | +0x04 | name |
| str | +0x18 | description |
| str | +0x2c | chat text (kind 7) |
| u32 | +0x40 | **kind** 0..7 |
| u32 | +0x60 | object index (kind 1) |
| u32 | +0x64 | player spec A |
| u32 | +0x50 | attribute A (kind 2) |
| u32 | +0x44 | comparison 0 `<`, 1 `<=`, 2 `==`, 3 `>=`, 4 `>` (unsigned) |
| u32 | +0x5c | value to compare with |
| u32 | +0x68 | player spec B |
| u32 | +0x54 | attribute B (kind 2, compare-to-player) |
| u32 | +0x58 | epoch (< 14) or tech id (kind 3) |
| u32 | +0x78 | trigger index (kind 4) |
| u8 | +0x80 | kind 4: test "active" |
| u8 | +0x81 | kind 4: test "has fired" |
| u8 | +0x85 | kind 2: compare with player B's attribute B instead of the value |
| u32 | +0x70 | kind 6: time window end, seconds |
| u32 | +0x6c | kind 6: time window start, seconds |
| u32 | +0x74 | kind 6: hour-of-day bound |
| u8 | +0x82 | kind 6: test difficulty |
| u8 | +0x83 | kind 6: test time window |
| u8 | +0x84 | kind 6: test hour of day |
| u32 | +0x48 | kind 6: difficulty (default 1) |
| u32 | +0x4c | kind 5: diplomatic stance; values >= 2 are clamped to 1 on load |
| u32 | +0x7c | id |

## 4. Effect (005af31f)

Read order (offsets are the in-memory field; `*` = adjusted on load):

1. `str` +0x14 name; `str` +0x28 description; `u32` +0x140 duration seconds (messages).
2. six `str`: +0x50 message text, +0x64, +0x78, +0x8c object name (set-name), +0xa0 sound file
   (under `Sounds\`), +0xb4 replacement text (change-text).
3. `u32` x 37, in this order: +0xc8 resource, +0xcc diplomatic stance, +0xd4 media player spec,
   +0xd8 new-owner player spec, +0xdc player spec, +0xe0 other-player spec, +0xf0 media kind,
   +0xf4, +0xf8* player kind, +0xfc trigger kind, +0x100 **category**, +0x104 object kind,
   +0x10c tech id, +0x128 calamity/graphic type, +0x12c, +0x130, +0x134 game value
   (hour / cinematic speed), +0x138 game value 2, +0x13c game kind, +0x144 text slot, +0x148*
   attribute index, +0x11c, +0x150, +0x154, +0x108 attribute operation, +0x14c attribute value /
   facing degrees, +0x158 object, +0x15c behaviour kind, +0x160, +0x164 second object, +0x168,
   +0x16c civ points, +0x170 resource operation, +0x174 resource amount, +0x178 area,
   +0x17c object, +0x180 trigger index.
   - `*` +0xf8: if > 11 subtract 2; if still > 11 set 0.
   - `*` +0x148: only when major == 0 and minor < 205 (not the campaigns): if > 16 add 3.
4. `u8` x 7: +0x18d, +0x18e (change-text: clear), +0x18f (flare: at object vs area), +0x190,
   +0x191 (tech mode), +0x192 (game effect: at area vs object), +0x193.
5. `u32` +0xe4 AI kind; `u32` +0x120; `u32` +0xe8; `u8` +0x188 (weather on/off); `f32` +0x110;
   `u32` +0x114; `u32` +0x118.
6. `list<u32>` (unit ids, `FUN_0040fecc`; length 0 or 1 in the campaigns).
7. `u32` +0xd0; `u32` +0x124 object; `u32` +0xec; `u8` +0x189; `u8` +0x18c; `u32` +0x184 id;
   `u8` +0x18a; `u8` +0x18b.

Total fixed part: 3 strings-with-u32 head, 6 strings, 37 u32, 7 u8, 3 u32, 1 u8, 1 f32, 2 u32,
list, 3 u32, 2 u8, 1 u32, 2 u8. No version branches at 231. `+0x11c` and `+0x154` are 0xffffffff
and `+0x150` 0 in every record.

## 5. Object (005b7b12, a unit query)

| type | field | meaning |
| --- | --- | --- |
| str | +0x04 | name |
| `list<u32>` | +0x1c vector | resolved unit ids (fixed membership) |
| u8 | +0x80 | membership resolved and frozen |
| u32 | +0x28 | owner player spec |
| u32 | +0x2c | type filter: 0 any, 1..14 epoch+1, 15..71 class, 72..112 second category, >= 113 custom set |
| u32 | +0x30 | unit type id (0 = any) |
| u32 | +0x48 | parent object (subset of another object) |
| u32 | +0x34 | minimum count |
| u32 | +0x38 | maximum count |
| u8 | +0x81 | re-query every time (dynamic) |
| u32 | +0x68 | area test: 0 none, 1 in area, 2 not in area |
| u32 | +0x6c | proximity test vs object +0x44: 0 none, 1 near, 2 not near |
| u32 | +0x70 | attribute range test: 0 none, 1 inside, 2 outside |
| u32 | +0x74 | player-relation test (`FUN_00631b64`) vs players +0x60: 0/1/2 |
| u32 | +0x78 | current-goal test: 0 none, 1 doing goal +0x5c, 2 not doing it |
| u32 | +0x7c | visibility test vs players +0x60: 0/1/2 |
| u32 | +0x3c | area index |
| u32 | +0x40 | proximity mode: 0 within LOS, 1 attacking, 2 within fixed distance |
| u32 | +0x44 | other object (proximity) |
| u32 | +0x4c* | attribute index for the range test; +3 if > 16 when minor < 205 |
| u32 | +0x50, +0x54 | attribute range low, high |
| u32 | +0x58 | (1 in most) |
| u32 | +0x5c | goal type id (1000 default; 6001..6004 special) |
| u32 | +0x60 | player spec for tests +0x74/+0x7c |
| u8 | +0x82 | only when minor > 20: attribute test flag |
| u32 | +0x64 | id |

## 6. Area (005aa3bc)

| type | field | meaning |
| --- | --- | --- |
| str | +0x04 | name |
| str | +0x18 | description |
| f32, f32 | +0x2c, +0x30 | anchor point x, y, stored rounded to int |
| 4 x f32 | +0x38, +0x40, +0x3c, +0x34 | rectangle min x, min y, max x, max y (tile units, integral, ordered in every file) |
| u8 | +0x68 | (1 in 1229 of 1266) |
| u8 | +0x69 | anchor point set (1 exactly when the anchor is non-zero) |
| u32 | +0x5c | kind: 0 rectangle (centre = rect centre), 1 region containing the anchor, 2 player-owned region at the anchor |
| u32 | +0x60 | 0 everywhere |
| u32 | +0x64 | id |

## 7. DialogMessage (0059f722)

`str` +0x04, `u32` +0x30, `str` +0x18, `u32` +0x34, `u32` +0x38, `u32` +0x2c, then
`u8` +0x3c only when major > 0 or minor > 199. Not present in any campaign or in the user's
52 saved games. `SaveDialogMessages_005a5d42` writes the count and each message by its slot 1,
whose body is not in the export; the port writes the fields in the order the restore reads
them (`scenario::triggers::DialogMessage`) **[likely]**.

## 8. Writing it back (`scenario::triggers::write`)

The writer lays the chunk out as section 1 reads it, from the records the reader reports and
the tail it summarizes. Three values the loader adjusts are written as the file held them, so
the reader keeps both forms: a condition's stance before the clamp (`stance_stored`), an
effect's player kind before the mapping (`player_kind_stored`), and a trigger's references and
a record's unit ids as their stored bytes (a stored -1 stays -1). Strings are written as
`UWideString::Save` writes them: the length with the NUL, the bytes, the NUL. The extra
effects are written from their own list (`Pools::extra`) and the dialog messages from the summary. Every
campaign scenario's chunk read and written back is the same bytes
(`crates/scenario/tests/users_triggers.rs`, 37 of 37), and so is every one of the user's 52
saved games' (`crates/scenario/tests/users_savers.rs`), with their pending effects and clocks.

The editor's triggers tab (`crates/app/src/editor/triggers.rs`) adds, copies, deletes and
reorders records as the manager does (`CreateTrigger` 005a095c, `CopyTrigger` 005a1764,
`DeleteCondition` 005a0d2b, `MoveConditionDown` 005a0a3c and their kin): a new record takes its
pool's counter (item 8), raised, as its id and `<Trigger N>` with the counter as it was as its
name; a deletion remaps every reference to the pool (`RemapConditionIndex` 005a2ac8 and its kin)
with the deleted index and -1. The references each record's remap slot touches are the fields
sections 2 to 6 name and the effects' object lists (`+0x8`): `scenario-editor.md` 8.3.

## 9. Counts in the 37 campaigns

2,195 triggers, 4,427 conditions, 8,251 effects, 3,929 objects, 1,266 areas; 0 pending effects,
0 extra effects, 0 dialog messages. Chunk 6 is 28 KB to 224 KB unpacked.

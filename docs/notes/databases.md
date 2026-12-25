# The game databases (`db/*.dat`): what the schemas leave out

`schemas/<table>.tsv` describes each fixed table's fields (`cargo db check` verifies them,
`cargo db generate` makes `db::generated`). This note says how the words the loaders do not
explain were closed out, so the next reader knows which names are readings and which are
bookkeeping. Nothing here changes behaviour: a schema row only names bytes.

## 1. Conventions for fields no code explains

The decompiled EXE loads most tables in one function per table (`FUN_004d67ce` for `dbupgrade`,
`FUN_0040f5fc` for `dbgamevariant`, `FUN_00664c71` for `dbareaeffect`, `EEUnitClass::EEUnitClass`
0061c35b for `dbobjects`). Each reads the record into a stack buffer and copies fields out, so a
word the loader never copies is read by no code in the EXE. The schema rows for those words say
so in their evidence, with a bracketed tag:

- `[unread]`: the loader copies nothing from this word and no other reader was found; the data
  column says what it holds (zero everywhere, a small count, stack residue in unused records).
- `converter_number`: the word just before the record's own id (offset `0x64` in most tables, `0x0` in
  `dbcivilization`, `dbcpbehavior` and `dbuihotkey`), a number the data converter wrote and the
  game ignores. In `dbaiunittargeting` and `dbterraintype` it is the id plus one; in `dbfamily` and `dbweapontohit`
  it is the same series 100, 119, 121, 122, 125, 126. Never read by the EXE.
- `template_word_0x44`, `class_word_0x504` and their like: copied by the loader into a runtime
  object, at the offset the name keeps, and proven unread there (section 3).
- Unused records of `dbobjects` (112 of 724, `object_id` -1) hold stack residue in every word
  after `0x3b4`; the used ones hold 0 there. These words are `u32` and never interpreted.
- `dbui*` tables are read by `Low-Level Engine.dll` (`decomp/src/low-level-engine`), which reads
  each record whole into a stack buffer and takes the fields it uses.

## 2. Readings worth remembering

- `dbobjects 0x334` is the class's minimap colour index (class `+0x5ac`), the word the port's
  minimap layer already read (`notes/rendering.md`, marker colours).
- `dbobjects 0x368` is copied to class `+0x498`, with 0 replaced by `-20.0`; every record has 0.
- `dbareaeffect 0xa0..0xac` are four floats copied both to template `+0x50..+0x5c` and to
  `+8, +0xc, +0x10, +0x30`, which the out-of-sync dump prints (`FUN_00664c71`).
- `dbgfxeffects 0x80, 0x88, 0xa8, 0xe0` are copied by `FUN_004d11b5` to `EEGraphicEffect`
  `+0x20, +0x70, +0x78, +0x86`; their consumers were not traced.
- `dbcalamity 0xe8` is the byte `notes/calamities.md` 2.2 lists as unread (class `+0x24`).
- `dbaiunittargeting 0x70` is word 1 of the targeting block; `FUN_006399ca` uses the other nine.

## 3. Words proven unread (2026-12-20)

A word the loader copies into a runtime object is unread when every read of that object's
offset in the program is shown to belong to another class. The method: find where the loader
puts the objects (a global vector, whose address the machine code names: `mov ecx, 008d1fc0`),
list every function that touches that global or calls its getters, and list the offsets each
reads through the objects.

- `dbanimals` 0x98, 0x9c, 0xb8, 0xba, 0xd8 (animal `+0x89`, `+0x28`, `+0x84`, `+0x83`, `+0x2c`):
  the animal records sit in the global vector `DAT_008cfa3c`, referenced only by the loader,
  the unloader, `FUN_004cfad2` (find by kind: callers read `+0x3c` or nothing) and
  `FUN_004a00a2` (callers: the herd's constructor and `EEHerd::RestoreAfterLoad`, which keep the
  record at herd `+0xa4`). Every read through herd `+0xa4` in the herd code (0049c73c to
  004a0105) is one of `+0x24`, `+0x30`, `+0x34`, `+0x38`, `+0x3c`, `+0x40` to `+0x7c`, `+0x80`
  to `+0x82`, `+0x85` to `+0x87`.
- `dbcliffterrain` 0x74, 0x78 (cliff `+0x1c`, `+0x20`): the cliff objects sit only in the vector
  at `008d1fc0`; its references are the loader, unloader, the vector's own initializer and exit,
  the count (00513b94), the restore (0051241d) and the random map's script-value loop
  (0066dc35, which reads no member). The one function that reads a member is the cliff painter
  `00512fb0`, which reads `+0x14` and `+0x18` only.
- `dbunitset` 0xb4 is read after all: `EESETSObject::EESETSObject` (0057ed81) lists a set in the
  editor's class combo only when it is 1 (`notes/scenario-editor.md`).

The rest were settled the same day by following pointers through the disassembly (registers,
arguments, returned values, and the objects a pointer is stored in). For each global the raw
bytes of the executable were searched for its address too, so a reference the listing hides (the
cases after a jump table) is not missed.

- `dbareaeffect` 0x90, 0x94, 0x98, 0xb0, 0xb4 to 0xb8 (template `+0x44` to `+0x4c`, `+0x60`,
  `+0x64` to `+0x68`): only 006649b7 and 00664c71 write them. Twelve functions read one of those
  offsets through a `[x + 0x10]` pointer and none handles an area effect; the manager's vector
  (00917548) is used by 00663a5f, 00663cd4 and 00663d94, which read none.
- `dbterraintype` 0x74, 0x78 (`+0x14`, `+0x18`): the vector 008d1ffc, its getter 00513be7.
- `dbcolortable` 0x84, 0x88, 0x8c (`+0x28` to `+0x30`): the vector 008cfa74; 00526b85, 005169f5
  and 00516a1e return the colours at `+4`, `+0x1c` and `+0x10`, and 004d063f compares the first.
- `dbeffects` 0x3c, 0x40: the rows at 00919e70; 005ba0d2, its handlers and five other functions.
- `dbworld` 0x18: the rows at 00917bb8, read at `+0`, `+4`, `+0x10` and `+0x14` only.
- `dbobjects` 0x6c, 0x21c, 0x220, 0x368 (class `+0x504`, `+0x584`, `+0x47c`, `+0x498`): every
  instruction with such an offset works on another class (the game's settings, the main form).
  0x32c (`+0x598`) is copied by 00651818 into a group of the unit panel, whose methods never use
  it; that nothing else reaches into the group is likely, not shown.
- `dbsounds` 0x74 (`+0x24`): the sound's own methods, its vector 008d1f7c, and the reads through
  every field a sound is stored in.
- `dbtechtree` 0x104 (node data `+0x40`). 0xc8 (`+0x70`) **is read**, by 00556ed1 and 0055be2c
  with the two words before it, as the port already does (`game::techs`).
- `dbgraphics` 0x70, 0x74, 0x28c, 0x290, 0x298, 0x29c, 0x2a4 (graphic `+0x308`, `+0x30c`,
  `+0x4a4`, `+0x4be`, `+0x4a0`, `+0x2ec`, `+0x310`). 0x2b0 is read (the texture's surface format)
  and so is 0x6c, `draws_model` (`notes/rendering.md` 8.1.1).
- `dbanimals` 0x88: the list at the animal's `+4`.
- The interface's tables: the words the DLL's readers leave in their buffers, which the schemas
  name with the reader's address. `dbuicontrols` 0x288 is kept (`+0x100`) and never used;
  `dbuifonts` 0x7c sets a style bit no font reads.

No word the simulation reads is ignored by the port among these. `dbobjects` 0x3ae, though,
named `is_tree`, goes to class `+0x618` (the objects that hide units) and not, as its row said,
to the tree byte `+0x619`, which is resource type 3 (0061d45a to 0061d471).

## 4. The bytes beside narrower fields (2026-12-21)

The converter wrote each record as a C structure, so a byte field followed by a word leaves
the compiler's padding up to the next multiple of four, and a structure that ends in a byte is
padded to a whole word. `cargo db columns TABLE` lists these bytes after the undescribed
words. Each was settled by the loader's reads: a loader that reads the record into a stack
buffer names a local for every byte it copies (`local_N` is offset `buffer - N`), and one that
reads through a pointer names the offsets; where neither shows a byte, the machine code was
searched for its displacement (`objdump -d` of `Empire Earth.exe`'s `.text`).

- **Padding** (`pad:N`, 187 bytes in 22 tables): no loader reads a byte of it, it follows a byte
  field, and it ends on a word or at the record's end (which `cargo db check` enforces). Most
  hold 0; some hold values the converter left (`dbtechtree.tech` 0xf6 is nonzero in 3,761 of
  4,412 records), which is why they cannot be read as fields. The loaders are those in each
  row's evidence; the interface tables' are `Low-Level Engine.dll`'s (`UIBackgroundTable::Create`
  10063cf0, `UIControlsTable::UIControlsTable` 10067fae, `UIFontTable::Create` 1006f039,
  `UIForm::Create` 1007030d).
- **Read after all**, among bytes no row described: `dbobjects` 0x21a (class `+0x5e7`, printed
  by the out-of-sync dump as "Affected by Grav", 005eba72: set on the falling projectiles),
  0x37e (`+0x60f`, which the computer player's unit selector tests at 00493dae, as
  `game::computer::selector` already does), 0x37f and 0x380 (`+0x610`, `+0x611`, carried by
  the Airport or by a carrier in `CanBeCarriedBy_0061e3e7`, which the editor's placing already
  read as raw bytes and now reads by name), and `dbgfxeffects` 0xde (effect `+0x87`).
- **Copied and not read**: `dbobjects` 0x209 (`+0x608`) and 0x319 (`+0x5fe`): the
  constructor's stores (0061cb4f, 0061c8d3) are the only instructions with those
  displacements. `dbanimals` 0x85 goes to the animal's `+0x88`, which the herd code never
  reads (section 3). `dbgfxeffects` 0xde's `+0x87` is read by no instruction of the effects code
  (004d0000 to 004fffff); the four byte reads of `+0x87` elsewhere (0049ea1c, 00575b6c,
  00598d02, 0059c648) are in the herd, terrain and editor code, so it is likely unread.
- **Bytes between byte fields that no loader copies**, described as `[unread]` fields:
  `dbobjects` 0x247 (the civilians), and 0x2e0, 0x2e1 and 0x2e9 inside the passability block,
  which the constructor fills from 0x2dc to 0x2ea leaving these out (tile class 5 takes 0x2dc
  again); `dbcalamity` 0xcc (1 everywhere), 0xce to 0xd0, beside the two flags the calamity
  code reads (0xcd, 0xd1): no instruction of 004a6000 to 004acfff has those displacements;
  `dbmusic` 0xb4, the byte before the fourteen epochs' flags (`EEMusicObject` 004d4022 copies
  0xb5 to 0xc1); `dbterrain` 0xc8 to 0xca, before the one byte of the word `FUN_004d54a0` copies
  (0xcb).

With these, every byte of every record is described (10,044 of 10,044).

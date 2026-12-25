# The command panel

How the original fills the in-game form's button area with commands, units to train, buildings
to place, technologies to research and powers to cast, and what a click on each does. Read from
`EEUIFMGMainGroup`, `EEUIFMGStatusButton` and `EEUIFMainGame` in `Empire Earth.exe`, checked
against the user's `dbuicontrols`, `dbbuttons`, `dbobjects` and `dbtechtree`. Tags as in the
other notes: **[sure]** read and checked against data, **[likely]** read but not checked,
**[guess]** not read, **[gap]** known to be missing. Addresses are the base game's.

The unit information panel beside it (portrait, hit points, the nine attribute slots
"SRMUpgrade Button/Text 1..9") is a different class, the status box
(`EEUIFMGStatusBox_cpp_006549c1`, "mAttributeCount" asserted at most 9); it is not covered here.

## 1. The controls

All of it lives in the in-game form 11 ("Scott Main Game Form", 1600 × 1200). The engine creates
every `dbuicontrols` record of control type 1000 as an `EEUIFMGStatusButton` (the game's
user-defined control factory `EEUIManager` 0065bf72, case 1000, `operator_new(0x14c)` then the
constructor 00656ff9) **[sure]**. Two families of type-1000 controls exist, both in control
group 1:

| Controls (`dbuicontrols`) | `form_index` | Grid | Bevel texture |
| --- | --- | --- | --- |
| "SRMAction Button 1..9" (321..329) | 78..86 | 3 × 3 | `act_borderup` / `act_borderdown`, 63 × 63 |
| "SRMTrain/Research Button 001..096" (700..795) | 110..205 | 16 × 6 | `MGBevels` (0,0)-(40,40); pressed is the same square mirrored (40,40)-(0,0) |

Positions (fractions of the screen, `left_offset_type` 4):

- Train/Research button `n` (0-based slot `n = 16·row + column`) spans x from
  `0.180625 + 0.04·column` to `+0.04`, and y from `0.85083 − 0.05333·row` to `+0.05333`; row 0
  is the bottom row (y 0.8508..0.9042), rows grow upward to y 0.584 for row 5 **[sure: data]**.
  The records are in slot order except 744..746, whose names and `form_index` (156, 155, 154)
  are swapped in the data but whose rectangles still follow the slot rule.
- Action button `k` (1..9) sits on the same squares as Train/Research slots 0..2 (k 1..3),
  16..18 (k 4..6) and 32..34 (k 7..9): bottom row first, then upward **[sure: data]**.

There are no pages: the grid is fixed and a button's slot comes from data (§2).

Other controls in the area that belong to the panel:

- "SRM Behavior Scout / Stand Ground / Guard / Aggressive" (3006, 3005, 3007, 3004; group 9,
  `form_index` 232, 228, 233, 229) on row 2, columns 0..3; plain type-1 buttons raising
  `dbuicontrolevents` 205..209.
- "SRM Formation ..." (3108..3115; group 8, `form_index` 236..243) on row 2, columns 1..8;
  events 241..248. The port already handles these (`crates/app/src/hud.rs`
  `FORMATION_BUTTONS`).
- "SRM Cancel UI Mode" (3226, `form_index` 244, type 31, `but_cancel input` textures, help
  string 19509) at x 0.2606..0.3006, y 0.849..0.901, which is roughly where Action button 3 sits.
- "SRMTimedFighterRally / BomberRally / AtomicBomberRally" (829..831, `form_index` 208..210),
  text buttons above the grid used only for the Airport (§2.4).

A form's controls are reached in code as `*(form + form_index·4)`: offsets 0x138..0x158 are the
action buttons, 0x1b8..0x334 the 96 train/research buttons, 0x340..0x348 the timed rallies,
0x390..0x3a4 the behaviour buttons, 0x3b0..0x3cc the formation buttons, 0x3d0 the cancel
button **[sure: every offset lines up with a `form_index` above]**.

## 2. Filling the panel

`EEUIFMGMainGroup::virtual_1` (00651709) runs every interface update **[likely: called per
frame]**. It picks the panel's unit (`FUN_006518bb`: the first selected unit whose `+0x3c` is
non-zero, else the first selected, else the player's `+0x9dc`), shows the cancel button exactly
while the interface mode `EEUIFMainGame+0x5c0` is non-zero, and:

- when that unit's id differs from last time, rebuilds (`FUN_00651818`): the status box, then
  the buttons (`EEUIFMGMainGroup_cpp_00651a19`), and hides the behaviour and formation
  sub-panels (entity groups disabled, backgrounds 0x97 and 0x98 hidden);
- otherwise only refreshes the queue counts (`FUN_0065241c`, §4).

`FUN_00651818` sets the panel state `+0xc` to 3 when the unit exists, has a class, and belongs
to the local player, else 0 **[sure]**. `00651a19` also reads states 1 (commands only) and 2
(only the Stop command in Action button 1, tech buttons too), but no writer of 1 or 2 was found
**[gap]**.

### 2.1 The rebuild (`EEUIFMGMainGroup_cpp_00651a19`) **[sure unless marked]**

1. Remove every hot key of form group 2, hide all 96 train/research and 9 action buttons and
   release their icons, and hide the three timed-rally buttons.
2. Stop unless: the unit exists and belongs to the local player (or the player's `+0x467` flag
   allows otherwise), it is alive (`+0x3c`), two class flags hold (`+0x340`, `+0x335`; the
   register Ghidra lost makes the owner of these flags uncertain **[likely: the class]**), the
   cancel button is hidden (no targeting mode), and the player's slot 29 (`+0x74`) agrees.
3. **Commands** (state 1 or 3): the unit class's nine command slots (`class+0x34c..+0x36c`,
   copied by `EEUnitClass` from `dbobjects` words 0x16c..0x18c, not yet in the schema). Slot
   `k` holding a `dbbuttons` id in 2..49 that exists (`FUN_005bb037`) becomes Action button
   `k+1` (`FUN_00658587`: command mode, id at `+0x144`, button object at `+0x11c`). Id 29
   (Set Unit Behavior) takes the icon of the behaviour button matching the unit's current
   stance (form 0x3a0/0x390/0x3a4/0x394 for stances 0, 1, 2, 5); id 30 (Set Formation) the icon
   of the current formation's button (0x3b0..0x3cc for formations 0..7).
   These two show that bitmap as the button's own and no icon: `CopyData` (00657893) clears
   `+0x14b` for ids 0x1d and 0x1e, so they are octagons without the round ring (pictures,
   2026-12-20).
4. A unit of object 66 (Airport) also runs `FUN_006522c6`: the three timed-rally buttons show
   minutes and seconds left, and command 12 is hidden while a player count `+0x4e4` is below 10
   **[likely]**.
5. **Technologies** (state 2 or 3): for each of the class's `buildable_tech_count` techs
   (`class+0x544`, list at `class+0x2c`, from `dbobjects` 0x374 and 0x47c..): the tech node
   (`FUN_004019a1`) must be available (node slot 1, prerequisites and epoch) and either still
   queueable (node `+0x1d`) or accepted by `FUN_004928b7` **[likely: already being produced]**.
   Its button object (node `+0x10`, from the tech's `button`) gives the slot: `ui_location`
   (`dbbuttons` 0xd8, button object `+0x20`), skipped when negative or 10,000 or more, clamped
   to 95. That Train/Research button gets the tech (`FUN_006585bf`: tech id `+0x12c`, the
   producer's object id `class+0x4b8` at `+0x130`, the unit's id at `+0x13c`).

Unavailable techs are therefore not shown at all; there is no "locked" look.
A tech that makes no object is unavailable once researched (`EETechTreeNode::IsAvailable`
005bef72: its byte `+4`, unless the record's `+0x7c` says it makes one), and queuing it anywhere
clears `+0x1d`: only the building making it still shows it. Until 2026-12-23 the port showed
both, and a researched tech later in a class's list took the square of the next one of its line.

### 2.1.1 When it rebuilds, the hot keys, and the airport (2026-12-03, `port/forms10`) **[sure unless marked]**

- **Rebuilds.** The form's `CopyData` (0064e197) runs the group's `Update` only when its poll
  ticked or the panel unit changed (slot 5, `HasPanelUnitChanged` 00652614); when the form's
  flag `+0x5df` is set it first marks the group changed (slot 4, 006526b7: `+0x21`, read from
  the binary's vtable 00834be4) and clears the flag. `+0x5df` is set by the local player's tech
  tree on every change (`EETechTree::RefreshInterface_005bc95a`), a repaired or finished
  building (`BuildingRepaired` 0060bd19), `BeginCast` (0064f9c3), `BeginHeal` (0064fb30), the
  Garrison command (`ExecuteCommand` at 00658416), the flare mode (00649b51), `CancelUIMode`
  (00649862) and the form's constructor. The regeneration and the garrison healing of a unit in
  the local player's selection call slot 4 directly (00625b47, 00625a31). `UpdateQueueCounts`
  rebuilds the squares alone when the unit's hit points are 0 where they were not at the rebuild
  (`+0x10`). The port: `app::command_squares`, comparing between frames (the person's epoch and
  researched techs, a selected unit's hit points rising, the panel unit finished, the aim's
  start and end) **[port]**.
- **The gate's mode test.** A rebuild while the form's mode is on (the cancel button shown)
  shows nothing, so a power's, a heal's or the garrison's targeting empties the panel until the
  mode ends, while a placement or a rally keeps it.
- **Order.** The class's own list (`class+0x2c`, `dbobjects` 0x47c) is walked in order and each
  tech set on its square's button, so a later tech replaces an earlier one on a shared square.
- **The second way in.** A tech no longer open to queueing (node `+0x1d`) still shows while the
  unit's own production queue (`+0x4c..+0x50`, tech ids) holds it (`IsTechBeingProduced_004928b7`:
  `std::find` over that vector).
- **Hot keys.** A command's key is bound bare; a tech's bare and again with Shift (modifier
  0xe1), so Shift with a tech's letter presses it (queueing five), and Shift with a letter no
  tech square holds reaches the main form's group 0 (the airplane keys, `app::aircraft_keys`).
- **The airport** (object 0x42, `UpdateTimedRallyButtons_006522c6`, also run by every
  `UpdateQueueCounts`): its command 12 is hidden while the local owner's tech tree epoch
  (`player+0x9d4`, `+0x4e4`) is below 10. Its three timed-rally buttons (form `+0x340..+0x348`)
  show `"%d:%2d"` (minutes and seconds, `FUN_00546433`) of the airport's goal queues 1 to 3
  timers (`unit+0x94 + 0x28·i`: start `+0x1c` plus duration `+0x20` less the game time, while
  `+0x24` runs, `FUN_005f5b29`). The airport's commands 12 to 15 start them and
  `EEMIncrementRallyTimer` (0x8e) adds to them (section 10).

### 2.2 Where slots and icons come from **[sure]**

| Button | Slot | Icon |
| --- | --- | --- |
| Command | its index 0..8 in the class's nine command words | `dbbuttons[id].texture_file` |
| Tech (train, build, research, power) | `dbbuttons[tech.button].ui_location`, 0..95 | `dbbuttons[tech.button].texture_file` |

The icon is not the trained object's own button (`dbobjects` 0x128) but the tech's. A
`dbbuttons` record (`FUN_004cfc3d`, 224 bytes) holds the texture file (0x64), the id (0xcc),
`icon_row` (0xd0), `icon_column` (0xd4), `ui_location` (0xd8) and a hot key index (0xdc, not yet
in the schema). `FUN_004cfe6b` loads the texture (mip maps off for ids below 50, the commands)
and places the icon's corner at `(icon_column·41 / width, icon_row·41 / height)` in it, on a
texture left at the engine's clamp, so a corner past a side reads the last texel (`panel::icon_cell`);
every shipped record but 1162 (`but_radardish`, (5, 5) on 64 texels: its last corner everywhere)
has row and column 0, so each icon is its own texture (`but_barracks`,
`but_plague`, `act_stop` ...). `FUN_004d016b` draws it at rest and `FUN_004cff8b` pressed, the
latter offset by half a texel **[likely]**; the extent depends on constants at 00827908 and
008278d8 that were not read **[gap]**. Many building and unit-tech records name a placeholder
texture (`zut_smileyface_00T`); the shipped icons are on the tech's own button record.

`ui_location` values in the data are 0..45 (rows 0..2), plus 46, 47 and 50 for commands and
unused records. The designers kept Action-button squares free: buildings put the rally point in
command slot 0 and their units from location 1 or 2; citizens use command slots 0, 1 and 3.

### 2.3 Examples from the user's data **[sure: data]**

| Selection | Action buttons (dbbuttons id) | Train/Research slots (tech → `ui_location`) |
| --- | --- | --- |
| Citizen (object 32) | 1 Explore 23, 2 Garrison 24, 4 Stop 3 | 53 buildings: House 3, Barracks 1071 → 7, Dock 2023 → 6, Archery Range 2054 → 8, Siege Factory 4033 → 10, Missile Base 11017 → 38 ... |
| Barracks (34) | 1 Rally point 7 | 67 techs, e.g. Clubman 1073 → 2 |
| Town Center (35) | 1 Rally point 7 | 102 techs, e.g. Citizen 1074 → 1, Saw Tech 5021 → 6 |
| Prophet (216) | 1 Stop, 2 Explore, 7 Set Unit Behavior, 8 Set Formation | Famine 1016 → 5, Fire 1013 → 6, Earthquake 1018 → 7, Volcano 1017 → 8, Plague 1019 → 9, Hurricane 1022 → 10 |
| Rommel (203) | Stop, Explore, Patrol, Set Formation (slot 7) | Battle Cry 1902 → 3 |
| Clubman (20) | Stop, Explore, Patrol, Set Unit Behavior, Set Formation | none |
| Priest (1) | Stop, Explore, 4 Convert 20, Set Unit Behavior, Set Formation | none |

## 3. Clicks

### 3.1 Left click on a tech button (`EEUIFMGStatusButton::ButtonUp` 006573d3) **[sure]**

Every click first hides the behaviour and formation sub-panels. Then, by the tech's `kind` and
its object's class (`DAT_009418a0[object]`):

- **Power** (kind 5): the calamity class (`EECalamityManager_cpp_004a8fb7` with
  `calamity_index`). Some selected unit must have power `+0x2d0` at least the class's cost (slot
  4, `+0x10`) and pass `FUN_005befcb` (may cast). If none: the error sound (0x208) and string
  0x274e as a message, at most once per `DAT_00917bb8+0x844` ms (`+0x118` keeps the time). If
  one does: the click sound (0x207) and `FUN_0064f9c3`, §3.4.
- **Placed object** (object > 0 whose class answers slot 21 `+0x54` true and whose unit class
  `+0x4b4` is not 21, the carriers): kind 6 → wall placement (`FUN_0064f92a`, mode 6); a gate
  (unit class 25) that `creates_object` → gate placement (`FUN_0064f86c`, mode 11); anything
  else → building placement (`FUN_0064f72a`, mode 1). §3.3.
- **Everything else** (units, research, epochs, upgrades): `EEPlayer` slot 21 (`+0x54`, the
  `CanBuildTech` check: tech, producer object, count 1) must pass; if it fails, the error sound
  and its message (rate-limited as above). Otherwise an `EEMResearchTechnology` (message 0x52,
  28 bytes: producer unit id `+0x10`, tech id `+0x14`, flag `+0x18`) goes to the command queue
  (`DAT_0091984c` slot 6), with the click sound. With **Shift** held and a trained (non-placed)
  object, the check is made for 5 and the flag set: the building queues five
  (`notes/economy.md` §4.1).

No cost is taken here: `EEMResearchTechnology::Execute` checks and pays again in the simulation.

### 3.2 Right click on a tech button (`MouseRButtonUp` 0065806a) **[sure]**

For any kind but 5, sends `EEMRemoveTechnology` (message 0x53, `FUN_00658716`: producer id,
tech id, 0, and the Shift flag when the object is a trained unit), which dequeues one (or five).
Right click does nothing on powers and command buttons (`MouseRButtonDown` 0065804c ignores
command buttons).

### 3.3 Placing buildings, walls and gates **[sure unless marked]**

`FUN_0064f72a`: the builder (`FUN_0055fafb` of the button's unit id) must exist; `CanBuildTech`
is checked for the builder's object. On failure the error sound and string 0x273a; on success
the click sound, the tech goes to `EEUIFMainGame+0x514` (`+0x10`), the mode becomes 1
(`FUN_0064fc01`) and `FUN_005f4608` puts a ghost of the object under the cursor.

`FUN_0064fc01(mode)` is the only mode setter: it clears the ghost (`FUN_0052e1ad`), lets a wall
(mode 6) or gate (mode 11) in progress cancel itself, and stores the new mode.

Mode 1's mouse handler (`FUN_00658c60`): on a released left click (mouse slot 8 `+0x20`, with
slots 7 and 3 quiet), every ghost site must be placeable (`+0x330`; for farms, object 42, with
several sites, bad sites are tolerated); then `FUN_004017e3` re-checks `CanBuildTech` for the
Citizen (object 32), shifts the point by half the footprint (`class+0x58c`), builds an
`EEMBuildUnit` (`FUN_00401a41`: point, tech, Shift flag) and hands it on (`FUN_0066192f`). Shift
(the keyboard's key code 0xe1 through `gISKeyboard`) keeps the mode for another placement;
otherwise the ghost goes and the mode returns to 0. A released right click clears the ghost and
returns to mode 0.

**Wall placement** (mode 6, `EEUIBuildWall` at `+0x494`; its update `EEUIBuildWall::Update`
0063fe56, read 2026-12-03). `BeginWallPlacement` asks no price. A click (the left button's slot 8)
over the world takes the start and sends a wall of that one tile (slot 5, 0063fdb4 →
`QueueBuildWallMessage_00401934`, which asks `CanBuildTech` each time); each later click sends the
wall from the last click's tile to its own and starts the next there, so a wall is drawn corner by
corner; a right click ends the builder. Between clicks it previews the wall: the
pointer's tile alone before the first click, then the line from the start's tile centre to the
pointer's walked in steps of one (`GE2DPoint::InterpolateTo`), truncated to tiles, with repeated
tiles and up-right corners dropped (`EEPreviewWall` 00629d75) and a ghost of the wall class
standing on each. It skips the preview while the pointer is on the start's or the end's tile,
so coming back to the start leaves the last line's ghosts. The port: `app::wall_preview`
(ghosts shaped and turned as the pieces will be, `World::wall_ghost_pieces`) and `main::wall_click`.

**Gate placement** (mode 11; read from the disassembly). `BeginGatePlacement` (0064f86c) finds
the tech's class through the person's tech tree, keeps the tech (`+0x514`'s `+0x10`, `+0x4c4`)
and the class (`+0x4b8`), starts the gate placer (`+0x4b4`, vtable 0082f65c, slot 2 at 0063fb76
with the person's player), sets mode 11 and plays sound 0x207. The placer's start marks the
player's wall pieces (`FUN_0060331e`): every piece of its wall object over which an odd number
of the four orientations fit (`FUN_006028df`) gets its middle piece, which is itself, marked
(`+0x33d`, a highlight colour) with the first orientation that fits (`+0x270`); its end
(0063fb40) clears the marks (`FUN_00603135`). Its mouse handler (slot 4, 0063fbf4) takes the
tile of the wall piece under the cursor, else the ground's; on a released left click it asks
`FUN_00603069` for the first living marked piece on that tile and, if there is one, calls slot 5
(0063fb12 → `EEABuild::BuildGate` 004018c7): `CanBuildTech` (slot 21, the tech for the Citizen)
and an `EEMBuildGate` with the tile as a point (the integers, no half tile), the tech, the
orientation and the person's player. Either way the placement then ends. Moving onto a new tile
with a marked piece moves a ghost of the gate there: three ghosts of the gate's class at yaw 0
on parts 0, 2 and 4 (`CreateGatePlacementGhosts_005f47f4`, posed by `FUN_005f5224` for the
orientation), the orientation kept at the placer's `+0x18`; a tile with none clears it. The
placer's wall object (`+0x14`, from `BeginGatePlacement`'s `VectorAtOrDefault_0042e31f(0)`) is
the gate tech's first producer, its wall: tech 3043 (the Copper Gate) lists object 467, the
Copper Wall. The port (`panel::Aim::Gate`, `main::mark_gate_pieces`, `main::aimed_click`,
`main::place_gate_ghost`; `World::gate_wall`, `World::mark_gate_pieces`,
`World::gate_mark_at`, `World::may_send_gate`) marks at the start, asks `CanBuildTech`, sends
the same order, ends the same way, tints the marked pieces and shows the ghost.

### 3.4 Casting a power **[sure unless marked]**

`FUN_0064f9c3(tech)`: needs a selection. The targeting state at `EEUIFMainGame+0x518` gets the
tech (`+0x14`) and the class (`+0x10`); the caster is the first selected unit (`FUN_004aef89`
with its id). The class's target kind (slot 5, `+0x14`; 1 = on the caster, 2 = a tile, 3 = a unit,
`notes/calamities.md` §3.2):

- kind 1 (the battle cries): cast at once (`FUN_00401b59`), no targeting;
- otherwise mode 5, the cancel button shown, and for tech 1017 (Volcano) a ghost of the
  class's object (`+0x44`) follows the cursor through the same `FUN_005f4608` as buildings.

Three kinds of class test their ghost in their own way before the plain test
(`UpdatePlacementGhostValidity_005f4189`; `game::ghost_sites`) **[sure]**. A Dock or a Navy Yard
(005f3e48) also wants three tiles of land (no water, no cliff) in the one-tile ring round its
footprint, its corners too, and with less shows its whole footprint refused; the Build command
does not ask it again. The Volcano (object 0x16e, 005f436f) takes the cast's test on every tile
of its footprint, with no tile on the map's edge or under a calamity immunity that refuses the
person. Unit class 0x18 (005f4064) tests its overlap set, but its one class with data, "Steel
Mill 4", is not in the game.

Mode 5's mouse handler (`FUN_006594e7`), over the world only:

1. `FUN_00401c47` asks, for every selected unit `FUN_005befcb` accepts, the class's `CanCast`
   (slot 15, `+0x3c`) at the tile under the cursor and the unit there (class slot 6, `+0x18`,
   picks the target unit). 0 allows, 1 refuses, 2 is calamity immunity.
2. Allowed, and the panel's unit (`FUN_006631f5`) is alive and is the caster: cursor 0xd; on a
   click of **either** button (mouse slot 8 of `sLMouseButton` or `sRMouseButton`),
   `FUN_00401b59` builds `EEMCastCalamity` (message 0x75, `FUN_00401dd5`: caster, target unit,
   tile x, y, tech; with a target unit, its tile replaces the clicked tile) and hands it on
   (`FUN_0066192f`). That the right button casts too is what the code says; that slot 8 means
   "clicked" is **[likely]**.
3. Refused: cursor 0xe; immunity: cursor 0x11; nothing sent.
4. Otherwise (the caster is gone or no longer the panel's unit): the ghost is cleared and the
   mode returns to 0.

The UI checks power and the target's suitability (`CanCast`); it does not check range: the
cast goal walks the caster into range (`notes/calamities.md` §3.2). Whether `FUN_0066192f`
also ends mode 5 after a cast is not read **[gap]**; for building placement the handler ends
the mode itself.

### 3.5 Command buttons (`FUN_00658176`, from `ButtonUp` when `+0x148` is set) **[sure]**

Each command id (a `dbbuttons` position) either sends a message at once, enters a targeting
mode (cursor in `DAT_009197a8+0x98`, cancel button shown), or opens a sub-panel; all play the
click sound.

| Id | Command | Effect |
| --- | --- | --- |
| 0, 1 | (none in data) | set a field of `+0x12c`'s `+0x4ec` to 1 / 0 |
| 2 | Unload Transport | panel unit of unit class 29 (the Fortress in the data): `EEMUnloadTransport` (0x68) at its own tile; else mode 3 (pick the point), cursor 0xc |
| 3 | Stop | `EEMStopActiveGroup` (0x8a), mode 0. **[port]** An airplane that is taking off and would close every NeoEE in the game is left out (`World::stop_closes_the_original`, `notes/original_bugs.md` 8); the others selected stop |
| 5, 12..15 | timed / atomic rallies | modes 12, 10, 15, 14, 13 |
| 6 | Attack Ground | mode 19, cursor 0x17 |
| 7 | Rally point | mode 2 |
| 9, 10 | Fighter, Bomber Rally Point | modes 8, 9 |
| 18 | Patrol | `EEMPatrol` (0x73) with -1 |
| 19 | Replant Farms | `FUN_005f355f(-1)` message **[likely]** |
| 22 | Cancel | `EEMClearAirportCommands` (0x87) |
| 23 | Explore | `FUN_0064a60d` message **[likely]** |
| 24 | Garrison | mode 7, cursor 0x15 |
| 25, 26 | Lock, Unlock | `EEMLockUnlock` (0x8c) with 1 / 0 |
| 27, 34 | Heal (Mech), Heal | `FUN_0064fb30`: mode 16 |
| 28 | Self Destruct | `EEMSelfDestruct` (0xa5), mode 0 |
| 29 | Set Unit Behavior | show group 9 (the stance buttons) and background 0x97 |
| 30 | Set Formation | show group 8 (the formation buttons) and background 0x98 |
| 31 | Disband | `EEMDisband` (0xa4), mode 0 |
| 4, 8, 16, 17, 20, 32, 33, 35 | Repair, Erect Wonder, Sentry, Build, Convert, battle cries, Assimilate | nothing here **[gap: handled elsewhere or unused]** |

The attack-ground handler (`AttackGroundModeMouse_00658a41`) shows pointer 7 (no line of sight,
§3.7) when the player cannot act (`FUN_0044e46e`), and otherwise compares the squared distance
from the panel's unit to the point (`FUN_0060a86b`) with the square of `class+0x41c`, which is
the **minimum** range (`notes/combat.md`): at or beyond it pointer 1 (attack), inside it pointer 3
(target too close). A press of either button sends `EEMAttackGround` (0x9f, the point) only when
at or beyond the minimum, and in either case returns to mode 0 **[sure]**. (An earlier reading
here called `+0x41c` the range; the comparison sends only when the point is far enough.)

The other handlers, read for the port **[sure unless marked]**:

- **Garrison** (mode 7, `GarrisonModeMouse_00658fc2`): on a press of either button over the
  world, with a unit under the mouse that is finished (`+0x340`), has the panel unit's owner and
  has room (its class's capacity `+0x550` differs from its occupancy `+0x284`), sends
  `EEMLoadGarrison` (0x7b) for the panel unit; otherwise a minimap flare with text 0x7c3a (a
  garrison that is full) or 0x7c41 (nothing to garrison in). The mode ends either way.
- **Unload** (mode 3, `UnloadModeMouse_006591fc`): on a press of either button, sends
  `EEMUnloadTransport` (0x68) for the panel unit at the point; with no panel unit, a flare with
  text 0x7c3b. The mode ends either way.
  **[port]** A point where one of the selected loaded ships would find no water to stop at is
  refused with that same flare and nothing is sent (`aim_mouse::closes_the_original`,
  `World::unload_finds_no_water`): the original's client sends it, and every NeoEE in the game then
  closes (`notes/original_bugs.md` 8).
- **Rally** (mode 2, `RallyModeMouse_006597ff`): pointer 15 over the world; a click sends
  `EEMSetRallyGoal` for a panel unit whose class allows it (`+0x607`), with the unit under the
  mouse if any; Shift (key 0xe1) keeps the mode for another point, as for the airport's rallies
  (the handler before it at 00658934, which also shows pointer 1 over a visible enemy).
- **Heal** (mode 16, `HealModeMouse_00659391`): pointer 18; over a unit whose object the panel
  unit's heal set (`UnitSetContains_004a7618`) lacks, pointer 19 and nothing sent; otherwise a
  click sends `EEMHealUnit`.
- **Flare** (mode 18, `FUN_00658ee3`): pointer 22; a click sends `EEMSendFlare` at the point.

### 3.6 Modes and how they end **[sure for the table]**

`EEUIFMainGame::UpdateMouse` (00659b97) calls the handler for the current mode from the table at
`+0x570` (filled in the constructor 0064c8b0), unless the mode is 17 or the cursor is over the
interface (`+0x10c`):

| Mode | Handler | Mode | Handler |
| --- | --- | --- | --- |
| 0 normal | `FUN_00659656` | 10..15 rallies | `LAB_006589ae` .. `LAB_00658a2c` |
| 1 building | `FUN_00658c60` | 11 gate | `LAB_00658e77` |
| 2 rally | `FUN_006597ff` | 16 heal | `FUN_00659391` |
| 3 unload | `FUN_006591fc` | 17 | `FUN_004f43a5` (never called here) |
| 4 (never set) | `FUN_006599af` | 18 | `FUN_00658ee3` (sends message 0x9c at the tile) |
| 5 cast | `FUN_006594e7` | 19 attack ground | `FUN_00658a41` |
| 6 wall | `LAB_00658ead` | 7 garrison | `FUN_00658fc2` |
| 8, 9 rallies | `LAB_006589d8`, `LAB_006589c3` | | |

The keyboard table at `+0x520` returns "not handled" for every mode but 17
(`EEUIFMainGame::UpdateKeyboard` 00659b6f), so keys go to the form's hot keys. A mode ends by its
handler (after a placement or cast, or a right click in mode 1), by `EEUIEMGCancelUIMode`
(00649862: ends a gate in progress or clears the ghost, mode 0, cursor 0, hides the cancel
button), or by a new mode. `EEUIFMainGame::Open` (0064f409) attaches that cancel event to a
control for triggers 1008 (pressed) and 1014 **[likely: the cancel button; the control's
register was lost]**. Which key cancels (Escape) is not found **[gap]**.

### 3.7 Pointers

The mouse pointer is one of 24 pictures, picked by number each frame through
`DAT_009197a8+0x98` **[sure]**. The engine's `RTSMouse` loads ten (`RTSMouse::virtual_1`
00510abc, from the file table at 008a8478..008a84a0, into `+0x4c`); the game's `EEMouse` loads
fourteen more (its loader at 004ffede, from 008a7d20..008a7d58, into `+0xa8`) and its lookup
(004ffec0) answers numbers 10..23 from `+0xa8 + 4·(n − 10)` and the rest from the engine's
(`RTSMouse::virtual_3`). Ghidra did not make functions of the two `EEMouse` methods; the
disassembly was read **[sure]**. Each picture is a 32 × 32 surface loaded from a `.tga`
(`RTSMouse_cpp_005109f7`); the user's files are 24-bit with a pure blue background, which the
port keys out **[likely: the surface's colour key is not read]**; the hot spot is taken as the
top left, where the arrow's tip is **[likely]**.

| No. | Picture | No. | Picture |
| ---: | --- | ---: | --- |
| 0 | normal | 12 | leave transport (unload) |
| 1 | attack | 13 | calamity |
| 2 | invalid target | 14 | invalid calamity |
| 3 | target too close | 15 | rally point |
| 4 | gather | 16 | protected conversion |
| 5 | build | 17 | protected calamity |
| 6, 9 | blank | 18 | heal |
| 7 | no line of sight | 19 | invalid heal |
| 8 | plus | 20 | patrol |
| 10 | convert | 21 | garrison |
| 11 | board transport | 22 | flare |
| | | 23 | attack ground |

Who picks which **[sure]**: entering a mode sets one (`ExecuteCommand`: unload 12, attack
ground 23, garrison 21), and each mode's handler (§3.5, §3.6) overrides it over the world (cast
13, 14 or 17; attack ground 1, 3 or 7; rally 15; heal 18 or 19; flare 22). Ending a mode, or
leaving the world for the interface, sets 0.

With no mode, `FUN_0065029e` picks the hover pointer: nothing unless the selection's leader
lives and the selection's flags (`selection+0x38`, the kinds of its members) are non-zero, the
mouse is over the world, and a unit is under it. A complex unit flagged `+0x33b` gives 2; else,
by the flags, later tests winning:

- 0x10 (`FUN_0064eb64`): over an enemy, 1 or 2 by the selected members' power **[likely]**;
- 0x04, or the leader's class `+0x624` (`FUN_0064f232`): over one's own or a non-enemy, 18 when
  the leader may heal it and 11 when it can be boarded or garrisoned; over an enemy, 10 when some
  member may convert it, 16 when it is protected, else the attack test below;
- 0x40 (`FUN_0064f1e0`): 4 over what the selection can gather;
- 0x01, citizens (`FUN_0064ec5f`): 4 over what they can gather; over an enemy with hit points, 1
  when a member can attack it; over one's own, 5 over a damaged or unfinished building (and
  object types 0x42, 0x43), 11 over a finished garrison or transport (5 for a damaged unit of
  class 29);
- 0x02, soldiers (`FUN_0064f128`): over one's own, 11 to board or garrison, 20 over a unit of
  kind 0x20 **[likely: a patrol point]**; over an enemy, the attack test (`FUN_0064ee0f`): 1 when
  some member can attack it and it lies at or beyond that member's minimum range, 3 when it lies
  inside, 2 when only out-of-power members could; 7 instead of 1 when the target is out of sight
  and the selection has flag 0x8000.

What the selection's flag bits stand for beyond gatherers (1, 0x40) is not read **[gap]**.

### 3.8 What the panel's own messages do (their `Execute`s)

Each message names its sender's slot (byte 10 of the object), and all but Heal and a replant
with a granary's id act on that player's selection (`player+0x9bc`), doing nothing when it has
no leader (`GetGroupLeader_004039d7`). The selection's members are unit objects: `+0x2c` the
class, `+0x3c` hit points.

- **LockUnlock** (0x8c, `EEMLockUnlock::Execute` 004b9866) **[sure]**: every selected unit gets
  the message's byte in its `+0x33c`, and so do the two objects `FUN_006030fc` and
  `FUN_00603123` return for it. That byte is what the gate script's Locked and NotLocked read
  (`notes/actions.md` 7), and the two objects are the gate's parts 1 and 3 counted from the
unit's chain, for the head the doors beside it (`notes/actions.md` 7.1) **[sure]**. Nothing
  else is checked: any selected unit takes the byte. In the user's data six classes offer Lock
  and Unlock (commands 25, 26), the gates **[likely]**.
- **HealUnit** (0x92, `EEMHealUnit::Execute` 004b74e0) **[sure unless marked]**: with the target
  looked up by id (nothing when gone), four times, for a group kind 1 to 4
  (`BuildFromSelection_005dd18b`, **[gap: what the kinds select; likely the movement
  domains]**), a new active group is built from the selection; a non-empty one takes the goal
  `EEUGHealUnit(target, 1)` (the 1 marks it the player's own **[likely]**), group action 16001
  (HealUnit), and is dispatched. Nothing checks the target beyond the lookup: a dead or
  held unit, or the healer itself, takes the goal like any other, and the goal's conditions
  let it go (`World::order_heal`). Each such group then plays one acknowledgement from a member
  drawn with `RandomIntInRange_005531c2` **[gap: which generator; a sound only]**. The panel's
  Heal mode sends the message only over a unit whose class is in the panel unit's heal set
  (§3.5).
- **ReplantFarms** (0x81, `EEMReplantFarms::Execute` 004bb625) **[sure]**: with −1, only when the
  selection's leader is a Granary (object 52) or an Improved Granary (698), each selected unit
  that is one replants for the sender, and the farms of all are put on their tiles once, at the
  end (00545c8f), so two granaries sharing a square both lay a farm on it
  (`World::execute_replant`). With an id, that object, if it is one, replants for its
  owner (`+0x18`); no sender check was seen. The replant (`EEUnitClass_cpp_0061efd9`, with the
  Farm class `DAT_00941948`) asks the player whether the Farm's tech (`class+0x4e0`) may be built
  now (`EEPlayer` slot 21 with producer 32, the Citizen). If so, with `s` the Farm's footprint
  (`class+0x58c`, 2 in the data) and `d` = `s` for 1..4 (10 for 5, 0 otherwise), it visits
  the three by three squares at x = `gx − d + k·s`, y = `gy + d − j·s` (j outer, k inner, 0..2;
  `gx, gy` the granary's anchor tile `+0x1c, +0x20`), skips the granary's own corner, and where
  the Farm fits (`FUN_0062e940`, `CanPlaceBuilding_00638d2a` on each tile **[gap: that test's
  checks]**) creates a Farm there (class slot 12), sets its hit points to 1 and places it. No
  cost is taken: a farm is paid when its first farmer starts (`notes/economy.md` 3.2).
- **Disband** (0xa4, `EEMDisband::Execute` 004b575d) **[sure]**: every selected unit with hit
  points above 0 whose class has `+0x61b` (`dbobjects+0x3ad`, `disbandable`; set for no record
  of the user's data, and no class there offers command 31) gives back
  `EEPlayer::RefundCost` (slot 17, 005546f5) of its class's tech with producer its own object
  id and factor `hp / full × 0.75` (`full` the owner's stats `+0x144`; 0.75 is `DAT_008257b0`,
  read from `.rdata`), stored as a float. `RefundCost` adds, for resources 2..6, the price
  (node slot 3, recomputed) times the factor, truncated (`fild`, `fmul`, `_ftol`, read from the
  bytes: the function returns `ret 0xc`, three arguments). The unit then gets graphic effect
  0xbc and the kill slot (24) with "animated" 0, so it is Dead at once, not Dying. For the local
  player a sound (`FUN_00405a58(0xe)`, `FUN_004d4a51`) plays.
- **SelfDestruct** (0xa5, `EEMSelfDestruct::Execute` 004bd55f) **[sure unless marked]**: every
  selected unit with hit points above 0 whose class has an explosion object (`class+0x408`,
  `dbobjects` `explosion_object`; only the Mech Fury in the data, its Bomb) is killed with
  "animated" 1, and the kill spawns that object (`notes/units.md` 5.2). Then `EEPlayer` slot
  35 is called with the selection's leader **[gap: what it does]**.

## 4. How state is shown **[sure unless marked]**

`EEUIFMGStatusButton::CopyData` (00657893), each frame:

- **Queue count**: `+0x140` (reset and recounted by `FUN_0065241c` from the building's queue at
  `+0x4c`, consecutive equal tech ids counted together; for a citizen or fishing boat, unit
  classes 6 and 22, from the buildings it is to build, by each one's class tech `+0x4e0`; each
  run adds to the first non-command button, in square order, with that tech; only when the
  panel unit is the local player's) is drawn as a number on the button when non-zero
  (`DrawTextA` 00657b7a), in the square's record font (Tahoma 12 bold with a shadow, white,
  flush left). Ported: `panel::queue_counts`, `Hud::draw_grid`; capture
  `game/compare/port-queue-counts-{before,after}.png`.
- **The look** **[sure]**: `EEUIFMGStatusButton::DrawPolygons` (00657ab9) draws, when the icon
  shows, the icon (`+0x124`) in white, and over it the "cannot" bitmap (`+0x120`) when the button
  is not available; then `UIButton::DrawPolygons` draws the record's own texture over both: the
  Action buttons' `act_borderup` (a round frame, clear outside its ring) and the Train/Research
  buttons' `MGBevels` square. Nothing fills the square first, so the world shows around a round
  icon, as the original's screenshot (`game/compare/original-hud-industrial.png`) shows. The
  port had laid every button on a dark square with a drawn bevel; it now blits the record's
  texture over the icon (`Hud::note_bevel`, `Hud::draw_grid`, `GridButton::action`) and keeps the
  old look only where the texture is missing.
- **Pressed [sure]**: a left press (`UIButton::MouseLButtonDown` 100652f9) or a right one
  (`EEUIFMGStatusButton::MouseRButtonDown` 0065804c, unless `+0x148`) captures the mouse and sets
  state 2; while held, leaving the square shows it at rest and coming back pressed
  (`UIButton::MouseMove` 1006537e); the release acts only over the square pressed (the left
  through `ButtonUp`, the right in `MouseRButtonUp` 0065806a by `GERectangle::Contains`). In state
  2 `UIButton::DrawPolygons` draws the pressed bitmap: the Action buttons' `act_borderdown`, the
  Train/Research squares' `MGBevels` from (40,40) to (0,0), the bevel turned half round. The icon
  (`+0x124`) does not move. The port: `Hud::grid_clicked` (press, follow, release on the same
  square), `Hud::pressed_square`, `Hud::pressed_bevel` (a reversed region drawn mirrored),
  `Hud::draw_grid`; test `a_command_square_presses_as_a_button`. Before, a release over any
  square fired it.
- **Available** `+0x14a`: commands always; powers when some selected unit has the power and may
  cast (as in §3.1); other techs when `CanBuildTech` (count 1, no message) passes, that is, the
  player can pay and the population and limits allow.
- **Icon** shown (`+0x14b`) when there is a button object and the command is not 29 or 30 (those
  use the control's own bitmaps, §2.1).

**Production progress** is on the status box's portrait, not the squares
(`EEUICPortrait`, `FUN_0064297d` from `SetUnit` 006428d7 and the box's update) **[sure]**: when the
portrait's unit is the local player's and its head item has started (`+0x27c`, milliseconds left,
above 0), `+0xc0` is set and the total is worked out afresh, the tech's build time (vtable `+0x10`)
times the made class's multiplier (`+0x94`) or 1.0, truncated; the done share
`(total - left) / total` of the portrait's width is tinted (0.15, 1, 0.15) and the rest, to one
past the right edge, (1, 0.15, 0.15), both at opacity 0.5 (`DrawPolygons` 00642326). The tooltip
then reads 0x2afd with the item's name. **The upgrade bar** (`+0xc1`) **[sure]**: set while the
class has a level in its upgrade queue (`FUN_00642e3d`, the head of the player's map entry at
`+0x920`, 0x10 for none), for the local player's unit. Its whole is the level's time, the
first level's while the stat's level field is 1 and later ones' after (`dbworld` rows 57 on),
and its part left the head's time left (`FUN_00642e87`); the done part, from the left edge to
`left + width × (total − left) / total + 1` (`_DAT_008254dc`), is yellow (1, 1, 0.15, the
rhombus at `+0xb0`), the rest red to one past the right edge. The rectangles are
`GERectangle`s, whose first field is the larger y (`GERectangle::Contains` 10003c05), and y grows
downward: with both shown, production takes the upper half (to one past the middle) and the
upgrade the lower half (the middle to one past the bottom), and `FUN_006422bb` halves the
production's hit area to match; the upgrade alone covers the whole height and one past it.
Ported: `panel::production_progress`, `World::upgrade_progress`, `hud::draw_portrait_bars`;
capture `game/compare/skirmish/port-production-{start,half}.bmp`.

**The points bought** are written over the portrait's top right corner when there are any
(`EEUICPortrait`'s text at `+0xa0`, made in 00641fbb and written by 0064297d): the class record's
`+0x48`, the summed weights of the levels the unit's owner has, at most dbworld row 47's ten; in
white, flush right, in `dbuifonts` 0x36 (Tahoma 12 bold with its shadow) at a size of half the
portrait's height (`CreateClosestFont`). Ported: `World::points_bought`,
`Hud::draw_portrait_points`.

**The portrait's help string** (`EEUICPortrait::GetHelpString` 00642496) **[sure]**: with the
upgrade bar showing, text 0x2afc ("Left/Right Click to cancel %s improvement") with the head
stat's name, unless production shows too, the mouse is in the production's half and the unit
is the local player's, which reads 0x2afd ("... %s research") with the item's name: the made
class's name (`class+0x560`) when the tech makes an object (`+0x7c`), else the tech's text
(`+0x74`). Production alone reads 0x2afd; neither, no string. Ported: `help_text::portrait`.

**The portrait's click** (`EEUICPortrait::MouseLButtonDown` 00642657) **[sure unless marked]**:
nothing unless the portrait's unit lives (`+0x3c` at least 1) and is in the world (`+8`). With
the unit's item in production (`+0x25c`, not 100000) and the first level queued for its class
(`FUN_00642e3d`: the head of the class's entry in the player's upgrade map `+0x920`, 0x10 for
none): a queued level alone is taken back (`EEMRemoveImprovement` 0x8b with the stat); an item
alone is cancelled when the class's slot 18 allows (`EEMRemoveTechnology` 0x53 with its current
flag `+0x18` set: `Execute` 004bbbb1 then runs `CancelCurrentProduction` 005ef6a7 on every
selected unit of the producer's object type, refunding the item in full and clearing the
timer); with both, `GetBounds` (006422bb) halves the portrait when the tint (`+0xc0`) and the
upgrade's bar (`+0xc1`) both show, a press on the tint's half cancels the item and one elsewhere
takes the level back while the bar shows. Each plays 0x207. The port: `main::portrait_click`,
`hud::Hud::portrait_pressed`, and `Action::CancelProduction` (`game::flares`, wire and save tags
of its own, the original's 0x53 with its current flag both ways). The class's slot 18 is
yes for the buildings and carriers, which alone produce (`game::units::may_train`); the tint's half is the upper **[likely]**.

`DrawPolygons` (00657ab9) draws the icon and, when not available, a dither overlay over it
(the texture `textures\Dither` loaded in the constructor: 32 by 32, a checker of opaque black
and white at 0x63 of 255, stretched over the whole square with linear filters, so the icon shows
grey through a black mesh; agrees with an original's greyed square at 1920 by 1080). So "cannot afford" and "not enough
power" look the same: dithered. Techs not yet available are absent (§2.1).

**Tooltips** (`GetHelpString` 00657ba4) are assembled from `Language.dll` strings: for a tech,
its object's name (a per-player name override if set, else the class's `+0x560`
`name_string_id`) or, with no object, the tech's `name_string_id`; then a power cost (label
0x7548 and the class's cost) for kind 5, or the resource costs (`FUN_005be9f9`); a count line
(0x7705) when the class slot 27 value exceeds 1; the description string for techs that create
objects; and the hot key's name. For a command, string `6001 + id`, plus the power cost for
Convert and Assimilate when a priest, prophet or mech (unit classes 13, 14, 26) is selected, and
the hot key's name. Where the finished text is displayed ("SRMHelp Info", type 24) is
**[likely]**.

## 5. Hot keys **[sure]**

Rebuilt with the buttons, in form group 2:

- a command's hot key is `dbbuttons` 0xdc; a tech's is `hotkey_index` (tech `+0x78`); both index
  `UIHotKey::sHotKey`, whose records are `dbuihotkey` positions 1..26, the letters A..Z
  (`FUN_00652643`, `FUN_00652668`);
- the key going down puts the button down (`UIButton::ButtonDown`, state 2 at `+0xc8`) and the key
  coming up acts, as a click does, once however long it is held: the event 00834c00 (00649c0e)
  calls 00658032 for the one and 0065803a for the other, which calls `ButtonUp` only while the
  state is still 2. Both fire only with exactly their own modifiers (`UIHotKey::FireEvents` lle
  10075547), Control or Alt held firing none, and Shift's five is read as the button comes up. The
  state is the mouse's too: a press dragged off the square or let go on it puts it up, and the
  key's release then does nothing; the mouse's release on it acts whatever the state. A form that
  opens while the key is held takes the release, and the square stays down until its next press.
  Filling the panel anew leaves the state, so the key coming up acts on what the square shows by
  then (`Hud::grid_presses`);
- techs get a second hot key, the same key with modifier 0xe1 (Shift, the code the placement
  handler reads), so Shift+key queues five.

Examples: Stop P, Explore L, Garrison G, Set Unit Behavior B, Set Formation M, Patrol Z;
Citizen C, Barracks B, Clubman S; Plague A, Hurricane C, Earthquake E, Fire F, Famine R,
Volcano V. Two squares of one panel can share a key: Stop and Cancel of the carriers (classes 126
and 127, P), and at a Town Center or Capitol two heroes' upgrades (X or Z), when one hero's line is
a step behind the other's. The key then presses both, the one filled last first:
`UIForm::UpdateKeyboard` (lle 1007280c) stops at the first hot key that fires only if its `+0x35`
is clear, and 00651a19 sets it on every key of the panel.

## 6. For the port

The port can drive the whole panel from data: the 96 + 9 control rectangles, the class's nine
command words and tech list, `ui_location` and `texture_file` from `dbbuttons`, the availability
test it already has for `EEMResearchTechnology`, and the cast check from
`notes/calamities.md` §3.1. Open: the wall and gate modes, Escape, panel states 1 and 2, the icon
extent constants, whether a cast ends mode 5 by itself, the selection's flag bits (§3.7), the
placement test a replant asks, and the player slot Self Destruct calls (§3.8) **[gap]**.

## 7. The port so far

`crates/app/src/panel.rs` and `hud.rs` port the train/research grid:

- **The squares.** The in-game form's type-1000 controls 700..795 become the grid's 96 squares,
  slot = position − 700.
- **What fills them.** For the panel's unit (the first selected, alive, finished (`+0x340`: a
  building site shows nothing) and the person's, while the person is not out, `+0x467`), each
  tech its class produces that the player may build now, in its `dbbuttons` `ui_location`
  (none below 0 or from 10,000, else at most 95), with that button's icon
  (`textures\<name>.sst`); a command shows when its record exists, whatever its own square.
- **How a button looks.** It is dithered, `textures\Dither` over the icon, when the player cannot pay
  or the unit lacks the power's cost.
- **A left click** does one of three things:
  - a power aims a cast;
  - a tech that makes an object, from a unit that moves, places a building;
  - otherwise a unit object trains (`Action::Train`) and anything else is researched
    (`Action::Research`).
- **While aiming,** the next left click on the world sends `Action::Build`, `Action::Cast` (a
  tile) or `Action::CastOn` (the unit under the cursor, for plague and fire). Which button acts,
  and on its press or its release, is the mode's own (`app::aim_mouse::does`): a placement takes
  the left's release and ends on the right's, a rally the left's press or the right's release, an
  unload, a garrison and an attack on the ground either's press, a heal and a cast either's
  release. Escape and the Cancel button end every one.

The class's nine commands (`dbobjects` `command_1..9`, 0x16c..0x18c, now in the schema) sit on
the Action buttons' squares (slots 0..2, 16..18, 32..34) with their icons and are never
dithered. Stop (3) sends `Action::Stop` (wire and save tag 13) for each of the person's selected
units. A scripted unit drops its goals and enters its idle action, and every unit drops its
order and path.

The stance and formation buttons (control groups 9 and 8) and their backgrounds (`dbuiback`
0x97, 0x98) are sub-panels, hidden and unclickable until Set Unit Behavior (29) or Set Formation
(30) opens one. As in the original, every square's press first hides both, so pressing the
command again keeps its sub-panel open and one replaces the other; picking a button closes it,
and so does the panel unit changing or going (`Hud::follow_panel_unit`, after each frame's input
and ticks, as `EEUIFMGMainGroup::Update` hides them). An open sub-panel's button takes the click
from the Action button under it (the stance row covers slots 32..35). A stance
button sends `Action::SetBehavior { unit, stance }` (wire and save tag 14; `EEMSetUnitBehavior`)
for each of the person's selected units, with Scout 0, Stand Ground 1, Guard 2 and Aggressive 5.
Each unit then keeps its own stance (`Unit::stance`, saved and checksummed, save version 14),
which the behavior code uses instead of its class's.

Hot keys: each command's `dbbuttons` `hotkey_index` (0xdc, now in the schema) and each tech's
`hotkey_index` name a letter (1..26, a..z). Typing it with no form open presses that square, as
a click does.

The other command buttons (`panel::press_command`), through the port's lockstep commands:

- Explore (23) sends `Action::Explore` for each selected unit (`notes/actions.md` 5.3);
- Rally Point (7) and Garrison (24) aim; the garrison order goes to each selected unit;
- Unload Transport (2): a unit of unit class 29 unloads where it stands (`Action::Unload`); any
  other aims, and a click unloads the panel unit at the tile, as mode 3 does;
- Attack Ground (6) aims; a click at or beyond the panel unit's minimum range sends
  `Action::AttackGround` for each selected unit, and one inside it ends the aim with no order;
- Patrol (18) aims, and a click sends `Action::Patrol` (`EEMAddPatrolPoint`) for each selected
  unit; with Shift held the aim stays for the next point. Deviation: the original's button sends
  `EEMPatrol` with −1, a patrol of the unit's town (`notes/actions.md` 5.4), which needs towns'
  patrol groups the port does not have;
- Lock and Unlock (25, 26), Replant Farms (19), Disband (31) and Self Destruct (28) send
  `Action::Lock`, `Action::Replant`, `Action::Disband` and `Action::SelfDestruct` (wire and
  save tags 28, 30, 31, 32; `game::panel_orders`, §3.8) for each selected unit. A lock is the
  unit's `locked` flag, saved and checksummed (save version 41), which the gate's Locked reads.
  A replant lays the unpaid farms of §3.8 around each selected granary of the sender's, and
  disbanding and self-destructing remove the unit as §3.8 says;
- Heal (27, 34) aims (pointer 18, or 19 over a unit outside the panel unit's heal set, where a
  click sends nothing), and a click sends `Action::Heal` (tag 29) for each selected unit: a
  healer's script takes the player's heal goal in HealUnit;
- the airport's timed rallies are section 10's; its Fighter and
  Bomber Rally Points (9, 10) and command 12 aim `EEMSetAirportCommand` with 8, 9 and 10
  (the UI modes, taken as the command numbers **[likely]**), and Cancel (22) clears.

Deviations in these: the replant's placement is the port's flat-ground test plus no overlap
with a standing object or resource, not the original's placement test; the port's commands name
one unit each, so a replant with −1 does not first ask that the leader be a granary, and a
replant with a granary's id requires the sender to own it; Heal builds no groups and only a
scripted unit that heals takes it; Disband shows no effect and plays no sound; a self-destructed
unit leaves no explosion object (the port spawns none on a kill), and the player slot 35 call is
not ported.

The pointer (`crates/app/src/pointer.rs`, §3.7) is drawn from the user's pointer files at the
mouse, with the system's arrow hidden over the window: each aim's mode pointer (attack ground's
1 or 3 by the minimum range, a cast's 13, or 14 for a unit cast with no unit under the mouse),
and with no aim the original's hover choice from the selection's kind mask (`crate::hover`,
`notes/interface.md` 7.5). Over the panels or an open form it is 0.

Counts (§4, §8): a train or research square shows how many of its tech the panel unit has queued
(`panel::queue_counts`), and each upgrade button and the hit-point bar shows the levels of its
stat queued behind the head (`panel::queued_levels`), for the person's own unit only. Tests:
`hud::tests::the_train_squares_count_the_queue`,
`hud::tests::upgrade_buttons_count_the_levels_behind_the_head`. Captures:
`game/compare/port-queue-counts-{before,after}.png`, `game/compare/port-upgrade-queued.png`.

Placing a building (§3.3; `crates/app/src/placement.rs`, from the skirmish walkthrough): the
ghost centres on the tile under the cursor, its footprint's corner the tile less `size / 2`
(`PlaceBuildingAtPoint_004017e3`); the class's model is drawn there with the units and its
footprint outlined on the ground, green where every tile may be built on and red where not
**[port: the colours]**. The test is the world's own ground test (`Map::fits`) and no standing
unit, resource or building on a tile of it, as the port reads `CanPlaceBuilding_00638d2a`
**[likely]**; it runs again only when the tile or the tick changes. A click on a site that fails
does nothing and the placement goes on, as `BuildingModeMouse_00658c60` does; with Shift the
build is sent queued (`Queued::Build`) and the placement stays, and a rally point with Shift is
queued (`Queued::Rally`) and its aim stays. A square the player cannot use (dithered: it cannot
pay, or the caster lacks the power) refuses: sound 0x208, and at most once every `dbworld` row
75 milliseconds (3000) text 0x273a for a building, 0x274e for a power or `CanBuildTech`'s own
for a unit or research on the chat line; Shift's five are refused without either (006573d3). A power asks the whole selection, not the panel unit the
square is dithered by: it is refused only when none that may cast it has its cost
(`main::refusal`, `main::refuse`). Shift on a unit's square trains five, refused when five
cannot be paid. Corrected 2026-12-22 from the code: a building's 0x273a comes from
`BeginBuildingPlacement` (0064f72a) with every press, outside the period; a wall's and a gate's
square never refuse (0064f92a and 0064f86c ask nothing, their clicks do); and a building's click
asks `CanBuildTech` again (004017e3): refused, nothing is sent or shown, and the placement ends,
or stays with Shift.

Each of these is one message for the whole selection **[sure]**, and the port's click gives the
same (`main::for_selection`): a placement (0x56, `PlaceBuildingAtPoint` 004017e3) sends every
selected citizen to the site (004b3d85), a gate (0x86, 004b3c04) sends nobody, and a wall (0x59)
the whole selection; a unit's square (0x52, five in one message with Shift) trains at every
selected building like the panel unit, in the selection's order, each paying as it starts, so
too little for all trains at the first ones, and the interface has only asked the price once
(004bbe02); a research starts at one, the first idle; a right click on a square (0x53, 0065806a)
drops one at each, five with Shift for a unit. The fortress's unload in place (0x68, 004bf756)
and the airport's Cancel (0x87, 004b5518) walk the selection too. Over the original's protocol
an order the port gives each selected unit goes as that one message
(`Orders::push_run`). Tests: `main::tests::a_skirmish_walkthrough`,
`original_guest_tests::{an_order_to_the_whole_selection_is_one_message,
placements_and_production_keep_the_selection}`, `placement::tests::the_footprint_centres_on_the_cursor`,
`main::tests::the_refusal_period_is_the_databases`.

Not ported yet:

- the placed-object test, for which a moving producer stands in.

## 8. The upgrade buttons

The status box's nine attribute slots are the unit-upgrade buttons (`notes/economy.md` §6.2 for
levels, prices and the queue). Each is an `EEUIFMGAttribute` (control type 1005, `dbuicontrols`
302..310; the form's control factory builds 0x3ed with its constructor 00650fea), a subclass of
`EEUIBUpgrade` whose `+0x118` is a stat index; the Text control beside it (312..) is held at
`+0x11c`, and the button forwards `CopyData`, `DrawTextA` and `SetDirty` to it. The subclass
adds one thing: a count, `+0x128`, the levels of its stat queued behind the head of the class's
upgrade queue (`FUN_00556bb4`, which counts and removes nothing despite the name it was given;
stored by `EEUIFMainGroup::UpdateButtonQueueCounts` 00656cf2 for the person's own panel unit),
written when above 0 (`CopyData` 0065111f, `DrawTextA` 00651190) in white from the button's top
left plus twice its border **[sure]**. The status bars below draw the same count the same way. The left and
middle status bars (269, 270, type 1006, `EEUIFMGStatusBar` 00834c24) derive from
`EEUIBUpgrade` (their vtable slots 35..38 are its methods) and are upgrade buttons too **[sure]**.

**Filling** (`EEUIFMGStatusBox_cpp_006549c1`, for the unit the box shows): all nine buttons and
texts are hidden first, then each applicable stat takes the next button, in this order, gets its
icon pair, is shown and gets its text label. The class tests, from the disassembly **[sure]**:

| Order | Stat | Shown when (class field) | `dbobjects` source | Icons |
| ---: | --- | --- | --- | --- |
| 1 | 1 attack | `+0x510 > 0` and kind ≠ 22 (naval citizen) | attack | 0, 1 |
| 2 | 11 range | byte `+0x5f2 == 1` | byte 0x1bc | 2, 3 |
| 3 | 14 speed | `+0x430 > 0.0` | maximum_velocity | 4, 5 |
| 4 | 0 area effect | byte `+0x5ea` | byte 0x1b4 | 6, 7 |
| 5 | 12 repair | byte `+0x5eb` | byte 0x1b5 | 20, 21 |
| 6 | 7 armour (shock) | byte `+0x5ec` | byte 0x1b6 | 8, 9 |
| 7 | 6 armour (pierce) | byte `+0x5ed` | byte 0x1b7 | 10, 11 |
| 8 | 2 armour (arrow) | byte `+0x5ee` | byte 0x1b8 | 12, 13 |
| 9 | 3 armour (gun) | byte `+0x5f0` | byte 0x1ba | 14, 15 |
| 10 | 5 armour (missile) | byte `+0x5f1` | byte 0x1bb | 16, 17 |
| 11 | 4 armour (laser) | byte `+0x5ef` | byte 0x1b9 | 18, 19 |
| 12 | 15 transport capacity | `+0x54c > 0`, not hidden (below) | i32 0x1b0 | 46, 47 |

Rows 6..11 are the sibling `EEUIFMGStatusBox_cpp_00654244(unit)`, which continues the same
counter. The flag bytes are copied one for one in `EEUnitClass::EEUnitClass` (0061c915..
0061c986); they match `FUN_006266b5`, the "class has the stat" test, exactly. Data: 0x1bc is 1
on 201 records, all with range > 0; 0x1b0 is non-zero only on transports, carriers, siege towers,
the airport and the fortress (2..40); 0x1bd..0x1bf are uninitialised padding (non-zero on
112 records), so read 0x1bc as one byte **[sure]**. The counter asserts at most 9, so no class has
more than nine; unused buttons stay hidden. Transport capacity is hidden when the owner is not
the local player and `owner+0x9e4[local player's index]` is non-zero. Stat 12 is shown but
never buyable (always dimmed).

The status bars carry a stat as well: the left one (hit points, icon 24) is stat 9 when
`+0x55c > 0` and kind ≠ 1 (resource); the middle one is stat 8 for flight time (`+0x534 > 0`,
kind ≠ 28; icon 26) or mana (`+0x580 > 0`; icon 42), clickable (`+0x14f` = 1), or garrison
(`+0x550 > 0`; stat 15, icon 44) with `+0x14f` = 0, so not clickable. A press offsets the bar's
picture (`FUN_00653151`) **[sure]**.

**The bars in detail [sure unless marked].** The tests are on the base class (`unit+0x2c`), the
values on the player's stats (`unit+0x34`): the left bar shows when the class has hit points and
is not a resource (unit class 1); the middle one is the first of flight time (unit class not 28,
the air animals), a garrison (skipped when the unit is another player's whose stance toward the
local player, `owner+0x9e4[local]`, is hostile) and mana; none shows otherwise. Texts
(`UpdateUpgradeButtonText_00655e96`): under the bar `"%d/%d"`, over it `"+ %d"`, the bonus being
the stats' value less the class's, 0 when negative; flight time in whole seconds (the
milliseconds over 1000); a garrison's bonus label is empty, so not drawn (`DrawTextA` 00652e8d
draws the upper label only with text). Colours: the hit points' fill (0, 1, 0) from the
constructor, flight time (0, 1, 0.5), a garrison (1, 1, 0), mana (0, 0, 1) from the static
triples at 00943278, 00943288, 00943298; the bar's ground grey (0.5, 0.5, 0.5) at full opacity
**[likely: which `SetColor` call is the bar's is read from the order, the calls' receivers being
lost]**. Pictures (`InitUpgradeIconSources_0065329b`, all in `unit improvements_02`): row 24 the
heart (1, 81)-(63, 143), 26 the gauge (1, 144)-(63, 206), 42 the hand with the orb (81, 1)-(160,
81), 44 the people with a plus (1, 1)-(80, 81); the odd rows are each a texel up and left.
Placement (`EEUIFMGStatusBar` 006526e7, horizontal): with `h` the control's height and `b` its
border, the picture is a square `min(h, width) - 2b - 0.125` across at the inner corner; the bar
runs from that side past the left edge to `b + 2` short of the right, between `0.46 h` below the
top and above the bottom; the bonus label from `b + 2` below the top down to the bar, the value
label from 2 below the bar to `b` above the bottom, both across the inner width and right-aligned
(`+0x11c` 2). `DrawPolygons` (00652e4d) draws the button's own fill and border only when the bar is
clickable (`+0x14e`, copied from `+0x14f` each frame). Both bars are `EEUIBUpgrade`s, so a click
buys or takes back their stat (9; 8 for flight time and mana) as the attribute buttons do. The
port: `panel::status_bars`, `Hud::draw_status_bar`, `Hud::status_bar_clicked`, `bar_pieces`;
tests `the_status_bars_follow_the_box`, `a_status_bar_places_its_pieces`,
`the_middle_status_bar_shows_a_garrison`; captures `game/compare/port-middle-status-*.bmp`.

**Icons.** The icon table is 48 entries of 0x14 bytes at `DAT_00942eb8` (four floats, a
rectangle, then a `GEBitmap*` at `+0x10`); the button gets entry `2k` as its normal bitmap and
`2k+1` as its pressed bitmap (`UIButton::SetNormalBitmap`/`SetPressedBitmap`), scaled for the
screen by `GEBitmap::ComputeStretchedCoordsAndScale`. The loader `FUN_00655830` builds them from a
48-row source table at `DAT_009428b0` (32 bytes: index, two corner points in texels, an 80×80
size, a flag byte), filled by the static initialiser `FUN_0065329b`. Textures:
`textures\unit improvements_01`, `textures\unit improvements_02` and
`textures\unit upgrades_03`; rows 24..27 and 42..47 use `_02`, rows 28..37 use `_03`, the rest
`_01` **[likely]**. The corner values are read (`hud::stat_icon`, `hud::resource_icon`): rows 28 to 37 are the resources a
unit carries (34 food, 32 wood, 28 stone, 30 gold, 36 iron), row 6 the burst of area damage, and rows 16
(missile armour, which no class has) and 20 (repair, likewise) are 35 by 17 texels cut from other cells.

**Text beside each button** (`FUN_00655e96`, per frame): `"%d+%d"`, the class's base value and the
upgrade bonus (current stat minus the class base, 0 when negative), each rounded down past a ±0.0001
nudge, the bonus as the difference and not between two rounded values (`upgrades::shown_bonus`). Speed is shown ×20 and area effect ×10; repair uses class `+0x554` against stats `+0x140`;
transport capacity shows `"%d/%d"`, the room taken against the class's; then what the unit carries
(`notes/interface.md` 19.2). The armour texts
are `UpdateUnitStatUpgradeTexts_00655c2f`'s, written the same way. Status bars show current/maximum and a `"+ %d"` bonus line.

**Dimmed** (`virtual_38` 0064050d, applied by `FUN_00640aa3`, which takes a dimmed button's
background opacity and border to 0 and gives a bright one 0.15 and 1 back, so a dimmed button
shows only its picture; corrected from an earlier reading of a faded button)
unless all hold: the local player has a selection (`player+0x9c0`) whose first unit exists; the
game's upgrade option `DAT_00918e9b` is 1 (a setup checkbox read at game start; its meaning
**[likely]**); the class is not exhausted (`FUN_00556c16`: has a tech, the points budget and the
level maximum allow one more); the stat's increase fraction is > 0 and the stat is not 12. In
the scenario editor (`+0x12c` set) only the has-stat test applies, on the editor's unit. The class is the selection's first unit's, not the shown unit's: another player's unit looked at
(the selection empty) has every button dimmed. The port: `panel::stat_dimmed` (with
`World::upgrade_exhausted` for `FUN_00556c16`) and `panel::editor_stat_dimmed`.

**Left click** (`ButtonUp` 006402dc): `virtual_37` (00640476) asks `FUN_00555575(class, stat)`
for the first selected unit. Yes: sound 0x207 and `EEAUpgradeImprovement(unit, stat, buy,
send = not editor)`, which in play posts `EEMImproveUnit` (0x77). No and not dimmed: sound 0x208,
and the failure text is posted at most once per dbworld row 75 milliseconds (`+0x844`). A dimmed
button does nothing. **Right click** (`MouseRButtonUp` 006409bb, release inside the button): the
same action with `buy` = 0, posting `EEMRemoveImprovement` (0x8b), with no check in the UI.
No hot keys **[likely]**: nothing in `EEUIBUpgrade` or the status box binds a key to them.

**Tooltip** (`GetHelpString` 006405bd): see §9.

**Who** **[gap]**: the box shows any single unit, and buying acts on the first selected unit;
neither the UI nor `EEMImproveUnit` checks that the unit is the local player's (§6.2).

## 9. The panel's built help strings **[sure unless marked]**

Three of the panel's controls build their help strings as the mouse rests on them, rather than
reading a `dbuicontrols` string. Ported in `crates/app/src/help_text.rs` (with
`game::upgrade_offers`), drawn after the same delay as the controls' own strings; checked on
Waterloo by `hud::tests::help_strings_name_the_stat_and_the_price` (capture
`game/compare/port-help-upgrade.bmp`).

**A square** (`EEUIFMGStatusButton::GetHelpString` 00657ba4). For a tech: the name (the one a file
or a trigger gave the person's class, where it has one, `crate::given_names`), then ": ",
then the price, then the hot key. The name is the made class's (`class+0x560`; a per-player
class copy with `+0x58` set uses its own name at `+0x4c`) when
the tech's object (`+0x6c`) is at least 1 and has a class, else the tech's text (`+0x74`,
`name_string_id`). The price is, for a power (kind 5), text 0x7548 "Power", ": " and the power's
cost (the calamity's vtable `+0x10`); otherwise the cost text below at the full factor. Then,
when the class's population (vtable `+0x6c`, `class+0x558` **[likely]**) is above 1,
`" %s: %d"` with text 0x7705 "Pop Cost"; then, when the tech makes an object (`+0x7c`) and its
text id is above 0, a space and that text. For a command (`+0x148`): text `0x1771 + id`; for
commands 20 and 35, when the selection's first unit is of unit class 13, 14 or 26, ": ", "Power",
": " and the conversion's cost (`ConversionManaCost_005ffeea`). Either way, a hot key adds
`" (" + name + ")"`, the name from `UIHotKey::GetHotKeyName` (Low-Level Engine 100752d0: each
modifier's key name cut before " key" and followed by " + ", then the main key's, so "C" for the
C key). The cost text ends with a space, so a key follows two spaces: "Citizen: Food: 50  (C)".

**The cost** (`EETechTreeNode::FormatCost_005be9f9`): for food, gold, iron, stone and wood in
that order (texts 0x75a4, 0x75a7, 0x75a8, 0x75a6, 0x75a5), each whose price at factor 1.0 is
above 0, its name, ": ", the price at the factor asked for, and a space.

**An upgrade button** (`EEUIBUpgrade::GetHelpString` 006405bd), when the local player has a
selection: text 0x7546 "Unit Improvements Not Allowed" when the game's upgrade option
(`DAT_00918e9b`) is off (the port's setup has no such option); the control's own string for a
button with no stat (`+0x118` 16); otherwise the stat's name (`FUN_00626e74`: texts 0x7530 to
0x753f by stat, stat 8 "Flight Time" 0x7536 for a class with flight time and "Power" 0x7548
otherwise, stat 13 none). Then, when the stat's increase fraction is 0 (always for stat 12) or the
class is exhausted (`CanUpgradeClassFurther_00556c16`, which answers true when no level is left:
no tech, `+0x4e0` 100000; the points of levels bought and queued plus this one's weight over
the budget; or the next level past the maximum; it asks neither for queue room nor whether the
port raises the stat), a space and text 0x7544 "At Maximum". Otherwise the next level's gain
(`FormatUpgradeStatDelta_0062695f` through `006278fd`, " + N"), ": ", and the price
(`FormatCost` with the class's tech, the factor the cost fraction times the level
`CountUpgradeLevel_00556b41`), or "No Technology Node Associated With This Object" when the
class's tech is not in the tree. In the scenario editor the string is the name and the gain, or
" At Maximum" for a stat the class lacks **[not ported: the editor's panel]**. `MouseMove`
refreshes the string when the level changes. With the selection empty (another player's unit
looked at) it gives no text: the port shows no tooltip there (`main::panel_help`).

**The gain** (`FormatUpgradeStatDelta_0062695f`) is worked on the player's current stat, which
holds the levels bought: `n = level − applied + 1`, the levels queued plus one; the gain is the
stat after `n` steps less the stat after `n − 1`, each truncated. A float stat steps by the class
base times the fraction (0.1 when 0), at least 0.1 for area effect (`_DAT_008254f0`), 0.05 for
speed (`_DAT_00825508`) and 1 otherwise, and is stored to `f32` after each step
(`ApplyUpgradeLevels_00627030`); a whole stat steps by the truncated product, at least 1
(`ApplyIntegerUpgradeLevels_00626ff3`); flight time shows each side divided by 1000 first. Stat
13 has no case and shows " + 0". Ported: `World::upgrade_offer`, `upgrade_exhausted`.

## 10. The airport's timed rallies (2026-12-12) **[sure]**

Three buttons of the main form (`dbuicontrols` 829 to 831, form `+0x340..+0x348`) belong to the
airport's goal queues 3, 2 and 1. Their records hide them at first.

- **When they show.** `UpdateTimedRallyButtons_006522c6` writes `"%d:%2d"` (minutes, seconds) of
  `start + duration - now` on each while its queue's timer has something left
  (`FUN_00546433`, `FUN_005f5b29`) and hides it when the figure is 0. Nothing stops a timer, so
  one left alone runs on below 0, unsigned.
- **What starts a timer.** `EEMSetAirportCommand` with commands 12 to 15: each queue it fills
  gets a timer of 60 s from now. No class's button in the data sends those commands (the panel's
  12 aims command 10), so in the base game the buttons are only seen over a saved game's airport
  or another program's order.
- **What a press does** (the handler at 00649b8e, vtable 00835420, where Ghidra made no function;
  the constructor near 0065b11f gives the three their queue bytes 3, 2 and 1). With an Airport
  (object 0x42) in the selection it sends one `EEMIncrementRallyTimer` (0x8e) for the queue,
  whose `Execute` (004b7c6d) adds 60 s to the timer of each selected Airport whose queue holds a
  goal.

The port: `game::rally_timers` (`Unit::rally_timers`, in the checksum only while one runs, saved
since version 234, read from an original save's goal queues), `Action::IncrementRallyTimer`
(0x8e both ways in `lockstep`), `Hud::draw_rally_times` and `main::rally_timer_pressed`.

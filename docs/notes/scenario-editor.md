# The scenario editor

How the original's scenario editor (`EEUIFScenarioEditor` and its tabs, `EESE*` actions)
changes a scenario, read from the code. The port's editor is `crates/app/src/editor.rs` and its
modules; the edits on the file are in the `scenario` crate. Elevation is `world.md` 1.7.

Every edit is an action object (`EEAction`, slot 1 `Execute`) queued and run on the game's
thread; the brushes' actions first queue rectangles (slot 3 `PaintArea`) and `Execute` drains
them, last queued first (`DequeBack_Ptr4_005986fb`).

## 1. The terrain tab

`EEUIFSETerrain` (constructor 0059b710) builds two radio buttons over the terrain controls:
**Terrain** (control 200, string 0x501c, checked at the start) and **Bulldozer** (0xca,
0x501e) **[sure]**. Checking either runs `EEUIFSETRBPaintType::Check` (0059b19b): Terrain
enables controls 0xcb (the "Terrain Type" label, 0x501f), 0xcc (the type list,
`EESEUITerrainTypeLB`), 0xce (the "Terrain Color" label, 0x503e), 0xcf (the colour list,
`EESEUITerrainColorLB`) and 0xc9 (the preview bitmap); Bulldozer disables them (each control's
slot 0x68 with 1 or 0) **[sure for the ids, likely that slot 0x68 is the enable switch]**.

The terrain type list (`EESEUITerrainTypeLB`, 0xcc) draws each entry's texture beside its name
(`DrawPolygons` 0059acd1: the entry's bitmap, set by `SetTexture` 0059b04f from the terrain's
texture, at the line's left corner; `RefreshTerrainTextures_0059c5bb` sets every line's and the
preview's texture for the terrain chosen) and the form sorts the gathered terrains
(`FUN_0059e7f6`: an introsort whose comparator `FUN_0059ebf9` takes each terrain's name string, `GetString` of `+0x54`, and compares them with `_mbsicmp`, without case) **[sure]**. The
port's list (`editor/terrain_list.rs`) is a list box 84 high with lines of 16, so five show, with
a scroll bar, and a choice scrolls it only as far as brings the line into view (0059cd3a). Each
line has the first piece of its terrain's texture set (`<base>_1.sst`); a terrain that only
scatters objects shows the first one's button. A press on a line chooses the terrain
(`Action::PickTerrain`) and its own colour type with it (0059b56b) **[port]**. Test
`terrain_list::tests::the_list_is_sorted_and_scrolls_the_chosen_line_into_view`.

The colour list (`EESEUITerrainColorLB`, 0xcf) has a line for each listed terrain type, filled with
the type's colours, `+0xc` to `+0x10` of the palette; `DrawPolygons` (0059a9c4) draws them side by
side, each the line's width over their count in whole pixels, and no name. Choosing one
(`EEUIETerrainColorChange::ProcessEvent` 0059b350) colours the preview's corners: of `n` colours
the first (top left), number `(n - 2) / 3` (top right), as many from the end (bottom left) and the
last (bottom right); fewer than three take the first and the last **[sure]**. The port draws both
(`panel::draw_swatches`); test `terrain_list::tests::a_colour_line_holds_its_types_colours`.

The map's paint control (`EEUIFSETerrainPaint`, slot 34 at 0059b234) builds the action a press
queues: with Terrain unchecked (`+0x110` of control 200 clear), an `EESEAPaintMoutains`, the
Bulldozer (the class's name notwithstanding); otherwise an `EESEAPaintTerrain` with the chosen
type's terrain (`+0x50` of the type list's entry) and the chosen colour **[sure]**.

## 2. The Bulldozer

`EESEAPaintMoutains::PaintArea` (005986cb) queues the brush's rectangle unconditionally and
returns 1 (the terrain brush's `PaintArea` 00598d81 first checks that a tile of the rectangle is
on the map). `Execute` (005984e0), for each rectangle, walks its rows from the top one down and
each row's tiles left to right, takes every unit on each tile's object list, follows each up
its container chain (complex unit `+0x30`, then `+0x1cc`) to the outermost, and gathers them;
sorts them with object 0xdf first (`SortUnitsObjectDFFirst_00598898`); and for each, clears
`+0x40` when its class's family (`+0x4b4`) is 1, calls its slot 0x60 with (0, 0, 0) and queues
it for deletion (`RTSPlayer::QueueUnitForDelete`); then redraws the minimap over the rectangle
(the minimap, `DAT_009428a8`, slot 2) **[sure]**.

In the saved file that is every unit standing on the rectangle's tiles gone. A unit stands on
the tile its position is on, which the players chunk records (`scenario::delete::units_on_tiles`)
**[likely: that a tile's object list holds the units by position, not by footprint]**. The
deletion is `scenario::delete::delete_units`, the same as Delete's (section 3.2), occupants
included **[likely: that slot 0x60 kills a transport's occupants as a death does]**. Each unit
found is first followed up its container chain (`+0x1cc`, which the players chunk records,
`scenario::players::Links`) to the outermost (`scenario::delete::outermost`), so a gate's
middle part is what is killed. Its kill takes the rest of the chain: `EEComplexUnit::Kill`
(005ed43f, slot 24) ends by calling slot 24 on the unit at `+0x1d0` with the same first
argument, so each part after it is killed in turn and, killed with no animation (0), enters Dead
(6003, through `EEComplexUnit::SetAction` 005efcf0), whose entry queues it for deletion **[sure
for the code; likely that the editor's tick then deletes them as it deletes the head]**. So the
port deletes the chain after each outermost unit too (`scenario::delete::chained_after`): the
whole gate goes, as with Delete (3.2).

## 3. The units tab

### 3.1 The selection

The editor keeps the chosen units in a vector at `+0x21c`, each marked chosen at `+0x29`, and a
count at `+0x2ac` of the chosen units that carry others (complex units whose occupant list is
not empty, or whose complex unit's `+0x2a4` is above 0) **[sure]**. The first unit is the one
the tab describes (`FUN_0058be4b`); the count shows the cargo list (`EESEUnit::ShowCargo`).

- `AddToSelection` (0058e1e7) appends the unit (it does not look for it: callers do), counts
  it if it carries, and describes it when it is the only one.
- `RemoveFromSelection` (0058f753) takes the unit out if it is there, uncounts it, hides the
  cargo list at zero, and describes the new first when the first left.
- `RemoveFirstFromSelection` (0058f688) takes the first out the same way.
- `ClearSelection` (0058f623) empties it, zeroes the count and hides the cargo list.

Clicks and lassos reach the editor as the game's selection messages
(`network_messages.md` 3.3), read by `EESEAMouseClick::Execute` (005972db) and
`EESEALasso::Execute` (0059724d) **[sure]**:

| Message | Click | Lasso (`SelectUnits` 005971b6) |
| --- | --- | --- |
| 0x48 `H` | clear, then add the unit (if any) | |
| 0x49 `I` | a chosen unit (or none) leaves, an unchosen one joins | |
| 0x4b `K` | clear | |
| 0x76 `v` | an unchosen unit joins | |
| 0x4e `N` | | clear, then every lassoed unit joins |
| 0x4f `O` | | every unchosen lassoed unit joins |
| 0x50 `P` | | unchosen lassoed units join, chosen ones leave |

The lasso gathers units through the view's frustum (`CollectUnitsOfClassInFrustum_0050f45a`).
Which mouse input makes which message in the editor is not read; the port follows play: a click
is 0x48, with Shift 0x49; a drag is 0x4e, with Shift 0x4f **[port]**. The unit of a click is the
one under the pointer, as play picks it (`PickUnitsUnderMouse_0050ec37`, the pointer's ray
against each drawn unit's box and triangles; `Editing::unit_under`, `crate::picker::under`): bare
ground beside a unit has none. A lasso holds the units whose model lies in its frustum
(`Editing::held_in`, `crate::frustum`).

`AddToSelection` counts a unit that has occupants or room for some (`+0x2a4`), so an empty
transport shows an empty cargo list **[sure]**.

**The marks [sure].** A chosen unit's byte `+0x29` sends it down the path a game takes the
person's selected units: `FillRenderRecord_00502622` gives it its ring, its health bar and its
mana. While a drag is under way the units the box holds are marked as well
(`BuildObjectRenderQueues_00503b83`), and the box is drawn as a game draws it
(`EEUICSelectUnits::DrawPolygons` 00643274). Nothing shows its bars for being under the mouse. The
port is `editor/marks.rs`.

### 3.2 Delete

`EESEUnit::UpdateKeys` (0058c780): with units chosen and Delete (DirectInput 0xd3) down, it
queues an `EESEADeleteUnit` for the person's player, whose mode is 1 when Shift (the game's
0xe1) is held, else 0 **[sure]**. `EESEADeleteUnit::Execute` (00596990): with no unit id given
(`+0xc` = -1), mode 0 takes the first chosen unit and `RemoveFirstFromSelection`; mode 1 takes
every chosen unit and `ClearSelection`. Given an id, it takes that unit and removes it from the
selection if chosen. The right button's unit (3.3) and the armed delete's are the one under
the pointer, so a click on bare ground deletes nothing; until 2026-12-12 the port took the drawn
unit nearest the tile, up to two tiles away. Test
`tests::a_right_click_deletes_only_the_unit_under_the_pointer`. It sorts them object 0xdf first, then deletes each: a plain unit as the
Bulldozer does; a complex one through `DeleteComplexUnit` (00596913), which unregisters an
airport from air traffic control, kills its occupants (`KillOccupants` 005eb000) until none are
left, unloads it from its holder (`FUN_00596b48`: `UnloadOccupant` 005eed30 on the holder's
occupant list), kills it and queues it for deletion, then does the same for the unit chained at
`+0x1d0` (a gate's or wall's next part) **[sure]**. A chosen unit among those deleted
re-describes the selection (`EESEUnit::UpdateSelection`).

`scenario::delete::delete_units` writes the result into the players chunk: each deleted unit's
entry emptied (its class id and a zero byte, as `remove_unit`), the occupants of each deleted
with it, and each deleted unit's id taken out of a surviving holder's occupant list, the list's
count shortened. Each chosen unit takes the units chained after it by `+0x1d0`
(`scenario::delete::chained_after`): the middle part of a gate takes all five.

### 3.3 Rotation

`EEUIFSEBRotation::ButtonUp` (0058a2e5) steps the facing index (`+0x114`) by the button's
direction (`+0x118`, set by keys 0x33 and 0x34 in `UpdateKeyboard` 0058a4f8), wrapping 0 to 7,
turns the button's four bitmaps, and turns the units waiting to be placed
(`RotatePlacementUnits` 0058a434) when there are any, else the chosen units
(`RotateSelectedUnits` 0058a5b5) **[sure]**. Either turns a unit only when its class's angular
acceleration (`class+0x43c`, `dbobjects` 0x9c) is above 0.0 (`DAT_00824e64`), and a chosen unit
only when it is complex (`+0x30`): it sets the unit's transformation to `GetAngle`'s yaw
(`scenario::facing`) and commits it. `EESEARotateUnits::Execute` (0059a63f) does the same with
an angle given. The button's keys press it as they go down and let it go as they come up, so the
units turn as the key comes up (`UpdateKeyboard` 0058a4f8).

### 3.4 The cargo list

`EESEUnit`'s constructor (0058a70e) builds the cargo list (`EEUIFSELBCargoList`, control 0x3f2,
225 by 99 at (260, 465) of the design), its label "Cargo" (string 0x503c) and the Remove button
(`EEUIFSEBRemoveCargo`, 0x3f4, string 0x503b, 100 by 25 below it); `EESEUnit::ShowCargo`
(0058bdeb) shows or hides the three together, by the selection's carrier count (3.1)
**[sure]**.

`EESEUnit::UpdateSelection` (0058c1df) empties the list and, for each chosen unit in the order
chosen, puts in each unit of its complex unit's occupant list (`+0x70`) in the list's order
through `FUN_00589d3e` **[sure]**. That inserts a line, named by the occupant's class's name
string (class `+0x560`, `dbobjects` `name_string_id`), before the first line whose name it sorts
below by `operator<(UWideString, UWideString)` (engine 1008084b: `_mbscmp`, a byte compare), so
the list is sorted by name and equal names keep their order **[sure]**. The line chosen before
the refill stays chosen if the list still has that many lines, else the last line is; with none
chosen the first counts **[sure]**.

Remove (`DeleteSelectedCargoUnit_00589e29`, from `EEUIFSEBRemoveCargo::ButtonUp`) queues an
`EESEADeleteUnit` with the chosen line's unit id **[sure]**: `Execute` (00596990) takes the unit
out of the selection if it is chosen and deletes it (3.2); unloading it from its holder
(`FUN_00596b48`) sets the action's flag `+0x15` when the holder is chosen, and the flag refills
the list (`UpdateSelection`). The carrier count is not lowered, so a carrier emptied keeps an
empty list showing **[sure]**.

The port is `crates/app/src/editor/cargo.rs`: the lines are rebuilt from the players chunk for
each frame they show, and Remove deletes through `scenario::delete::delete_units`, which takes
the id out of the holder's occupant list. Only the first six lines show **[port: the list does
not scroll]**.

### 3.5 The unit list and the units waiting to be placed

`EESEUnit::RefreshUnitList_0058c2f5` fills the unit list (control 0x3f1) with every class whose
`class+0x5f8` (`dbobjects` `editor_listed`, 0x318) is set and that the layer offers: the world's
layer (the "nature" check, `+0xcc` control's `+0x110`) takes classes with `class+0x609`
(`dbobjects` 0x245), the players' layer those with `class+0x60c` (0x244) **[sure]**. A filter
(`DAT_00919e68`, 0 to 5) picks among them by flags the class's constructor sets at `+0x5d4`
from its unit class: 4 for unit kind 27 or unit class 23; else 1 for unit classes 3, 7, 17, 26,
28; else 3 for a building; else 0 for unit classes 5, 6, 13, 16, 23 (unit class 2 with
`+0x61e` or object 0x43); else 2 for unit classes 4, 8, 10, 14, 18, 21, 22, 27; else 5 **[sure]**.
`FUN_005899bc` inserts each line before the first existing line the sort mode's comparator
puts it before, prefixed in modes 1 and 2 by `%d: ` (`DAT_008add48`) with the class's epoch
(`+0x508`) plus one or its family (`+0x4c4`, `dbobjects` 0x68, not a cost) **[sure]**. The mode
is `GetSortMode` (0058befb) from three radios: the first checked is 0, the second 1, the third
2, none 3 (the name's comparator, the epoch's prefix). `SetSortMode` (00589b13) installs the
comparator: 1 by the epoch as a signed int (`LAB_00589b52`), 2 by `+0x4c4` as an unsigned (`LAB_00589c0f`),
each answering true for less, false for greater and, when equal, the name's comparator
(`FUN_00589b8e`, a string compare of the class's name string at `+0x560`); a class's epoch is
its tech's when the tech tree holds the tech, else the record's own (`dbobjects` 0x70).

`EESEUnit::StartPlacement_0058c025` arms the chosen class for the owner chosen (the player
combo's index + 1, or 0 with the world's layer) when the class is offered to that owner
(`+0x609` for 0, `+0x60c` else); a class made by a wall tech (tech kind 6) and a gate class
(unit class 25) start their own builders (3.6) **[sure]**. The units waiting to be placed are the placement ghost's
(`FUN_0056313a`); a left click queues an `EESEAPlaceUnit`, a right click ends the placement
(`EESEUnit::UpdateMouse`) **[sure]**. `PlacePendingUnits_0059972a` refuses the whole group when a
unit is not placeable (`+0x330`) and is object 0x2ba or 0x34 among others; else each waiting
unit is recorded with a carrier and a transformation **[sure, from the disassembly at
005997c0]**:

- The ghost (`FUN_005f4dda`, the editor's and the game's) stands on the tile under the mouse
  (`+0x284`, `+0x288`); for a building or a class of tile size 2 and more it is drawn at the tile
  for an even size and at the tile's centre for an odd one, which is the centre of the footprint
  whose low corner is the tile less `size / 2`, and `UpdatePlacementGhostValidity_005f4189`
  tests every tile of that footprint (through `FUN_00638d4f`, while editing `FUN_00638fb3`). A
  smaller class that is no building is tested on its tile alone.
- A small class that is no building is recorded where the ghost stands (`+0x10`, `+0x20`,
  `+0x30`). Any other is recorded at `(tile − ⌊size · 0.5⌋) + 0.5` on each axis
  (`0.5` is `DAT_00824ad0`, the cut `_ftol`), at the height of that tile's lowest corner
  (`RTSTile+0x10`); `EEUCBuilding::CreateUnit` (00600d11) adds 0.001 (`DAT_00831668`) to a
  building's height but for objects 0x24, 0x41 and 0x167. That is the centre of the footprint's
  corner tile, yet every building of the campaigns stands at its footprint's centre with the
  corner as its tile (2979 of 2998 of tile size 2 to 6): the complex unit's set-up re-seats it
  **[sure]** (`FUN_005ed24b`, from `CreateUnit` 0061eb9d through 005ea105: the tile is the
  floored point, the corner, and for a class of size above 1 both coordinates gain
  `size · 0.5 − 0.5`, so the unit stands at the footprint's centre). The port places it there
  with the corner as its tile.
- The carrier is the unit under the mouse (`DAT_009197a0+0x130`'s `+0xc`'s `+0x138`, an id)
  when it is complex, the owner's, of a class that carries (`class+0x54c` above 0), with room for
  the class (`+0x2a4` at least `class+0x558`) and a class that may carry this one
  (`CanBeCarriedBy_0061e3e7`: the four transport fits `class+0x601` to `+0x604` against unit
  classes 0x11, 0x10, 0x12 and 0x1d, `+0x611` against unit kind 15 and `+0x610` against the
  Airport). The editor's test then skips the ground (`FUN_00638fb3`'s second step).

`EESEAPlaceUnit::Execute` (005994ef) makes each through its class's slot `+0x34` (`CreateUnit`):
first the record's orientation is set again with `SetOrientationYPR(yaw, pitch, 0)`, the yaw from
`ConvertToOrientation`, the pitch the ground's climb along the facing
(`TerrainTiltAngleAlongY_0051216a`) for a class with `+0x5f3` and otherwise 0 (the pitch is a
local kept across the records of one action, so a later level unit takes an earlier tilted one's
pitch; the port places one unit an action). Aboard a carrier the record's x and y become −10000
(`DAT_0082c730`) and, once made, the unit is loaded (`EEComplexUnit::LoadOccupant_005e8715`: the
room lowered by its population, the occupant list appended, the holder `+0x1d8` set), the carrier
joins the selection if not chosen and the cargo list is refilled. Buildings are finished
(`SetConstructionFinished_005eff65(1, 0, 1)`), and mana is set to its maximum **[sure]**.

The test the ghost and the placement take while editing is `FUN_00638fb3`
(`game::placement_test::World::editor_can_place`): a gate needs only its four neighbours on the
map; any other class needs the tile's class, a flat tile unless it builds on elevation, no
blocker for the owner, and, when small (tile size below 2), complex and not a building, no unit
in the 3 by 3 region cells round the tile nearer than half the two inner collision spheres
(`FUN_006391b8`, unless the unit's object is in the class's overlap set) **[sure]**.

The port (`crates/app/src/editor/placing.rs`): the units tab's `<`, `>`, Owner and List step
through the list, Place arms the line's class, and each left click places one with the
rotation's facing until Escape or a right click; a wall or gate class starts its builder (3.6)
**[port: the original's list scrolls and has its own owner combo]**. The unit list is a box of four lines (`panel::UNIT_ROWS`, `placing::window` keeping the
chosen line in view) with arrows to step it; a press on a line chooses it, a press on the line
already chosen starts its placement (`EEUIFSELBUnitList::OnLineActivated` 00589993, which then
fires event 0x3f0), and Enter on the Units tab starts it too (`UpdateKeyboard` 00589c4b calls
`StartPlacement` when the key is down). Changing the owner, filter or sort refills the list and,
while a class is being placed, starts the placement again on its first line
(`RestartPlacement` 0058bd07: `StartPlacement` when the placing flag `+0x13c` is set); choosing
a line alone leaves an armed class armed **[sure]**. Tests
`tests::the_unit_list_chooses_activates_and_restarts`. The Units tab's layout (the buttons, the
four-line list box and its arrows) is the port's own arrangement; the original's is not read
**[port]**. The right button on the map is
`EESEUICCommandUnits`'s, the game's `EEUICCommandUnits` (constructor 00641264) with slots 16, 18
and 34 its own: RTTI places the three in vtable 0082f090, which the constructor 0058702b writes,
and only the Units form's constructor makes one (0058b615, the control at `+0x110`). `+0xb9` is
its "dragged" byte: the press (slot 34, 00587146, called by `EESEUnit::UpdateMouse`) clears it
and sets `+0xb8` to 1, and the inherited `MouseMove` (0064198c) sets it once the pointer is
farther than 0.02 of the screen from the press. While it is set, slot 16 (005870b0) turns the
selection to the angle from the press to the pointer (`EESEARotateUnits`, 0059a6dc); when the
button comes up with it clear, slot 18 (005870e0) deletes the unit under the pointer
**[sure]**. The port is `editor/right_button.rs`; the facing arrow is not drawn **[port]**.
`GetLayer` (0058becb) returns 2 when neither radio, World Player (0x5049) nor Players (0x5026),
is checked, which cannot come about: one of the pair always is **[likely]**. The Sort button steps the
three modes in place of the radios (`placing::shown`, `Listed::line`) **[port]**. The footprint, the tilt and the carrier are the original's (`placing::site`,
`placing::pose`); the unit under the mouse is the one the pointer is on (3.1), and a unit put aboard is written off the map with the carrier as
holder and appended to the carrier's list (`scenario::board`). The port's world holds such a unit
off the map (`World::spawn_held`), as it holds a scenario's carried units. Tests
`placing::tests::a_large_building_centres_on_its_footprint`,
`a_unit_placed_on_a_carrier_goes_aboard`.

**The units waiting [sure].** A click places the list `ShowPlacementGhost_005f4608` filled
(`DAT_00918cc0`): the class's ghost, then for an Airport its three runway pieces and for a
granary (0x34, 0x2ba) its `max(size, 3)² − 1` Farms. `PlacePendingUnits_0059972a` walks it in
order and places each placeable one; an unplaceable granary with others waiting places none
(the count `FUN_004dd727` reads, `0x918300 + 0x9c4`, is the same list's), and the Airport ends
the walk once placed, so its pieces are never placed by the editor. The port is
`Editing::place_pending`; test `placing::tests::a_granary_is_placed_with_its_farms`.

A file keeps an Airport's runway layout (`+0x26c`) in its record and in each of its pieces'
(`PlaceAirportPieces_0061f0de`), and the original reads its runway from there: the port writes it
in fresh records too (`World::saved_runway`).

**The ghost.** While a class is armed, the mouse over the map shows its placement ghost
(`EEGhostUnit`, `ShowPlacementGhost_005f4608`, moved to the tile by `FUN_005f4dda`) with the
placeable flag the footprint's test sets (`UpdatePlacementGhostValidity_005f4189`). The port
draws the footprint as an outline on the ground, green when every tile takes the class and red
when one does not (`Editing::ghost`, `placing::draw_outline`; the footprint is the one placement
uses, `placing::footprint`), and now also the class's model, standing at the footprint's centre
and half opaque (`placing::ghost_model`, `GHOST_OPACITY`), in the owner's colours **[likely: the
original's ghost is a unit object, `EEGhostUnit`, 0x334 bytes, drawn as one; its opacity and tint
are not read]**. A wall class armed with its first click made shows a ghost on each tile of the
line to the mouse (`CreateWallPlacementGhosts_005f4a1c` makes one `EEGhostUnit` for each tile of
`ListTilesOnLine_0063580c`'s line; `Editing::wall_ghosts`), each on the animation its tile's shape
asks, at its first frame, with that animation's own model and turn **[sure]** (`EEShapeWall`
006383e9, `SetWallPiece` 005f4db7; `World::wall_ghost_pieces`), and so are the gate's ghosts and
the pieces placed (test `walls::tests::walls_gates_and_their_ghosts_are_drawn_as_the_games`). A
unit's record keeps the graphic's animation index (`+0x260`), which the port writes
(`live::graphic_index`); before 2026-12-12 it wrote its own place in its list, so a wall placed
by the port's editor then may stand on another piece. The gate's three ghosts (`CreateGatePlacementGhosts_005f47f4`, called by `EESEUnit::Update`
0058b9f4 when the mouse tile has a marked piece, `FUN_00603069`, else the ghosts are cleared)
are three `EEGhostUnit`s of the gate's class, each turned by the builder's yaw (0 when the
class's `+0x440` is 0) and shaped by `FUN_006029ef(…, 2, k)` for k 0, 2, 4: a straight piece
(graphic 9, yaw 0), a post (11) and a straight piece (9, yaw `DAT_00828020`) **[sure]**. Where
each stands is `FUN_005f5224` (called straight after, with the tile under the mouse or the
piece under it): it takes the marked wall piece's orientation (`+0x270`, set only for a piece
with `+0x33d`), lists the gate's five tiles (`EEGetWallGateTiles` 00602b38, as
`game::chains::gate_tiles`) and puts the ghosts on tiles 0, 2 and 4 of them, each at the
tile's centre (`tile + _DAT_00824ad0`, 0.5), height from the terrain mesh, its tile (`+0x284`,
`+0x288`) and its placeable byte (`+0x330`, copied to `+0x2a0`) set from whether a marked piece
was found **[sure]**; that is `game::chains::gate_ghost`, and the editor now draws it
(`Editing::gate_ghosts`, `find_gate_ghosts`; test
`walls::tests::a_wall_and_a_gate_are_placed_and_saved`). **The tint [sure]:** the ghost's
render record (`FUN_00501c29` queues one per ghost, the placeable byte `+0x330` going to record
`+0x144`, the ghost's tile bytes `+0x2a0` and heights `+0x44` copied beside it) is drawn by
`FUN_0050a4a1`, which outlines each footprint tile's edges as lines in `00912cb8` = (0, 1, 0),
green, set by static initializer 00509bb5, and redraws the edges of every tile whose own
placeable byte is clear in `00912ca8` = (1, 0, 0), red (00509be5). So allowed placement is
green and refused is red, which are the port's `GHOST_CLEAR` and `GHOST_BLOCKED`, and the model
itself is not tinted by the flag: the flag only picks a depth pass for it (`FUN_0050a4a1`'s
`+0x144 == 0` branch) **[likely]**. The gate's ghosts show only on a marked piece, where
the flag is set, so they are always outlined green. Tests `tests::the_ghost_covers_the_footprint_the_placement_uses`,
`tests::the_ghost_stands_as_the_class_model_and_a_wall_shows_a_ghost_a_tile`.

### 3.6 Walls and gates

`StartPlacement_0058c025` reads the class's tech (`class+0x4e0`) first: a wall tech (kind 6,
`dbtechtree` `kind`) sets `+0x13d`, keeps the tech's id at `+0x34` and starts the wall builder
at `+0x1c`; else a gate class (`class+0x4b4` 25) sets `+0x13e`, keeps the class at `+0x40` and
starts the gate builder at `+0x3c` **[sure, from the disassembly; the note said the reverse
before]**. The wall builder (`EEUIBuildWall::Update` 0063fe56) takes a first click as the wall's
start (state 1) and each click after as its end, queues the segment (`EESEUnit::PlaceWall`
0058b97f, `EESEAPlaceWall::Place` 0059a050) and starts the next segment there; a right click
ends it. `EESEAPlaceWall::Execute` (00599f78) calls `EEBuildWall` (00629ddb) for each segment
with the tech's class, the owner, finished pieces (foundation 0) and the placement test
unchecked (the arguments read from the disassembly at 00599ff0) **[sure]**.

`EEBuildWall` (`game::wall_lines`):

1. The tiles (`ListTilesOnLine_0063580c`): one for a click on the same tile; else the thin line
   with both ends (`RasterizeTileLine_0063379d`), the middle of three tiles dropped where the far
   one lies one up in both x and y from the near one, walking back from the end
   (`EEDropDiagonalCorners` 0062f9e9; only that diagonal), then repeats (`EEDropRepeatedTiles`
   00637a43).
2. The join (`FUN_00631d51`, from the disassembly): a line of two or more takes before it the
   player's pieces of the class beyond its start, stepping away from its second tile while a
   piece stands (`EEExtendWall` 00635753, each inserted at the front, so nearest last), and after
   it the pieces beyond its end. A single tile looks at the ring round it, corners first, a
   corner between two walls left out (`EEGetCornerTiles` 00631425 with 0, so `EEGetRingCorners`
   00631236 asks `BothTilesHoldWalls_006310f1`; its second corner's quirk as in `World::ring`), for
   every unit of the player's of the class (`CollectPlayerUnitsOfClassOnTiles` 00636582): with
   one, the line is that piece's extension, the piece and the tile; with two, the second piece
   and its extension follow; else the tile alone.
3. The shapes (`FUN_00636cdc`): every tile starts as 0, a post. Each tile after the first is
   compared with the one before; the step's way is 2 along y, 4 along x, 3 diagonal with both
   differences of one sign, 1 the other diagonal. When the way is the one of the step before,
   the tile between the two steps is shaped: level (the two tiles' lowest corners, `RTSTile+0x10`,
   within 0.4) and not a slope (two raised corners, `CountRaisedCorners`) gives straight 2 along
   y, 1 along x, 4 and 3 on the diagonals (a tile with one raised corner along an axis stays a
   post); a step up or down onto a slope gives the step shapes 5 to 8 along the axes and 9 to 12
   on the diagonals by the sign of the step and the tile's corner heights; anything else a post.
   So the ends and every turn are posts. The first comparison starts from tile (0, 0) with
   height 0, which never shapes anything.
4. For each tile: where `CanPlaceBuilding_00638d2a` (unchecked) lets the player build, a piece
   is made at the tile's centre (`CreateUnitAtTile`, slot 12), given full hit points and finished
   (`SetConstructionFinished_005eff65(1, 0, 1)`), and shaped (`EEShapeWall` 00638628:
   `WallPieceAndYaw_0063842b`'s graphic, 11 for a post, 9 straight, 10 diagonal, 6 a step, 3 a
   diagonal step, and its yaw from the jump table, some shapes keeping the turn the piece has);
   else the player's standing piece of the class on the tile (`FindPlayerUnitOfClassOnTile`
   006364f6) is reshaped, and kept for step 5 when it has hit points, is a wall but no gate, and
   is not a post.
5. Junctions (`FUN_0062e73b`): a kept piece with more than two neighbours becomes a post, graphic
   11, with no turn. The neighbours are the eight tiles round it (the unsigned loops skipping
   column and row 0), each counting one for every entry of its list when the newest entry is a
   wall of the player's with hit points, and nothing otherwise: the walk at 0062e7c4 to 0062e7ea
   never loads the next unit (it is loaded once, at 0062e7c1), so a soldier or a patrol point come
   after the wall hides it **[sure, disassembly and NeoEE's run of powers 901]**; plus each tile a
   piece was placed on, on its own column or the next and its own row or the next, counted again.
   A placed tile one column or row *before* the piece is not counted: the differences are loaded
   as 64-bit integers with a zero high half (0062e831 to 0062e849), so −1 is 4,294,967,295. A
   piece laid in play is not on its tile's list until the tick's end, so there nothing else
   counts it. The look matters to the game: a citizen building the piece turns to its model's tag
   point (005f0b9c), which moves with the piece's turn, and walks off from that heading (NeoEE,
   `powers` 908: piece 0200002e wrong at 4,155, the citizen's first step at 4,190, the checksum at
   4,234); and a post's wider model stops a passing arrow (`powers` 901, tick 6,098).

The gate builder (`EEUIBuildGate::Update` 0063fbf4) takes the owner's marked wall piece under
the mouse with its orientation (`FUN_00603069`, the marks `FUN_0060331e` makes) and queues
`EESEAPlaceGate` (00598f3d); its `Execute` (00598e97) builds the gate (`FUN_006022e3`,
`notes/actions.md` 7.1) and restarts placement.

The port (`crates/app/src/editor/walls.rs`): the unit list arms a wall or gate class with its
builder (`placing::Builder`); a wall draws from click to click on the world under the editor
(`World::build_wall`) and writes each new piece as a fresh entry with the id the world gave it,
each reshaped piece patched in place (`scenario::fresh::reshape`: animation, frame, turn); a gate
(`World::mark_gate_pieces` for the gate tech's wall, `World::gate_mark_at`, `World::build_gate`) deletes the five pieces and writes the parts with
their links and actions (`FreshComplex::chain`, `action`). Test
`walls::tests::a_wall_and_a_gate_are_placed_and_saved`. The gate's ghosts are drawn (3.5); the port marks the
pieces at each click rather than once when the builder starts **[simplified]**.

### 3.7 Moving a unit

`EESEUnit::UpdateMouse` (0058c4f1): a double click (250 ms, the input system's) on a unit picks it
up. `PickUp_005977a3` takes the unit and every unit chained after it (`+0x1d0`), sets each off the
map and shows its ghost. While one is held a left press asks `FUN_00597826`, which lets the move
go only if every ghost is placeable; `EESEAMoveUnit::Execute` (00597472) then puts each down: on
its footprint's corner or the tile, at the tile's height (a helicopter at its flight height,
`class+0x418`), standing level or pitched to the ground's climb (`class+0x5f3`) at its own yaw, or
aboard the carrier under the pointer, which joins the selection; the ground is levelled under a
building. Escape or a right click runs `Cancel` (00597a17), which **deletes** the held units. A
gate is not held: it is killed and its placement started again **[sure]**.

The port (`editor/moving.rs`, `scenario::put_down`) leaves the unit on the map until it is put
down, testing the place on the scenario without it, so giving a move up leaves the unit where it
stood **[port: no unit is lost by a cancelled move]**. The Move button picks up the first chosen
unit **[port]**. A gate double clicked (unit class 25) is deleted and its class armed for its owner.
The ground is levelled in the map the scenario saves, under a building moved or newly placed
(`ground::level_ground`, `notes/world.md` 5.1). Tests
`moving::tests::a_building_levels_the_ground_it_is_put_on`,
`moving::tests::a_unit_moves_only_where_its_ghost_is_placeable`,
`a_double_click_picks_a_unit_up`, `scenario::board::tests::a_unit_is_put_down_aboard_and_on_the_ground`.

### 3.8 Undo

The toolbar's Undo and Redo queue `EEUIFSEUndo`'s action, whose `Execute` pops the interface's
undo queue. Nothing in the editor is ever on it: `EEUserInterface::ProcessActions` (006608d7)
keeps only an action whose byte `+8` is set, and the constructor of every editor action clears it
(delete, move, place unit, wall and gate, paint elevation, mountains, blank and random map); the
actions' undo slots are empty functions (0056278e, 005248d4) **[sure]**. So the original's two
buttons do nothing. The queue would hold 100 actions: past that the oldest is dropped (the `100 <`
of 006608d7) **[sure]**. The port's undo is its own: a whole scenario a stroke or action, which brings
back a deleted unit with its chained parts and its occupants (test
`tests::undo_brings_back_a_deleted_unit_with_its_chain_and_occupants`) **[port]**. It keeps 100
states too. A state is the map's chunk (about 51 bytes a tile: 3.3 MB for 256 tiles a side, 53 MB
for 1,024) and the file's copy of it, the players and the triggers, so a hundred whole copies
would be 670 MB and 10.7 GB; each chunk is kept in blocks of 4 KB, shared with the state before
where they are the same (`editor/history.rs`), so a stroke costs its own rows. The oldest states
also go when what the states hold of their own passes 512 MB, which takes many new maps in a row
**[port]**.

## 4. The ground: terrain, colours and cliffs

### 4.1 The terrain brush

`EEUIFSETerrainPaint` (0059b234) gives the `EESEAPaintTerrain` it builds the type list's
terrain and a colour: the colour list's chosen terrain type (`EESEUITerrainColorLB`, the
types whose `show_in_editor` is set, in table order, filled by `EEUIFSETerrain` 0059b710), or,
when the colour list has no choice, the terrain's own type (terrain `+0x68`) **[sure]**. The
port's colour list (1) always has a choice, since choosing a terrain chooses its own type.

`EESEAPaintTerrain::Execute` (00598ca8), for each queued rectangle `{left, top, right,
bottom}` **[sure]**:

1. Unless the terrain only places objects (`objects_only`, terrain `+0x87`: the forests and
   ambient brushes), `FUN_00512c6a` walks rows `top` down to `bottom`, columns `left` to
   `right`; each tile on the map takes the terrain (`EEMap::SetTileTerrain_00513941`, the mesh
   tile record's byte 2 only, the water byte kept) and the terrain's class through the tile's
   slot 5 (`ComputeTileClass`, the depth rule winning). Then the colour pass (4.2) over the
   rectangle with the colour's type.
2. Terrain objects are scattered (`ScatterTerrainObjects_00598b7a`, section 6.2).
3. The cliff painter (`PaintCliffs_00512fb0`) over tiles `left − 2..right + 3` by
   `bottom − 2..top + 3`, exclusive.
4. The minimap is redrawn over the rectangle.

While the button is down `EEUIFSEPaint::MouseMove` (0059400b) paints a rectangle at each point
from the last tile to the new one: `GE2DPoint::InterpolateTo` (the engine's 10025325) with a step
of 1, so the points stand one tile apart along the line, each coordinate truncated, and a diagonal
passes the tiles a Bresenham line would skip or repeat. The rectangles are executed from the last
back to the first (`Editing::line`) **[sure]**. A stroke may start or pass off the map; back on it,
the port goes on from the tile it came in at, not from the last point outside **[simplified]**.

### 4.2 The colour pass (`FUN_00512dfb`)

Over tiles `left..=right` by rows `top` down to `bottom` (signed loops), for each tile on the
map, four corners in the order `(x, y + 1)`, `(x + 1, y + 1)`, `(x, y)`, `(x + 1, y)`, each
given `GETerrainMesh::SetColorSet` with the type's colour set when its height is at least
`−scale` (`−(+0x1816d8)`, `fcompp`/`ja`), which stores the set's entry the mesh's colour noise
picks (`notes/rendering.md` 8.2.1) as the vertex's colour byte **[sure]**. Not every corner is
visited: in the bottom row only the upper two, and at its left end only `(x + 1, y + 1)`; in the
left column above it only the right two. So the pass colours exactly the vertices whose four
tiles lie in the rectangle (`left + 1..=right + 1` by `bottom + 1..=top + 1`), some twice
**[sure, from the assembly at 00512e53]**. The port is `scenario::mesh::Mesh::colour_rectangle`.

`FUN_00512d13` (a tile repainted, as the de-cliffer does) runs the tile's slot 5, sets the
terrain of the tiles `x − 1..=x` by `y − 1..=y` and colours over those four tiles, which is the
tile's own four corners. The cliff painter colours the same way around each face it finds,
with the type of the cliff set's first terrain (`rts_engine::cliffs::paint_noting` reports the
faces).

### 4.3 After an elevation dab

`EESEAPaintElevation::Execute` (00598165), for each rectangle, after the brush
(`FUN_00518cb8`, `world.md` 1.7) has widened it to the tiles it changed `{left, top, right,
bottom}`: the de-cliffer over tiles `left..right + 1` by `bottom..top + 1`, then the cliff painter
over `left − 2..right + 3` by `bottom − 2..top + 3`, then the minimap **[sure]**.

The de-cliffer (`EEMap::RemoveShallowCliffs_0051357b`), columns outer: a tile on the map whose
class is 9 and whose four corners span less than `f32(1.5 × scale)` (the stored product, no
allowance, unlike the painter's `1.5 × scale − 0.0001`) is repainted with the map's default
terrain (`+0x181734`) through `FUN_00512d13` and given its class **[sure]**
(`rts_engine::cliffs::decliff`). Both loops compare unsigned (`jae`), as do the painter's, so
a rectangle whose start is below zero is skipped whole: near the map's low edges the passes do
nothing **[sure]**.

The tiles around each vertex the brush moves take their terrain's class again
(`EEMap::virtual_5`); the port reclassifies the changed rectangle grown by one **[simplified]**.

### 4.4 The elevation tab's three brushes

`EEUIFSEElevation` (constructor 00590734) builds three radio buttons: **Paint Hills** (control
0x96, string 0x7701, checked at the start), **Paint Cliffs** (0x97, 0x7702) and **Paint Cliff
Paths** (0xa0, 0x7703) **[sure]**. `EESEAPaintElevation::Execute` (00598165) reads 0x96 and
0x97 only, so Paint Cliff Paths is "neither" (`world.md` 1.7's table) **[sure]**:

- Hills: a plateau at `level · s/2`, rings of slope `s`.
- Cliffs: a plateau at `level · 2s`, rings of slope `4s` after a gentler first ring or two;
  levels below zero sink it under the sea (the port called this mode "water"). It has a slider
  of its own (0xa2, 0 to 16), the level 10 less its place, so -6 to 10, and the box shows four
  times that, the hills' -24 to 40 (`CreateAction` 0059428d) **[sure]**.
- Cliff Paths: no height set (`set` 0, so `RTSMap::PaintElevation` 00518cb8 writes no first
  vertex); each vertex of the rectangle but its top left corner is clamped within `s` of the
  neighbours the pass visited before it (the left, upper left, upper and upper right ones, as
  `world.md` 1.7 lists them), then the rings are clamped within `4s`. A path cut through a cliff
  with it slopes down from the top left of the brush. A flat map is left as it was.

The port is `scenario::elevation::Mode::{Land, Water, Paths}`, with `cargo scenario elevate`'s
`water` and `paths`.

**The right button [sure].** The press (`EEUIFSEPaintElevation::MouseRButtonDown` 0059474e) keeps
the ground point, its tile, the tile's hill level (its height by twice the root of six, rounded
down) and the brush's radius, and an upright plane through the point with the normal (1, -1, 0).
Each move (0059449f) meets the pointer's ray with that plane; the height there, less the point's
and plus the level kept times half the hill step, gives a level, hills' by 4.899 and cliffs' by
1.2247 to a unit of height, and the brush is queued at the tile with it, unless it equals the
vertex's height by 2.449 (for both brushes) or is outside -24 to 40 (a cliff's counted four
times). Paint Cliff Paths pulls nothing. With key 0x39 held **[likely: the space bar's scan
code]** the left button takes its level from the ground under the pointer, always in hill levels
(`CreateAction` 0059428d). `PaintArea` (00598362) queues a square only when a vertex of it differs
from the level read as a height, an original slip that leaves alone only level 0 over ground at
0. The port is `editor/right_button.rs`, `Editing::level_at` and `Editing::paints`.

The tab's two captions over the level slider are labels 0x98 and 0x99, strings 0x4e32
("Raise/Lower") and 0x4e33 ("Terrain"), one under the other at x 280; the slider (0x9d, built
by `FUN_0059113d`) stands upright under them at x 297, its highest level at the top, over the
level's box (0x9f), and its thumb follows the mouse while held (the slider's own handling; the
port's `panel::drag_level` gives the level at the pointer's y, held to the range, whatever its x).
Paint Cliff Paths shows no slider (`EEUIEElevationTool::ProcessEvent` 00590605) **[sure]**. `FUN_005910cf` runs on the mouse's position and, when the point is
on the map, enables the brush's rectangle (`+0x2c` of the brush at `+0x244`) and sets it at the
tile (`FUN_0059051e`): the port draws that rectangle, the `2r + 1` square the brush would paint,
as an outline under the mouse (`tools::brush_outline`, `editor::find_brush_preview`). The
strings were read from `Language.dll` (the blocks of 16 strings by id).

**Colour bytes [sure].** Every height the brush writes (the set and each clamp that changes a
vertex, `ClampVertexStep` 00518090) recolours the vertex through `EEMap::UpdateVertexColor`
(0051183b, the map's slot 5) when the new height is below 0, or when the old one was below 0 and
the new one is not. A wet vertex takes the water's colour set by depth (`SetWaterColorSet`
1003c45a, `rendering.md` 8.2.1); a dry one the colour set of its terrain's type at the entry the
noise picks (`SetColorSet`), the terrain of tile `(x − 1, y − 1)`, or of `(x, y)` when that is off
the mesh. A vertex whose own tile `(x, y)` is off the mesh first steps back along the map's edge:
both coordinates past the width (`+0x1816f8`, the chunk's first side) to `(x − 1, y − 1)`; `x` past
the height (`+0x1816f4`) with `y` within the width to `(x − 1, y)`; `y` past the height with `x`
within the width to `(x, y − 1)` (signed compares). A dry vertex that stays dry keeps its byte.
The port is `scenario::elevation::paint_shaded`, whose caller (`scene::World::elevate`) picks
the byte from the terrain tables and the mesh's noise. The tiles' classes `UpdateVertexColor`
also recomputes are the editor's simplified pass (4.3).

### 4.5 Classes the file does not keep

Tile classes are runtime state: the cliff painter makes faces (class 9) of tiles it does not
paint (its second pass), and paints cliff terrain on tiles it does not make faces, and the
de-cliffer tests the class. A scenario opened in the editor is restored as the game restores
any map (`EEMap::Restore` 0051241d: cliff-painted tiles repainted with the default terrain, the
painter over the whole map, colouring around each face), so the editor's map, and what it
saves, is that restored map with the edits on it. The port keeps the classes beside the map
chunk (`crates/app/src/editor/ground.rs`, `Editing::classes`, kept with undo) and applies them
when it builds the map for an edit (`scene::World::edit_map`).

## 5. The triggers tab's player combo box

`EESETSUICBPlayer` (constructor 00586c88) is the combo box every trigger form uses for a player
spec. `FillList` (00586dde) appends one line for each bit of the mask at `+0xe0` in bit order:
World (0x717a, bit 1), Any Human (0x717b), Any Computer (0x717c), All Human (0x717d), All
Computer (0x717e), Any Player (0x717f), Any Exclude World (0x7180), then with bit 0x80 "Player
%d" (0x7181) for players 1 to the count at `+0xe4` **[sure]**. `GetSelectedPlayer` (00586d28)
and `SetSelectedPlayer` (00586d87) map a line to the spec its bit's position gives, and player
`p`'s line to spec `6 + p`, so a spec is the same number whatever the mask offers **[sure]**.
`ResolveTriggerPlayerSpec_005a23f6` reads them so: 1 and 2 draw one human or computer player at
random, 3 and 4 take every one, 5 draws any player and 6 any but the world **[sure]**.

Each form sets the mask before filling the list (`ShowControls`, read from each): the
conditions' Diplomacy, PlayerResearch and PlayerResource forms 0xde for both players; the
effects' PlayerDiplomacy 0x99 (both), PlayerResource and PlayerTechnology 0x98, PlayerView,
PlayerCivPoint and MiniMapFlare 0x88, Player 0x80, AI 0x94, MediaSendDialog and
MediaSendMessage 0x8a, SetObjectOwner 0xe7; the object page (`PopulateControls` 00581aad) 0xe7,
0xc6 and 0x82 for its three, the count the scenario's players (`FUN_005660de`) **[sure]**. The
port's form words each spec as the combo box does (`trigger_form::player_spec`) and steps only
through the specs its form's mask offers (`player_mask`, `step_spec`) **[likely: which player
effect kinds share the Player form, and that the object page's owner is its 0xe7 box]**; it
offers players up to 16 rather than the scenario's count **[simplified]**.

**The screen's rectangles [sure, read from `EESETriggerScreen::EESETriggerScreen` 0056b75e].**
The five page buttons lie at y 290 to 309 across x 4 to 303, the list of the page's records at
(4, 312) to (303, 416), New, Duplicate and Delete at y 418 to 437, and the page's form below y
448, so the screen sits over the lower map and the panel, and the map above stays in view for
choosing units and areas. The port keeps those rectangles (`trigger_form::PAGES_TOP`, `LIST_AT`,
`NEW_TOP`): the tab no longer covers the map (`Tab::covers`, `Tab::top`), the rows are 17 high (six
show), the scroll and priority buttons stand beside the list, a form's fields run in three columns
and a trigger's If and Then side by side (three references each). The form starts at y 448, as the
original's does. The original's tab buttons are 31 square (`_DAT_0082f880`) and 44 apart
(`_DAT_0082eb08`) along y 567 (`CreateTabGroup`'s `FUN_0058e79a` through `FUN_00591225`,
`0x440dc000`), at the screen's foot, so no tab row sits above the pages; the port's was a
20-high row along the panel's top, which pushed every page 18 down. It now draws its tab buttons
at the original's rectangles, captioned with the first letters of the name (`panel::TAB_TOP`,
`TAB_SIZE`, `TAB_PITCH`, `PAGE_TOP`) **[sure for the rectangles]**.
Test `tests::the_trigger_screen_keeps_the_originals_rectangles`.

### 5.0 Units chosen on the map for an object

The trigger screen's map command (`EESEUICTriggerSelectUnits`, made by the screen's constructor
with two callbacks, vtables 0082ed64 and 0082ed50) turns a click into the editor's click action
(slot 3 at 005973b4) and a drag into its lasso (slot 3 at 005972b9: `SelectUnits` 005971b6,
queued), so units are chosen on the map into the editor's selection (3.1) while the triggers
show **[sure, from the disassembly]**. The object page then takes them (`FUN_0058281d`, with its
units check box `+0x3c` set): its list (`+0x48`) is refilled with each chosen unit's class name
and the units' ids are collected; a name that starts with `<` (a default) becomes the first
unit's class name and its number, the id modulo 1000 (`%d`), with `+` (`DAT_008adb9c`) when more
than one is chosen **[sure for the name; likely that the ids become the object's frozen units]**.
A double press (005871b2) takes every unit of the pointer's unit's class and owner in view.
The page has no button for it: with Select On Map chosen and the object page shown, the map above
the form takes clicks, boxes and double presses, each changes the object's units and its default
name at once (0058156a, 0058158b), and loading a page puts its object's units back into the
selection (005822ec); every other page has none chosen (00581960) **[sure]**. The port does the
same (`Editing::use_selection`, `choose_alike`). Test
`tests::the_trigger_screen_chooses_units_on_the_map`.

The area page draws on the map the same way (`EESETSArea::HandleMouse` 0056dccf): a press starts a
rectangle at the tile under the mouse, its far corner follows the mouse, the map moving under it
too (0056d792), and the release sets it; a kind that takes a tile takes the one where the button
goes up. The page highlights the area it shows (0056da64) **[sure]**. Test
`tests::the_area_page_draws_its_area_on_the_map`.

`FUN_0058281d` is the object page's default-name builder, called last by `UpdateControlsFromData`
(005822ec) and read in full, its literals taken from `Empire Earth.exe`: a name opening with `<`
is rebuilt as `<` body `>` (`DAT_008ac900`, `DAT_008ac8fc`). With the Selected Units box on
(frozen byte `+0x80`) the body is string 0x32c9 (`<NONE>`) when none is chosen, else the first
unit's class name and its id modulo 1000, and `+` after them when more than one is chosen. Off,
it is `#:` (`DAT_008adb98`) and the parent's name when the Subset Of combo (`+0x94`) is set, else
the unit type combo's (`+0x7c`) line, else the class combo's (`+0x70`) line, else the owner
combo's (`+0x68`) text, a space and string 0x5033; a Dynamic box (`+0x60`, byte `+0x81`) adds `*`.
`editor::object_name` builds it; the port renames after each field press and after Selected
Units, and the object's Exists condition with it (`EESMObject::SetName`). A new object is
frozen with none chosen, so its default name reads `<<NONE>>` once built **[sure from the code]**.
Tests `object_name::tests`, `tests::an_objects_default_name_follows_its_record` and
`tests::selected_units_become_an_objects_units`.

The page's list box (`+0x48`, from y 306 to 437, seven lines, filled by `FillSelectedUnitList`, 0058281d, when the check box `+0x3c`
is on) takes one line per chosen unit, the class's string `+0x560`, and the ids become the
object's units (`object_name::selected_unit_lines`, drawn by `trigger_form::selected_units_list`
through `view::controls::ListBox`, scroll buttons at its right and the wheel) **[sure]**. The check box's caption is string 0x7664 "Select
On Map".

**The object page's combos [sure, read from `EESETSObject::EESETSObject` 0057ed81, `PopulateControls`
00581aad, `UpdateControlsFromData` 005822ec and `UpdateDataFromControls` 00581e3b; strings from
`Language.dll`].** The class combo (`+0x70`, the object's `+0x2c`) is not the trigger manager's
table: the constructor fills it with the 0x71 families, strings 0x7d01 to 0x7d71 ("Any Family",
"Epoch 1" to "Epoch 14", "NoFamily", "Resource", ..., the "RPS" kinds), then each unit set
(`EEUnitSetManager`, the global at 00917570, filled from `dbunitset`) that exists and whose
byte `+0x39` (the record's `+0xb4`) is 1 as string 0x7711 `"Set: %s"` with the set's name
(`+0x20`, its `UString`'s text). A family's line is its own number; a set's value is `0x71` plus
the set's position, which `UpdateDataFromControls` writes and `UpdateControlsFromData` takes
away; an unknown value falls back to line 0 (`combos::filter_lines`, `filter_sets`). The
default name's class term is that line, unless it is line 0. The trigger manager's table at `+0x128`
(name `+8`, id `+0x64`, `FUN_005a3187`, with "[id]" before each name when `+0x236` is set) is
the **Subset Of** combo's (`+0x94`) list of objects, which the port's reference stepper
shows. The goal type combo (`+0xc4`, stored at `+0x5c`) lists, for every id from 0 to 0x3e81
that passes the loop's comparisons (1000, 1002, 1003, 1006, 1008, 1009, 1012, 1013, 1017, 2001,
2004, 2011, 2017, 2021, 4002, 4004, 4012, 4026, 5000, 6001, 6002, 10003, 15000 and 15001 among
the registered ones), the name of the entry the global map at 00941858 holds for it. That map is
the unit AI's action table by id (`RegisterAction` 00618e11 inserts every action into it and into
the name map at 00941868), so the goal is a unit's **state**: the check box's caption (string
0x766e) is "Has State", and `UpdateDataFromControls` looks the chosen name up in the name map and
stores its id (`combos::goal_lines`, `goal_listed`). The check boxes are, with their strings:
"In Area" 0x766c (`+0x80`, area `+0x84`), the proximity box (`+0x88`; its combo `+0x8c` lists
"LOS", "Range" and "Near", strings 0x7149 to 0x714b, stored at `+0x40`, and `+0x90` picks the
object at `+0x44`), "Has Attribute" 0x7670 (`+0x98`; the combo `+0x9c` lists strings 0x71ac to
0x71f6, 75 attributes, stored at `+0x4c`, then the "Min" and "Max" edit boxes at `+0x50` and
`+0x54`, swapped when out of order, and a check box at `+0x82`), "Visible By" 0x766d (`+0xb8`,
players `+0x58`, mask 0xc6), "Has State" 0x766e (`+0xc0`, goal type `+0x5c`) and "Selected By"
0x766f (`+0xc8`, players `+0x60`, mask 0x82); `FUN_00582c2a` enables each box's controls with it.
The port's earlier "Test Relation" and "Goal Of" rows had the wrong captions and tied the
`+0x60` players to the goal box; they are now the "Visible By", "Has State" and "Selected By"
rows. The page is one screen of fixed rectangles (5.0.1), which the port now draws whole. The proximity box's caption and the flag's are read now: the constructor (0057ed81) makes the proximity check box (`param_1[0x22]`, `+0x88`) with the empty global 008cf49c (bss) as its caption, so it has none; its mode combo (`[0x23]`) and object combo (`[0x24]`) and the attribute combo (`[0x27]`) have none; the Min and Max edit boxes (`[0x29]`, `[0x2b]`) are labelled by strings 0x7669 "Min" and 0x766a "Max" (`[0x28]`, `[0x2a]`, the same strings label the count's edit boxes); and the flag's check box (`[0x2d]`) has no caption either, the label `[0x2c]` before it reading "%" (008adb74) **[sure for the captions]**. The port's captions follow (`Field::spec`), the "%" drawn beside the flag's box rather than before it **[port]**. Tests `combos::tests::the_goal_list_is_the_listed_actions_by_id`,
`the_class_filter_lists_the_families_then_the_unit_sets`,
`trigger_form::tests::the_object_tests_show_their_fields_while_on` and
`object_name::tests::the_selected_list_names_each_unit_by_its_class`.

### 5.0.1 The object and area pages' rectangles

**The object page [sure, read from `EESETSObject::EESETSObject` 0057ed81, the floats from
`Empire Earth.exe`: `_DAT_0082ed48` 199, `0082d3e0` 19, `0082d638` 99, `0082d86c` 74, `0082eb1c`
270, `0082eb18` 21, `0082e2bc` 79, `0082eb14` 269, `0082e2b8` 224, `0082eb10` 109, `0082d518`
149, `008254dc` 1, `00825784` 2, `00825ac4` 3; strings from `Language.dll`].** A rectangle is
stored bottom, left, right, top, and `+0x18`, `+0x1c`, `+0x20`, `+0x24` of a control read the
same, so a control below another lies at its `+0x18` plus a constant. Every page of the screen
has the Name label (0x7663) at (329, 290) and its edit box under it (329, 312, 249 wide,
0056b75e). The object page then makes two radio buttons (`PTR_00823da8` is `UIRadioButton`, ids
0x834 and 0x835, 199 by 19) "Select On Map" (0x7664) at (329, 336) and "Object Specification"
(0x7665) at (329, 356): the first is checked while the frozen byte (`+0x80`) is set
(`UpdateDataFromControls` 00581e3b stores `+0x3c`'s `+0x110`; `UpdateControlsFromData` 005822ec
checks `+0x3c` when the byte is set, else `+0x40`). A radio already chosen does nothing
(`UIRadioButton::Check` 10079670). The Min and Max labels (0x7669, 0x766a) lie at (329, 398) and
(429, 398), 74 wide, with edit boxes of five digits at (341, 413) and (441, 413), 50 wide; the
Dynamic check box (0x766b) at (379, 377), 99 by 19. The right column (x 589, 200 wide): the Owner
label (0x7666) at y 290 over its player combo box; then each label starts three below the box
above and each box one below its label: "Family" (0x503a, the class filter `+0x70`), "Class"
(0x7667, the unit type `+0x7c`) and "Use Object" (0x76a7, the parent `+0x94`). With Select On Map
the "Unit Selected List" label (0x7672) and the list box of the chosen units take that place
(589, 290). The tests below y 448, each a `UITriStateCheckBox` (`PTR_00823fd8`, vtable 0082eb38;
`SetCheckState` 1007dada takes 0, 1 or 2 and picks the clear, ticked or crossed pair of bitmaps,
`CycleCheck` 1007dca3 steps `(state + 1) % 3`, so the port's None, Is and Is Not stand for
those): In Area (4, 448, 99 wide) with its area combo (114, 448, 270 wide); the proximity box
(4, 484, 21 wide, no caption) with its mode combo (27, 484, 79) and object combo (114, 484, 269);
Has Attribute (4, 520, 109) over its attribute combo (4, 540, 224), the Min and Max labels at
(243, 520) and (293, 520), 44 wide, with edit boxes 44 wide under them, and the "%" label (343,
520, 19 square) over its check box (343, 540); Visible By (404, 448, 99) with its players combo
(508, 448, 150); Has State (404, 484) with the goal combo (508, 484, 149); Selected By (404, 520)
with its players combo (508, 520, 150) **[sure]**. The port draws the page whole at these
rectangles (`trigger_form::object_page`, test
`the_object_page_keeps_the_constructors_rectangles`), the tests as check boxes drawn clear,
ticked or crossed (`panel::Widget::CrossBox`), a clear test's controls as plain text, as the
original disables them (`FUN_00582c2a`) (test `the_object_tests_are_tri_state_check_boxes_and_the_frozen_radio_pair_is_one_choice`).
Captions follow the strings: the class filter is "Family", the unit type "Class", the parent
"Use Object" and the frozen box "Select On Map" (the port's earlier "Class", "Unit Type", "Subset
Of" and "Selected Units" were guesses). **The font and the boxes [sure].** Every page's font is the
screen's: `EESETriggerScreen` 0056b75e is made with `DAT_009197bc`, "gFontArial14" (`FindOrCreateFont`
of Arial, string 1 of `Language.dll`, size 14, at the table filled in part-028 near 0053785f), and a
label is that font's `+0x2c` less one high, an edit box that and six; `GEFont::GEFont` 1002711c takes
`+0x2c` from `GetTextMetricsA`'s `tmHeight` of `CreateFontA(-14)`. Arial at 14 pixels is 16 high under
GDI (ascent 1854 and descent 434 of 2048 units, each rounded up: 13 and 3; the same rule gives the 13
that Arial at 11 pixels is known to be), so a label is 15 high and an edit box 22, which moves the
filters to y 306, 344, 382 and 420, the count boxes to y 415 and the units list to 306 **[sure: the
figures are Arial's own `OS/2` table, `usWinAscent` 1854 and `usWinDescent` 434 of 2048 units
(`hhea` agrees), read from `Arial.ttf`; GDI's `tmHeight` is each scaled and rounded up, 13 and 3
at 14 pixels (16) and 10 and 3 at 10 or 11 (13)]**. The name's edit box is made with the smaller
"gFontArial10" (13 high by the same rule), so it is 18 high. A combo box or check box has the
rectangle its constructor gives it (19 high, `_DAT_0082d3e0`), and the wrapper the trigger page's
combos use (`FUN_005859ff`) builds the rectangle itself from a point: the y plus 19 and the width less
one **[sure]**. The attribute row's Min and Max labels are 19 high, so their edit boxes stand at y 540,
a pixel under their feet, 44 by 19 (the port had 534 **[fixed]**). **The radio group [sure, read from
`FUN_0058196e` (called by `FUN_00582ce9`, after `FUN_00582247` hid every control of the page)]**: the byte
`+0xdc` (the frozen byte) clear, Object Specification, shows the Owner, Family, Class and Use Object
labels and combo boxes (`+0x64`, `+0x68`, `+0x6c`, `+0x70`, `+0x74`, `+0x78`, `+0x7c`, `+0x94`), the
Min and Max labels and edit boxes (`+0x50` to `+0x5c`) and Dynamic (`+0x60`) and hides the units list
and its label (`+0x48`, `+0x44`); set, Select On Map, it does the opposite, so the counts and Dynamic
are Object Specification's alone (test `the_radio_group_shows_its_own_controls`).

**The area page [sure, read from `EESETSArea::EESETSArea` 0056d39a].** Besides the name, a combo
box (id 0x898) of the three kinds, strings 0x77ec "Select Rectangular Area", 0x77ed "Select
Continent Tile" and 0x77ee "Select Town Tile", at (329, 336) to (578, 354), and at (329, 412) to
(578, 431) a label (0x7676 "No Area Selected") or a button (0x7675 "Center Camera On Area"). The
corners are not fields: a click or drag on the map sets them. The port draws these at the
rectangles (`trigger_form::area_page`, test `the_area_page_keeps_the_constructors_rectangles`),
the area itself being drawn on the map (5.0).
The button's listener (vtable 0082df30, slot 1 `FUN_005601c5`) asks the page for the point
(`FUN_0056d9f3`: a point area's anchor `+0x1c`, `+0x20`, a rectangle's centre `PTR_00823264`) and looks
at that tile (`FUN_00401f3e`: the tile's middle, `+ _DAT_00824ad0` 0.5, at its cell's height) **[sure]**.
The port moves the editor's camera to the middle of the rectangle's centre tile, 0.4 over its ground
(`Press::CenterCamera`, `Editing::area_center`, `area_page::center_of`; test
`area_page::tests::the_camera_button_looks_at_the_areas_centre_tile`) **[likely for the centre being the
mean of the corners]**.

### 5.0.1a The trigger, condition and effect pages

**The trigger page [sure, read from `EESETSTrigger::EESETSTrigger` 00583705, `UpdateControlsFromData`
0058654f, `UpdateDataFromControls` 005861df, `RemoveEntry` 00586a33, `ChangeOperator` 00586437,
`ShowOperator` 00586adf and `ShowControls` 00586b5e; floats from `Empire Earth.exe`, strings from
`Language.dll`].** The page shows **two conditions and two effects at a time**, side by side, and
scrolls them by one: the shown indexes are `+0xa4` and `+0xa8`, the left arrow shows while the first
is not 0, the right while it is below the count less two, and an index that reaches the count less
one goes back to 0. The arrows are buttons 19 square (ids 0x9dc to 0x9df, handled by `FUN_0056037b`)
at (3, 473) and (636, 473) for the conditions and (3, 521) and (636, 521) for the effects. The row of
conditions is y 496 and the effects' y 543; the second entry lies 308 to the right. A condition: a
"not" check box (0x9cc, 0x9cd, 21 by 19) at x 56, a combo box (200 wide less a pixel, 19 high) at
x 92 and an operator combo box 54 wide at x 294 with the lines "End", "And" and "Or" (strings 0x76bd,
0x76b6, 0x76b7; choosing one on the last entry makes the next). An effect: the delay's edit box (four
digits, ids 0x9d2 and 0x9d3, 44 wide) at x 45, then the combo box and operator as the condition's.
The headings: "not" (0x76b4) at (45, 473) and (353, 473), "Delay" (0x76b5) at (45, 521) and
(353, 521), and the entries' own, "Condition" and "Effect" (strings 0x765c and 0x765d) with the index
shown (`%s %d`, 0-based as the code formats it) at x 103 and 411, 199 wide; "If" (0x76b2) at (3, 496)
and "Then" (0x76b3) at (3, 543). Along y 448: the label "Trigger Statement" (0x76b8) at (0, 448),
149 wide, and four buttons 114 by 19 from x 180, 116 apart (ids 0x9d8 to 0x9db: remove the first and
the second shown condition, then effect), each captioned "Del" and the heading's text, the first of
each hidden while it is the only entry. At the right: "Trigger Is On" (0x76b9) at (329, 342);
"Conditions True For" (0x76ba) at (329, 367), ticked when the seconds are not 0, with the seconds'
edit box at (349, 389), 59 wide, and "seconds" (0x76ab) at (411, 389), both enabled with the box;
"Looping" (0x76bb) at (329, 418) and "Include In Cinematic" (0x7bd5, the byte `+0x5b`) at (583, 418),
249 wide, which the 800-wide screen cuts. The screen's constructor makes the "Description" label
(0x76a8) at (589, 290) and a multi-line edit box (0x963) at (589, 310), 219 wide and 97 high
(`_DAT_0082dc14`), shown only on this page. The port draws all of this (`trigger_form::trigger_page`,
tests `the_trigger_page_keeps_the_constructors_rectangles`,
`the_statement_shows_two_entries_a_side_at_the_constructors_rectangles`,
`the_arrows_scroll_a_statement_of_three_by_one` and `a_delay_typed_is_held_to_four_digits`); a
statement of the file with more than two entries scrolls.

**The statement's combo boxes [sure for what is cited].** `FUN_00586097` fills the condition boxes
with the scenario manager's conditions (`FUN_005a3246`) and the effect boxes with its effects
(`FUN_005a3599`), in the manager's order, so a box's line is the condition's or effect's own index,
which `UpdateDataFromControls` 005861df stores as it is (`FUN_005b9b98`), the built-in ones first.
Each box drops its list (`UIComboBox`), and so does the operator box, whose constructor lists only
And and Or (0x76b6, 0x76b7): `ShowOperator` 00586adf shows End (0x76bd) as the text of a link of 0,
selecting no line, and the box's line `i` stores the link `i + 1`. Choosing an operator (`ChangeOperator` 00586437, ids 0x9d0, 0x9d1,
0x9d6, 0x9d7) stores the link, **appends a zeroed reference when the entry is the last and the link
is not End** (`FUN_005b9bbe`, `FUN_005b9cbc`: condition or effect 0, no delay, not clear), and
after the second shown entry's operator (0x9d1, 0x9d7) turns the statement on by one (`*first + 1`,
whatever the link chosen) before `UpdateControlsFromData` holds the first shown within the entries.
`RemoveEntry` 00586a33 (ids 0x9d8 to 0x9db) removes the first or second shown entry (`FUN_005b92c2`,
`FUN_005b9339`: the last left ends the statement) and, when the entries left are one past the first
shown and it is not 0, turns the statement back by one. The port opens the lists as the other
forms' combo boxes do (`trigger_form::open_lines`, `Press::OpenReference`, `Change::Set` and
`SetLink`; tests `a_statement_combo_box_opens_its_list_and_a_choice_sets_the_entry`,
`the_second_operator_chosen_scrolls_the_statement_on` and
`removing_the_last_entry_scrolls_the_statement_back`); a new entry's condition is 0, not the first
of the pool as the port's earlier add button made it. The debug prefix the manager adds to each
name while its byte `+0x236` is set is not drawn **[port]**.

**The condition and effect pages [sure, read from 0056ea99 and 00572a2a].** Each makes a label,
"Type Of Condition" (0x7682) or "Type Of Effect" (0x7690), at (329, 336) to (528, 355) and under it,
4 below, a combo box of the six kinds, 199 by 19, at (329, 359); everything else is a sub-screen's
own (`EESETSCT*`, `EESETSET*`), laid out below y 448 by its `ShowControls`. The port draws the label
and the combo box there, with the name at (329, 290) and (329, 312) (`trigger_form::type_page`, test
`a_condition_page_draws_its_name_and_type_at_the_constructors_rectangles`); the sub-screens' fields
stand at their `ShowControls` rectangles too (5.0.3), each label at the alignment its form gives it
(left unless `ShowControls` sets 1, the middle, or 2, the right).

### 5.0.2 Sliders

`ShowAttributeRanges` (0057d409) and the Set AI Attribute effect's `ShowControls` (0057cd55) lay out
the three groups; the start cinematic's speed is a slider of 0 to 29 too (`ShowControls` 00575e77).
**[sure, read from the three]** The attribute label "Attribute" (0x7695) lies at (405, 473) to
(605, 493) over its combo box at (405, 498). Each group is a column 125 wide, 20 high: a caption
(0x5059 "Set Int Value 1", 0x505a "Set Int Value 2", 0x505b "Set Float Value") at (x, 524) to
(x + 125, 544) with a 49 wide label after it (`_DAT_0082544c`) holding the range as `"%d:%d"`
(008ad9d0), the slider under it at (x, 545) to (x + 125, 565) and a 49 wide label after the
slider for the value, x being 10, 220 and 405; a group whose bounds are equal is hidden. The
attribute's help string goes to each control's `+0x8c`, the hover text, so it is no caption (the
port's "help" is that text, no longer drawn). The cinematic's "Game Speed" (0x7bd4) lies at (220, 473)
to (320, 493), its slider at (220, 498), 99 by 19 (`EESETSEffect::BuildControls` 00571b93 makes the `+0x98` slider so; the label's foot plus 5) and its
value label, 40 wide, 40 from the slider's left and 5 below its foot. The port draws each as a slider
control (`panel::Slider`): a press on the track goes to the position under it (`Press::Slide`,
`panel::hit`), the third group and the cinematic speed writing the record, the first two moving only
their thumb since the file keeps nothing of them (`ReadControls` 0057c8e6) (`trigger_form::slide`,
`Choice::ai_slider`; tests `the_ai_variables_groups_are_sliders_that_move_with_a_press` and
`type_page::tests::the_ai_variables_sliders_keep_the_constructors_rectangles`).

### 5.0.3 The condition sub-screens and the default names

**The condition sub-screens' controls [sure for the positions, read from `FUN_0056e14f`, which
makes the condition page's shared controls once, and from each sub-screen's `ShowControls`;
likely for the combo boxes' widths].** The page's controls are 149 by 19 labels (`_DAT_0082d518`),
59 wide edit boxes (`_DAT_0082dffc`), 290 wide combo boxes, 150 wide player combo boxes,
249 wide check boxes and 149 wide radio buttons; a `ShowControls` moves the ones it needs
(`+0x6c`, left and top), resizes some (`+0x70`, the rectangle stored bottom, left, right, top) and
sets a combo box's width by the number it passes (`PTR_00823320` is `UIComboBox::ChangeWidth` 10066226, which sets the right edge to the left plus the number, so the width is exactly the number **[sure]**: 125, 50, 150, 200, 250; a check box's `PTR_00823f80` is `UICheckBox::ChangeWidth` 100657b2, the same). The Player
Attribute form (`EESETSCTPlayerResource::ShowControls` 00571234) lies at (4, 448) (the heading,
300 by 20), the players' combo at (4, 478), "'s" (0x767e) at (156, 478), the attribute combo at
(168, 478), the comparison at (298, 478), the radio buttons "Use Amount" (0x7681) at (353, 478)
and "Use Player Attribute" (0x7680) at (353, 502), and, with the second, the other players'
combo at (507, 478) and the other attribute's at (507, 502), or the amount's edit box at (507,
478). The Diplomacy form (`EESETSCTDiplomacy::ShowControls` 0056f8f5): "Player" at (4, 476), the
players' combo at (4, 498), "Diplomacy Towards" at (164, 476), the other players' at (164, 498),
"is" at (316, 498) and the stance combo at (338, 498). The port draws both
(`trigger_form::sub_screens`, tests `the_player_attribute_form_keeps_show_controls_rectangles`,
`the_other_players_attribute_replaces_the_amount` and
`the_diplomacy_form_keeps_show_controls_rectangles`); the radio pair is one field, a press on the
chosen button doing nothing (`Press::Field(ComparePlayers, 0)`). **The other four conditions [sure, read from the four functions with the
same floats; strings from `Language.dll`].** *Game* (`EESETSCTGame::ShowControls` 0056fdc1): the
heading "Game Condition Details" (0x7689) at (4, 448); three check boxes 200 wide (the page's 249
wide ones, `UICheckBox::ChangeWidth(200)`), "Difficulty Level at" (0x768a) at (14, 478) (the
heading's left plus 10, its foot plus 10), "Elapsed Time is" (0x768b) 10 right of the first
combo's right edge, (224, 478), and "Hour is at least" (0x76bf) 10 right of the second, (434,
478). Under the first lies the difficulty's combo box, 200 wide, at (14, 500) (three below the
check box's foot), with Easy, Medium and Hard (0x73e1 to 0x73e3), so the port's difficulty is a
combo of three and no longer a number. Under the second, "Min" (0x7669) and "Max" (0x766a) labels
60 wide (`0082cb90`) by 20 at (264, 500) (40, `008278d8`, right of the check box's left edge) and
(334, 500), with the elapsed time's edit boxes under them at (264, 523) and (334, 523), 59
wide. Under the third, a slider of 0 to 23 (`UISlider::SetRange(0, 0x17)`) 99 wide
(`_DAT_0082d638`) and 19 high at (494, 500) (60 right of the check box's left edge) and a 20 by
20 label 2 after it showing the value (`"%2.0f"`, the handler `FUN_00570498`). The port draws
the slider as the AI variable's (`Press::Slide`, `slide`). *Player Research*
(`EESETSCTPlayerResearch::ShowControls` 005706b5): the heading "Player Condition Details"
(0x7683), the players' combo (mask 0xde, the page's player combo) at (4, 478), the label "Has
Researched" (0x7684) at (164, 478) to (364, 498), and the technology combo, 250 wide
(`ChangeWidth(0xfa)`) at (164, 508). *Trigger Attribute* (`EESETSCTTriggerAttribute::ShowControls`
00571903): the heading "Trigger Condition Attributes" (0x7677), the label "The Trigger" (0x7678)
at (14, 473) to (304, 493), the trigger combo, 290 wide (`ChangeWidth(0x122)`) at (14, 498) and,
10 right of its right edge, the check boxes "Is On" (0x7679) at (314, 498) and "Has Fired"
(0x767a) at (314, 527), 100 wide (`ChangeWidth(100)`). *Chat Message*
(`EESETSCTChatMessage::ShowControls` 0056f729): the heading "Chat" (0x76c6) and the message's
edit box at (14, 473) to (304, 493) (a filter on id 0x3f1); the form has no player combo, so
the port's players row is not drawn for it. Tests
`the_game_form_keeps_show_controls_rectangles`, `the_player_research_form_keeps_show_controls_rectangles`,
`the_trigger_attribute_form_keeps_show_controls_rectangles`, `the_chat_form_keeps_show_controls_rectangles`
and `the_game_form_writes_through_its_controls`. **The effects' forms [sure for the positions, read from the `ShowControls` and `FUN_00571b93`,
which makes the effect page's shared controls once; strings from `Language.dll`].** The page's
controls are 149 by 19 labels, 59 wide edit boxes (`_DAT_0082dffc`, ids 0x979), 249 wide check
boxes, 289 wide combo boxes, 290 wide trigger and object combo boxes and **175 wide player
combo boxes** (`0xaf`, ids 0x992 to 0x994; the conditions' are 150), and each form moves and
resizes the ones it needs (`UIComboBox::ChangeWidth` the width, as for the conditions). The
effect headings are the category's own words, "Player Effect" (0x769a) and "Trigger Effect"
(0x76b1), without "Details" as this note once said. *Player* (`EESETSETPlayer::ShowControls`
0057a231): the heading at (4, 448), 210 by 20; "Action" (0x7692) at (10, 473) to (210, 493)
over the action's combo, 200 wide, at (10, 498); "Player" (0x502b) at (220, 473) to (395, 493)
over the players' combo at (220, 498), 175 wide, its mask 0x80 (0x99, 0x98, 0x88 as the form's
sub-forms set it, `player_mask`). *Diplomacy* (0057aa4f): "To" (0x7693) 20 by 20 at (405, 498),
"Player" at (435, 473) to (610, 493) over the other players' combo at (435, 498), 175 wide,
and under it, 4 on from its foot, the label (0x769d, "Diplomacy", not "Stance") at (435, 522) to
(535, 542) over the stance's combo (Allied, Enemy), 100 wide, at (435, 545). *Award Civ Points*
(0057a82f): "Amount" (0x767f) at (405, 473) to (480, 493) over its edit box at (405, 493), 59
wide. *Set-Attribute Level* (`EESETSETPlayerResource::ShowControls` 0057adde): "Attribute"
(0x767c) at (405, 473) to (480, 493); the attribute's combo, 125 wide (`ChangeWidth(0x7d)`),
5 right of it at (485, 473); the operation's combo (To Exactly, To Increase By, To Decrease By),
165 wide (`ChangeWidth(0xa5)`), 3 under the label's foot at (485, 496); "Amount" 75 wide, 5
under that combo's foot at (485, 520); and the amount's edit box ending at the operation
combo's right edge (650): its left is that edge less its own width (`UIControl::GetWidth`,
read from the disassembly at 0057b116, which calls it on the edit box itself, so a constant 59),
(591, 520). *Trigger* (`EESETSETTrigger::ShowControls` 0057e942): the heading at (4, 448),
"Trigger" (0x765b) at (10, 473) to (210, 493) over the trigger's combo at (10, 498), and
"State" (0x76b0) 10 right at (220, 473) to (420, 493) over the state's combo (On, Off, Fired,
Not Fired), at (220, 498), both combos 200 wide. The port draws these (`trigger_form::sub_screens`,
tests `the_player_effect_form_keeps_show_controls_rectangles`,
`the_diplomacy_effect_form_keeps_show_controls_rectangles`,
`the_civ_points_effect_form_keeps_show_controls_rectangles`,
`the_resource_effect_form_keeps_show_controls_rectangles` and
`the_trigger_effect_form_keeps_show_controls_rectangles`); Victory and Defeat show the Player
form alone **[likely: they have no sub-form, as the generic rows had them]**. The other
effects' forms (the Object, Media, Game and AI categories' and the Player effect's camera,
technology and flare) are read the same way and listed at the top of
`trigger_form/effect_forms.rs`, whose tests hold their rectangles **[sure]**; Build Object and
Maintain Object share `FUN_00576302` (slot 5 of 0082e49c and 0082e47c), and the label over a
Use Area pair's combo box says Area or Object (`FUN_00577c21`). The hour is a slider of 0 to 23
(0057554c). The military group's two list boxes (00574037) are combo boxes **[port]**.

**The default names [sure for the words, where each comes from and the spaces between pieces,
read from the disassembly where Ghidra drops the string `this` of the concatenations].** `UpdateDefaultName` of the
condition page (0056f1b0) and of each effect sub-screen (`EESETSEffect` 00573141 picks the
sub-screen by the category) rebuilds the name when it opens with `<`: the brackets (`008ac900`,
`008ac8fc`) around the first word of the kind's string (the text up to its first space) and what
the kind adds. A condition of type 2, 3 or 5 adds a space and the player's text; type 4 the
trigger's name with no space ("Trigger-" is the first word of "Trigger- Attribute", string
0x7276); type 7 `="`, the message and `"`. Media (0x7355), Game (0x7387) and AI (0x73fa) effects
are the first word alone. An object effect (0x72a6) adds a space and the object's name (0x32c9
for none), and for Stance, Unit-Attribute and Class-Attribute the behaviour (0x7323), attribute
(0x71ac) or class attribute (0x71c0). A trigger effect is the trigger's name, a space and the
state (0x73d2). A player effect (0x730c) adds the player, and by kind: Diplomacy the other player
and the stance, Set-Attribute Level the attribute, Modify-Tech-Tree ` + ` (`008ad8dc`) or ` - `
(`008ad8d8`) by whether the tech is granted (`+0x191`) and the tech, Award-Civ-Points the number.
An object effect's text is `<`, the word, a space, the object and `>` and, for kinds 7, 8 and 12,
a space and the second word before the `>` (the chain `" "`, object, `" "`, word, `>` of
00579072, the space being `008a4d8c`). A player effect's is always `<`, the word, a space, the
player, a space, what the kind adds and `>` (one chain of six `operator+` in 0057a43f), so a kind
that adds nothing keeps a space before the `>` and the tech's ` + ` follows two spaces.
The port rebuilds the name after each change of a field
(`trigger_form::default_names`, called from `editor::trigger_press`), leaving the Always True
and Exists conditions to the object's own naming.

**The enables [sure, `FUN_00582c2a`].** The handler of the object page's check boxes enables only
the proximity box's object combo (`+0x90`); the mode combo (`+0x8c`) is always enabled
(`object_page`, test `the_object_tests_show_their_fields_while_on`).

**Areas on the map.** The area page's map command (`EESETSArea::HandleMouse_0056dccf`, `Update`
0056d792) works in two modes (`SetAreaMode` 0056dbeb, the byte at `+0x34`). In the point mode a
left press that lands on a tile sets the area's four rectangle words to that tile
(`FUN_0056dfe4` copies four words into the area at `+0x34`, `+0x38`, `+0x3c`, `+0x40`: the high
y, the low x, the high x, the low y, as the area record holds them). In the rectangle mode a
press starts a rectangle on its tile (`FUN_0056e07a`), the mouse over the map drags its far
corner (`FUN_005980f4`: the low and high of the two x and the two y, as floats of whole tiles,
both ends inclusive), and the release copies the rectangle into the area **[sure]**. Which kind
takes which mode (a rectangle drags; the regions, kinds 1 and 2, click) and that a point also
becomes the anchor (+0x2c, +0x30, flag +0x69) are **[likely]**. The port's triggers tab covers
the map, so its area page has a Pick On Map button: the tab steps aside, the map shows, a press,
drag and release set the area as above (`trigger_form::AreaPick`, `Editing::set_area`,
`editor::pick_on_map`), Escape giving it up, the rectangle outlined while it is dragged
**[port]**. Test `tests::an_area_picked_on_the_map_sets_its_rectangle`.

### 5.1 Export and Import

`EESEIAExport::Execute` (00560627) writes the scenario's player-visible texts to a text file
(`.lcl`, the dialog's extension at 008ac5c4) so that they can be translated:
`{Version_1}` and a blank line (`DAT_008ac590` is 1), then `FUN_005b5580`'s scenario texts,
`{1_After Math}` (the manager's `+0x4`, text 0), `{0_Hints}` (`+0x18`, text 1),
`{3_Instructions}` (`+0x68`, text 5) and `{2_History}` (`+0x2c`, text 2), each header on its line
and the text followed by a blank line; then `FUN_005a21c8`'s records: every effect with a text,
`{id_Effect:name}` (its `+0x184` and `+0x18`) and the text (media kind 1's replacement `+0xb4`,
kinds 2 and 3's message `+0x50`; object kind 10's new name `+0x8c`), every chat condition (kind
7), `{id_Condition:name}` and its text `+0x2c`, and for each player after the world
`{n_Player Name:name}` with no text **[sure]**. So text 0, which the story tab calls the
instructions' sound and every campaign leaves empty, is the aftermath by the export's name
**[likely]**.

`EESEIAImport::Execute` (00560a0d) reads the first line's version (refusing one above 1), and
`EEScenarioManager::ImportTriggerText` (005a3899) reads the rest line by line: a line the braces
(`{}`, 008af190) split into two pieces starts a section, any other line joins the section's text,
and each text loses the newlines the export put after it. `FUN_005a4845` then puts each section
where its header says (`FUN_005b5650` the scenario texts by name; `FUN_005a446f`,
`FUN_005a43eb`, `FUN_005a4546` the effect, condition or player by number), failing with 9 when
the record is missing or of a kind without a text **[sure]**. The port is
`crates/app/src/editor/exchange.rs`, writing and reading `<scenario>.lcl` beside the scenario;
it checks the whole file before changing anything (the original does when `+0x54` asks,
`FUN_005a506b`), and the whole import is one undo step **[port]**. Test
`exchange::tests::an_export_imports_back`.

### 5.1.1 The Story/Instructions tab

`EESEInstructions` (00560ec7) builds the tab: three combo boxes of the files the map, the movie
and the sound over the instructions may name, a box for each of the instructions, the hints and
the history (the aftermath's is built and hidden), each under its label **[sure]**. `crates/app/src/editor/story_page.rs`
draws them at the same rectangles. The original fills the controls as the tab shows (005623ab)
and reads them back as it is left (00562653); the port writes a text when its box is left **[port]**.
The box for the localization's name, Export and Import stand at the foot. Export asks before it
writes over a file (00560838) and says when it is done (00560627); Import asks before it replaces the scenario's
texts (00560d00), checks the file first, and over the check's errors asks again whether to go in
as far as it can (00560a0d, `editor/notice.rs`) **[sure]**.

### 5.2 Triggers alone, and the quick save

`EEUIESaveScenarioTriggersOnly::ProcessEvent` (0058ca8c) writes the scenario manager alone to
`ScenarioTriggers.scn` (its slot 3) and a report to `ScenarioTriggers.txt`: each trigger's name,
`Description:` with the text quoted, `\tTrigger starts OFF` (`+0x58` clear), `\tConditions True for
%d` (`+0x4c`), `\tLooping` (`+0x5a`), `\tIf ` with each condition reference (` NOT`, ` (name) ` or
` (BAD CONDITION) `, ` AND` for link 1 and ` OR` for 2) and `\n\tThen ` with each effect reference
(` (Delay %d sec) `, ` (name) ` or ` (BAD EFFECT) `, the link), a blank line; then a line for each
effect after the built-in with a category that no trigger calls, each condition of kind 2 or more
that no trigger tests, each object that no effect, tested object condition or other object
names, each area after the two built-in that no effect or object names; then a warning for each
looping trigger calling an effect of category 1 kind 10 or 12, or category 2 kind 5 **[sure]**.
`EEUIELoadScenarioTriggersOnly::ProcessEvent` (0058d34e) loads the manager back from the file
(slot 1). The port (`editor/trigger_file.rs`) writes the file beside the scenario as a scenario
file holding the scenario chunk alone, and counts only the object and area references the
port's lists name **[port]**.

`EEAQuickSaveLoad::Execute` (005952d3) saves the game into a memory archive (`+0x24`) named
`EEQuickSave`, also to a file when `+0x29` is set (`QuickSaveWriteFile_0059554b`), or with
`+0x28` set loads the game back from it **[sure]**. The port keeps the editor's whole state and
writes `EEQuickSave.scn` beside the scenario; its quick load can be undone **[port]**. Tests
`trigger_file::tests::triggers_saved_alone_load_back`, `a_quick_load_restores_the_quick_save`.

### 5.3 The other combo lists

Read from each form's `ShowControls` (the string ids their loops count through; the words are
`Language.dll`'s, held in `editor/combos.rs`), the line chosen being the combo's index, which
`ReadControls` stores as it is **[sure for the lists cited]**:

- The player attribute condition (`EESETSCTPlayerResource::ShowControls` 00571234) and the player
  resource effect (`EESETSETPlayerResource::ShowControls` 0057adde) fill the same 61 lines:
  0x73e6 to 0x73f0, "Variable0" to "Variable9" (`"%s%d"`, 0x79e0), each stockpile resource (0x75a4
  to 0x75a8) as "<name> Sent" then "<name> Received" (`"%s %s"`, 0x7bd6, 0x7bd8), and 0x79e1 to
  0x79fe with 0x79f6 and 0x79f7 showing 0x79fe. The effect's operation is 0x733c to 0x733e.
- A unit attribute effect: 0x71ac to 0x71bf with 0x7396 to 0x7398; a class attribute effect
  (kind 12): 0x71c0 to 0x71d5 with 0x7396 and 0x7397; the stance effect (kind 7): 0x7323 to 0x732d;
  the order of Task-Object and Task-Area: 0x72bf to 0x72c4 (kind 5 edits the object at `+0x168`
  and the order at `+0x160`, kind 6 the area at `+0x164` and the order); the change-text effect:
  0x736e to 0x7370 (Hints, Instructions, History).
- The kinds' lines are the original's own words, whose order is the kind the record holds
  (`EESETSETObject::ReadControls` 00578ced stores the combo's index in `+0x104`): object 0x72a6 to
  0x72b2 (the earlier port's names for 5 and 6 were swapped and the fields of 5, 6 and 7 wrong),
  player 0x730c to 0x7317, trigger 0x73d2 to 0x73d5, media 0x7355 to 0x7358, game 0x7387 to
  0x738d, AI 0x73fa to 0x7400; the condition types are "Always True" (0x32cc), "Exists" (0x32cb)
  and 0x7274 to 0x7279.
- The tech lists (research condition 005706b5, technology effect 0057b30c) are made once: every
  epoch's techs with an id above 14 (`FUN_005bd94c`) and the epochs 0 to 13 are gathered; the
  research condition keeps those listed (`+0x7e`) that make no object (`+0x7c`), the effect every
  listed one; they are sorted by name (`CompareTechNames` 00570c66: a tech's class's name when it
  makes an object, else its own string `+0x74`), and a name the table lacks (`FONTS`) is
  "BAD Node %d - (name not available in release)". The record holds the tech's id. The port's
  sort is a byte comparison with ties in the database's order **[likely]** (the original's is an
  unstable introsort). Tests `combos::tests`, `trigger_form::tests::a_tech_list_steps_by_lines`.

- The calamity effect (game kind 2, `EESETSETGameCalamity::ShowControls` 0057503c) lists, in the
  manager's order, each `dbcalamity` record of a kind that has a class (3, 4, 7 to 10, 13 to 17,
  `EECalamityManager` loader 004a8b09) and an index of 0 or more, by its name string (`+0xe4`,
  class `+0x14`), the line holding the index (`+0x80`, class `+0x18`) (`combos::calamity_lines`).
- The graphic effect (game kind 3, 00575aa8) lists each `dbgfxeffects` record with an id of 1 or
  more (the loader makes no class else, `FUN_004d1340`) whose byte at `+0xde` is 1 (class
  `+0x87`), by its name string (`+0xa8`, class `+0x78`), the line holding the id (`+0x68`, class
  `+0x5c`) (`combos::graphic_lines`).
- The Set AI Variable effect (AI kind 5, `EESETSETSetAIAttribute::ShowControls` 0057cd55) lists
  attributes 0 to 128 whose `dbcpbehavior` record (loaded at its id, `FUN_004d070e`) has its
  byte at `+0x34` equal to 1, by string 0x6d60 (28000) plus the attribute; `ReadControls`
  (0057c8e6) stores the attribute in the effect's `+0xe8` (`combos::variable_lines`,
  `Field::AiVariable`). Its three slider groups
  (`ShowAttributeRanges` 0057d409) show for the attribute's record (`008cfa80 + n * 0x38`) when
  their bounds (`+0x8/+0xc`, `+0x14/+0x18`, `+0x24/+0x28`) differ: the range as `"%d:%d"`, the
  help string 0x6f54 + n, the slider at its minimum; the third's value label is position over
  `+0x2c` (0 as 1) as `%g`, and `ReadControls` stores that quotient at `+0x110`, reading neither
  of the first two sliders (`editor::ai_ranges`, `Field::AiFraction`; the port steps the third and
  shows the first two read-only **[port]**). The original divides by `+0x2c` unguarded in
  `ReadControls`; the port keeps the guard.
- The object page's unit types (`PopulateControls` 00581aad): "<Any>" (0x32c8, value 0), then
  each class from 1 to 0x2ff that exists, is neither unit class 9 nor 0xc and is editor-listed.
  The original sorts the ids with the library's default order (`FUN_00582dc1`'s third argument is
  only the element type's pointer, MSVC 6's `sort(first, last)`), so the lines ascend by class,
  not by name as the earlier note had it (`combos::class_lines`).

A record that holds a value its list lacks shows the list's first line, and keeps it, since
`CommitCurrentPanel` 0056cc40 reads every control back into the record (0040f94d, 0057b1ea)
**[sure]**. The camera's zoom slider names six of its places and shows the others less 51
(0057bce0). Toggle AI has eight toggles, Gather the last (0x73c0).

**The widgets [port, after the constructors' kinds].** The trigger forms' fields are drawn as the
original's widget kinds (`panel::Widget`): a toggle is a check box (a square ticked while on, its
caption beside it, `UICheckBox`), a number an edit box (`UIEditBox`: a press types digits into
it, Return writes the number held to the field's largest, Escape drops it), and a field that
lists lines (an owner or player spec, a reference to a record, the kinds, the tech, class and
attribute lists) a combo box (`UIComboBox`: a box with the line held and a drop button). A press
on a combo box opens its list under it (over it near the foot of the screen), eight lines high
and scrolled to show the held line, in a list box (`view::controls::ListBox`) with scroll buttons
and the wheel; a line pressed writes its value and closes the list, and any other press closes it
(`Press::Open`, `Choose`, `ListScroll`, `trigger_form::dropdown`). The list's lines are drawn
after every other control so that it covers what lies under it. The object page's tests are
tri-state check boxes, as the original makes them (5.0.1). Tests
`trigger_form::tests::a_combo_box_lists_its_lines_and_a_choice_sets_the_field`,
`an_edit_box_takes_the_number_typed`,
`the_object_page_draws_check_boxes_edit_boxes_and_combo_boxes` and
`tests::the_trigger_forms_widgets_open_scroll_and_choose`.

## 6. The world under the editor

### 6.1 The original edits the live world

The editor does not edit a file: every action changes the running `RTSWorld`, and saving writes
the world out as a saved game does **[sure]**. `EESEAPlaceUnit::Execute` makes units with the
unit-class table's `CreateUnit` (`DAT_009418a0`), `EESEAPaintMoutains` and `EESEADeleteUnit`
queue units for deletion on their player (`RTSPlayer::QueueUnitForDelete`), the scatter tests
tiles with `CanPlaceBuilding_00638d2a` and makes objects with `CreateUnitAtTile`, and
`EESEACreateRandomMap::Execute` (00596426) resets the world (`EEWorld::Reset`), builds a new
`EEMap` and runs the random-map generator into it (`GenerateRandomMapWithRetries_0066d402`),
then adds each player's generated units to the world **[sure]**.

The port's editor keeps the scenario's map and players chunks as its state and builds the
game's world from them (`crate::sim::Sim::replace_chunks` and `Sim::world`, the start every
game takes) whenever an edit asks the world (`editor/live.rs`, `Editing::with_world`) **[port]**.
What the world makes is then written into the players chunk as the original's save would write
it: a fresh entry (`scenario::fresh`, `scenario-players-format.md` 6) from the class, the
owner's stats and the unit as `World::spawn_made` left it. The world is rebuilt per question
rather than kept, so it holds the restored map (`EEMap::Restore`'s cliffs) rather than the
editor's own tile classes **[simplified]**.

**The players the editor makes.** A new map's players past the first (`StartScenarioEditor`
0065c75d) and those that fill a loaded file's empty slots (0052e329, with 999,999 of each resource)
are computer players, saved as kind 1 with their managers and the attributes of the user's
`dbcpbehavior` (`EEComputerPlayer::Initialize_00431697`) **[sure]**. The port makes them as the
editor opens the file (`editor::computer_seats`), from a fresh computer player of a blank world;
until 2026-12-25 they were saved as persons, and stood idle in a game played on the map.

### 6.2 The terrain brush's scatter

`ScatterTerrainObjects_00598b7a`, after `FUN_00512c6a` painted the rectangle and before the
cliff painter **[sure, from the disassembly]**: a local `URandom` whose state word is
`TMGetTime()` (the constructor's seed 0 then the time stored over it); for each tile, rows top
down and columns left to right, on the map: `URandomIntegers::Generate(1, 100)` below the
terrain's `object_chance_percent` (`terrain+0x7c`), then the object `URandom::Generate()` times
the list's count (`fimul`, stored as `f32`, rounded to even; the count taken as count − 1), the
placement test for the world's player (`CanPlaceBuilding_00638d2a(world, class, x, y, 0, 0)`),
and `CreateUnitAtTile(x, y, 0)` at the tile's centre. The forests and ambient brushes
(`objects_only`) scatter without painting. The port is `Editing::scatter`, between
`paint_square_of` and `settle_paint` as in the original.

### 6.3 The random map

`EESEACreateRandomMap::Execute` (00596426) waits for the renderer to pause, takes the map size
from the game options (`GetMapDimensions_00524e1f`), resets the world, builds a new `EEMap` of
that size, gathers the players not removed (`+0x467`), the start epoch the lowest of the
computer players' (`+0x9d4`'s `+0x4e8`, 13 when none), then generates with the map type's
generator (`EERandomMap::GetGenerator_0066d650`, the action's `+0x10`) and seed
(`GenerateRandomMapWithRetries_0066d402`), centres the camera on the start it returns, adds each
player's generated units to the world (`QueueUnitForWorldAdd_0053b8e7`, finished buildings
counted as resource references), and redraws **[sure]**.

The port (`editor/random.rs`, the map tab's Map Type, Map Size and Random Map) runs the game's
random-map pipeline (`crate::skirmish::build`, as a random-map game) for the scenario's own
players: every player after the world that is in use (the person's
slot first, the others computer players; the original takes any number, but with one player its
generator's placing, `Default.dll` 1000b1f0, moves two points through pointers that 1000af40 leaves
unset, so the port refuses fewer than two **[port]**), the starting epoch the lowest of the computer
players' tech trees' `+0x4e8` (`scenario::players::Player::starting_epoch`), 13 when there is
none, and the clock's milliseconds as the seed. It writes the terrain and heights into a new
map of the generator's side with the mesh's entries, water bytes, default terrain and cliff set as
the painter left them (`Editing::write_generated`), restores the cliffs, gives each vertex the
colour the painter gave it last (`Editing::colour_generated`), and makes every generated unit through
the world, written as fresh entries (6.1), for the players whose names, stockpiles, stances and
trees stay. Test `random::tests::the_random_map_button_makes_a_map_with_units` The triggers and the
story's texts go too: after `EEWorld::Reset` the action makes a new `EEScenarioManager`
(`SetScenarioManager` 005334dc) **[sure]** (`Editing::reset_to`). The camera goes to the start
the generator returns for the editor's player: the action hands the generator that player's
place in its list (`local_14`, counted with the world first) and centres on the point it gets
back (`CenterOn_0051ec85`); the editor's player (`DAT_00918e84`, the world's
`+0xb84`) is the file's local player (`EEPPlayerHelper::mLocalPlayerIndex` 0053ef2a) **[sure]**
(`random::camera_of`), and the map's centre for the world or a player not handed
over. The mesh's colour noise takes
the map's seed, where the original's takes the clock. Both new maps take a new
environment manager's chunk (00523ffc: no storms, 5,000, white; `scenario::small::new_environment`,
`Editing::reset_to`).

### 6.4 A blank map from a height file

`EESEACreateBlankMap::BuildMap_005957f7`, after the reset, when the Map tab's Elevation File
names a file of `data\Scenarios\Elevation Maps` **[sure]**: `NAME.txt`'s first line (at most
0x20 bytes) gives the picture's width and height (`sscanf "%d%d"`), and `NAME.dat` holds that
many signed 16-bit heights, row by row; a size of 0 or a short `.dat` leaves the map flat. The
second side becomes the first times height over width. The picture is laid over the grid's
diamond by a `GETransformation` (lle row-major 3 × 4, `Rotate` and `Scale` premultiplying):
turned by −π/4, y scaled by −(h − 1)/(side₂ √2), moved so grid point (0, side₂) is the
picture's corner, x scaled by (w − 1)/(side₁ √2) (read from the instructions at 00595bdb to
00595ccc, where Ghidra drops the translation). Each grid vertex below the grid's side takes the
sample at its image rounded to the nearest and held to the picture; from 0 up it is scaled by
Land Height over Land Cutoff and capped at Land Height, below by Water Depth over Water Cutoff
and floored at minus Water Depth; between −0.1 and 0 it is 0. Then each tile's lowest corner and
water byte, the shorelines, each vertex under the sea painting its tile with terrain 0x1f
(`PaintTileTerrain_00512d13`) and, when deeper than its eight neighbours are high, taking the
water's colour by depth (`SetWaterColorSet`), and the cliffs over the whole map.

The Map tab's controls (`EEUIFSEMap` 0059198c, `ShowElevationControls` 00593b92): under Blank,
Elevation File (0x7712) 15 right of Map Height over a 200-wide file combo box (`<NONE>` and the
`.dat` files, tip 0x2afe); with a file chosen four labels and six-digit boxes, each starting at
"0" (Water Depth 0x7c, Water Cutoff 0x7d, Land Height 0x79, Land Cutoff 0x78, 30 to 75 under
the label's foot), and Map Height with its box hidden. The port is `editor/height_file.rs` and
`editor/map_page.rs`; test `height_file::tests::a_height_file_shapes_a_blank_map`. **[likely:
that the combo's event 0x3eb shows the boxes as a file is chosen; the port runs the restore's
cliffs, the painter on a new map whose tiles hold no cliff]**. The user's install has no
height file.

## 7. The campaign editor

`EECampaignEditorBehavior` holds the campaign being made (`EECampaign`, 00672a14): its texts,
the civilization it requires, its background picture and its scenarios, a changed flag
(`+0xe9`) and a new flag (`+0xe8`) **[sure]**.

- **New** (0067446a): the name, description, author and e-mail from strings 0x1bd1 to 0x1bd4,
  every scenario removed, the password empty; unchanged and new. A new campaign, one without a
  password, or one whose password was entered is unlocked (`GetIsUnlocked` 00674737).
- **AddScenario** (00674264) appends a scenario the list does not hold; **RemoveScenario**
  (00674fe3) takes one out; **MoveScenario** (00674319) finds the scenario's place `p` (from 1),
  refuses a target `p − 1 + by` off the list, takes it out and puts it back at the target, one
  less when the target lies past `p`: a move of one goes one, a move of two goes one too. Each
  marks the campaign changed.
- **Validate** (0067525a): a name (`ValidateName` 00675202, refusal 0x1bd0), then at least one
  scenario (`ValidateScenarios` 00675291, refusal 0x1bca); the check between them
  (`FUN_006751fd`) returns 1.
- **Save** (`EECampaign::Save` 00673ec6, `SaveArchive` 00673ca2): the tags (`RequiredCivName`,
  one space when none is chosen, `DAT_008a4d8c`; `BackgroundImage`; `CampaignName`;
  `CampaignDescription`; `AuthorName`; `AuthorEmail`; `CampaignPassword` encrypted,
  `FUN_00672e9f`, when set), the scenario list (`FUN_00672cf6`), each scenario from `Scenarios\`
  (`ListScenarioFiles` 00673391), each sound a scenario's media effects play
  (`ListEffectSounds` 00673ba4: category 4, kind 0 or 2, a sound named, from `Sounds\` with
  `.wav` or `.mp3` tried when the name has neither, `ListEffectSound` 00673845), the sound and
  the map picture each scenario's briefing names (`EESMMediaStrings::ListMediaFiles` 005b4fd5:
  texts 4 and 6, `Sounds\` with `.wav` then `.mp3`, `Scenarios\` with `.jpg`; text 3, the movie,
  is passed over, and an empty text or "<NONE>" names nothing) and the
  background picture, each under its directory and the prefix, lower case
  (`notes/scenario-campaigns-format.md` 1). **Load** (00675108) reads the archive back.

The port is `crates/app/src/campaign_editor.rs` (`Draft`), written through `ssa::write` and
read back by the campaign reader, and `empire-earth --campaign-editor NAME SCENARIO...` (`-S`
removes, `S^` and `Sv` move) edits and saves one from the command line; test
`campaign_editor::tests::a_saved_campaign_reads_back`.
**The password** is kept at `EECampaign +0x88` and the password entered at `+0xd4` of the editor's
behavior (`SetPassword` 006751d0 sets it and marks the campaign changed; `Save` 006750c4
validates, then copies it into the campaign, `FUN_00674192`) **[likely for the copy: its
destination is not shown]**. `GetIsUnlocked` (00674737) is true when the campaign is new
(`+0xe8`), its password is empty, or the entered one equals it **[sure]**. The file keeps it
encrypted by `UEEncryptUString` (10061b3b, `Low-Level Engine.dll`; `FUN_00672e9f` calls it,
`FUN_00672e2d` calls `UEDecryptUString` 10061ea3) **[sure]**: text of eight-digit upper case
hex words (`%08X`), each a 32-bit value rotated left 3 and exclusive-or'd with `0xb7b226bd` (the
first row of the key table at 100d8df8, read from the binary; `FUN_10061493`, undone by
`FUN_100614d0`): the text's length, the length padded with spaces to a multiple of four, the
padded text four characters a word (first highest, as signed ints joined with shifts and ors),
and a checksum, the sum of the bytes of both lengths and of every padded character as a signed
char. Decrypting checks the checksum (false when it differs). That the text comes back without
its padding is **[likely]**: the decompilation shows `GetSubstring` without its length. The
port is `scenario::campaign_password` (tests pin the words of "abc"), `Draft::password` and
`Draft::entered`. 
**Files missing and files already there [sure]**: one the file system finds nowhere refuses the
save with string 0x1bd6 and its name (`FUN_006735b9`); one found inside an archive
(`EECampaign::NotArchived` 00673c6e), as the game's own fanfares in `data.ssa`, is left out.

### 7.1 The screen

The main menu's Game Tools (control 352) opens the game tools menu (form 9: Scenario Editor
232, Campaign Editor 233, Civ Builder 2982, Return to Main 388), whose Campaign Editor opens
form 24, "Campaign Editor Form" **[sure for the records]**. The form's controls by their slot
in the form's array (`dbuicontrols` `form_index`, the `+0xf8` array the handlers index): the
name box 895 (slot 2), the author's 896 (3), the e-mail's 900 (7), the campaign files' list 903
(10), the description box 904 (11), the scenarios on offer 907 (14), the campaign's scenarios
908 (40), the password box 2924 (35); the buttons Save 897, Delete 898, Add 909, Remove 910, Up
911, Down 912, Scenario Editor 913, Back 914, New 2985 and Password OK 2986. The editing
controls are group 1 and their disabled stand-ins (2913 to 2922, 2984) group 2 **[sure]**.

- `EEUIECEOpen::ProcessEvent` (005bf7bf) points the file dialog at `data\Scenarios\`, starts a
  new campaign (`FUN_005c0211`: `New`, the files' list choice cleared, the password box
  emptied) and fills the form (`RefreshCampaignEditorForm_005c0593`): the four boxes from the
  campaign (slots 2, 3, 7, 11, each also into its disabled label), the files' list
  (`FUN_005c0d76`), the scenarios on offer (`FUN_005c0e14`) and the campaign's
  (`FUN_005c0f59`), each list keeping the line chosen, and `UpdatePages` (005c070a) shows
  group 1 when the campaign is unlocked (`GetIsUnlocked`), group 2 when not **[sure]**.
- Three more controls the decompilation's borrowed names hide **[sure, by the slots]**: the
  background picture's combo 3106 (slot 44, a `UIFileComboBox` over `data\Scenarios\*.jpg`
  with "<NONE>" first; `ShowAuthor` 005c0a77 chooses the campaign's line without case, else
  "<NONE>"; `ReadAuthor` 005c0a0c), the required civilization's box 3234 (slot 47,
  `ShowFirstScenario` 005c0bc1, `ReadFirstScenario` 005c09ce) and the custom files' list 3008
  (slot 15, `ShowScenarioList` 005c0eb2: every picture and sound the scenarios name and the
  background, by its place in the archive; a file found nowhere shows string 0x1bd6 and the
  names). `CampaignEditorHasUnsavedChanges_005bfc5f` is true only for an unlocked campaign,
  when it changed or the name, author, e-mail or password box differs; it looks at none of the
  description, the civilization and the picture.
- Add (005bf93b) adds the scenario chosen on offer; Remove (005bf99c) takes out the campaign's
  chosen one; Up and Down (005bf9fd, 005bfa61) move it (`MoveScenario` with −1 or 1) and the
  choice follows (`FUN_005c019f`: line + by) **[sure]**.
- Save (`SaveCampaign` 005bfad2) shows "Saving" (0x7c62) and continues
  (`EEUIECECampaignSaveContinued` 005bfb4e): the boxes read into the campaign
  (`FUN_005c04a0`), saved (`FUN_006750c4`, which validates), a refusal shown, else the files'
  list filled again **[sure]**.
- A campaign file chosen (`EEUIECECampaignSelected` 005bfbf0), New (005bffc8), Back
  (`EEUIECEMainScreen` 005c005b) and Scenario Editor (005c0103) ask first when
  `CampaignEditorHasUnsavedChanges_005bfc5f` finds changes (strings 0x1bf9, 0x1bf3, 0x1bfa,
  0x1bfa), one answer saving first (`SaveBeforeOpen` 005bfdc8, whose choice moves a line down
  when the save added one, `FUN_005c0042`) and the other going on
  **[likely: which callback is Yes]**; then `OpenCampaign` (005bfe35) opens the file chosen (a
  failure shows its message and starts a new campaign), New starts one, Back goes to the main
  screen (`FUN_00661db4(0)`) and Scenario Editor opens the editor.
- Delete (005bff2a) asks (0x271d) and deletes the chosen file (`DeleteSelectedCampaign`
  005c0312), then opens the campaign at its line or starts a new one (`FUN_005c0357`); with no
  file chosen it says so (0x1c28) **[sure]**.

The port is `crates/app/src/campaign_editor_screen.rs` in the menus (`crate::menus`): forms 9
and 24 drawn from the databases, the lists and boxes over them. A campaign with a password
opens locked (group 2: its texts in the stand-in labels 2914, 2915, 2916, 3107 and 3235, and
the password box) until Password OK (`EEUIECEPasswordEntered`
005bfed9: the boxes read, `SetPassword`) is pressed with the same text; a locked campaign cannot
be saved, by its button (`GetIsUnlocked` before 006750c4). Opening one empties the password
entered (00675108). `ScanCampaignAndScenarioFiles_0067483e` fills both lists, sorted: the files of
`Campaigns\` that are not the game's own (`FUN_00675bfd` finds no checksum for the name) and the
files of `Scenarios\` the campaign does not hold; when an archived scenario's copy in `Scenarios\`
has another byte sum, it says so once a scan (string 0x7c67) **[sure]**. A file that does not
open, save or delete says why and changes nothing (strings 0x1bf0, 0x1bfc, 0x1bfb on opening,
0x1bd5 and 0x1bcb on saving, 0x1bd7 from `Delete` 0067458a). The
Scenario Editor buttons (this screen's, after its unsaved-changes question, and the Game Tools
menu's) start the editor on a new blank map in a new run of the program (`crate::new_map`,
`--edit`), the menus closing behind it, where the original starts a default new game under its
editor form **[port]**. Save shows "Saving" (0x7c62, no OK) for a frame, then saves
(`FUN_005bfad2`, `EEUIECECampaignSaveContinued`). Tests
`campaign_editor_screen::tests::the_screens_buttons_edit_and_save_a_campaign`,
`menus::tests::the_game_tools_open_the_campaign_editor`.

## 8. The editor's features

What the original's editor does, feature by feature, for the milestone's measure: each scored
1 when the port does it as the original does, 0.5 when partly, 0 when not (2026-11-28).

| # | Tab | Feature | Score | Where, or what is missing |
| --- | --- | --- | --- | --- |
| 1 | Map | Create a blank map of a size and terrain | 1 | `editor/map_page.rs`, `Editing::new_map` with its terrain's objects (section 8.4); a map from a height file is 6.4 |
| 2 | Map | Random map of a type and size | 1 | `editor/random.rs`, for the scenario's own players and start epoch; the camera goes to its centre |
| 3 | Elevation | Paint Hills | 1 | `scenario::elevation` |
| 4 | Elevation | Paint Cliffs | 1 | `scenario::elevation` |
| 5 | Elevation | Paint Cliff Paths | 1 | `scenario::elevation::Mode::Paths` |
| 6 | Elevation | The colour bytes a height change renews | 1 | `paint_shaded` |
| 7 | Elevation | The de-cliffer and the cliff painter after a dab | 1 | `rts_engine::cliffs` |
| 8 | All | The five brush sizes, painting along the mouse's path | 1 | `editor/tools.rs` |
| 9 | Terrain | Paint a terrain | 1 | `editor/ground.rs` |
| 10 | Terrain | Paint a terrain colour | 1 | the colour pass |
| 11 | Terrain | The Bulldozer | 1 | `scenario::delete::units_on_tiles` |
| 12 | Terrain | The terrain objects' scatter | 1 | `Editing::scatter`, before the cliff painter |
| 13 | Terrain | The sorted list boxes with each terrain's texture | 1 | `editor/terrain_list.rs`, `editor/panel.rs` (`draw_swatches`): the type list, the colour list's strips (0059a9c4) and the preview in the colours chosen (0059b350) |
| 14 | Units | The unit list: layers and filters | 1 | `editor/placing.rs` |
| 15 | Units | The list's sort modes by epoch and family | 1 | `placing::shown`; a Sort button steps the modes |
| 16 | Units | Placing units through the editor's placement test and the class factory | 1 | `place_waiting` |
| 17 | Units | A large class centred on its footprint | 1 | `placing::site` |
| 18 | Units | Placing a unit aboard a carrier under the mouse | 1 | `placing::carrier_under`, `scenario::board` |
| 19 | Units | A unit tilted to the ground (`class+0x5f3`) | 1 | `placing::pose` |
| 20 | Units | The placement ghosts | 1 | `Editing::ghost`: the footprint's outline and its test, the class's model, a wall's ghosts and a gate's three (`Editing::gate_ghosts`), outlined green or red (3.5) |
| 21 | Units | Rotation, of chosen and waiting units | 1 | `scenario::facing` |
| 22 | Units | The selection: clicks and lassos | 1 | `editor/selection.rs`, `Editing::unit_under` |
| 23 | Units | Delete, one or all chosen, with occupants and chains | 1 | `scenario::delete` |
| 24 | Units | The cargo list and Remove | 1 | `editor/cargo.rs` |
| 25 | Units | Walls drawn from click to click | 1 | `game::wall_lines`, `editor/walls.rs` |
| 26 | Units | Gates over a wall's pieces | 1 | `editor/walls.rs` |
| 27 | Players | Each player's name | 1 | typed into its row (`player_pages::type_row`) |
| 28 | Players | Starting epoch | 1 | start and end from their lists (`Editing::choose_player_line`, 0056a5b1) |
| 29 | Players | Stockpiles | 1 | typed into their boxes, six digits (`player_pages::type_row`, `set_stockpile`) |
| 30 | Players | Stances toward the others | 1 | `set_stance` |
| 31 | Players | Civilization | 1 | `editor/civilizations.rs`, `scenario::players::set_civilization` (section 8.1) |
| 32 | Players | Max players (0x5020) | 1 | `Editing::choose_max_players`, `scenario::players::set_players_in_use` (section 8.1) |
| 33 | Triggers | The five pages: New, Duplicate, Delete, priority, with references remapped | 1 | `editor/triggers.rs` |
| 34 | Triggers | Each condition's and effect's fields by kind, and the If/Then statement | 1 | `trigger_form.rs`, each at its `ShowControls` rectangles (5.0.3), the military group's two list boxes among them (00574037) |
| 35 | Triggers | Objects and areas | 1 | `trigger_form.rs`; units by click, lasso and double click on the map (5.0) |
| 36 | Triggers | The player combo boxes and their masks | 1 | `player_mask` (section 5) |
| 37 | Triggers | The other combo lists (classes, attributes, techs) | 1 | section 5.3; the difficulty is a combo and the hour a slider (5.0.3) |
| 38 | Triggers | Choosing units and areas on the map | 1 | drawn straight on the map above the screen, as their pages show (5.0) |
| 39 | Triggers | The screen's own layout (`EESETriggerScreen`) | 1 | section 5; the screen starts at 279, where the map's view ends, over its own tiled background (0056ca40), with Hide UI (section 8.4) |
| 40 | Story | The seven texts | 1 | `editor/story_page.rs` (5.1.1), the boxes and file lists at the original's rectangles |
| 41 | All | Undo and redo | 1 | a whole scenario a step; the original's buttons do nothing (3.8) |
| 42 | All | Save, every chunk packed | 1 | `scenario::write_packed`, from the save screen (`crate::editor_save`, 0059a706) |
| 43 | All | Save and load the triggers alone (`EEUIESaveScenarioTriggersOnly`) | 0.5 | `editor/trigger_file.rs` (5.2); fixed names |
| 44 | All | Quick save and load (`EESEAQuickSaveLoad`) | 1 | `editor/trigger_file.rs` (5.2) |
| 45 | Story | Export and import (`EESEIAExport`, `EESEIAImport`) | 1 | `editor/exchange.rs` (5.1), with its questions and messages (5.1.1) |
| 46 | All | The panel and its seven tabs, the map preview | 1 | `editor/panel.rs`, `editor/toolbar.rs`, `editor/civ_tool.rs` (section 8.4); the scene is drawn behind the panel (0058f883) |
| 47 | Campaign | The campaign's list and tags, validated and saved as an archive | 1 | `campaign_editor.rs` (section 7) |
| 48 | Campaign | The campaign editor's screen | 1 | `campaign_editor_screen.rs` (7.1); the Scenario Editor opens the port's editor on a new blank map |
| 49 | Campaign | The password's encryption | 1 | `scenario::campaign_password` (7) |
| 50 | Units | Moving a unit with its chain, its ghost and a carrier | 1 | `editor/moving.rs`, `editor/ground.rs` (3.7) |
| 51 | Players | The tech page: techs switched off | 1 | `editor/techs_page.rs` (8.2); no page for a player stored without a tree |
| 52 | Players | The computer page: its boxes, the citizens' share and CPU Only | 1 | `scenario::players::Toggle`, `Editing::toggle_computer_only` (8.2) |
| 53 | All | The load screen, the question on leaving and the way back to the menu | 1 | `toolbar::Asking`, `editor_save.rs`, `Leaving` (section 8.4) |
| 54 | All | Hide UI, the unit limit and the editor's hotkeys | 1 | `toolbar::hotkey`, `Brush::shown_tab` (section 8.4); the unit limit's share (0059f272, `diplomacy_page::options_controls`) |
| 55 | Players | The diplomacy grid and the Game Options | 1 | `editor/diplomacy_page.rs` (8.2); the stances' help strings (0x2198, 0x2199, 00567211) as tips |

Sum: 55 of 55, 100% (2026-12-14: rows 54 and 55 whole). Judged again on 2026-12-12: the table had said 49 of 49 with a row of it
scored 0.5 and others whose own last column, or the list of open work kept beside it, named something
left; those are 0.5 now, and six features the editor has that no row named are 50 to 55.

### 8.1 The Players tab's Max Players and civilization

`EESEPlayerScreen::BuildControls` (00563eb8) makes the Max Players combo box (`EESECBMaxPlayer`,
string 0x5020), and `FUN_00563d1b` is run for a choice (`ChangeSelection` 0056399f): it lists
"N Players" (`"%d %s"`, string 0x5026) for N from 2, hides the player rows past N, redraws the
diplomacy grid (`DiplomacyGridShowPlayers` 00568279) and posts an event whose handler sets
`DAT_00918e8c` to N + 1 (the players in use, the world included, `notes/players.md` 10.7)
**[sure for the list and the rows, likely that the saved count is the players chunk's second
word]**. The port's combo box sets that word (`Editing::choose_max_players`), from 2 to the
players the file holds less the world (005660fd).

The civilization combo box of each player's row (`FillPlayerControls_0056a60b`) lists "<NONE>"
(0x32c9), the premade civilizations (`dbpremadecivs`, 0x78-byte records) and the files of a
folder; choosing one loads the civilization and applies its powers to the player
(`FUN_00668465`: both counters 0, the name set, each code priced and bought, the points
available 0, `notes/economy.md` 6.3; `FUN_00521c4b` for each power code applies it to the
player's classes) **[sure]**. The simulation already does this from the saved record: a
scenario keeps each player's civilization (players chunk step 15, `FUN_00521b50`: the codes, the
points available `+0x34` and earned `+0x38`, two flags, the name, again at step 17) and the game's
setup applies its powers (`Sim::civilization_powers`, `World::set_up_civilization`). So the
port's players tab lists "<NONE>", the premade civilizations and the person's own files, with
"Unknown Civilization" (0x7700) for one the list lacks (`editor/civilizations.rs`,
`player_pages::Lists`) and writes the record the loader would leave
(`game::civilization_record::Record::premade`, `scenario::players::set_civilization`), the
flags kept; the live change to the classes is the setup's, as the file keeps none of it
**[port]**. Test
`tests::a_civilization_chosen_is_saved_with_its_powers`.

The seven tab buttons' icons are in `textures\SE Buttons` (008ae5bc), which is among the user's
files, at the texels the tabs' table gives (008adfc0, `panel::ICONS`): the coloured icon, and the
grey one while the tab is chosen, as `EEUIFSEMainButton::Check` (005915cd) and `UnCheck` (00591670)
swap them **[sure]**.

### 8.2 The Players tab's pages and Set All Players

`SelectPage` (00566887) shows one of five pages: resources, civilization, the computer player,
diplomacy and the tech lists **[sure]**. The first three (`editor/player_pages.rs`) are one table
(00563eb8, 00569046): row 0, "All Players", at y 74 with Set All Players under its words, and player
`n`'s row at `130 + 26 (n - 1)`, under the columns' headings. Row 0 is nobody's: no name, colour,
CPU Only or Shared LOS, 1,000 of each resource and all the epochs to start with **[sure]**. A row
shows CPU Only and the third page's boxes only where a computer plays it (0056a380). The other two
pages are `editor/diplomacy_page.rs` and `editor/techs_page.rs`, the latter for the player the Units
tab places for, whose combo box it shares. CPU Only is the third flag (`+0x36`) of the player's
block of the options in the file's header (`EEGameOptionsPlayer::Save` 005248d5), block `n` less one
for player `n` **[sure]**: the setup of a game on the scenario keeps such a slot for a computer. Test
`tests::computer_only_is_saved_in_the_header`.

The diplomacy page (`editor/diplomacy_page.rs`; `DiplomacyPanelBuild_005672ac`) is a triangle of
buttons, one for each pair of players in use (00568279), each showing the greater of
the pair's two stances (0056842d): a press (00567277) turns it between allied and hostile, and
both players take it when the page is left (005688b9) **[sure]**; the port writes the press at
once, and leaves a pair nobody presses as the file has it **[port]**. Beside it stand the Game Options: their boxes are the header's and the world chunk's
(`EEGameOptions`), and the unit limit's slider runs over `dbworld` row 0x1a's range
(`DiplomacyPanelBuild_005672ac`). Test
`diplomacy_page::tests::the_page_sets_the_stances_and_the_options`.

The tech tree page (`editor/techs_page.rs`) has four radios (Units, Buildings, Heroes,
Technologies) and two lists, the techs enabled and those disabled for the player. 00566600 sorts
every tech by the class it makes into the four; `FillTechLists` 0056676c lists those with the
listed flag (`+0x7e`), by name, or by epoch and name with `"%d: "` before each under Display
Epochs (`FUN_00587a5f`). The four buttons (`EESEBSelect::Select` 00563603) move the chosen line or
all of them: `FUN_00587781` sets each tech's disabled flag with its spreading
(`EETechTreeNode::SetDisabled` 005bf3b3), so disabling takes along every tech that needs it and
enabling every tech it needs, and then picks the next line left. The lines that would go along are
marked (`CopyData` 005874e6, a bar of pure blue behind each by `DrawPolygons` 0058765f).
The flag is the third of a tech entry's three in the player's stored tree
(`scenario::players::set_techs_disabled`) **[sure]**. `SaveState` (005bc632) stores only the
nodes with a state, so a tech disabled for the first time gains an entry and one left with no state
loses its own (the port adds new ones after the rest **[port]**). A held `>` or `<` moves a line again
after 500 ms and then every 200 (0056354f, its polls 00919dd0 and 00919da8) **[sure]**. A player stored without a tree (a blank map's, as the
port writes it) has an empty page **[simplified]**. Test
`techs_page::tests::a_tech_disabled_is_saved_with_what_needs_it`.
 The starting epoch raises the highest with it (00568f75, 005bc8f6).
Set All Players (`CopyFirstPlayerToAll` 00566571) copies row 0 to every player's with
`EESEPlayerRow::CopyFrom` (0056a144): only what the page shown holds and both rows have, so never a
name or a colour **[sure]**. The eight boxes of the computer page are bytes of the tuning block
(`scenario::players::Toggle`): the nine flags at its byte 437 are the player's `+0xefc`, `+0xefb`,
`+0xf00`, `+0xefe`, `+0xefd`, `+0xeff`, `+0xf01`, `+0xef4` and `+0xf02` in that order, and the
citizens' share (`+0xbdc`) is at its byte 101 **[sure, from `EEComputerPlayer::Save`]**.

### 8.3 References, sorts and the effect kinds

When a record of the five pools moves or goes, the manager renumbers every word that names its
pool: 005a2b4e, 005a2c9e and 005a2e70 for one place, and 005a2a1b, 005a2b0d, 005a2c1f, 005a2d8d
and 005a2f27 through a map of every place, in which a place that is gone becomes 0 **[sure]**. The
map form serves the sorts (A-Z, `AlphaSort` 0056c6fe: 0059feb8, 0059ff9d, 005a00ed, 005a0213 and
005a046b), which order a pool by its names' bytes with the library's `std::stable_sort`, not the
introsort of `game::stl_sort` **[sure]**. The port is `editor/trigger_remap.rs`.

An object is also named by the effects' lists at `+0x8`, the objects of Create AI Military Group,
kept in the objects' order (`AddObject` 00573a09). Every effect kind's `ReadControls` is read and
its words are edited (`trigger_form/effect_page.rs`): a place is an area or an object by one
radio, whose byte is `+0x18f` for the camera and the flare, `+0x189` for what the camera faces and
the AI's target, and `+0x192` for a calamity or a graphic, the last with words of their own
(`+0x12c`, `+0x130`) **[sure]**. Task-Object's and Task-Area's orders past the six are the
calamities, index plus 6 (00579640) **[sure]**. The kinds' rectangles (`ShowControls`) are ported
for every kind (5.0.3).

### 8.4 The form: its buttons, the Map and Units tabs, Hide UI and leaving

**The form [sure].** An 800 by 600 design whose panel starts at y 438. `DrawBackground` tiles the
picture `scenpart` by 256 over the strip; the Units tab tiles `scenunit` by 255 over a column 225
wide (0058be5d), the trigger screen `scenpart` again over its own rectangle (0056ca40), and a full
tab (Players, Story) shows the whole parchment instead (0058f0d0). At y 567 are the seven tabs and,
from x 415, the file buttons Quick Load, Quick Save, Save, Load, Test and Exit (0058eca2). The
port is `editor/panel.rs` and `editor/toolbar.rs`; the tips are drawn over the buttons **[port]**.

**The map's view [sure].** The scene is drawn into a rectangle of the screen, not behind the
panel (`SetGameView` 0058f883, `FUN_005351e8`): 800 by 438 from the top left as the editor opens
(0058f363), from x 225 beside the Units tab's column (`OnShow` 0058bf37, again 800 wide as it is
left, `OnHide` 0058bd25), 279 high over the trigger screen (0056ce77) and 438 again under Hide UI
(0056c7d7). The camera projects into it, so its target is the view's centre. Under the editor's
flag the rectangle is not scaled to the screen; the port scales it from the design as it scales
the panel **[port]**. The port is `editor/map_view.rs`: the frame draws the scene and the ghosts
into a buffer of the view's size, and every question of what lies under the mouse (the tiles,
the units, the lasso, the right button) reads the mouse through `View::pixel` and the view's
size; test `map_view::tests::the_scene_fills_the_view_only` writes
`game/compare/port-editor-view-*.bmp` at 800 by 600 and 1280 by 720.

**The Civilization Builder button [sure for the button, likely for Exit].** Control 0x11 of
`CreateScenarioEditorMainButtons_0058e79a`, 31 square 12 right of the last tab (307, 567), its
icons at (192, 116) and (224, 116) of `SE Buttons`, its tip 0x2159. It opens the builder as the
Game Tools menu does, with the editor's flag (`FUN_00668925`); the port's Exit closes it back to
the editor. After each save (`CivBuilderWriteCivilizationFile_00668089`) every player from 1 whose
civilization's name with `.civ` is the file's name is listed for `EEAResetAllPlayerInfo`, which
gives each the file again. The port is `editor/civ_tool.rs` and `Menus::for_editor`: the players
take the file's civilization as the players tab's combo box gives one, in one step of the
history, the names compared without case **[likely]**; test
`civ_tool::tests::a_saved_civilization_goes_to_the_players_using_it`.

**The Map tab [sure].** Three radios (Blank, Random, Seed; 005916ad) each show their boxes: a side
for each way from 15 to 400 and the terrain; a size and a type; those and the seed, a number to
1,000,000. Create Map (00593a23) makes the blank map or the random one, drawing a seed unless the
Seed radio's was typed. A blank map (005955fe) resets the world first, which keeps the players
and drops every unit, trigger and text, and then runs the terrain brush over the whole of it when
its terrain has an object chance, so forests come with their trees. The port is
`editor/map_page.rs`, `Editing::new_map` and `Editing::scatter_map`.

**The Units tab [sure].** The column has World Player and Players with the player's box, the six
kinds' icons, the three sorts and the list of 24 lines (0058a70e); the panel Move, Copy, Delete
and Place, the cargo, and the rotation button, whose arrow is one of two bitmaps turned by
quarters (00589fdd, 0058a406). The port is `editor/units_page.rs`.

**The status box [sure].** Under the column, the first unit chosen: its icon 30 square at (6, 451),
its name at x 40, the bars 51 by 35 at (6, 489) and (6, 526), and from (62, 466) its stats 20
apart, an icon of 17 and the value, the first five in one column and the rest from (156, 486)
(`BuildStatusBoxControls_00594c3f`, filled by the game's own 006549c1). "Armor" (0x76d7), over the
second column, is made hidden and nothing shows it. The port is `editor/status_box.rs`, which asks
the editor's world what the game's panel asks; its own buttons moved to x 566 **[port]**. A click on a
stat, or on the bar of the hit points (stat 9) or of the flight time or mana (8), changes the class's upgrade level for its player, the left button up and the right down
(`EEUIEStatusBoxUpgrade::ProcessEvent` 004058e7; sounds 0x207 taken and 0x208 refused, and a tip
naming the upgrade); a garrison's bar shows the tip but takes no click (006549c1 clears its
`+0x14f`, which 00652faa and 006530f4 test): `status_box::click_stat` over `scenario::upgrade_levels`.

**The player's colour [sure].** The button is one of the first three pages'; each release takes the
next of `dbcolortable`'s sixteen (0063e1e6, wrapping in 0063e222). Leaving the tab writes the
parts into the player (`+0x438`) and the place into the header's options (`+0x24`), 0056ab3f.

**Hide UI [sure].** A box on the Triggers tab alone (0x12, string 0x215a), ticked while the trigger
screen shows; cleared, the screen goes and the map has the view down to the panel (0059f2b8).

**Keys [sure].** The semicolon (0x27) quick saves and the slash (0x35) quick loads; on the Units
tab 1 to 8, and with Alt 9 to 16, choose the player (0058f997). The constructor's own (0058d3e1):
Ctrl with S and L save and load the triggers alone, the backquote held turns the camera, Home
(0xc7) turns it back, `[` and `]` zoom (005c913c) and Tab steps the see-through modes (0064a102).
`editor::see_through` has Tab's modes: the units one shows
through are found from the world under the editor whenever the units change. The chat line each
step queues (event 0x418) is not shown here **[likely]**.

**Leaving [sure].** Exit asks whether to save (string 0x271e); Yes opens the save screen and leaves
once it is done, No leaves at once, Cancel stays. It goes back to the main menu (0058f2b8). Load
opens the load screen on the scenarios and starts the editor on the one chosen. The port's editor
is a process of its own, so leaving starts the menus' (`Leaving`) **[port]**.

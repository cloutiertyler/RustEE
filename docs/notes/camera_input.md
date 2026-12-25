# Camera, selection and command input: what the original does

The list of everything the original's camera, mouse selection, right-click orders, pointers,
waypoints and hot keys do in play, each with the functions behind it, and how far the port has
it. The milestone "Camera, selection and command input" (`progress.toml`, `camera`) is measured
from this list (`cargo progress`, the `features` measure): a row ending `ported` counts whole,
`partial` half and `missing` nothing. A row is `ported` only when the port does what the
functions do; the gaps of a `partial` row are in the note it points to. The details live in
`notes/interface.md` 7 and 9 and `notes/rendering.md` 9.5.

Things the original has that play never reaches are left out of play (the editor has them, `crate::editor_camera`, 2026-12-03: Rotate on the backquote held, Home for the home rotation, F2 for the zoom mode; Revolve's key is not read): the camera's rotation and
revolution and the return to the home rotation (`EEUIERotateCamera` 005d5e71,
`EEUIERevolveCamera` 005d5dd9, `EEUIEReturnToHomeRotation` 0058ca2a, `Rotate` 0051dcbe,
`Revolve` 0051db63, `SetTargetFirstOrientation_0051ea3e`, `SetTargetSecondOrientation_0051eaf7`)
act only in the "Isometric" zoom mode inside the scenario editor; a double click on the path
point would select its patrol group (`EEMSelectPatrolGroup` 0x74, `QueueSelectUnitsMessage_0040337d`),
but the picker never lists the path point (`AddUnitToPickList_0050f6e2`), so no click reaches it.
The centre-camera action (`EEACenterCamera::Execute` 00401e3f) is the scenario editor's: its
constructor (00560179) is called only by the editor's object list and its centre-on-area event
(`EESEEObjectUnitSelect::ProcessEvent` 00560115, `EESEECenterCameraOnArea::ProcessEvent`
005601c5); it centres on the point keyed as a cut with the zoom kept (`CenterOn`, `SetZoom` with
`DAT_00918db0`, `FUN_0051ee1d`), or on a camera object (359) takes
the object's own view as a cut: its model's focus point, along its facing, at zoom 0 of mode 3,
which is level and on the point, and then the isometric mode again (`editor::CameraTo`,
`Editing::camera_view`).

The editor's camera is the perspective one (`view::scene::Camera::editor`): `Open` 0058f363 sets
zoom mode 2 and the home rotation (yaw 45, pitch −35), the flag `DAT_0091986c` gives it mode 3's
offsets (0 to −42) and rear plane (58) whatever its mode and keeps its front plane at 0.1, and its
eye is held 0.4 above the ground but to no least height. A scroll and a zoom glide, as in the
isometric mode (`crate::zoom_glide`).

## 1. The camera

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| Edge scroll: the step `(zoom + 0.5)(setting + 0.5)·0.25` every 25 ms on the outermost pixel | `EEAScroll::Execute` 004050fc, `SetEdgeScrollDirections_004051a0` | `view::steering`, `scene::steer` | ported |
| Arrow keys scroll by `0.05` the same law | `EEUIEKeyboardScroll::ProcessEvent` 005c9070 | `view::steering` | ported |
| The middle button's grab scroll: the pointer frozen, the mouse's own counts | `EEUIEGrabScroll::ProcessEvent` 005c8f00, `RTSMouse::UpdateFromDevice` 00510e5d (`+0xa4`) | `crate::hand` (`take_counted`), `platform::Window::{set_pointer_frozen, take_counts}` (input 6) | ported |
| The scroll's limits: the ground ray and the edge planes against the map's edges | `EECameraControl::Scroll` 0051e2e6, `GroundPointAlongRay_0051d5af`, `ClipRayToMapEdges_0051d704`, `GETerrainMesh::InitializePlanes` lle 1003bcd1 | `view::scroll_limits`, `crate::scroll` (a scroll lets go of the followed unit, as `FUN_0051ee2e`/`FUN_0051ee45` do; the isometric mode's scroll glides, `crate::zoom_glide`; the lock is a cinematic's hold of the camera and the input; leaving zoom mode 3 is the row below's gap) | ported |
| The wheel's zoom, 0.05 a notch, 0 to 1 | `EEUIEWheelZoom::ProcessEvent` 005d9417 | `view::steering::zoom_by_wheel` (not its zoom mode 3 case: outside the editor, in mode 3 the wheel puts the mode back to 0 and the zoom to 1.0 and cuts, `FUN_0051ee01(0)`, `FUN_0051e790`, `FUN_0051ee1d`; the port has mode 3 only in a cinematic, which holds the input) | partial |
| `[` (0x1a, farther) and `]` (0x1b, nearer) held zoom, in a game (64d35e, 64d390) and in the editor (58db48, 58dba8) | `EEUIEHotKeyZoom` 005c913c | `view::steering`, `scene::steer` (until 2026-12-20 the port had = and − here, which change the game's speed, and not the brackets) | ported |
| Zoom's offset and pitch, keyed as a 0.3 s glide, a scroll cutting it | `SetZoom` 0051f2f3, `BuildZoomKey_0051ddd7`, `SetTargetKey_0051e79c`, `Scroll` 0051e2e6 | `crate::zoom_glide` (pitch and offset; the key's turn round a centred unit is reached only by the cinematic camera, `view::cinematic`, camera 8) | ported |
| F2's zoom modes, the perspective camera | `EEUIEMGTogglePerspective` 0064a20d | `view::scene::ZoomMode`, `Camera::zoom_to` (the isometric mode keys the offset and keeps the pitch; `CameraPitchForZoom` 0051da2d's mode 2 and 3 branches are never used by play: `BuildZoomKey` and `Scroll` skip the orientation in mode 2, and mode 3's law is `view::cinematic::pitch`) | ported |
| Centring on a point or unit: a cut, every caller in play setting the cut flag (`FUN_0051ee1d`) or jumping | `CenterOn` 0051ec85, `SetTargetKey_0051e79c`; the minimap 0040373e, the saved group 004bc636, the hot keys 005d8bf0, the events 00404ce0 | `Camera::look_at`, a follow let go | ported |
| The minimap moves the camera, held to the camera's bounds | `EEAMiniMap` 0040352c, `CenterCameraOnTargetClampedToView_0040373e`, `QueueCameraMoveToMouse_0065eafa` | `crate::minimap_mouse` | ported |
| Following a unit, let go as `UpdateFrame` does | `FollowUnit` 0051f23f, `UpdateFrame_0051ee75`, `CameraFocusPointOfUnit_0051d890`, `SetTargetKey_0051e79c` | `crate::camera_keys`, `crate::focus_points` (the model's point, glided to at 15 or the unit's speed times the game's; a zoom while following cuts; the zoom key's turn is never reached by a follow, camera 8) | ported |
| The eye kept above the ground, the front clipping plane | `KeepAboveGround_0051cc45`, `ComputeFrontClip_0051ce31` | `view::cinematic::Pose::cleared_by` (`KeepAboveGround`, exact: the cinematic camera's at 0.1, the person's at 0.4 through `Camera::lift`, set each frame by `main::keep_above_ground`, the whole view lifted and the key untouched; free only with no unit followed); `view::scene::Camera::front_clip` (`ComputeFrontClip`, camera 10: the frame's front plane, also the picker's near plane) | ported |

## 2. Selecting

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| A click: alone selects (0x48), Shift adds and never removes (0x76), Control toggles (0x49), nothing with no modifier empties (0x4b) | `EEAMouseClick::SelectAtMouse` 00403c1e, `EEMAddUnitToSelectedGroup::Execute` 004b3395 | `lasso::click` | ported |
| What the picker lists: not the path point, ambient objects or unit classes 9, 11, 12, 20 | `AddUnitToPickList_0050f6e2` | `kinds::pickable`, `select::picked_at_all` | ported |
| The unit under the cursor: the cursor's ray against each listed model | `FUN_0050ec37`, `GEPhysicalModel::Intersects` | `crate::picker` (the box pass at 0.9 and 1.2, the triangle pass, the choice by depth and priority `FUN_0050e34b`; `GetPixelSize` lle 10035449 as `Projector::pixel_size`; the ray between the near and far planes with the tolerance 3 over their difference; the frame's draw list is the port's class filter and the feet after as the fallback) | ported |
| Another player's unit is viewed, not selected, unless the selection has a leader | `EEPlayer::SelectUnit` 0055b2e2, `AddUnitToSelection` 00554e85 | `select::viewable`, `Selection::released` | ported |
| What still holds a resource without hit points is picked, viewed and gathered from: a tree, mine or patch from its first take on, an animal's body; not the Farm (0x2a), nor one with nothing left | `AddUnitToPickList_0050f6e2` (asks no hit points), `EEPlayer::SelectUnit` 0055b2e2, `IssueRightClickOrder` 00403cf1 | `picker::remains`, `picker::stands` | ported |
| A box: the person's living listed units in it, those not buildings, or one building alone | `EEUICSelectUnits::MouseLButtonUp` 0064366c, `CollectUnitsInFrustum_0050e5ba` | `lasso::picks`, `Selection::found_in`, `crate::frustum` (the models against the box's frustum, as `FUN_0050e813` and `FUN_0050e9e9` do; the world's units are walked, not the frame's draw list) | ported |
| The box's rule: Control 0x50 before Shift 0x4f before 0x4e | `QueueSelectUnitsMessage_0040337d` | `lasso::Rule` | ported |
| The message carries 63 units, by the ids' middle bits; its `Execute` takes finished units | `EEMSelectUnits::EEMSelectUnits_004bd072`, `FUN_004bd15a`, `EEPlayer::SelectUnits_0055b3fb`, `AddUnitsToSelection_00554887` | `lasso::carried`, `lasso::apply` | ported |
| Control's box puts each unit in or out, an unfinished member out, the viewed unit cleared | `EEMAddAndRemoveUnitsFromSelectedGroup::Execute` 004b2ee6 (disassembled), `SelectUnitsByIds_00554640` | `lasso::apply` with `Rule::Toggle` | ported |
| A double click on one's own living unit: its object on the whole screen, 32 and 480 together, buildings too | `EEUICSelectUnits::MouseLButtonDoublePressed` 00643583, `EEUnitPicker::PickUnits` 0050f589 | `Selection::all_of_kind` | ported |
| A double press: two button presses under 250 ms apart, two key presses under 450 ms | `ISMouseButton::CheckForDoublePress` 1004c97f, `ISKey::CheckForDoublePress` 1004aa8f | `crate::presses`, `select::DOUBLE_CLICK` | ported |
| The drag's box drawn | `EEUICSelectUnits::DrawPolygons` 00643274 | `Selection::draw_drag_box`, `select::drag_lines` (eight `GELine`s, four black a pixel down and right, four white) | ported |
| While a box is dragged, the units its release would take are drawn as selected: rings and bars (each frame, with the lasso's `+0xd1` set, `EEUnitPicker::PickUnits` 0050f589 fills the set `DAT_008d2a90`, which `FillRenderRecord_00502622` reads; the scenario editor's lasso does the same through 0050f45a) | `BuildObjectRenderQueues_00503b83` | `Selection::boxed_now`, `Selection::rings`, `Selection::health_bars`; the editor's `editor::marks::Marks` | ported |
| The selection's sweep: a unit leaves as it is taken off the map (boards, garrisons, lands), and one selected while held stays; the dead leave (**[port]**, the original keeps a dying unit until its body enters UnitRotting, 6002) | `EESelectedGroup::RemoveInvalidUnits` 005f960d, `TakeUnitOffMap_005ef8a8` | `Selection::sweep` | ported |
| The selection's kind mask, or-ed from its classes', afresh when the last of a class leaves | `EEUnitClass::EEUnitClass` 0061c35b, `EEGroup::AddUnit` 005f62fd, 005f6dca | `crate::kinds` | ported |
| Saved groups: Control creates, a digit selects, twice centres, Shift adds, Alt centres; the buttons | `EEUIEHKSelectGroup` 005d8b36, 005d8a13, 005d8a72, `EEUIBSavedGroup::MouseLButtonUp` 0063f85e, `EESavedGroup::RemoveInvalidUnits` 005f912f | `Selection::group`, `group_button` | ported |
| The icon bar's clicks: select, Control's class, Shift's collection, the right button's removal and unloads | `EEUICUnitIconBar::MouseLButtonUp` 006443eb, `MouseRButtonUp` 006446e0, `MouseMove` 006447d9 | `crate::icon_bar` | ported |

## 3. The right click

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| The ground: one move on the selection, with the formation and its facing | `FUN_0040373e`, `EEMPathTo` 0x4d | `Selection::walk_group` | ported |
| The right button's drag: the facing the person sets by dragging, taken from the press to the cursor's ground once it is 0.02 of the screen's height away; a plain click's from the selection's centre; "facing required" and "use formation" with them | `EEUICCommandUnits::MouseLButtonDown_00641c7f`, `MouseMove` 0064198c, `MouseRButtonUp` 00641b53, `IssueRightClickOrder` 00403cf1 (`notes/interface.md` 7.3.1) | `crate::command_drag`, `Selection::order` | ported (the arrow's picture not) |
| A unit: the order decided once for the selection by its kind mask (gather, repair, heal, board, attack, walk to the point or the unit), an unseen unit the ground | `EEAMouseClick::IssueRightClickOrder` 00403cf1 | `orders::decide` | ported |
| Healing by the right click | 00403cf1, `CanHealUnit_00630e07` | `orders::infer_on`, `World::right_click_heals` | ported |
| Drop-off (0x61), smart farmers (0x8f) on a granary or a farm, the transports by kind, return to base (0x90) | 00403cf1, `SelectGroupMemberForOrderFlag_00403ade`, `EEMDropoffResource::Execute` 004b586f | `orders::decide`, `game::behavior::dropoff` | ported |
| A selection of buildings' right click: the rally (0x66) at the click, on a unit too; an airport's planes on the world's stock | 00403cf1, `EEMSetRallyGoal::Execute` 004be00d | `orders::decide`, `Action::SetRally` with the unit under the cursor, `game::rally` (`notes/actions.md` 5.4) | ported |
| The minimap's right press: rally for buildings, else the move | `QueueRallyOrMoveFormationMessage_00403542` | `crate::minimap_mouse` | ported |
| Shift queues the order (bit 0 into the move, attack, gather, repair) and waypoints on the ground | 00403cf1, `SetGoal_005dd436` | `orders::shifted` | ported |
| Smart farmers on a farm with exactly one granary beside it, for a selection of more than one: 0x8f on that granary (the farm's own object 0x2a, the granaries of `FUN_0062fb49`, a list of exactly one); Shift into it never read, return to base and the rally's append byte | 00403cf1 (the branch at 0040424a to 0040434c), `FindAdjacentGranaries_0062fb49`, `EEMSmartFarmers::Execute` 004be8b4 | `orders::gathered`, `World::lone_granary_beside` (input 6: unit tested), `orders::shifted` | ported |

## 4. The pointer

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| The 24 pointers, loaded and drawn | `RTSMouse::virtual_1` 00510abc, the `EEMouse` loader 004ffede | `pointer::Pictures` | ported |
| The modes' pointers: build, gate, cast, rally, garrison, unload, attack ground, patrol, heal | the mode handlers (`notes/command_panel.md` 3.6) | `pointer::for_aim` | ported |
| The hover pointer's frame: no mode, a living leader, the mask, a held unit invalid, later kinds winning | `PickHoverPointer_0065029e` | `hover::pointer` | ported |
| The selection's buildings: attack, or invalid when unfinished against an armed enemy | `HoverPointerForKind10_0064eb64` | `hover::buildings` | ported |
| Citizens: gather, attack, build on one's own damaged building, board | `HoverPointerForCitizens_0064ec5f`, `FUN_0062a7b6` | `hover::citizens`, `kinds::boards` | ported |
| Fighters: board, patrol, attack, no sight for the short-sighted | `HoverPointerForSoldiers_0064f128` | `hover::soldiers` | ported |
| Fishers: gather | `HoverPointerForGatherers_0064f1e0` | `hover::fishers` | ported |
| Priests and healers: heal, board, convert, protected conversion | `HoverPointerForHealers_0064f232`, `EEUCBasicPriest::virtual_55` 00600381 | `hover::healers`, `World::conversion_protected` | ported |
| The attack test: attack or too close by each member's minimum range | `HoverPointerAttackTest_0064ee0f`, `CanAttackTarget_004c02a3` | `hover::attack_test` (the parked planes of an airport or carrier each in their own place and range, a member holding units skipped, the model's centre placed for a modelled target) | ported |
| Whether the target is in sight | `IsUnitVisibleToPlayer_00631b64` | `select::in_sight`, `World::sight_on` (the early true of a player whose sight is off) | ported |
| Which units may be targets of the mouse | `IsTargetableClass_00631a09` | `kinds::targetable` | ported |

## 5. Hot keys

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| Tab and comma: the idle citizens and soldiers, Shift adding | `EEUIEHKUnitSelection::ProcessEvent` 005d8bf0 | `hotkeys::Hotkey::IdleCitizen`, `IdleMilitary` | ported |
| H and Control with a letter: the next building of a type | 005d8bf0, `EEUIFMainGame::EEUIFMainGame` 0064c8b0 | `hotkeys::Hotkey::Cycle` | ported |
| The keypad's + and −: the game's speed | `EEUIEMGChangeGameSpeed` 0064a2a3 | `hotkeys::Hotkey::Speed` | ported |
| Return the chat, F10 the options, Page Up the chat log, F3 pause, F11 the clock | 00649a13, `EEUIEMGDisplayOptions` 00649a6f, 0064a58d, 00649f9a, 0064a050 | `crate::hotkeys` | ported |
| Alt with S, D, G, A: the stances | 0064a394 | `hotkeys::Hotkey::Stance` | ported |
| Delete: the group's leader deleted; with Shift every member (the message's mode) | 0064a084, `EEMKillUnit::EEMKillUnit_0064a68b`, `Execute` 004b7ed0 | `main::delete_pressed`, `original_orders` (`notes/interface.md` 9.4) | ported |
| F1: leave a game the scenario editor's test play started, for the editor waiting on it; single player, no replay | `EEUIEMGEnterScenarioEditor::ProcessEvent` 00649c49 (bound at 0064c8b0 between Space and F2) | `hotkeys::Hotkey::Editor`, `main` (`session.from_editor`), `editor::test_play` | ported |
| Escape: the mode cancelled, the pointer back to normal | `EEUIEMGCancelUpdateState::ProcessEvent` 00649fee | `session::Escape` | ported |
| Space: the next event; the period: follow | 005d8af8, 0064a1b3 | `crate::camera_keys` | ported |
| Alt+F: the flare | `EEUIEMGFlareMode::ProcessEvent` 00649b51 | `hotkeys::Hotkey::Flare` | ported |
| A, B, D, F: the nearest of the person's planes of a kind, unless the panel has the bare letter | `EEUIESelectClosestAircraft::ProcessEvent` 005d9090, `IsAircraftOfKind_005d9298`, `UIForm::UpdateKeyboard` lle 1007280c | `crate::aircraft_keys`, `main::airplane_keys` (the tile's centre under the mouse; a head goal other than a location passes it over) | ported |
| Control with Alt or Shift and Z: attack a player | `EEUIEMGAttackPlayer::ProcessEvent` 0064a0b9 | `hotkeys::Hotkey::AttackPlayers` (Control with Alt or Shift and Z; none while a replay plays or with more than one person), `Action::AttackPlayers` | ported |
| Shift alone: the shift mode, entered as it goes down and left as it comes up; the physics repeats the exit every four seconds while Shift is up | `EEUIEMGEnterShiftMode` 00649adf (vtable 008348d4), `EEUIEMGExitShiftMode` 00649b18 (008348e8), `EEMEnterShiftMode::Execute` 004b5f36, `EEMExitShiftMode::Execute` 004b6045, `EEPhysics::CheckExitShiftMode_00547a03` | `crate::shift_mode`, `game::command::Action::ShiftMode` | ported |
| F5 (not F4, which is `EEUIEMGInGameLoadAndSave` 00649d51): the see-through modes 0, 1, 2 with their chat lines; mode 2 draws trees at 0.35 | `EEUIEMGToggleShowHiddenUnits::ProcessEvent` 0064a102 (vtable 0082f6d8, bound to F5 alone at 0064db19), `ComputeObjectDrawOpacity_005044d7` | `crate::see_through` (`ModeOne`: mode 1's marks and looks, slot 16 of `EEUnit` 0061648e and `EEComplexUnit` 005ea87e, the flag 0x10 as a unit moves (00617030) and as mode 1 begins; a move is seen frame to frame, and a hider cloaked and hidden from the person, enemy to them, takes the tree's path and marks nothing, `Object::shrouded`, 005ea87e's first test) | ported |
| The hot key groups the form enables: groups 0 and 2 always on, so none of the form's keys is ever off (`notes/interface.md` 9) | `FUN_0064fbb3` (called once, with 0), `UIForm::AddHotKey` 1007001c, `SetHotKeyGroupEnabled` 10071db3 | `hotkeys::one_a_frame`: the walk from the last key added, one key without the flag a frame (`UIForm::UpdateKeyboard` 1007280c) | ported |

## 6. What is left (2026-11-28, camera 6)

Camera 4 put the rally on a unit into the simulation (`game::rally`: the click's unit decides
the goal, kept in goal queue 1, saved, and taken by each unit trained), gave the airplane keys
their head-goal test, and ported the picker's two passes and its choice (`crate::picker`).

- **The zoom's glide** carries the pitch and the offset; the original's key also carries the
  point looked at and turns round a centred unit (`BuildZoomKey_0051ddd7`: with a centre unit
  and an attached one that differ, the key's yaw and pitch become the angles from the attached
  unit's focus point to the centre's, `UMArcTan2(-dx, dy, acos(-dz) - pi/2)`) **[gap]**.
- **The scroll's ground-ray limits** (`EECameraControl::Scroll` 0051e2e6,
  `GroundPointAlongRay_0051d5af`): the step `(zoom + 0.5)` times the input turned by the
  camera's transformation, with the camera's ground axes tried in turn when the turn leaves
  nothing, normalised and scaled back to the input's length; the new point dropped onto the
  ground (`DAT_0082c6d4` 0.4 above it, `DAT_0082c6d0` 0.1 in zoom mode 3) when it lies within
  `_DAT_0082c6d8` (10) of the camera key's offset, then tested against the world's four edge
  planes (`DAT_009183bc+0xca8`, `+0xcc0`, `+0xcd8`, `+0xcf0`) and pulled back along each.
  `view::scroll_limits` ports the rules (2026-11-28, camera 5). **Camera 6 (2026-11-28)
  traced the planes and wired the scroll.** The planes are the terrain mesh's: the mesh sits at
  `RTSMap + 0x1c`, so `+0xca8..+0xcfc` are its front, back, left and right planes
  (`GETerrainMesh::GetFrontPlane` lle 10006270 `+0xc8c`, `GetBackPlane` `+0xca4`,
  `GetLeftPlane` `+0xcbc`, `GetRightPlane` `+0xcd4`), each a point and a unit normal into the
  map, built once by `GETerrainMesh::InitializePlanes` (lle 1003bcd1) from the tile rows'
  first columns (`+0x17b57c`; `height − 1` for row 0, `width − 1` for the last,
  `CreateFlatMesh` 1003918d) and the row count (`+0x17c6d0`): front and right through
  `(width, width + height)` with normals `(1, −1)` and `(−1, −1)`, back and left through
  `(height, 0)` with `(−1, 1)` and `(1, 1)`, normalised. `0x4ff7ef` only reads them (the
  minimap's view outline). `Scroll` itself, read from the disassembly: the step is turned by
  the camera's whole transformation (`+0x84`, the interpolated frame `UpdateFrame` sets, so
  the pitch shortens the forward part before the step is normalised), the line from the point
  looked at (`CameraKeyLerpOffset` at the key's progress `+0xd8`, not a key) runs through
  `GroundPointAlongRay`; the ground is used when the key's position (its offset along the
  view, `BuildZoomKey`) lies within 10, or the point is under sea level; near, the ground
  under the middle of the view's bottom edge plus the drop raises the point (the screen point
  is `(+0x274, +0x278 + +0x268)`, the viewport's centre across and its centre plus half its
  height down, through `ScreenPointToWorldRay_00512075` and `EEMap::PickTileUnderRay` 005189ac
  with its water flag: the terrain mesh, or the water's plane when nearer; ported 2026-12-14,
  `crate::scroll::bottom_ground`, where the port had met a level plane under the centre); then the point is moved onto the
  left or else the right plane when on or outside it (`IsPointOnOrBelowPlane` lle 10025f0f,
  a line along the normal), and onto the front or else the back. The port's `Camera` keeps
  the target, yaw, pitch and offset that stand for `+0x84` and the key.
- **The picker:** walks the frame's pick list from its end, the order `BuildObjectRenderQueues_00503b83`
  files the drawn units in: the terrain's visible tile rows (`GETerrainMesh::GetVisibleTileRow`,
  rows ascending from `GetTileRowsInVolume` lle 1003c154, each from its lowest column), each
  tile's object list newest first, a unit filed at the first tile that lists it
  (`crate::picker::drawn_order`, `World::tile_listing`, 2026-12-14); the box and the drag's highlight walk
  the same list. The list
  leaves out a record drawn fainter than 0.35 (`AddUnitToPickList_0050f6e2`'s fourth argument
  is the record's opacity, `+0xfc` of a unit's record and `+0x24` of a plain object's, which
  `ComputeObjectDrawOpacity_005044d7` writes there; `_DAT_0082c498` = 0.35): an enemy's cloaked
  unit cannot be clicked until its fade passes about 0.83, nor a building faded at the camera's front plane (`picker::near_fade`), see-through trees (exactly 0.35)
  can (`crate::picker::OPACITY_LEAST`, 2026-12-14). With F5's see-through mode on, the choice takes every hit's depth as within the tolerance (`+0x2ac`, copied from `DAT_00919448` by `FUN_0050f663`), so the priority alone decides between hits (`picker::replaces`).
- **The rally:** ported (camera 7, below).

Camera 6 (2026-11-28) traced the edge planes and wired the scroll (above; `crate::scroll`), and
gave F5 its see-through modes (`crate::see_through`; the key is F5, not F4, which is the in-game
load and save). What it read of the rest, for the next agent:

- **The zoom key's turn round a centred unit** (`BuildZoomKey_0051ddd7`'s branch with a centre
  and an attached unit that differ) is reached only by its callers outside play's keys: the
  period's follow (0064a1b3) calls `FollowUnit` 0051f23f with the attached unit either none or
  the followed one, so its key is the pitch alone or `UnitViewOrientation`; `SetZoom` 0051f2f3
  rebuilds around the kept `+0xd0` and `+0xd4`; the callers that can make the two differ are
  `EEACenterCamera` (00401f17, the editor's) and the trigger effects at 005a47e9 and 005b056f
  (read by camera 7, below).
- **The attack-player key** sends `EEMAttackPlayers` (0x70: the local player at `+0x10`, the
  event's byte `+0x10` at `+0x14`, 0 for Control+Alt and 1 for Control+Shift at 0064d8c6 and
  0064d903), unless a replay plays (`DAT_0091984c + 0x2e`). Its `Execute` (vtable 00829118
  slot 10, 004b3851) calls `FUN_005346e4(player, flag)`: every living computer player's AI
  (`player + 0x9b4`) runs `FUN_0046ffb7(player)`, the enemy-wonder attack
  (`EECPCombatManager::AttackEnemyWonder_00472427`, the alert 0x30d4, the attack and defence
  timers halved), and with the flag `FUN_004700e9`, the defence (`DefendWonder_0047283e`).
  The simulation's side is ported (`Action::AttackPlayers`, its tags in the save and the wire,
  the original's 0x70; `computer::wonder_response`, `notes/computer_players.md` 5.1.1): the
  unit both aim at is the sender's most valued (`FUN_00470ff5`), not a wonder. The app's key
  sends it (input, 2026-11-28).
- **The shift mode** is simulation state: `EEMEnterShiftMode::Execute` (004b5f36) sets the
  sender's `player + 0xb49` (and for the person `DAT_009197a8 + 0xa0`), `EEMExitShiftMode`
  clears it, and `EEPhysics::CheckExitShiftMode_00547a03` sends the exit every four seconds while
  the flag is set and the left Shift (0xe1) is up. `EEUCBuilding::AirplaneAvailableToLaunch_00600a5c`
  reads the owner's flag (`FUN_005f5b1c`) in its human branch. **Ported by camera 7** (below).
- **The rally on a container** (`EEMSetRallyGoal::Execute` 004be00d, read again): for the
  sender's living container with room (`class + 0x550 > 0`, `+0x08`, `+0x3c > 0`), when the
  container's head goal (`+0x1f0`) is not already a load-garrison goal (type byte 12 at `+5`),
  the message builds `EEUGLoadGarrison(container, …, 1)` (00614120); a goal that is not valid
  (`+0x70` 0) is deleted and nothing is kept; else it is pushed on the container itself
  (`PushUnitGoal_005f05bd`), the container's action set to 12003 when its stats' `+0xac` is at
  most 0 (an immobile building) or 8000, its class slot 29 called, and the rally keeps a copy
  (goal slot 4). With the head goal already a load-garrison goal, the rally keeps a copy of
  it. The airplanes' branch (a selected unit of class 3, not an airport) clears queues 0 and 1
  unless appending, appends each goal to queue 0 (a goal of type 2 cloned without its queue
  argument) and to queue 1, then sets the action 1000 when the current action is 5000, else
  8000, and calls class slot 29. **Ported by camera 7** (below).

Camera 7 (2026-11-28) ported the shift mode and the rally's two branches:

- **The shift mode.** Shift's press and release are the main game form's hot key on 0xe1 with
  any modifiers (`EEUIFMainGame::EEUIFMainGame` 0064c8b0, `AddHotKey(0xe1, 0x7fff, 0x7fff,
  0x7fff, press, 0, release, ...)`): the press's handler (00649adf, not in the export; read from
  the disassembly) builds `EEMEnterShiftMode` (0064a5e0) with the physics' integer clock
  (`DAT_00919774 + 0xd0`) and posts it to every peer; the release's (00649b18) builds
  `EEMExitShiftMode` (00547e5a) the same way. Neither asks whether a replay plays. The clock is
  the message's one field (wire byte 5); `Execute` never reads it. The port: 0x88 and 0x89 are
  `Action::ShiftMode` both ways (`original_orders`, `original_encode`), the flag is
  `Player::shift_mode` (a flags bit, saved), and the app sends it (`crate::shift_mode`), with the
  physics' check counting the step once per tick that ran. The airport's launch check
  (`AirplaneAvailableToLaunch_00600a5c`) reads the flag through the command it finds for the
  airplane's kind (`FUN_005f5b1c`: the goal's unit's owner, the airport's): with the flag set a
  human's airplane takes none of the airport's commands and launches only for its own goal.
  When the airport has no command of the kind, the list's end node is read, but either answer
  leads to the head-goal test, so the port need not model it.
- **The rally on a container** (`game::behavior::garrisons`, `rally_garrison_goal`): as read
  above; the goal is player-initiated (`FUN_00614120`'s last argument 1, where
  `EEMLoadGarrison::Execute` 004b8fef passes 0). A goal that takes nobody is deleted before the
  selection's walk, so the click changes no rally at all (the list of goals is empty and
  `local_6` is 0).
- **The airplanes' rally** (`game::rally`, `airplane_rally`): airplane classes take a rally
  (`dbobjects+0x234` is 1 for the fighters), so a NeoEE peer can send 0x66 naming one. A click
  on the airplane itself (`local_6`) leaves the goal list empty: queues 0 and 1 are emptied
  unless appending, and no action is set. A held airplane takes the goal and is launched by its
  airport rather than entering TakeOff **[port]**.
- **What F5 sees through is buildings as well as trees** **[sure]**: the class byte `+0x618` is
  `dbobjects` 0x3ae, which the schema calls `is_tree` but which is set for 144 classes: every
  tree, and nearly every building, wall, gate, tower, wonder and scaffolding. The modes' lines
  say it ("Normal Hidden Units Mode", "Buildings Always Transparent"), and an original picture
  of a granary with citizens behind it shows mode 1. The byte beside it, `+0x619`, is the trees'
  alone (resource type 3, 0061d466). "Tree" below means a class with `+0x618`. Objects are on
  the list of every tile of their footprint, so a unit behind any far tile of a building marks
  it; a marked gate part marks the parts chained after it (`+0x1d0`). A remembered building in
  the fog is drawn whole (005035ad). In a cinematic the marks are cleared (both slot 16s).
- **F5's mode 1** (`crate::see_through::ModeOne`). `ComputeObjectDrawOpacity_005044d7` asks a
  tree, or an object whose render flag 0x10 is set, its class's slot 16, and draws it at 0.35
  when that answers yes. The flag 0x10 means "moved": `EEUnit`'s set-position (at 00617030)
  sets it on every move, and F5's step into mode 1 (`FUN_0064a102`) sets it on every complex
  unit whose `+0x346` is set. `+0x346` (`EEComplexUnit::Initialize_005ed24b`) marks the units
  that hide behind trees: class `+0x5d4` bit 0 clear (not an aircraft: unit classes 3, 7, 17,
  26, 28, `EEUnitClass::EEUnitClass` 0061c35b), not a tree (`+0x618`), `+0x620` clear (unit
  classes 9, 11, 12, 20) and a maximum velocity (`+0x430`) above 0; or family 0x2e. Such a
  unit's slot 16 (`EEComplexUnit::virtual_16` 005ea87e), when flagged, marks every tree on its
  tile and on `(x, y − 1)`, `(x + 1, y − 1)` and `(x + 1, y)`: flag 0x20 and, in bits 0 and 1,
  `((clock + 2) / 1000) % 3` of the physics' integer clock; then clears 0x10. A tree's slot 16
  (`EEUnit::virtual_16` 0061648e), and that of a complex unit that hides nothing, look again
  when 0x20 is set and its second is at most the clock's (`(clock / 1000) % 3`): the flags are
  cleared, and the tiles behind it are searched from the last listed (`(x, y)`, `(x, y + 1)`,
  `(x − 1, y + 1)`, `(x − 1, y)`, or for a footprint `+0x58c` of 2 or more `(x, y)`, the column
  `x − 1` from `y + size` down and the row `y + size` from `x − 1 + size` down); a simple
  object there that moves and is no tree or set piece, or a hider with hit points (or the
  world's with an amount, `+0x38` 2, no citizen), sets 0x20 again with the next second. The
  answer is 0x20 and not slot 22 (`+0x345`, a foundation not yet begun; false for a simple
  unit, 004b129f). `DAT_00918ea0` (clear in play) would skip the marks and clear 0x20.
- **The zoom key's turn round a centred unit, its two trigger callers** (read from the
  disassembly at the calls). `ShowNextDialogMessage_005a45ca`'s call (005a47e9) passes the
  message's unit as the centre (kept, `param_6` 1) and, as the attached unit, the same unit, or
  none when the message's class `+0x2c` is set (`~-(x != 0) & unit`); both go through the
  same `+0x30 → +0x1d8` redirection, so they never differ: the key is `UnitViewOrientation`
  (`FUN_0051d95f`) or the pitch alone, the turn is not reached. `PlayerViewCamera_005b007c`'s
  call (005b056f) passes the effect's unit or area centre and the look-at unit or area, which
  differ: that is the turn, and the cinematic camera ports it (`view::cinematic`,
  `Pose::aimed`: yaw `atan2(−dx, dy)`, pitch from the unit direction, `crate::shots`). So
  normal play's camera never needs the turn; only `EEACenterCamera` (00401f17, the scenario
  editor's) remained, which gives the same unit twice and so takes `UnitViewOrientation`.

Camera 5 left for a simulation agent: the rally's container load-garrison goal and the airplanes'
branch (`game::rally`, `notes/actions.md` 5.4). Still app-side and open: the zoom key's turn round a
centred unit (needs the centre and attached units kept in the camera), the edge planes' data, the
attack-player key (`EEUIEMGAttackPlayer` 0064a0b9, a message 0x70 built by 0064a5ac), F4's hidden
units (`FUN_0064a102` cycles `DAT_00919448` 0, 1, 2 with chat lines 0x21aa to 0x21ac, read by the
draw at 005044d7 and the units' render record) and the form's hot keys.

Camera 8 (2026-11-28):

- **The picker's size and ray.** `GERasterizer::GetPixelSize(GEPhysicalModel, GEViewport, bool)`
  (lle 10035449) takes the model's sphere (the model's centre `+200` placed, the radius of the
  current frame times the scale), moves it a radius to either side along the camera's x, takes
  both to normalised coordinates (`NormalizePerspectiveCameraPoint` 10005e0c: x times `+0x248`,
  over the depth; the orthographic one 10005dd1 times `+0x23c`) and returns their difference times
  `+0x26c`, half the viewport's height (`SetViewRectangle` 10049701); twice that when the
  difference is negative, 0 at depth 0. `FUN_0050ec37` multiplies it by the reciprocal of
  `DAT_009193fc` (the video mode's width; `_DAT_0082c49c` in the editor) and compares with 0.17.
  The ray is the pixel unprojected at the viewport's near and far depths, and the tolerance is
  `_DAT_0082c494` (3) over far less near, in shares of that ray. The port does both
  (`view::scene::Projector::pixel_size`, `ray_between_depths`; `crate::picker`); the near plane
  stays at 0.1 where the original's `ComputeFrontClip_0051ce31` (the least of three ground
  distances along the view's edges, 0.1 to 35) moves it **[port]**.
- **The draw list** (`AddUnitToPickList_0050f6e2`, array of 0x50-byte records, `+0x2a8` the count)
  is filled by the render-record fillers (`FillTileObjectRenderRecord_00501dff` and the unit
  ones), so only what the frame's culling kept; the entry also needs the class's `+0x4b4` set,
  `+0x620` clear (outside the editor), `+0x4b8` not 0xdf and a scale at least `_DAT_0082c498`.
  The port lists the world's pickable units near the frame **[port]**.
- **`EEACenterCamera::Execute`** (00401e3f) calls `BuildZoomKey` (00401f17 is that call, inside it)
  with the same unit as centre and as look-at, so the key's turn (`local_8 != param_8`) is not
  reached there either: it takes the `UnitViewOrientation` branch (`FUN_0051d95f`). The turn is
  reached only by the cinematic camera effect (`view::cinematic`). The zoom key's angles round a
  centred unit are therefore not needed in play or the editor's centre action.
- **The one-key rule** (`UIForm::UpdateKeyboard`): the form walks its groups from the last and
  each group's keys from the last added; a key without the `+0x35` flag that fires ends the
  frame's other flagless keys. The port's table is in the original's `AddHotKey` order
  (`hotkeys::order`).
- **The attack test** (`FUN_0064ee0f`), read again: a member whose container list is nonempty is
  skipped unless it is an airport or a carrier (object 0x42, 0x7e, 0x7f), whose parked planes
  are each tested (`CanAttackTarget_004c02a3`, their own place against the target, range `+0x41c`);
  the target is the tile's centre plus 0.5, at the tile's height, or for a model the model's
  centre `physical+0x158` times the scale, placed. Still open: the parked planes and the model's
  centre.

Camera 9 (2026-11-28):

- **The drag box** (`EEUICSelectUnits::DrawPolygons` 00643274). The control holds eight `GELine`s
  (constructor 00642f2e: colours `00942590`, three zero floats, on the first four, and `009425a0`,
  three ones, on the last four). The call `display->vtable[0x50](lines, 8, screen)` takes 8 as the
  kind of primitive (lines), not a colour. With left, right, top and bottom the corners as
  `CopyData` 00643114 orders them (left before right, `+0xa0` the larger y): the black lines are
  the top, left, bottom and right sides each a pixel down and right, except the bottom, which
  stays on the bottom row; the white lines are the box, the top a pixel longer on the right, the
  bottom one row up. The pairing of the 14 `SetStartPoint`/`SetEndPoint` calls to the lines is
  in order (the decompiler lost each call's `this`) **[likely]**.
- **The attack test** (`FUN_0064ee0f`). A member that holds units (its occupant list, `+0x70` of
  its second part) is passed over unless its class is an airport or carrier (object 0x42, 0x7e,
  0x7f), whose parked planes are each tested with `CanAttackTarget` and their own minimum
  range at their own place; any other member is tested itself. The target is the tile's
  centre at the tile's height, or, for a unit whose model is loaded, the model's centre times its
  scale placed (the root sphere's centre, `World::model_sphere`). The port's occupants are the
  units `aircraft_keys::holder` names (aboard, or parked at their airport).
- **`IsUnitVisibleToPlayer`** answers true first for a player whose sight is off (`+0x466`,
  read from the file's player, `World::sight_on`, saved), or with no world. The port does not
  yet stop such a player's units laying sight (`notes/world.md` 4.3) **[gap]**.
- **Isometric zoom mode** (`BuildZoomKey_0051ddd7` at 51ded9..51df23, read from the disassembly):
  the key's offset is computed from the zoom whatever the mode (0.1 to -20.5, or the editor's
  and mode 3's); only the orientation is skipped for mode 2 (the guard before the pitch call).
  So in the isometric mode the wheel and the zoom keys move the camera along its view and keep
  the zoom, but leave the pitch. `Scroll` in mode 2 builds its key without the cut flag
  (`PTR_00823408` and the cut write are in its other branch) and with seconds 1.0, so the
  point glides at `SetTargetKey`'s pace; a zoom's key takes 0.3 s (`crate::zoom_glide`).
- **`Scroll`** returns before anything when locked (`+0xfe`), then lets go of the centred and the
  attached unit (`FUN_0051ee2e`, `FUN_0051ee45`) whatever the edges leave of the move, zeroes
  `+0xec` and `+0xf0`, and, outside the editor in mode 3, sets mode 0 and zoom 1.0 (`FUN_0051ee01`,
  `FUN_0051e790`). The port's `scene::steer` reports a scroll and `main` ends the follow.
- **`KeepAboveGround_0051cc45`** (disassembled 51cd50..51ce2b): the camera's transformation
  after the key's point is added, i.e. the eye. If the eye's tile is on the map (its row exists
  and the column is within the row's span) its height is raised to the ground there plus the
  clearance (`0082c6d4` 0.4, `0082c6d0` 0.1 in mode 3), off the map to the clearance; then the point
  ahead (eye plus the view's forward times `_DAT_009196d4 + 1`, the viewport's near plus 1) is
  tested the same way but only when its ground is higher than the eye now: eye = ground + clearance;
  last, with no centred or attached unit (`+0xd0`, `+0xd4`), not in the editor and not locked,
  the eye is at least 0.4. It is applied by `InterpolateCamera_0051d2f2` to the frame's matrix
  only, never to the keys. `view::cinematic::Pose::cleared` does this for the cinematic camera.
- **`ComputeFrontClip_0051ce31`** (named `CameraGroundDistanceAlongRay_0051d04a` for its helper):
  not ported. For the three screen points (centre, and the centre column's top and bottom
  edges) it takes the eye's ray, and the distance from the ray's near-plane origin to its hit
  with a horizontal plane (`SolveForZ`): the plane at height 10 (`0082c6f0`) for the front (default
  0.1 when the ray looks level or up or misses) and at -5 (`0082c6ec`) for the far candidate
  (default 85); the front is the least of the three, at least 0.1, at most the far candidate
  (the editor keeps 0.1), the rear 35 (58 in mode 3, `0082c704`, `0082c70c`) in normal play.
  Below the eye's height of 10 the ray cannot meet the plane above it, so the front stays 0.1; only
  near the farthest zoom (eye over 10) does it grow, to about 3. The ray's origin is itself on the
  near plane of the frame before, so the value alternates frame to frame **[likely]**; the port
  keeps 0.1 (`view::scene::FRONT`) and the picker's ray the same.
- **The box frustum** (`FUN_0050e813`, `FUN_0050e9e9`): the model's bounding sphere is tested
  against the four side planes of the selection frustum (`GEViewport` builds them from the
  box, `PTR_008238c0`), counting the planes the centre is outside of and taking back those within
  the radius times the scale; any plane left outside rejects it. Otherwise, at the level of
  detail `round((1 - _DAT_0082c4a4) × levels)` (one less when it equals the count), the
  model's mesh vertices (three per triangle, each placed by the unit's transformation) are
  tested against all four planes (`PTR_008238c8`), and the unit is in the box when any vertex
  of any triangle is inside every plane. Not ported: the port tests the unit's feet.
- **Wheel and `[`/`]` in mode 3** (`FUN_005d9417`, 005d9417 and the second handler near 0064e8..):
  `DAT_00918dc4` is the camera's `+0xf4` (the camera control is the static at 00918cd0): in mode 3,
  outside the editor, the handler sets mode 0, zoom 1.0 and the cut flag instead of zooming. The
  port does the same since 2026-12-20 (camera 10's entry below).

Camera 10 (2026-11-28):

- **`ComputeFrontClip_0051ce31` is ported** (`view::scene::Camera::front_clip`, used by
  `Camera::transform` and the picker's ray, `crate::picker::ray_of`). Read from the disassembly of
  `FUN_0051d04a` (51d04a..51d1f3) and the engine's accessors: the viewport's fields are front
  `+0x264` (`009196d4`), half height `+0x268` (`009196d8`), half width `+0x26c` (`009196dc`),
  rear `+0x270` (`009196e0`), centre `+0x274`, `+0x278` (`009196e4`, `009196e8`;
  `GEViewport::GetFrontClippingDistance`, `GetHalfHeight`, `GetHalfWidth`, lle 10005d5b..10005dc3).
  The three screen points are the centre and `(cx, cy ± half height)`; `FUN_00512075` takes a point
  to `((x - cx) / half width, -(y - cy) / half width, 1)` and unprojects it at the front and rear
  depths (`DenormalizePerspectivePoint` lle 10005cd6), so the edge points' normalised y is
  `± height / width`, the lens's vertical tangent. The line's direction is normalised, then its
  origin is **moved back to the eye** (`Intersects` against the plane through the eye with the ray's
  normal, `GetPointAt`, `operator=`), so the distance is from the eye and does not depend on the
  front of the frame before (camera 9's `[likely]` alternation does not happen). The distance is
  `GE3DLine::SolveForZ`'s hit with the plane (`0082c6f0` = 10 for the front, `0082c6ec` = -5
  for the far candidate), taken only for a ray looking down (`acos(-dz) - pi/2 < 0`) whose hit
  lies ahead; else the default (0.1, 85); never over 85. The 25 degree slope scaling is
  `0 * x + 85`, since `00913274` is 0 and `0082c6fc` 85. The front is the least of three, at least
  0.1 and at most the far candidate (the greatest of three, at most 85). Not modelled: mode 3's
  rear of 58 (the port's camera has no mode 3 outside the cinematic camera) and the editor's 0.1.
- **`GERasterizer::GetPixelSize` multiplies by half the viewport's width, not its height**:
  `+0x26c` is `GetHalfWidth` (lle 10005d91; `SetViewRectangle` 10049701 gives `+0x254`, the
  aspect, as `(r[2] - r[1]) / (r[3] - r[0])`, the width over the height, and `+0x26c` as half of
  the numerator). Camera 8 had read it as the height; `Projector::pixel_size` now uses the width,
  so the picker's `0.17` share is independent of the aspect.
- **Wheel and `[` / `]` in mode 3** stay open, and the reason is not what camera 9 wrote.
  `PlayerViewCamera_005b007c` has no cinematic gate: with its zoom field (`+0x118`) set it calls
  `SetMode(3)` (`FUN_0051ee01(3)`, at 005b0391 in the path branch and 005b04c0 before the key) and
  builds its key without taking the person's hands, only the camera *path* sets the lock (`+0xfe`,
  `FUN_0051d...` at 4858 of part-026). So a camera effect outside a cinematic leaves the
  person in mode 3, and the wheel then puts the camera back to mode 0, zoom 1.0, with a cut
  (005d9417), as a scroll does (0051e2e6) unless a path plays. Ported 2026-12-20
  (`Presentation::directed`, `Presentation::released`): an effect with a zoom outside a cinematic
  drives the view through `crate::shots` with the person's hands free, until the zoom or the point
  looked at is the person's. An effect without one still only glides the person's camera to its
  place, its look-at and follow flags not taken **[port]**.
- **The attack test's parked-planes branch** has its test (`hover::tests::
  an_airports_parked_planes_test_in_its_place`, over `hover::testers_of`).

- **The box frustum is ported** (`crate::frustum`, `game::physical::any_corner`,
  `World::model_lods`, `World::any_model_corner`). `FUN_0050e813`: the four side planes
  (`GEViewport::GetFrustrumWorldPlanes`, lle 10048fce, planes 2 to 5 of its six, each defined
  through the eye and a side of the box) are tested against the root model's sphere; a plane the
  centre is below (`IsPointBelowPlane`) counts, and is taken back when the centre is within the
  radius times the scale of it; any plane left rejects the unit. Otherwise the level of detail is
  `round((1 - 0.25) * levels)` (`_DAT_0082c4a4` read from the executable: 0.25; x87 rounding to
  even), one less when that equals the count, and `FUN_0050e9e9` takes the unit when any corner of
  any triangle of the model or its children, placed as it stands, is on or above all four planes
  (`IsPointOnOrAbovePlane`); the test is a boolean over all corners, so its walk order does not
  matter. The four planes meet at the eye, so inside them is the box's pyramid and nothing behind
  the eye. A unit without models, and the top-down view, keep the feet test.
- **`KeepAboveGround_0051cc45` now applies to the person's camera** (`Camera::lift`,
  `main::keep_above_ground`): each frame the eye is raised to the ground under it plus 0.4 and to
  the ground ahead, and with no unit followed to at least 0.4, by lifting the whole view; the key
  (the point looked at, which steering and the minimap use) is not touched. The cinematic camera
  clears itself at 0.1 (mode 3) and gets no lift.

## 7. What a person must check against the original (2026-11-28, input 6)

Everything below is unit tested against the original's code, but its feel needs a person with
the original beside it (NeoEE on the Windows PC), in one sitting: a scenario such as Waterloo
for the mouse and keys, a random map for the farms. On macOS the first confine may ask for
permission to read the mouse (Input Monitoring): allow it, or the unaccelerated counts stay off
and the pointer moves by the system's accelerated deltas (check 1). Tick each line on both.

**The mouse**

1. *Unaccelerated pointer (macOS).* Click into the match. Move the mouse a fixed distance slowly
   and then fast: the pointer must cover the same distance (1.5 frame pixels a count at the
   default sensitivity), as the original's does under DirectInput. A pointer that runs further
   when flicked means the HID manager was refused (`macos_hid`, `raw_counts::Source`), and the
   system's deltas are in use. With Input Monitoring allowed it must be linear.
2. *Capture.* A click into a match confines the pointer to the window (it cannot leave or reach the
   menu bar); Command-Escape frees it, a dialog and losing focus only until it closes or the window
   is back; Command-L toggles the setting (`confine=0`, `--confine off`) and, on, takes the pointer
   at once.
3. *Sensitivity.* The settings screen's slider at 1, 31 (default) and 100: the pointer moves about
   five times slower and about 2.8 times faster than at the default.
4. *Hand.* The right- and left-hand radio buttons swap the buttons, in the menus too.
5. *The grab scroll.* Hold the middle button and drag: the pointer stays where it was pressed (it
   does not slide or leave the screen's edge) while the view follows the mouse, right and up
   with the mouse's movement, without a limit at the screen's edge; the speed follows the grab
   scroll slider (4 to 100, default 50) and the zoom, and is the same slowly and quickly
   (counts, not pixels). Letting go puts the pointer back where it stayed, and a quick press and
   release does not move the view.
6. *Edge scroll.* Rest the pointer on each edge and corner: the view scrolls at the slider's speed,
   alike with the frame rate capped at 30 and at 120; nothing scrolls a pixel in from the edge.
7. *The wheel.* A notch nearer or further is a twentieth of the zoom; a trackpad's swipe in
   whole notches; the view glides over about 0.3 seconds.
8. *Clicks.* A unit's double click under a quarter second selects its kind on screen, a slower
   pair is two clicks; a group's digit twice within 0.45 seconds centres the camera; Control
   toggles a unit in the selection and Shift adds; a click on empty ground clears it.
9. *The lasso.* A drag under 10 pixels is a click, from 10 it is a box and stays one if taken back
   to the start; Shift and Control box as they click; only the person's units and one building
   alone; the box's colour is not read **[gap]**.
10. *The right click.* On the ground: a move, a group's formation kept, Shift adds a waypoint;
    on an enemy: attack, Shift queues it; on a tree, mine, fish, animal or farm: gather; on one's
    own damaged building with citizens: repair; on a farm with several citizens selected and one
    granary beside it, or on a granary: they farm round the granary (smart farmers: none of
    them stands idle, each takes a free farm); on a granary or a Town Center with a loaded
    citizen: drop off; on an airport with airplanes: return to base (Shift keeps the flight time);
    with a priest on a unit: convert (a friend walks), a healer on a wounded friend: heal;
    on a transport: board; with buildings selected: the rally, on a unit too. Each shows the
    pointer the original shows before the click.
11. *The 24 pointers by hover.* Over friend, enemy, tree, mine, farm, ground, unfinished and damaged
    buildings, transports, and out of sight for each kind of selection (citizens, soldiers,
    priests, healers, fishers, buildings, airplanes), and in each mode (build, gate, cast, rally,
    garrison, unload, attack ground, patrol, heal, flare).
12. *The minimap.* A left click centres the camera, held to the camera's bounds; a right press
    moves the selection (rally for buildings); a drag keeps following.
13. *The icon bar and saved-group buttons.* Left selects, Control's class, Shift's collection, the
    right button removes and unloads.
14. *Text boxes.* A held Backspace or an arrow repeats after 500 ms, then every 50 ms, and a held
    game key acts once.

**The keys**

15. *Camera:* the arrow keys scroll while held; `[` and `]` zoom; F2 cycles the zoom modes with
    their chat lines; Space the next event; the period follows the selection's first unit and
    any scroll lets go; Alt with a digit centres a saved group; F5 cycles the see-through modes.
16. *Selection:* Tab and the comma, the idle citizens and soldiers, Shift adding; H the Town Center
    and Capitol; Control with a letter cycles that building type (A, B, C, D, E, F, G, H, I, K,
    L, M, R, S, T, Y as the panel names them); Control with a digit makes a group, a digit
    selects it, twice centres it; A, B, D and F select the nearest airplane of a kind (Shift
    adds), unless the panel has the bare letter.
17. *Orders:* Alt with S, D, G, A sets the stance; Delete deletes the group's leader and Shift with
    Delete every selected unit; Alt+F aims a flare; Control with Alt or Shift and Z attacks a
    player (none while a replay plays); Shift alone enters and leaves the shift mode (an airport's
    airplanes take no commands from the shift mode's flag).
18. *Game:* F3 pauses; F4 quick saves, Shift+F4 loads the last quick save, Control+F4 the last
    automatic save (none; the port makes none); F10 the options; Return the chat; Page Up the chat
    log; F11 the clock's modes; the keypad's plus and minus the game speed.
19. *Escape* cancels a mode, a placement or an aim, closes the chat line and skips a cinematic;
    it never quits.
20. *F1 and test play.* In the scenario editor choose Play Scenario: the game opens the scenario;
    F1 leaves it for the editor, as does Exit, captioned Return to Editor. F1 in a normal game
    does nothing, and nothing in a network game or a replay.

The ledger's partial mouse rows (the drag box's lines' colour, the attack test's parked planes, a
target in sight) and the notes' **[gap]**s are the places the port is known to differ; anything
else a person finds different is a bug to record here.

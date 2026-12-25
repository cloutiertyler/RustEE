# Unit animation as simulation state

How a unit's animation runs in the original's tick, and what of it the simulation must keep.
The data side (which animation is which, frame ranges, models, the draw) is
`notes/rendering.md` 8.1.1. Ported in `game::animation`, with the starts in `game::behavior`
and the release in `game::units` (`World::animation_turn`).

## 1. Why it is simulation state **[sure]**

Three things make the animation part of what lockstep peers must compute alike:

1. **Draws.** Entering Idle and every finished idle loop draw from the synchronized generator
   (section 4), so the animation's timing moves the generator and with it every later draw.
2. **The shot's release.** A unit's direct damage, or its projectile's launch, happens when its
   attack animation crosses its release frame (section 5), so frame timing is damage timing.
3. **Saves.** `EEComplexUnit::Restore` (005e191d) reads the animation, its frame and the hold
   flag back from the stream, and `EEComplexUnit::Save` (005e6c29) writes them.

The animation index is not in the compared checksum (`EEComplexUnit::GetChecksum`,
`notes/parity.md` 2.1), only in the out-of-sync dump; its effect reaches the checksum through
the generator and the hit points.

## 2. The state **[sure]**

| Unit field | Meaning | Port |
| --- | --- | --- |
| `+0x260` | animation index (0 to 13) | `Unit::animation`, as a place in `game::animation` (`GRAPHIC_INDEX` maps it) |
| `+0x178` | current frame | `Unit::frame` |
| `+0x2fc` | milliseconds carried toward the next frame; while held, milliseconds of the loop delay waited | `Unit::frame_milliseconds` |
| `+0x337` | hold flag | `Unit::animation_held` |
| `+0x308` | next frame, for interpolation | not kept: presentation |
| `+0x23c` | fraction toward the next frame | not kept: presentation |

The graphic (unit slot 21) gives per animation: start frame `+0x350`, end `+0x388`, frame time
`+0x3c0`, frame count `+0x468` (`end − start + 1`, computed by the loader `FUN_004d1f6a`),
looping byte `+0x4c1`, loop delay `+0x318` (300,000 ms for animation 0 whatever the file
holds), speed-scaled byte `+0x4b0`, skip-alternate byte `+0x4cf`, sound frames `+0x3f8` and
`+0x430` (−1 when the sound does not resolve). `EEComplexUnit::Reset` (005ecd26) starts a unit
on animation 0, frame 0, not held.

## 3. StartAnimation (`EEComplexUnit::StartAnimation` 005efd6d) **[sure]**

`StartAnimation(index, frame, hold)`: a request for 13 while 13 plays, or for 2 while 2
plays, does nothing. Otherwise the index is stored; unless the unit's byte `+0x345` is set, the
model switches to the animation's and the frame becomes the requested one (−1: the start
frame); the carried milliseconds are cleared and the hold flag set as asked. The next frame,
the sound handoff and the start frame's sound follow (presentation). Every call site the port
reaches passes −1 for the frame. `+0x345` is not loaded **[gap]**, so the port always moves to
the start frame.

## 4. AdvanceAnimation (`EEUnitClass::AdvanceAnimation_0062462b`, class slot 47) **[sure]**

Called from each class's `UpdateUnit` (`EEUCLand::UpdateUnit` 00605347 and its kin) after the
physics action and the timers, with the tick's game milliseconds `t`. It returns the number of
frames stepped.

**Held.** `w = carried + t`. While `w` is under the loop delay, the carried milliseconds become
`w` and nothing else changes. Once it is not:

- an animation that does not loop stays held (its sound stops);
- the idle pair (7, or 8 for a unit that is not a high shooter, stats `+0x15c`) makes **one
  draw** (`URandom::Generate`): under 0.5, or a high shooter, starts 7, else 8, not held; a high
  shooter's 8 is its high attack and takes the next case;
- any other looping animation clears the hold, returns to its start frame and clears the
  carried milliseconds.

Returns 0.

**Playing.** The frame time is the animation's own, or for a speed-scaled one
`round(frame time ÷ r)` where `r` is the larger of the speed ratio (speed `+0x238` over the
class's maximum `+0x430`) and the turn ratio (`|+0x17c|` over the class's `+0x440`), each
raised to 0.5 when below (0 over 0 too: `jae` is not taken on an unordered `fcom`, 006248d2,
00624917). The speed ratio stays on the x87 stack, unrounded, through both comparisons and the
division (006248c7 to 0062493b); the turn ratio is stored as `f32` first. The quotient is stored
as `f32` and rounded by `fistp` (ties to even). Rounding the speed ratio first moves the frame
time by a millisecond at some speeds **[sure, disassembled 2026-12-21]**. With `e = carried + t`:

- `e` under the frame time: carried ← `e`, no step.
- Otherwise `s = e ÷ frame time` frames (1 when the frame time is 0) and the remainder `e mod
  frame time` is carried.
- Looping: `next = ((frame − start) + s) mod count + start`. When `next` is past the current
  frame, or the loop delay is 0, the frame becomes `next`; else (a wrap with a delay) the hold
  is set, the frame returns to the start and nothing is carried.
- Not looping: a foundation (unit slot 22) stands; otherwise when `(frame − start) + s` is
  under the count the frame steps there; else the hold is set on the end frame with nothing
  carried.

The arithmetic is unsigned 32-bit. The next frame, the fraction and "skip alternate frames"
(which changes only those two) are presentation, as are the frame sounds.

## 5. The shot's release (`ReleaseShotIfDue_0062405b`) **[sure]**

In AttackEnemyUnit 2001, AttackLocation 2002, WaitForReload 2021 and FaceLocation 2027,
`UpdateUnit` passes AdvanceAnimation's step count and the frame read at the top of the update
(after the action state machine ran). The shot is fired (`UnitFireWeaponOnce_0061e11c`) when the
unit plays the attack animation (0, or 8 in a high shooter's high mode), is not held, stepped,
and crossed the release frame `R` (sound frame `+0x3f8`) from `before` to `after`:
`before < R ≤ after`, or a wrap (`after ≤ before`) with `before < R`, or a wrap with
`R < before` and `R ≤ after`. Standing on `R` before does not count.

`EEUGAttackUnit::EnterAction` (0060b26f) on AttackEnemyUnit starts the attack animation and,
when its start frame is already `R`, fires at once; otherwise it sets the reload countdown
`+0x2a0` to the stats' reload. `UnitFireWeaponOnce` sets the reload only when it is 0, so a
release does not restart a reload already running. The ground attack's hook (0060ab08) is not
in the export; the port takes it to be the same **[likely]**.

Nothing from the release on tests the target's hit points. In the generic script the tick after
AttackEnemyUnit asks only whether the target is inside the firing arc, and a body may be
(`IsUnitFacingTarget_0061fc51` reads its position), so a swing whose release falls in that tick
is fired at a target another unit has just killed: the projectile is made, with its draws, and a
direct weapon counts one more felled (`+0x332`, 0061e0b7). The tick after, EnemyUnitDestroyed
ends the attack **[sure]**. A target gone off the map is not shot at **[port: the original aims at
(−10000, −10000)]**.

So one attack cycle: FaceEnemyUnit → AttackEnemyUnit (swing starts, reload starts) →
WaitForReload (the swing plays on) → the release → Reloaded → FaceEnemyUnit. In the install, 265
of the 276 armed classes with a graphic name a release frame inside their attack animation; the
others (fishing boats, the shark, bombs, two prophets) never release a direct shot
(`crates/game/tests/users_animations.rs`).

Gathering and building do **not** wait on frames: their strikes run on the goal's countdowns
(`EEUGGather::virtual_29` 00611801, `EEUGBuildRepair::virtual_29` 0060d7a5), which read no
animation field. Only the attack's release is frame-timed **[sure: no other reader of `+0x178`
in the action code was found]**.

## 6. Who starts what **[sure unless marked]**

| Caller | Start | Port |
| --- | --- | --- |
| Idle 5000 entry (0061ad41) | unless a building with no attack (class slot 21, class `+0x510`) or already in 7 (or 8, not a high shooter): **draw** 7/8, start it, hold, carried ← `FUN_005531c2(0, loop delay)` (**a second draw**) | `World::idle_animation` |
| `InitializeUnit` (0062113b) | enters Idle, so a unit made in play draws twice | `World::initialize_animation`, from training (`place_beside`) |
| Advance 10003 | 2 for a laden citizen (unit class 6, load > 0, class `+0x56c` 0), else 13 | `World::walk_animation` |
| TurnToUnitFacing 9006 | unless a location goal's facing is met: 2 if laden and not already 2, else 13 if not 13 | as Advance, strict; location goals count as met **[likely]** |
| FaceEnemyUnit 2012 | 13 when not facing and not in 13 | `swing_and_walk_entry` |
| AttackEnemyUnit 2001, AttackLocation 2002 | 0 (8 high), fire if on `R`, else reload | `World::begin_attack` |
| WaitForReload 2021 | 0 held, unless already 0, class `+0x5d4 & 1` (unit classes 3, 7, 17, 26, 28: those that fly) or a high shooter in 8 | `swing_and_walk_entry` |
| GatherResource (0061029e) | fishing boat 11; a living animal or unit 11, dead 10; Farm 6; other food 10; wood 3; stone, gold, iron 9 | `World::gather_animation` |
| Gather tick (00611801) | switches 10 and 11 as an animal dies | **[gap]** |
| WaitForOpenPosition (00611946) | **one draw**, 7 or 8, not held | `wait_for_position` |
| RepairBuilding (0060cb04) | 1 | `build_entry` |
| WaitForBuildSiteToClear (0060dab4) | 7, no draw | `build_entry` |
| Stop 10006 | physics action 4, **one draw**, 7 or 8 | not reachable: no port script uses it |
| `ApplyPush` (00549a08) | an idle unit pushed along walks (13, carried ← one frame time); an idle walker refused or barely pushed goes back to 7, held | `World::pushed_animation` **[likely: the push threshold is the port's floor]** |
| `ResolveCollisions` (00549e61) | an idle walker standing with no push: 7, held | `World::pushed_animation` |
| ResourcesRotting 6001, Dying (00620122) | 5, 4 | the port's bodies (`fall`, `decay`) time death and decay by duration |
| TurnToFaceHealee 16002 (`EEUGHealUnit::EnterAction` 00612ca3) | 13 when the healee is not faced (`IsUnitFacingTarget_0061fc51`) and 13 is not playing | `World::healer_animation` |
| HealUnit 16001 (`EEUnitClass::HealUnit_00621019`) | 3 when the healee is in healing range (`HealeeInHealingRange_00612c2f`) | `World::healer_animation` (`animation::HEAL`) |
| ConvertEnemyUnit 2004 (`EEUCBasicPriest::EnterAction` 00600267) | 9 | `priest_entry` (`animation::CONVERT`) |
| Airplane Takeoff 1000 (`EEUCAirplane::EnterAction` 005fbba0) | 13 once the runs are laid, with an airport | `flight_entry` |
| Airplane Land 1011, RecalculateLanding 1019 (cases 0x3f3, 0x3fb) | 13 | `flight_entry` |
| PrepareToMove 8000, airplane (005fbba0) and helicopter (`EEUCHelicopter::EnterAction` 0060462a) | 13 after the flight is planned | `prepare_to_move` **[likely for the airplane: the branch conditions before its plan were not all read]** |
| FaceEnemyUnit 2012 and CastCalamity 2017 under a cast goal (`EEUGCastCalamity::EnterAction` 0060e837) | 13 whether or not faced (not restarted while it plays), 11 | `cast_entry` (`animation::CAST`) |
| Airplane death 6000 (4), helicopter 6000 and Stop 10006 (13), gate, naval, missile, `ChangeUnitOwner` (00638670, restarts the current) | various | **[gap]**: those units keep their last animation |

Units on orders, which the original does not have, pick from what they do each tick
(`World::pick_animation`): walking, carrying, building, the gather kind; going idle runs Idle's
animation entry with its two draws; an attack starts its swing when it strikes, as the entry
would.

## 7. Where the port differs

- The order of a unit's turn follows `UpdateUnit` (`EEUCLand::UpdateUnit` 00605347): the
  actions, the move and pushes, the reload's countdown (`CountDownAttackTimer_005fe95c`), then the
  animation and the release (`World::unit_turn`, `World::count_down_reload`) **[sure]**. A reload
  started by a release (a swing longer than the reload) is seen run out by Reloaded a tick later
  than when it counted down before the actions.
- **High shooters** **[sure]**. Stats `+0x15c` is `dbobjects+0x219` (`class+0x5f7`,
  `Class::shoots_high`; 19 classes in the install: archers, slingers, javelins, catapults,
  trebuchets, bombards, artillery, the priest). They idle on 7 only (the draw is still made),
  Idle's entry does not count their 8 as an idle, and WaitForReload leaves their 8 alone. In high
  mode (`+0x342`, `Unit::high`, saved and hashed) the attack plays 8 and releases on 8's sound
  frame (`ReleaseShotIfDue_0062405b`, `EEUGAttackUnit::EnterAction` 0060b26f), each shot's reload
  grows by half (`UnitFireWeaponOnce_0061e11c`: the timer × 1.5 rounded; in the port's 50 ms ticks
  `ceil(1.5 · ticks)`), and its projectile takes the high arc (`SolveProjectileTrajectory_0062cbb3`).
  A new goal at the queue's head clears high mode (`PushUnitGoal_005f05bd`), the first auto
  waypoint put in front of a goal (004a26e3, 005edf6b) too. What sets it is a projectile
  that strikes a unit of unit set 42 other than its target
  (`FindReplacementTargetNearOldTarget_0061f6a4`, `crate::struck`), or a scenario or save.
- A release frame is taken as resolved whenever its sound is named; a sound past the end of
  `dbsounds` resolves to none in the original **[likely: no such row in the install]**.
- **Scenario and saved units** keep the record's animation state **[sure for the fields]**:
  `EEComplexUnit::Restore` (005e191d) reads high mode (`+0x342`) and the frame (`+0x178`) in step
  3, the animation index (`+0x260`, byte 20 of step 5) and the carried milliseconds (`+0x2fc`, byte
  104), and the hold flag (`+0x337`, byte 9 of step 6) (`notes/scenario-players-format.md`);
  `scenario::players::Animation`, applied by `World::restore_animation` with no draw. The campaigns'
  20,969 complex units hold indexes 0, 3, 4, 6 to 11 and 13; none holds 12, which the port does not
  keep (such a record would keep the placed state **[gap]**). Before, every loaded unit started
  on the first idle, not held.

# The weather: the environment manager and its storms

How the original runs its weather (`EEEnvironmentManager`, `EEEMStorm`), read from the code and
the disassembly of `Empire Earth.exe`. Ported in `game::environment`.

## 1. Where it runs **[sure]**

The world holds one manager (`EEWorld+0xb28`, read through `DAT_00918e28`). The physics tick
calls `EEEnvironmentManager::UpdateIfDue_00547f25` last in `UpdateWindAndSun_00547b6b`
(00547c77: `push [esi+0xd0]`, the integer clock), after the wind's draw and before the path
manager (`notes/parity.md` 5.2, step 5). It runs the update (005241c8) when the next run
(`+0x48`) is not after the clock **and** the setting byte `+0x58` is exactly 1 (`cmp byte
[ecx+0x58], 1` at 00547f2e).

The setting is written only by `SetEnabled` (005244a9), from three places:

- the world's set-up after a game loads (0052eec4, in the same function that calls
  `EEPathManager::Reset`): on when the Weather Effects option (`DAT_00919465`) is set and the
  communications object's "more than one player" (`DAT_0091984c+0x2e`) is clear, else off. So a
  lockstep game never has it from the option;
- the world's tear-down (0052d702): off, before the manager is deleted;
- trigger game kind 6 (`EESMEffect::Execute` 005ad29b): the effect's byte `+0x188`, as stored
  (`notes/triggers.md` 4.5). A scenario can therefore turn the weather on in any game, lockstep
  included.

Turning it off deletes the storms and unloads graphics 0x54 and 0xac; turning it on loads them.
The graphics are drawing's.

## 2. The update **[sure]**

`Update_005241c8`, disassembled:

1. the storms (`UpdateStorms_00524554`);
2. the drift (`FUN_00524684`);
3. `+0x30` from 2 back to 0 (no retail code sets it to 2: its meaning is a **[gap]**);
4. `+0x48 = ROUND(f32(DAT_009183c0 · (int)+0x54)) + now`: the interval (`fild`) times the game
   speed, **stored as `f32`** (`fstp dword [ebp+8]`), then rounded by `fistp`, ties to even. At
   speed 1 and the usual 5,000 that is every 5 s of game time, 100 ticks; at speed 1.5, 7.5 s.

`UpdateStorms_00524554` updates each storm from the back and deletes the finished ones
(`IsOver`). Then, while fewer storms stand than `+0x4c` (3, from the constructor, never saved):
one draw `FUN_005531a8(1e-4, 1.0)` on the synchronized generator (`ecx = DAT_00919774`), and if
the unrounded draw is at most 0.2 (`fcomp dword [0x8254ec]; ja`), one `URandom::Generate` on the
same generator (`DAT_00919774+0x18`), discarded, and `GetGraphicEffect_00404c83(0x54)` into a
local. **That is all**: the instructions from 00524662 to 0052467d build no storm, so this branch
starts nothing.

`FUN_00524684` moves the drift `+0x34` toward its rest `+0x38`:

- away from the rest, it steps by `+0x3c` (`fadd` or `fsub`, the result stored), and when the
  unrounded result passes the rest it lands on the rest;
- at the rest (an exact compare), it draws `FUN_005531a8(1/800000, 1/700000)`
  (`DAT_0082c764`, `DAT_0082c768`) and stores it as the new drift. Unless the unrounded draw
  equals the rest, the step becomes `|rest − draw| · 1/15` (the double `DAT_0082c7f8`), from the
  unrounded draw, stored as `f32` and held within `[1e-8, 1/750000]` (`DAT_0082c7f0`,
  `DAT_0082c760`). So the drift jumps and glides back over about fifteen updates.

The drift is read by the frame (`PrepareRenderFrame_0050130d` adds the frame's milliseconds
times it to a texture offset at `DAT_009125bc`): the clouds' scroll **[likely]**. No retail code
changes the rest.

Per update, with the weather on: one draw always, a second one time in five, and a third when the
drift has come back to its rest.

## 3. The storms never come **[sure]**

`EEEMStorm` (0x74 bytes) has a full implementation: a constructor that, for a kind other than 0,
spawns a storm effect (graphic 0x54 for kinds 1 and 3, 0xac for 2 and 4) at a random player's
area or the largest area of a kind (`CreateStormUnit_00523211`, with `RandomIntInRange_005531c2`
and the continent manager's random areas), routes it with a storm-shaper path modifier whose tile
test draws (`EEAIBPGModifierStormShaper::IsTilePassable` 00523739), and runs a state machine
(`Update_00523cf6`: route pending, travelling, pausing, dying, dead, restart) easing its strength
toward a target set by the time of day.

None of it runs in the retail build (a scenario's triggers make rain and snow of their own,
section 6):

- the only call of the constructor (00523120) in the whole executable is
  `EEEnvironmentManager::Restore` (0052426d), which passes kind 0, so `CreateStormUnit` is never
  called;
- `UpdateStorms`'s new-storm branch builds nothing (section 2);
- so the storm list starts empty in every game, and `Save` (005243ad) writes an empty list,
  which is what every campaign file and saved game holds (`notes/saved-games-format.md` 7).

`IsInStorm` (005240c9, asked by `EEUnitClass::AdvanceAnimation_0062462b`) therefore always
answers false, and `DeleteStorms`, `RepairPointers` and the storms' own functions have nothing to
act on. The port keeps no storms; a file holding one (which the retail game cannot write) is read
by `scenario::small` but its storms are not restored **[gap]**.

## 4. What a game starts with **[sure]**

The constructor (00523ffc): no storms, `+0x30` 0, the drift and its rest 1/800,000, the step
1/750,000, `+0x40` 0.25 and `+0x44` 0.75 (read by nothing found), the next run 0, the maximum 3,
`+0x50` 0, the interval 5,000, the setting 0, the colours white. A scenario or saved game's
environment chunk (kind 12) then restores `+0x30`, the drift, rest and step, `+0x48`, `+0x54`,
the colours and `+0x50` (`Restore` 00524223); the setting and the maximum stay. A game made from
the lobby keeps the constructor's values (`EEGameState::CreateGame_0052599b`).

So with the weather on from the start of a lobby game, the first update falls in tick 0 (the
clock reads 50 ≥ 0), with the drift at its rest: three or four draws.

## 5. In the port

`game::environment` keeps the manager's simulation fields in the world, saved (version 113),
and runs the update in the tick after the wind's draw. The app restores the fields from the
scenario's chunk and sets the weather for a single-player game from the options file (never for
a benchmark or a capture, so their runs compare **[port]**); trigger game kind 6 sets it in any
game. `cargo play`, `cargo replay` and the parity harness restore the chunk
too, through their shared peer (`play_command::Peer::start`), with the weather off as in
every game of more than one player.

## 6. The rain and snow a scenario makes **[sure]**

Triggers bring the effects the manager never does. `EESMEffect::Execute`'s game effect of kind 3
(`notes/triggers.md`) names a `dbgfxeffects` record: of type 42 (rain) or 61
(snow) with an area, `FUN_004fbd2a` makes it over the area's whole tile list. Campaigns use it:
rain (record 84) in nine scenarios, Waterloo, Cavalry of the Sky and the Peloponnesian War among
them, and snow (172) in Early Helladic and the Rise of Athens.

`EEE3DRain` (004edb3e, 004ed963, 004eda86, 004edf01, 004ee1eb, 004ee24b) and `EEE3DSnow` (004effa1,
004efdce, 004efeee, 004f04b0, 004f07b9, 004f082e, its flakes 004f0a46) share `EEE3DStorm` (004f1aff;
`Initialize` 004f033d stands it at the mean of its tiles). The laws are written at the head of
`crates/view/src/weather.rs`: the drops a tick makes by the ramp and the density, the caps of 65 a
tick and 1,400 falling, the fall, the flakes' drift and roll, the ripple (record 13) one raindrop
in 16 leaves on water, the two small models and their light. The snow's step is divided by the game's
speed; the rain's is not. A storm shows while the person sees
the tile of its middle (`EEEffect3D::PrepareDraw` 004fa919). Every draw is the effects' own
generator's, `DAT_008d2638` (004f8c48, 004f8c62, 004f8c9c load it before the call), so none of it
touches the simulation.

The world keeps what the triggers showed for the view (`game::shown_graphics`, never saved or
hashed) and `crates/app/src/trigger_effects.rs` makes it: the storms, an effect at an area's first
shuffled tile (`CreateEffectAtPoint_004fb842`) and the effects on an object's units
(`CreateEffect_004fae07`; types 20, 22, 33 and 38 run between a unit and the next one,
`CreateEffectBetweenUnits_004fb4df`). The rain's sounds (`UpdateSoundParameters` 004ee494,
`UpdateSounds` 004ee541) are `crates/app/src/storm_sounds.rs`: a loop (record 0x90, quieter while the
rain grows) whose volume and pan follow the camera from the storm's middle, and a rumble, one of two
(0x94, 0x98), every 5 to 14 s; the snow's records name none. **[port]** A storm
over a region rather than a rectangle falls on the region's box, and a storm standing when a game
is saved is not there when it is loaded.

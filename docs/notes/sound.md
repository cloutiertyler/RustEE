# Sound

How the original decides which sounds play, how loud and where, read from the decompilation and
written in our own words. The port is `crates/sound` (rules, mixer, and the in-game music's
DirectMusic player) and the live view's `crates/app/src/game_sounds.rs` and `unit_sounds.rs`
(events derived from the world each frame), with `game_music.rs` for the songs and
`menu_music.rs` for the menus.
Addresses are `Empire Earth.exe` unless marked `lle:` (`Low-Level Engine.dll`).

Tags: **[sure]** read directly; **[likely]** inferred from call sites or data; **[gap]** not
read, with the port's stand-in named.

## 1. The pieces

- `SESoundManager` (lle) holds the loaded samples, a fixed array of channels and a list of
  categories, and runs a scavenger thread. The game makes one, `gSoundManager`, in
  `InitializeSound_00538360` with 50 categories, over the Miles mixer plug-in **[sure]**.
- `EESoundObject` wraps one `dbsounds` record: its file, its volume (`volume_percent` × 0.01
  at `+0x14`), its instance limit (`+0x1c`) and its type, passed to the manager as the
  category (`+0x20`) **[sure]** (`FUN_004d4840`, `FUN_004d4a69`).
- `EEAmbientSoundManager` (vtable 0082c664) plays the ambient records (section 6); the music
  manager picks songs (section 7).

## 2. Channels and who gets one

**The channel count [sure].** `InitializeSound_00538360` (and the options' apply, `FUN_005c76a2`) sets the
manager's channels to the mixer's channel count times the "Max Number Of Sounds (percent)"
option / 100, at least 8 (`SetMaxChannels`, lle:1005c43c). Changing it stops every channel
(looping ones go to a paused queue). Every category is at 100% of the channels
(`SetCategoryPercentage(i, 1.0)` in the constructor, lle:10059f88), and only category 49 is
given a priority (0); so in practice the category limit equals the channel limit.

With no registry value the option is the default options object's (`DAT_009138f4`, read by
`LoadOptionsFromRegistry_00527b5a` at 005295e0): the function-local static at 009133e8 that the
options' constructor (`FUN_0052779d`) builds, whose `+0x50c` it sets to 1.0 **[sure, from the
machine code]**. So 100%, as the port has it (`registry_options`, `game_sounds::SOUNDS_PERCENT`).

The channel count it scales is the plug-in's maximum (`InitializeSound_00538360` calls the mixer's
`+0xb0`, which the engine's plug-in loader fills with `SPIMGetMaximumChannelCount`, lle part-014;
`Miles Sound System Mixer.dll` 1000151e returns `DAT_10005320`). `SPIMActivateMixer` (100011f3)
sets that from DirectSound's capabilities: it opens Miles' digital driver at 22,050 Hz, 16-bit
stereo, takes the driver's `IDirectSound` (`AIL_get_DirectSound_info`), calls `GetCaps` (vtable
`+0x10`, a 0x60-byte `DSCAPS`) and keeps `dwFreeHwMixingAllBuffers` (`+0x20`), replaced by 16
when it is 0 or above 64; it then makes that many sample handles (`SPIMCreateChannels`, which
also caps any later count at it) **[sure]**. A DirectSound that mixes in software reports no free
hardware buffers, and every Windows since Vista mixes DirectSound in software, so the original has
16 channels there **[likely: the value is the driver's; a card with hardware voices under Windows
XP gave up to 64]**. The port's mixer has 16 voices (`sound::VOICES_MAX`, 2026-12-21; it had 32),
so "Max Number Of Sounds" at 100% gives 16 and anything at or below half gives the floor of 8.

**Playing a sound** (`PlayAndReturnReferencedNode`, lle:1005b575) **[sure]**:

1. A record that is not loaded, or a call at volume 0 that is not queued, is refused.
2. If the record already plays as many instances as it may (`dbsounds instance_count_max`),
   `ReplaceNonLoopingInstance` (lle:1005ba08) looks for that record's one-shot instance with the
   lowest volume *below 0.01*; if there is one it is dumped and its channel reused, otherwise
   the call fails. So a record at its limit is not restarted while its instances are audible.
3. Otherwise the first free channel (`GetFreeChannel`), else a channel whose sample has stopped
   (`DumpNonPlayingChannels`), else `DumpLowerPrioritySample` (lle:1005a7e9): a channel of a
   lower-priority category (one-shot with least time left, or a looping one, which is paused),
   else among equal priority the one-shot with the least time left, *if* that is less than the
   new sound's whole length.
4. `ReallyPlayIt` (lle:1005b713) binds the sample, numbers the instance, sets volume, pan and
   pitch, and counts it against its category.

The steps in full, as `sound::Mixer::start` now follows them **[sure]**:

- Step 2 and 3 are chosen by two limits: the record's instances (playing and paused) and the
  category's (playing and paused, against the channel count, every category being at 100%).
  Below both, a free channel, else `DumpLowerPrioritySample`. At the category's limit (the
  category holds every channel), a one-shot takes `ReplaceCategoryInstance` (lle:1005b92f):
  among the category's voices (only the new record's own once one is met) the one ending
  soonest, *whatever the new sound's length*; a looping one of another record is paused for
  it, one of the same record refuses. At the record's limit, `ReplaceNonLoopingInstance`.
- **Priorities.** A category's priority is a number, smaller the more important. The game
  sets only category 49's, to 0 (`InitializeSound_00538360`); the others are never set (the
  `operator new` block's garbage), taken as one equal value above 0 **[likely]**. Category 49
  is what `EELoadSound` (00534d85) loads the triggers' voices and played sounds into, and the
  network's alerts (`Booted.wav`, `OutOfSynch.wav`, `Resending.wav`). `dbsounds`
  `sound_type` (1 to 6) is every other sound's category.
- **`DumpLowerPrioritySample`** (lle:1005a7e9): among voices of a *less important* category,
  the one-shot with the least time left, else the first looping one (paused, not stopped).
  Failing that, among voices *as important*: a looping one is paused for the newcomer; a
  one-shot is dumped only if a one-shot newcomer is longer than its time left.
- **The paused queue.** A looping sound that finds no channel, or loses one, waits in a queue
  ordered from least to most important (among equals, the newest first;
  `AddPrioritizedNodeToPausedQueue` lle:1005a647); its volume and pan can still be set. A
  looping voice starts at a random place in its sound (`GetRandomOffset`: the manager's
  generator, seeded 1 by the constructor, times the sound's length).
- **The scavenger** (lle:1005ba83), a thread woken every 1000 ms: one-shots below 0.01 volume
  (`_DAT_1009650c`) are dumped and looping voices below it paused; then the paused sounds
  above 0.01, most important first, take the free channels, the last free first, at a random
  place. `SetMaxChannels` empties every channel the same way: one-shots end, loops are paused.

The port runs the scavenger every second of mixed output, so it is deterministic. Pitch scales
the rate a voice steps through its sound (`sound::Cue::pitch`, a fraction of 65,536); the
ambient calls draw it (section 6), every other sound plays at 1.

**Volume, pan and the master in Miles [sure, from the machine code].** The master volume (the
sound option) is not one of the volumes the rules compare: `SESoundManager::SetMasterVolume`
(lle 1005c427) calls the mixer's `+0xf4`, `SPIMSetVolume` (msm 10001ab1), which sets Miles'
digital master to `round(127 × v)`. The plug-in rounds a sound's volume to `round(127 × v)` and
its pan to `round((pan + 1) × 127 × 0.5)` (`SPIMSetSampleVolume` 10001a74, `SPIMSetSamplePan`
100019ca: the constants 127.0, 0.5 and 1.0 at 1000314c, 1000315c, 10003160), both held to 0..127.
`Mss32.dll` then works out each sample's scales in one routine (21113f70, run by
`AIL_set_sample_volume`, `AIL_set_sample_pan` through 211141a0 when the value changed, and the
master): the volume and pan clamped to 0..127; the level `master × volume / 127`, truncated
(`imul 0x81020409`, `sar 6`) and held to 0..127; the right side's scale the pan table's entry at
the pan times the level over 8, the left's the entry at 127 less the pan, each raised to 0x7ff
from 0x7f0. The table (2114b378, 128 bytes) is twice the index up to 62 and 128 from 63, so the
near side keeps the whole level from the centre out (both sides are whole at the centre, pan 64)
and the far side falls linearly to nothing at the edge. `sound::mixer` (`Voice::gains`,
2026-12-21) is this, taking its 127 steps from the port's volume and pan, which are already
fractions of 256 **[port: a second rounding, one step at most]**, and scales each sample by its
side's scale over 2048 **[port: Miles' mixing loop itself is not read]**. Until then the port
lowered the far side in 256 steps and applied the master to the sum.

## 3. Where a sound is heard

Unit classes' slot 11, `GetSoundParameters` (`EEUnitClass` 0061e737 and overrides), passes the
unit's position and the sound's volume to `FUN_0062ecd1`, which returns volume, pan and pitch
**[sure]**:

- The tile under the point must be seen now by the local player (visibility counter ≥ 2, or
  the player sees all, `FUN_0044e46e`); otherwise volume 0.
- The point is transformed to the camera and normalized (`ProjectPointToCamera_0053c193`), then
  divided by its depth (by nothing at depth 0). In normal play's perspective view
  (`DAT_00919461` 0, `GEViewport::NormalizePerspectiveCameraPoint`) the depth is how far ahead of
  the eye the point lies; in the orthographic top-down view
  (`NormalizeOrthographicCameraPoint`) it is 1. The port: `view::scene::Projector::normalized`,
  `app::game_sounds::Ear::viewed` (2026-12-12; until then it gave every point a depth of 1, so a
  sound far up the screen played in full).
- Pan: 0 within ±0.25 of centre, then growing linearly with the distance beyond, clamped to
  ±1; mirrored for points behind the camera. The slope `DAT_00942540` is zero in the file and
  set by a static initializer (file offset 0x2285ad: `fld1; fsub [0.25]; fdivr [1.0]`) to
  `1 / (1 − 0.25)` **[sure]**, so the pan reaches ±1 at the screen's edge.
- If the point is more than 5 units from the camera (its eye, `DAT_00918328`, `…38`, `…48`: the
  translation of `DAT_0091831c`, which `GEViewport::SetCamera` takes; squared distance > 25), the
  volume falls linearly beyond the screen's left/right edge and beyond its top/bottom
  (half-height `DAT_009196ec`, the aspect ratio **[likely]**), the lower of the two. The slope
  `DAT_0094253c` is `1 / 0.25` (`DAT_00833abc`), set by the next initializer **[sure]**: a
  sound falls silent a quarter of the half-width off screen.
- Depth: full to 27, falling to silence at 35 (`(35 − d) × 0.125`); behind the camera, heard
  to 4 units with the slope `DAT_00942538` = `1 / 4` (the third initializer) **[sure]**. With
  the orthographic camera the depth is always 1, so this never acts in the top-down view.
- The result is clamped to 0..1 and multiplied by the sound's volume; pitch is 1.

Overrides go on from there **[sure: read 2026-11-28]**. The land priest (`EEUCLandPriest`
00605605, unit class 13) silences a unit with a body that the local player does not see as a
unit (`IsUnitVisibleToLocalPlayer_0051f96f`: `IsUnitVisibleToPlayer_00631b64` with whole-map
sight, so cloaks and footprints count). The helicopter priest (`EEUCHelicopterPriest` 00604b73,
unit class 26) first adds the Doppler pitch (`FUN_0062d22b`, the same as the air animal's and
`GetSoundParametersWithDoppler_006045f8`'s): with the volume and the speed (`+0x238`) both
above 0, `c` the cosine between the way to the camera's position (`DAT_00918328`, `…38`, `…48`)
and the unit's forward axis (`(0, speed, 0)` through its orientation, `Apply` 10004b0e of the
engine: a rotation only), each left as zero when every part is within 1e-4, and `s = 0.05 ×
speed` (`DAT_00828574`), pitch `= √(1 − 0.0025 × speed²) / (1 − s × (s + c) / (1 − s × c))`;
then the same silence. The airplane (005fb688), the air animal (005fa7a5), the helicopter and
the helicopter transport (both 006045f8) take the Doppler pitch alone **[sure]**. The port:
`app::priest_sounds`, for the deaths' and the animations' sounds.

Calls made only for the local player (`PlaySoundForLocalPlayer_0053bb1d`) play unplaced, at
the sound's volume, centred **[sure]**.

## 4. Random numbers

`SESoundManager`, `EEAmbientSoundManager` and `EEMusicManager` each hold a generator with
multiplier 0x343fd, increment 0x269ec3 and modulus 2³¹ **[sure]**; the ambient one is seeded
from the clock as its records load (`FUN_0051a74e`), the music one by its constructor
(`TMGetTime`). `URandom::Generate` (lle:10002117) returns the new state over the modulus as a
float, so a state near the top rounds to 1 **[sure]**. `FUN_0051a9a3` draws in `[low, high]` as
`(high − low) × draw + low`; `FUN_0051a9bd(low, high)` truncates `draw × (high + 1 − low) +
low` and pulls `high + 1` back to `high` (read from the bytes: `fimul`, `fiadd`, `_ftol`)
**[sure]**. None of this touches the synchronized generator.

## 5. Units' event sounds

A class's six `dbobjects` sound fields go to `class+0x3e4..0x3f8`, and
`EEUnitClassUpgrade::InitializeFromClass` (00627942) installs them in the per-player stats
record **[sure]**:

| Field | Stats | Plays | Evidence |
| --- | --- | --- | --- |
| `sound_0` | `+0x6c` | for the local player's new unit (`EEMHackANewUnit::Execute` 004b7044, the trigger effect that creates units `005acd49`) and finished building (`EEUGBuildRepair::BuildingRepaired` 0060bd19), unplaced at the sound's volume; trained units are taken to do the same **[likely]**, their path not read | **[sure]** |
| `sound_1`, `sound_2` | `+0x74`, `+0x78` | taken in turn by `FUN_006278b7` from `EEPlayer::virtual_35` (00558f45) and the trigger effect that orders objects (005b1f5b): an order's acknowledgement | **[likely]** |
| `sound_3`, `sound_4` | `+0x7c`, `+0x80` | taken in turn by `FUN_006278dc` from the selection paths (`FUN_0055b2e2`, `EEMSavedGroupSelect::Execute` 004bc636, 00554640) | **[likely]** |
| `sound_5` | `+0x70` | when a unit enters its death action (6000) or dies (`EEUnitClass::virtual_48` 00620122), a projectile's as it lands (00607b11, 00605e9b) among them, placed by section 3 | **[sure]** |

The "turn" is one global toggle per pair (`DAT_009424b8`, `DAT_009424bc`), flipped at every
ask whatever the class **[sure]**. `EEPlayer::virtual_35` skips the acknowledgement when the
leading unit is the same as last time and less than a delay has passed since
(`DAT_00917bb8 + 0x924`: the `dbworld` rows at 28 bytes a row, so row 83's integer, 2000 ms in
the user's data **[sure]**; the port reads it, `game_sounds::ACKNOWLEDGE_ROW`, 2026-12-21).
The selection sounds also need a game option (`DAT_00918e9e`) **[gap]**: taken as on.

Animations' sound frames (`dbgraphics`) are played by the view when a unit enters the frame
(`unit_sounds.rs`), by the two call sites' rules (section 5.1), placed by section 3
**[likely]**.

### 5.1 The animations' sounds **[sure from the decompilation, unless marked]**

Each of a graphic's fourteen animations names two sounds with their frames. They start in two
places: the animation's step (`EEUnitClass::virtual_47` 0062462b), when the frame it steps to is
the first sound's, else the second's, and the animation's start (`EEComplexUnit::StartAnimation`
005efd6d), when its first frame is; a held animation starts none until it is let go. The volume,
pan and pitch are the unit's class's (slot 11, `GetSoundParameters` 0061e737: the record's volume
by section 3's rule at the unit, then the fliers' Doppler and the priests' silence), and the sound
loops when its record says so.

A unit keeps one sound (`+0x258`). When the step names the sound it keeps and that one loops, it is
placed afresh and goes on; otherwise it starts again. Another sound, another animation and a hold
let the kept one go: `SESoundManager::Stop(node, not looping)` stops a looping sound and lets a
one-shot end **[likely: the second argument's use is read as taking the loop away]**.
`UpdateUnitSoundParameters_00625904` places the kept sound every third tick (every 21st off the
screen). The port (`unit_sounds`, 2026-12-12) does the same from the view, placing it every frame
**[port]**; before, it played both slots at a fixed share of full
whatever the record's volume, and only within 12 tiles.

### 5.2 The effects' sounds **[sure from the decompilation, unless marked]**

An effect drawn with a graphic's animation plays that graphic's animation 0 sounds through
`UpdateUnitLoopingSound_0053bfa4`: on a step onto the first sound's frame, else the second's, at
the effect's place by section 3's rule, looping when the record says so; a sound it already keeps
is placed afresh each frame, and the effect's end stops it. Its callers are the updates of
`EEE2DExplosion` (004d93c0), `EEE2DFire` (004d9c6a), `EEE2DImpact` (004da894), `EEE2DLightning`
(004dbf84), `EEE2DPlasmaPulse` (004dec3e), `EEE3DDisease` (004e3c55), `EEE3DHurricane` (004e83d8),
`EEE3DParticleEmitter` (004ec812) and `EEE3DVirus` (004f44fd). By the user's `dbgfxeffects` and
`dbgraphics`, only these records of those classes have a sound: the fire emitter (174: fire-8,
looping, on every fire of a damaged building), the aircraft's explosion (208: explosion1-8, once)
and the plague's vermin (39, 43, 44: rats-8, looping); and two type-5 fires (8, 9), marked DELETE,
that nothing names. An emitter passes "entered" only on its first update (`+0x90`), so a fire
refused a channel stays silent; the vermin ask again each time frame 0 comes round. The port is
`effect_sounds`, from the view's running effects; an effect the person cannot see is not kept
there, where the original's goes on at no volume **[port]**.

## 6. Ambience

**Records.** `dbambientsounds` rows are kept by id (`FUN_0051a74e` skips negative ids;
`FUN_0051a316` copies the fields) **[sure]**. The ids the manager asks for by number
(`FUN_0051c245`): 1 Day Town, 2 Angry Mob, 3 Ocean, 7 Night Time, 8 Air Raid, 9 Rooster,
10 Owl, 11 Crow, 12 Wind, 13 Daytime, 14 Wolf, 15 Hawk, 18 Dog, 19 Goat, 20–22 the three
forests.

**Beds** **[sure]**. Each record has a current and a target volume. Every frame
(`FUN_0051adc1`, ids from the last down to 1), a bed whose current differs from its target
steps (`FUN_0051c77f`): up to `start` if silent, else × `fade_in`, capped at the target
(`FUN_0051a378`); or down × `fade_out`, floored at the target and cut to 0 at or below 0.005
(`FUN_0051a3a8`). Applying a volume (`FUN_0051a40b`): 0 stops the voice; a bed with no voice
starts at its start volume; otherwise the voice's volume is set. Targets are clamped to
`volume_maximum` (`FUN_0051c72b`).

**The census** **[sure]**. As objects are prepared for drawing, `FUN_0051a4c5` counts, per
complex unit on screen: land citizens (`unit_class` 6), units whose goal is to attack a unit,
of unit sets 0x6e or 0x71 (class `+0x61d`, `+0x61c`) and class epochs 1 to 8, Farms (object 42),
Goats (326) and Eagles (327), and enemy bombers (family 20) once the person's epoch is past 8 and
only over one of their own towns (`player+0x7d0`, `FUN_0040dda4`), which starts the air raid; `FUN_0051a5d5` counts trees (`resource_type` 3) and
records the forest kind from the first tree standing in a forest (`+0x68` of
`FUN_0042c4d5`'s result, the kind most of its trees are of; `game::forest_areas`, 2.1.3 of
`notes/movement.md`). The census is cleared after each frame. The
ocean test reads a float of the map (`+0x17b5a0`) and divides the tree count by a map count
(`+0x17c6f4`). Both are the terrain mesh's, which the map holds at `+0x1c` **[sure]**: the tiles
in view (`GETerrainMesh::GetNumVisibleTiles`) and `GetVisibileWaterTilePercentage`, which
`GETerrainMesh::UpdateFogOfWar` (lle:1003c9f2) works out as the light on the corners of the
water tiles in view over the tiles in view: each corner once, a quarter for each of the four
tiles around it that is seen and an eighth for each only explored, or 1 for a person who sees the
whole map (00507007). So water only remembered weighs half. The port: `terrain_in_view`, which
takes a tile as in view when its middle is on screen **[port]**.

**When it runs** **[sure]**. The manager is a global at 0x009174e0. The draw counts frames in
its `+0x58` (`DAT_00917538`, incremented each drawn frame) and runs `Update_0051adc1` only when
`FUN_00506262` allows: the frame has reached `+0x5c`, ambience is enabled (`+100`,
`SetEnabled` 0051ae6a from the sound option `DAT_0091945d` at the game's set-up, off in
`StopGameSounds_00535c1f`) and not paused (`+0x65`, set by `Pause_0051a9f0` when the scenario
editor opens, which also stops every bed). Each run sets `+0x5c` ten frames on (`+0x60`, 10
from the constructor), so the manager runs every tenth drawn frame and every bed steps once a
run. `Resume_0051af3c` sets the counter to the due frame, so the next frame runs. The census is
counted only on the frames that run (the draw's flag at `param_4 + 0x10` of
`FillRenderRecord_00502622`) and cleared after the run. The port: `Ambience::frame`,
`set_enabled`, `pause`, `resume`, `stop_all`; the app enables and resumes it at the first frame
(`GameSounds::ambient_on`, the player's option).

**Time of day** **[sure]**. The manager divides the sun's position (`EEWorld+0xb74`,
`DAT_00918e74`; 0.35 at start, and `((hour + 18) mod 24) / 24` from the trigger that sets the
time): ≥ 0.955 dawn (1), ≥ 0.5 night (4), ≥ 0.452 dusk (2), else day (3) (`FUN_0051c7c6`);
handlers run only when the period at `+0x54` changes (`FUN_0051a6bf`), but each run resets
dusk's 2 to 0, so dusk's handler reruns every run. Day silences the night bed and, when the
sun is at most 0.07 and the rooster is due, lets it crow (`FUN_0051a7ea`) and then puts the next
crow off by the interval (`+0x2f0` of the records is the ninth's `+0x44`, at 0x4c a record).
Dawn sets the night bed to sun × maximum (when it differs), crows the same way, and then draws
once more for the next crow: `interval × draw` ahead, truncated (`FUN_0051a9fe`). The crow is
a draw at most its chance; without farms on screen at 0.35-0.6 of its maximum and a random
pan, else full and centred; pitch 0.9-1.062. Dusk sets the night bed to
`(2 × sun − 0.9) × 10` of its maximum, at least its start volume, at most its maximum
(`FUN_0051ac04`). Night's handler (`FUN_0051a96d`) sets the night bed to its maximum (`+0x234`
and `+0x230` of the records are the seventh's maximum and target). The sun is the world's
(`World::sun`).

**Per frame** (`FUN_0051b856`, `FUN_0051b597`, `FUN_0051af47`) **[sure]**:

- Town: below 4 citizens silenced (only if its bed holds a voice, as the mob, the ocean and the
  forests are), else start + 0.02 per citizen. With 5 or more fighting units the town is
  silenced and the mob plays at start + 0.02 per fighter.
- Crows (farms), goats and hawks (eagles), by day or dawn: when due and a draw is at most the
  chance, the next call is put off by the interval, then a pitch (crow 0.865-1.066, goat
  0.805-1.096, hawk 0.825-1.11), a pan and a share of the maximum are drawn, in that order.
- Air raid at its maximum with enemy bombers on screen, else silent.
- Ocean at its maximum when the water share is above 0.7, or above 0.2 and above 1.5 × the
  tree share.
- Forests, by day or dawn, with at least 160 trees or a tree share of 0.11: the forest of the
  trees' kind (2 the second, 3 the third, any other the first) takes a new random target in
  `[0.05, maximum + 0.01]` when silent or once its interval has strictly passed, the others
  fall silent; otherwise all three fall silent.
- Daytime at its maximum unless a forest or the ocean plays or it is dusk or night.
- Wind by day or dawn; owl and wolf by dusk or night: these play when the draw is *above* the
  chance (the code compares the other way round from the creatures). Wind: pitch 0.8-1.065,
  pan, share of the maximum. Owl: among few trees (share under 0.11) 0.25-0.65 of its maximum
  and a pan, among many 1-1.3 and centred, then pitch 0.9-1.065. Wolf: pan, pitch
  0.795-1.125, at its maximum. Each then waits its interval.
- A dog barks with more than 3 citizens when due; overdue by more than its interval plus 12 s
  it is rescheduled `FUN_0051a9bd(100, interval)` ms ahead instead; otherwise above its chance
  it barks at its maximum with a pan and a pitch of 0.6-1.2.

**Beds** in full (`ApplyVolume_0051a40b`, `AcquireVoice` 0051a3d4) **[sure]**: a bed starts
centred at pitch 1, looping as its sound's `dbsounds` byte at +0x78 says (49 records set it;
`AcquireVoice` copies it), and keeps its voice until it is silenced, so a one-shot bed that has
ended is set, never restarted. A bed whose start volume is 0 never rises: its first step
applies 0, which also zeroes its target.

## 7. Music

### 7.1 Which song, and when

In game the music is DirectMusic (`notes/platform.md` 1.6). The loader adds each `dbmusic`
song to a list per epoch it is marked for (`plays_in_epoch_N`) **[sure]**.
`NextMusicSongForEpoch_004d42fa` keeps, per epoch, a queue: when it is empty it is refilled
by drawing the epoch's songs one at a time at random without repeats
(`URandomIntegers::Generate`), and the next song is taken from its end, the last one drawn
**[sure]**.

**A player's own song [sure].** When `Data/Music/New Music.txt` exists the loader
(`LoadMusicObjects_004d4150`, `LoadNewMusicTxt_004d3e81`) takes it instead of the table: the first
word names the song (its file under `Data/Music`), the four numbers after it are its reverb, and it
plays in all fourteen epochs. Ported (`game_music::added_song`, `game_sounds::load_songs`).

`EEMusicManager` (vtable 0082c820, its own thread and generator) **[sure]**:

- **Start** (`FUN_005272be`): the next song for the local player's epoch, its score set to
  repeat 100,000 times, the intensity and the song's reverb (`SetReverbStyle` with `dbmusic`'s
  four values) applied, played, and faded in from 0 to the music volume in steps of
  `0.1 × DAT_009133dc` every `DAT_009133d8` ms (`FUN_005273fd`) unless the volume is about 0.
- **The run.** A song plays for `round(draw × 120,001 + 300,000)` ms, five to seven minutes
  (420,001 is cut to 420,000). `EEMusicManager::Update` (005276c5) counts it down.
- **The change** (`FUN_005274a4`): the epoch's next song, drawn again once if it is the one
  playing; if it is still the same, it plays on with a new run. Otherwise the old one fades
  out (`FUN_0052765e`), stops, and the new one starts and fades in, with a new run. An epoch
  change does not change the song; the next run's end picks from the new epoch.
- **Intensity** (`FUN_00503b83`, every 250 ms or more while drawing, with music on): the share
  of the complex units drawn (each unit filed among the units' records, not the trees' (class
  `+0x619`), with a complex part `+0x30` adds 1 to the denominator) that are alive (`+0x3c` not
  0) and whose order goal (`+0x1ec`) has type 2 (attack a unit), 3 (attack a place) or 11 (cast
  a power), counted in `FillRenderRecord_00502622` into `param_4[2]`, which is the caller's
  `local_38`: the caller passes `&local_40`, so the decompiled caller never shows the count
  rise (render 2026-12-14; `game_sounds::census`, `fighting`); with the conductor's intensity at `DAT_00919788 + 0x48` (the
  music manager's `+0x48`, which its constructor 00526e9c leaves 0 and `DoSetIntensity` 0052726c
  sets from the request `+0x50`; an earlier reading here took it for an option) it gives 1 for a
  share within 0.0001 of 0, else 2 below a threshold (0.5, `DAT_00824ad0`; 0.65, `DAT_00825500`,
  when the intensity is 2) and 3 at or above it (any non-zero share is 3 when the intensity is 3;
  above 3 it is 1). So the music climbs past half the units fighting, from 2 only past 0.65, and
  stays at 3 while any fight is drawn **[sure]** (`sound::music::intensity_of`, 2026-12-21). `SetIntensity` (0052723c) keeps the request; a
  lower one than the conductor's starts a 5,000 ms hold if none runs, a higher one ends it.
  The thread counts the hold down by its elapsed time at every wake, and `DoSetIntensity`
  applies the request unless a hold runs and it is lower, and `TransitionTo` the same score
  when it changes, so the style plays a busier groove.
- **The thread** (`LAB_005270bf`, read from the bytes) waits on five events with the song's
  run left as its timeout: 0 quit, 1 pause (`Pause_00527225`: a playing song stops, kept), 2
  intensity (then `Update` if playing), 3 start (`StartSong` when not playing: from paused the
  same score again; else `Update`), 4 stop (`DoStop`); a timeout while playing is the next
  song. The constructor leaves no song, intensity 0 and a 600,000 ms first wait; the game's
  set-up sets intensity 1 and the start event.
- **Fades** (`FadeIn_005273fd`, `FadeOut_0052765e`): the conductor's volume moves by
  `0.1 × DAT_009133dc` every `DAT_009133d8` ms; static initializers (00526e3f, 00526e53) set
  these to 1/3 and `_ftol(0.1 × 1000)` = 100 **[sure]**, so a fade lasts three seconds per unit
  of music volume. A change fades the old song out, stops it, then starts and fades in the new
  one: the music thread blocks in each fade, so they never overlap.

The port: `sound::music::Playlists` and `sound::music::Manager` (start, run, change, the
re-draw), driven by the live view's clock (`game_sounds.rs`), which names the song, and
`crates/app/src/game_music.rs`, which plays it (7.3) through the game's speaker at the music
volume option, the old song fading out before the new one fades in (`sound::music::Fade`). The
intensity is asked every 250 ms from the share of the units on screen whose order is an
attack (`Order::Attack`, `Order::AttackGround`), through `Manager::set_intensity` and
`apply_intensity`. The song's start and change (`StartSong_005272be`, `NextSong_005274a4`)
apply the song's reverb through `sound::reverb` (7.4); the fade-in's gate, a volume outside
-0.0001 to 0.0001 (`DAT_0082b140`, `DAT_00827ac0`, read from the binary), is `Fade::new`'s.

### 7.2 The menus' music

Forms name an MP3 (`dbuiforms.music_file`): `sounds\EEIntro.mp3` for nearly every menu,
`Arthurian.mp3` for the post-game summary and the demo's outro, `none` for in-game forms.
`UIForm::Activate` (lle:1006f917) stops the music for `none`, and otherwise
`UIManager::StartMusic` (lle:10079031) loads the file into category 0 unless it is the one
playing; the manager's update plays it looping at the music volume (`UIManager+0x114`),
centred, at a random place as every looping sound starts (lle:10079786) **[sure]**. So the
music runs on unbroken between menus. The port (`crates/app/src/menu_music.rs`) decodes the
forms' files when the menus load and follows the same rule; the files are decoded by
`sound::mp3` (7.5), not by the platform.

### 7.3 Playing the in-game music

`Data/Music` holds eight songs, each a segment (`.sgt`, about 3.5 KB), a style (`.sty`, 0.25
to 0.55 MB) and an instrument collection (`.dls`, 4 to 7 MB); `dbmusic.file_name` is the
segment's name without `.sgt`, and the segment names its style (style track) and collection
(band entries' references). A segment holds no notes. All eight have the same shape: one tempo
(75 to 130.5 quarter notes a minute), one time signature (4/4, Honor's 3/4), one chord at the
start (C major seventh, Pawns C major, over the C major scale), one groove command (level 1),
one band of sixteen channels, and a length (2 to 4.5 minutes) after which the game's 100,000
repeats start it over.

What DirectMusic does with them, and the port in `crates/sound` (`riff`, `segment`, `style`,
`dls`, `synth`, `performance`):

- **The groove level** is the command's level plus the conductor's intensity, the master
  groove level (`SEConductor::SetIntensity`) **[likely]**; with the game's intensities of 1 to 3
  the levels are 2 to 4, which is where the styles' patterns lie (a handful at level 1).
- **Pattern choice.** At each pattern's end, of the groove patterns (no embellishment, longer
  than one measure) whose groove range is nearest the level (holding it when any does), the
  longest that fits the measures left before the segment ends, at random among equals; when
  none fits, the longest, cut short at the segment's end. This is what a patched copy of
  GothicKit's `dmusic` records measuring against
  the original on `Pawns.sgt` (twelve measures at level 2, then four when seven are left)
  **[likely]**; the users test checks Pawns' first pattern. The pattern's rhythm (chord
  rhythm matching) does not matter with one chord.
- **Variations.** Each part reference draws one of its part's valid variations (those whose
  choice flags are non-zero below bit 28; all 32 in every part here) at random, references
  sharing a lock id sharing the draw. Nearly every note plays in all variations, so the draw
  changes little.
- **Notes.** A note's tick is its grid position (beats of the part's signature, grids of a
  beat) plus its offset, never before the pattern's start; its key maps its music value onto
  the chord (`style::key_of`): octave, chord position, scale offset and accidental; with chord
  intervals the chord's tone moved up the scale, with scale intervals alone steps of the scale
  from the root, the chord root an octave down; the play mode is the part's unless the note
  gives one (here parts play "always play", 14, or fixed, 0, where the value is the key). Time,
  duration and velocity ranges vary each by up to half the range either way, drawn from a hash
  of the note so the draw does not depend on when it is found.
- **Curves.** Volume (7), expression (11), pan (10), the modulation wheel (1) and pitch bend,
  shaped linear, instant, exponential, logarithmic or sine. Aftertouch curves (most of the
  curves in the files) are not played; DLS level 1 connects aftertouch to nothing.
- **The band** gives each channel its instrument (bank and program, looked up in the song's
  collection), volume, pan and transposition.
- **The synthesizer** (`synth`): a note finds its instrument's region for the key (and
  velocity), plays the region's wave repitched from its unity note and fine tune, forward
  loops, through the articulation's volume envelope (attack linear in amplitude; decay and
  release over 96 dB; sustain a share of 96 dB) and its LFO (to volume and pitch; the wheel's
  share to pitch), at velocity², volume² and expression² (DLS's concave curve), with a
  constant-power pan. Key groups cut each other. 64 voices; a new note takes a free voice, else
  the quietest releasing one, else the oldest.
- **Time** is music time, 768 ticks a quarter note, kept exactly in units of 1 / (6000 × rate)
  tick, so the tempo never drifts with block sizes; notes start at their exact frame.

### 7.4 How close it is, and what to listen for

The composition follows the rules above; the sound is an approximation of Microsoft's
software synthesizer, which is not read. What differs, or is not known:

- **The General MIDI set.** A band entry that names no collection (its flags ask for the GM, the
  GS or the default set) takes its instrument from DirectMusic's default collection, the system's
  `gm.dls` (the Roland set), which is not among the game's files. The port reads it where Windows
  keeps it, and on macOS the same Roland set in Core Audio's `gs_instruments.dls` **[port]**
  (`game_music::GENERAL_SETS`, `synth::Sets`, 2026-12-12); on a machine with neither, those
  channels are silent as before. They are Balance's drum kit (channel 9) and two melodic channels
  (13, 14), Honor's and Shadows' drum kits (9), and in Pawns four channels (3 and 11, GS
  variations; 12 and 14), the largest being channel 12 with 3,750 notes. Every patch they ask for
  is in the set. Rivers' channel 6 has notes but no instrument at all. Enmity, Fallen and Time play
  complete without it.
- **Reverb.** Each song's `dbmusic` reverb (`SetReverbStyle`: input gain 0 dB, high-frequency
  ratio 0.15 to 0.45, mix -9 to -7 dB, time 1.6 to 2.8 s) is applied by `sound::reverb`, which
  is DirectSound's waves reverb in kind (those four values are its parameters) but not in
  sound: Microsoft's algorithm is not read **[gap]**, so the port runs a Schroeder reverberator
  (four damped combs and two all-passes a side, 60 dB down in the time) at the mix level.
- **Interpolation and filters.** Linear interpolation, no filter (level 1 has none); the
  original's resampler is not read.
- **Envelope and LFO curves** are evaluated every 64 frames (1.5 ms) and ramped between;
  a release is at least 10 ms **[gap]**. The LFO is a sine.
- **Levels.** The mix is scaled by 0.7 and clipped **[gap]**; DirectMusic's own output gain is
  not read, so the music's loudness against the effects may differ.
- **Pitch bend range** is taken as two semitones (no curve sets it).
- **Embellishments** (intros, fills, breaks, endings) never play: the segments command none,
  and the game's transitions between songs are fades, not composed transitions **[likely]**.
- **Chord changes and variation modes other than random** are implemented only as far as the
  files use them (one chord; every reference random).

Renders of each song's first minute, at intensity 1, are written by the users test
(`crates/sound/tests/users_music.rs`) to `game/music-check/<song>.wav`.

### 7.5 MP3 files

The menus' music (`eeintro.mp3`, `siege.mp3`, `arthurian.mp3`) and the campaigns' voices (1,076
of the 1,141 MP3s in the install) are MP3s, which the original plays through Miles' MP3 codec.
All of them are MPEG-1 Layer III: 44,100 Hz (the lobby's copies of `eeintro.mp3` are 48,000
Hz), mono for the voices and joint stereo for the music. `sound::mp3` reads them from
ISO/IEC 11172-3 alone: the header, side information and bit reservoir, the scalefactors,
Huffman decoding, requantization, middle/side and intensity stereo, short and mixed blocks'
reordering, alias reduction, the inverse MDCT and its windows, and the polyphase synthesis.
Not read: MPEG-2 and 2.5, Layers I and II, free format (refused with `Error::Unsupported`;
`crates/app/src/mp3_voice.rs` then asks the platform's codec where there is one).

- **Tables.** The Huffman codes (Annex B) and the synthesis window are data. They were read
  from an installed LAME and FFmpeg, not typed in: each code's lengths sum to exactly one and
  none is another's prefix, and the decoder's output was compared with FFmpeg's. LAME's code
  lengths include the sign and escape bits, which were taken off. Everything else (the
  scalefactor bands, `pretab`, the powers, the MDCT cosines and windows, the alias
  coefficients, the intensity ratios) is written from the standard or computed at compile time
  in double precision.
- **Checks.** Five LAME-made files (`crates/sound/tests/data`, every MPEG-1 rate, mono and
  stereo, long, short and start and stop blocks, preflag) decode to FFmpeg's float output
  rounded to 16 bits (the output is within 0.51 of a least significant bit, which is the
  rounding itself). The user's `eeintro.mp3`, `siege.mp3` and a campaign voice match it the same
  way, all 1,126 MP3s on the Windows PC decode (14,326 seconds), and on macOS the decoder agrees
  with the system's to a mean of 0.016 of a least significant bit a sample
  (`mp3_voice::tests::agrees_with_the_system_decoder`).
- **Frames of no sound.** An encoder's `Xing`, `Info` or `VBRI` frame is skipped. A frame whose
  `main_data_begin` reaches further back than the reservoir holds (a stream's start, a cut)
  is silence. The encoder delay is not trimmed.
- **Damaged input.** `sound::mp3`'s tests feed it seeded random frames (valid headers, noise
  for the rest), random streams and the user's three music files with bytes changed and the
  tail cut: each gives samples or an `Error`, never a panic. `Reverb::new` holds a value that is
  not a number (a damaged `dbmusic` record) to the low end of its range, as it does one out of
  range; `f32::clamp` alone passed it on to an assertion.
- **Resampling.** The speaker plays at 44,100 Hz; a 48,000 Hz file is resampled by linear
  interpolation (`mp3_voice::resample`), and a mono file is made stereo.


## 8. The interface's sounds

Added 2026-11-28 after the main menu's buttons were found silent: the audio milestone's old
measure counted the sound classes' functions and so never looked at the interface. The sounds
below are what the original's interface plays, read from the Low-Level Engine's `UI*` widgets
and the game's own handlers. Nothing here reaches the simulation.

**Buttons, check boxes and radio buttons [sure].** Every control the factory makes from a
`dbuicontrols` record (`UIControlsTable::CreateButton`, `CreateCheckBox`, `CreateRadioButton`,
10068776, 10068a09, 1006972f) gives its `sound_file` to `UIButton::SetButtonDownSound`
(1006542e), which loads it through `SESoundManager::Load`. `UIButton::ButtonDown` (10064f39)
plays it, at volume 1, pan 0, pitch 1, as the left button goes down on the control
(`MouseLButtonDown` 100652f9 calls it through slot 0x88): not on the release. Moving off the
held button and back calls another slot (0x90, `MouseMove` 1006537e) that only draws the
state, so it plays nothing; the release calls `ButtonUp` (10064fac), which plays only a
button-up sound, and `button_up_sound_file` is empty in every record. Controls the games' code
makes itself (the scenario editor's tabs and brushes, the confirmation boxes' buttons) are
never given a sound, so they are silent in the original too. The sounds in the user's data are
`sounds\button1.wav` (the in-game form, the options tabs' check boxes and radio buttons, the
forms' small buttons), `button3.wav` and `button4.wav` (the menus' buttons: type 28, the capped
textured buttons of the main menu and its submenus, and type 1) and `button5.wav` (the setup
screen's Boot buttons, form 23). The port gives every record's sound to its control
(`Hud::control_sounds`, `Widget::sound`), queues it as the press goes down (`Hud::track_press`,
`Widgets::click`, `Hud::take_press_sounds`) and the menus' speaker (`MenuMusic::play`), the
in-game speaker (`form_clicks`, `summary_clicks`, the panel's frame) and the lobby play it.
The in-game panel's event buttons are named by event (`Hud::route`'s `down`), and played from
that when no queued press already played.

**The command panel's choice [sure].** An accepted press of a panel square plays `dbsounds`
0x207: after a unit or research is queued (`EEUIFMGStatusButton::ButtonUp` 006573d3), after a
sub-panel opens (`ExecuteCommand` 00658176) and as a building, gate, wall or heal aim begins
(`EEUIFMainGame::BeginBuildingPlacement` 0064f72a, `BeginGatePlacement` 0064f86c,
`BeginWallPlacement` 0064f92a, `BeginHeal` 0064fb30). A refused press plays 0x208 (ported
before, `main::refuse`). The unit icons, saved groups, the portraits and the upgrade buttons
play 0x207 and 0x208 as `notes/interface.md` 7 says (`game_sounds::{CHOSEN, PICKED}`).

**The chat's arrival [sure].** A chat line a player other than the person sent, which the
person hears, plays 0x3ae (`EEMInGameChat::Execute` 004b78c7, `EESoundObject::PlayDefault`
004d4a51); the person's own lines are silent. `triggers::advance_networked` asks for it
(`Session::play_record`), the frame plays it.

**The volume test [sure].** Letting go of the sound volume slider on the settings form plays
one of 0x34, 0x47, 0xa0 and 0x17a, chosen by `rand() % 4` (`EEUIEGSETestSoundVolume::
ProcessEvent` 005c6f4b). The port draws from the C library's generator formula, seeded by the
menus' seed; the in-game options form has no sliders in the port.

**The lobby [likely].** The WON lobby's skin names `ButtonClickSound: @ButtonClick`
(`_LobbySkin.cfg`: `sounds\ButtonClick.wav` in the lobby's resources folder, the theme's over
the base's) and two splitter buttons name `ClickSound: @ButtonClick`. The port plays it when a
button, check box or tab is activated, in the lobby and its dialogs (`LanSession::take_sounds`).
The resources also name AllReady, AllNotReady, AskToJoinRecv, Error, FriendJoined, FriendLeft,
InviteRecv, PlayerJoined, SierraLogon and WhisperRecv, which no script uses: the lobby's code
plays them (`WONAPI::EELobbySound::Play` 0068352f); the room's three are read in 8.2.

**Not played.** `EEMDisband::Execute` (004b575d, 0xe), which no class of the user's data can
reach (none is disbandable, `notes/command_panel.md` 3.8), is not needed. The civilization
timer's sound (0x3a8) is played since 2026-12-03: see 8.2.

### 8.2 The rules' sounds, the network's and the lobby's

Added 2026-11-28. The simulation never plays a sound, so the rules that the original plays
one from note it in a ring the view reads (`game::noises`, kept with `game::alerts`, never
saved or hashed, so the checksum is unchanged): a placed noise carries the `dbsounds` record
and the point, an announced one the record and the player.

**Unit actions [sure].** Placed, through the unit's class placement (`GetSoundParameters`
0061e737, slot 0x2c, then `PlayWithParameters` 004d4a69), by `Live::noise_sounds`:

| Sound | Where | Port |
| --- | --- | --- |
| 0x1e1 | `EEUCGate::EnterAction` 006031b9: a gate part entering action 0x3a9a (Opening) or 0x3a9b (Closing), none else | `World::gate_door_noise`, from `World::enter` |
| 0x86 | `EEUGLoadGarrison::TryLoadUnit` 00614484: the unit enters the garrison (`local_5 = 1`; a refusal returns before it) | `World::enter_garrison` |
| 0x183 | `EEUGLoadTransport::TryLoadUnit` 00614a6e: the unit is loaded (`LoadOccupant` 005e8715 answers anything but 7, its refusal) | `World::board` |
| 0x184 | `UnloadAtPoint_006160b2`: the holder's occupant count (`FUN_0042e347`) changed over the unload | `World::unload_at_point` |

**Repairs and production [sure].** `EEUGBuildRepair::BuildingRepaired` 0060bd19 plays the
class's made sound (stats `+0x6c`, unplaced at its volume) when the person's building is
finished, and `UpdateProduction` 00624df8 does the same for a unit it spawns (at its end,
`local_2c == DAT_00918374[DAT_00918e84]`); both are the made sound `Live::unit_events` plays
for the person's unit that appears or whose foundation finishes (section 5), so no new path
was needed. A repair of a standing building plays nothing (the function runs for the
foundation's first finish only).

**The event list's announcements [sure].** `EEPPlayerEventList::LoadSounds` (0055f0ce) loads
0x18d (`+0x30`), 0x86 (`+0x24`), 8 (`+0x2c`) and 2000 twice (`+0x28`, `+0x34`; the 2000s are
only loaded and freed, nothing plays them). `Announce` (0055f14c) plays, for the local
player's list only, unplaced at full volume (`PTR_008233ec(sound+0x18, 1.0, 0, 1.0, 0, 0)`),
0x18d for an attack (kind 1), 0x86 for an alert (kind 2) and 8 for a flare (kind 3), unless the
voice kept at `+0x20` still plays: one voice for all three. The raise announces when no
running event of its kind is near (`RaiseEvent_0055edd2`, as `World::raise_event` returns).
The port notes attacks and flares as announced noises (`raise_event`), and the frame plays
them through the alert's voice (`main::world_announcements`, `announce_sound`).

**The server's drop sounds [likely].** `EEServer::OnPlayerDropped` (004c34ad) and the client's
(004b02fc) end with `sounds\Booted.wav`, or `sounds\OutOfSynch.wav` when the removal is for
being out of sync, loaded and played at full volume, unless the fifth argument is set. That
argument is read as the game exiting (a player who left on purpose is silent, `Left`); the
others (lost, lagging, absent) play Booted. The port plays them for every removal it is told of,
the person's own included (`interface_sounds::removal_sound`, `triggers::advance_networked`).
`PlaySyncStatusSound` (004c3eb3), the server's slot 17, plays `OutOfSynch.wav` for 1 and
`Resending.wav` for 2, but nothing calls it **[sure, from the machine code]**: each call through
the server's pointer (`DAT_0091984c`) in `Empire Earth.exe` takes another slot, and no function of
the engine's `NESynchronousServer` (10053460 to 10055500 in `Low-Level Engine.dll`) calls slot
0x44. So the original plays neither there, and the port no longer plays Resending when the host
reports a resent turn (2026-12-12).

**The lobby's room sounds [likely].** The WON lobby code in the executable names the
resources' sounds through static keys (`FUN_007633c0`: `AllReady` 0x944718, `AllNotReady`
0x944380, `PlayerJoined` 0x944448, ...) and plays through `FUN_00746c60` (silent when the lobby
is muted or the staging sound option `FUN_00749600` is clear). Read from the disassembly:
`FUN_007dc380` (the ready check) plays `AllReady` when everyone becomes ready, not more than
once in 15 s (`time(0)`), and `AllNotReady` when that stops; the handler that adds a player to
the room (007da6xx) plays `PlayerJoined` after the add. The port plays the three on those edges of the
LAN room (`interface_sounds::room_sounds`, `LanSession::sound_room`); the first sight of a room
is silent. `WhisperRecv`, `InviteRecv`, `AskToJoinRecv`, `FriendJoined`, `FriendLeft` and
`SierraLogon` belong to the Internet lobby's whispers, invitations, friends and login, which
the LAN lobby has none of, and `Error` has no static key; **[gap]** the exact second test of
`AllNotReady` (`FUN_0074c660` against `+0x4f`) is read as the same edge.

**The Civilization Builder [sure].** `LoadUISounds_00667e05` loads two sounds from strings the
static initializers build (00667c96: `sounds\button1.wav` into 009434b0; 00667cc8:
`sounds\button2.wav` into 009434a0), into `DAT_0094349c` and `DAT_00943498`. `MoveToBought`
(00667af4) and `MoveToAvailable` (00667b45) play `DAT_0094349c` (button1) when the move
succeeds, and `BuyUpgrade` (00668ddc) plays `DAT_00943498` (button2) when the civilization
cannot afford the bonus (`vcall 0x18`). The port plays button1 when a bonus moves either way
and button2 when a click names a bonus that cannot be bought (`menus::civ::Session::
move_selected`); the port's builder has no point limit, so the refusal is rare.

**The civilization timer.** `EEMCivTimerExpired::Execute` (004b4f9c) plays 0x3a8 and the
string 0x7c43 for the warnings, and ends the civilization purchase for the others. The sender,
`FUN_0054778a`, runs on the network game's host alone, every tick while `+0xe3` (set at start)
and `CanBuyCivilization` (00524ebb: the world's flag at `DAT_009197a0 + 0x13c` and the option at
`+0x409` both clear) hold: it sends 0xa7 as a message past 4:00 and 4:30 (240000, 270000 ms) as
a warning and past 5:00 (300000) as the end (`notes/network_messages.md` 8.1). Ported 2026-12-03
(`game::civilization_timer`): the world keeps each message run, and the app plays 0x3a8 and shows
the string for a person still in (`civilization_timer_lines`).

### 8.1 Feature list

The audio milestone (`progress.toml`, `audio`) is measured from this table (`cargo progress`,
the `features` measure): a row ending `ported` counts whole, `partial` half, `missing`
nothing.

| Feature | Functions | Port | Status |
| --- | --- | --- | --- |
| The manager's channel rules, categories, instance limits, scavenger pass, master volume | `SESoundManager`, `EESoundObject` (section 2) | `sound::mixer`, `crate::speaker` | ported |
| Placement: fog, pan, edge and depth fades | section 3 | `sound::placement`, `crate::game_sounds` | ported |
| Units' made, acknowledgement, selection and death sounds | section 5 | `sound::cue`, `crate::unit_sounds` | ported |
| The ambient manager and its calls | section 6 | `sound::ambient`, `crate::game_sounds` | ported |
| The in-game music: playlists, timing, segments, styles, the DLS synthesizer and the songs' reverb | section 7 (the General MIDI channels play from the system's set; DirectMusic's own reverb is approximated) | `sound::{segment, style, dls, synth, performance, reverb, music}`, `crate::game_music` | partial |
| The menus' music and the MP3 decoder | section 7.2, 7.5 | `crate::menu_music`, `sound::mp3` | ported |
| The triggers' voices and the briefing's sound | `EELoadSound` 00534d85, `EEUIESIESoundOver` 005d7226 | `crate::voices`, `crate::presentation` | ported |
| The animations' sounds | section 5.1 | `crate::unit_sounds`, `crate::priest_sounds` | ported |
| The calamities' and the effects' sounds | `notes/calamities.md` 10, section 5.2 (Time Warp's "out" sounds as its first graphic ends, `crate::calamity_timing`, since 2026-12-12) | `crate::calamity_view`, `crate::game_sounds`, `crate::effect_sounds` | ported |
| A button's press sound as the left button goes down (menus, record-made forms in game, the summary) | `UIButton::ButtonDown` 10064f39, `SetButtonDownSound` 1006542e | `crate::hud` (`take_press_sounds`), `crate::interface_sounds`, `crate::menu_music` | ported |
| A check box's and radio button's press sound | `CreateCheckBox` 10068a09, `CreateRadioButton` 1006972f | `crate::widgets` (`take_down_sounds`) | ported |
| The command panel's accepted press (0x207) and refusal (0x208), aims included | `EEUIFMGStatusButton::ButtonUp` 006573d3, `ExecuteCommand` 00658176, `BeginBuildingPlacement` 0064f72a | `main::press_square`, `main::refuse` | ported |
| The unit icons', saved groups', portraits' and upgrade buttons' click sounds | `EEUICUnitIconBar` 006443eb, `EEUIBSavedGroup` 0063f85e, `EEUICPortrait` 00642657, `EEUIBUpgrade::ButtonUp` 006402dc | `crate::game_sounds` (`CHOSEN`, `PICKED`), `main::bar_and_groups` | ported |
| The airplane key's refusal | `EEUIESelectClosestAircraft::ProcessEvent` 005d9090 | `crate::aircraft_keys` | ported |
| The alert (0x86) | `EEPPlayerEventList::Announce` 0055f14c | `main::announce_alert` | ported |
| The chat's arrival sound (0x3ae) | `EEMInGameChat::Execute` 004b78c7 | `triggers::advance_networked`, `Session::play_record` | ported |
| The sound volume slider's test sound | `EEUIEGSETestSoundVolume::ProcessEvent` 005c6f4b | `Menus::settings_frame`, and over a game `settings_screen::press_in_game` | ported |
| The scenario editor's own controls, which the original never gives a sound | `EEUIFScenarioEditor::CreateTabGroup` 0058eb4b | `crate::editor` | ported |
| The lobby's button click | `_LobbySkin.cfg` `ButtonClickSound`, `EELobbySound::Play` 0068352f | `crate::won::lan` (`take_sounds`) | ported |
| The lobby's music option | `WONAPI::EELobbyMusic` 0068348a, 006834a5, `LobbyMusicCheck` | `LanSession::lobby_music_on`, `Menus::play_music` | ported |
| The lobby's room sounds (all ready, not all ready, player joined) | `FUN_007dc380`, 007da6xx, `FUN_00746c60`, 8.2 | `interface_sounds::room_sounds`, `LanSession::sound_room` | ported |
| The Internet lobby's whisper, invite, friend and login sounds | `FUN_007633c0` keys 0x944524, 0x94465c, 0x9445dc, 0x9443b4, 0x9449e4, 0x944974 | the LAN lobby has none of these events | not needed |
| The player event list's other announcements (0x18d, 8; the 2000s are never played) | `EEPPlayerEventList::Announce` 0055f14c, `LoadSounds` 0055f0ce | `game::noises`, `main::world_announcements` | ported |
| The civilization timer's sound (0x3a8), with the timer that sends it | `EEMCivTimerExpired::Execute` 004b4f9c, `FUN_0054778a` | `game::civilization_timer`, the app's `civilization_timer_lines` | ported |
| The disband sound (0xe) | `EEMDisband::Execute` 004b575d | no class of the user's data is disbandable | not needed |
| The Civilization Builder's bought and refused sounds | `LoadUISounds_00667e05`, `CivBuilderBuyUpgrade` 00668ddc | `menus::civ::Session::move_selected` | ported |
| The server's player-dropped sounds (Booted, OutOfSynch) | `EEServer::OnPlayerDropped` 004c34ad, `EEClient::OnPlayerDropped` 004b02fc | `interface_sounds::removal_sound` | ported |
| The sync-status sounds (OutOfSynch, Resending) | `PlaySyncStatusSound` 004c3eb3 | nothing calls it (8.2) | not needed |
| The unit actions' sounds: gates, loading and unloading | `EEUCGate::EnterAction` 006031b9, `TryLoadUnit` 00614484 and 00614a6e, `UnloadAtPoint_006160b2` | `game::noises`, `Live::noise_sounds` | ported |
| Repairs' and production's made sounds | `BuildingRepaired` 0060bd19, `UpdateProduction` 00624df8 | `Live::unit_events` (the made sound of a finished or new unit) | ported |

### 8.3 Checks by ear

What the code cannot settle is left to a person listening, the port and the original (NeoEE or
base 1.13 on Windows 10 or later) side by side on the same scenario, the same options and the
same machine's speakers. Each check says what to listen for and which reading it would overturn.

1. **The songs' reverb and level** (7.4). Start Waterloo in both, music at 100, sound at 0, and
   wait for the first song (the same song plays when the epoch's queue draws it; otherwise play
   on to the next). Listen for the tail after a phrase ends: how long it rings, how bright it is
   and how far back the instruments sit. The port's tail is a Schroeder design of the same four
   values; a clearly longer, darker or wetter tail in one of them is the difference to report.
   Then the loudness of the music against the effects with both at 100: if the port's music is
   clearly louder or softer, `sound::synth`'s `HEADROOM` (0.7) is the figure to change.
2. **The General MIDI channels** (7.4). Balance's, Honor's and Shadows' drums and Pawns' four
   channels play from the system's set. On a Mac without `gs_instruments.dls`, or a Windows
   without `gm.dls`, they are silent in the port; with them, the drum kit should sound the same
   kit as the original's.
3. **Sixteen channels** (2). In a large battle on screen with "Max Number Of Sounds" at 100,
   count, roughly, how many sounds overlap: the original on a modern Windows should top out
   at 16 at once, and new one-shots give way as the port's do. If the original is clearly
   fuller, its driver reports hardware buffers there and `sound::VOICES_MAX` is wrong for it.
4. **The pan** (2). Put a single unit (a citizen chopping wood) at the left edge of the screen,
   then the centre, then the right. In both, the near side should stay as loud as at the centre
   and the far side fade to nothing at the edge; at the centre both sides are equal.
5. **The music's intensity** (7.1). Start a fight that fills more than half the screen's units
   and let it fall to a skirmish of a few: the original's groove should stay busy (intensity 3)
   for as long as anyone on screen fights, and calm only once no one does and 5 s have passed.
6. **The acknowledgement's repeat** (5). Order the same selected unit about every second: the
   original answers the first order and then nothing until 2 s have passed since that answer.
7. **A fire found in the fog** (5.2). Burn a building where the person cannot see it, then
   scroll to it once it burns: the port starts its crackle as the fire comes into view; the
   original may stay silent (its emitter asks for the sound once, at volume 0, refused). A
   silent original means the port's view should keep unseen emitters.

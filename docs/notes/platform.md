# Empire Earth presentation: what the original does, and a plan for a cross-platform layer

Scope: how the original draws, plays sound and reads input, as input for phase 7 of `PORT.md`
(`platform`, `renderer`, `interface`, `audio`, `camera`), followed by a plan for a Vulkan and
SDL3 presentation layer, the alternatives (including SDL3's own GPU API and `wgpu`), and the
decisions the plan needs from the project's owner. This is a planning note, not a commitment.

Evidence comes from the module exports and imports in `decomp/src/*/pe-imports.json` and
`symbols.tsv`, the RTTI and assert strings in `strings.tsv`, the schemas in `schemas/`, and a
survey of file types in the user's install (`game/`). Engine names (`GERasterizer::SetFog`)
are real exported names from `Low-Level Engine.dll`. Formats were looked at only far enough to
count and classify them; no binary format was read in depth for this note.

Confidence tags: **[sure]** read directly from names, imports or data; **[likely]** one clear
reading; **[guess]** plausible, not confirmed.

---

## 1. What the original's presentation does

### 1.1 The module split **[sure]**

Presentation is spread across the engine and four plug-in DLLs. The engine loads plug-ins at
run time through `PIMModule` (it enumerates `*.dll` in a directory, `PIMModule::sDirectory`,
and asks each for `PIMGetName`, `PIMGetType` and `PIMIsValid`).

| Module | Role | Evidence |
| --- | --- | --- |
| `Low-Level Engine.dll` | Device-independent graphics (`GE*`), UI (`UI*`), sound (`SE*`), input (`IS*`), files (`FS*`), timers (`TM*`), threads (`TS*`) | ~3,000 exports; imports `DINPUT.dll` (`DirectInputCreateA`), `WINMM.dll` (`timeGetTime`, `timeSetEvent`, `mciSendCommandA`, mixer and aux volume), `GDI32`, `IMM32`, `ole32` |
| `DX7HRDisplay.dll` | Display plug-in: Direct3D 7 with transform and lighting on the CPU | imports `DDRAW.dll` (`DirectDrawCreateEx`, `DirectDrawEnumerateExA`); classes `DX7Rasterizer`, `DX7Screen`, `DX7Surface`, `DX7Movie`; string `Direct3D` |
| `DX7HRTnLDisplay.dll` | The same, with hardware transform and lighting | adds `DX7TnLRasterizer`; string `Direct3D Hardware TnL` |
| `Miles Sound System Mixer.dll` | Sound plug-in over Miles (`mss32.dll`) | 34 `AIL_*` imports (`AIL_open_digital_driver`, `AIL_set_named_sample_file`, `AIL_set_sample_pan`, ...); exports `SPIMActivateMixer`, `SPIMCreateChannels`, `SPIMLoadWaveData`, `SPIMGetDirectSoundInterface` |
| `Language.dll` | Resources only (0 functions); the UI's strings | `UResourceFile::GetString` is how fonts and controls get text |
| `Default.dll` | Not presentation: the random-map generators (`EEFlatClumps`, `EEIslandClumps`, ...) | symbols |

### 1.2 Graphics: Direct3D 7 fixed-function **[sure]**

The display plug-ins create DirectDraw with `DirectDrawCreateEx`, which is the DirectX 7 entry
point that yields `IDirectDraw7` and, through it, `IDirect3D7`. Nothing imports `d3d8.dll`.
The API is therefore Direct3D 7, the last fixed-function-only version: no vertex or pixel
shaders, a fixed lighting model, and up to eight texture stages with fixed combiner operations.
The two plug-ins differ only in where vertices are transformed and lit (`DX7Rasterizer` on the
CPU, `DX7TnLRasterizer` on the card); the port needs only one path.

The state `GERasterizer` exposes is exactly the D3D7 render state: `SetLighting`,
`SetShading`, `SetSpecular`, `SetFog`/`SetFogType`/`SetFogRange`/`SetFogColor`,
`SetAlphaTesting` with a compare state and reference value, `SetColorKeying`, `SetBlending`,
`SetCulling`, `SetDithering`, `SetZBuffer`/`SetZCompare`, `SetAmbientColor`,
`SetProjectionMode`, `SetWaitForVSync`, and a `SetWaterRippleEffect`. Texture stage state lives
on `GETexture` (`SetStageColorMode`, `SetStageAlphaMode`, `SetStageMinFilterMode`,
`SetStageMipFilterMode`, `SetStageTextureAddressingMode`, `SetStageMipMapBias`). `GELight`
has three attenuation terms and a range, which is D3D7's `D3DLIGHT7`. Faithful emulation is
therefore a known, finite target: a handful of shader variants that reproduce per-vertex
Gouraud lighting, linear or exponential fog, alpha test, color key and the stage combiners the
game actually uses. Which combiners it uses is not yet read **[open]**; `DX7Rasterizer`'s 96
functions are where to look.

The rasterizer also keeps profiling counters (`GetDrawnPolysPerFrame`,
`GetTotalTextureChangesPerFrame`), which hints at how tight the budget was in 2001.

### 1.3 Rendering structure **[sure for the classes, likely for roles]**

- **Terrain.** `GETerrainMesh` (98 methods) is the heightfield described in `notes/world.md`:
  vertex rows with heights, per-tile terrain, texture sets (`RegisterTextureSet`,
  `GETextureSet::GetTextureCoordinate`), per-vertex colors from color tables
  (`SetColorTable`, `GetVertexColor`, `dbcolortable`), water with its own vertex array and
  animation (`GetWaterRenderVertexArray`, `UpdateWaterAnimation`, `ComputeShorelines`), and
  fog of war applied to the mesh (`UpdateFogOfWar`) **[likely as vertex color]**. The map's
  skirt is drawn by `GenerateFrontEdgePolygons` and its seven siblings. Visible-tile culling is
  done on the CPU (`UpdateVisibleTerrain`, `GetNumVisibleTileRows`).
- **Models.** `GEModel` (104 methods) loads `.cem` files in chunks (header, counts, frames,
  materials, polygons, tag points), with a legacy loader for an older version. The files agree:
  719 of 730 models start `SSMF` version 2, and 11 are version 1 **[sure]**. Animation is by
  frames (`LoadFrameChunk`, `SetGraphicsCurrentFrame`, `SetGraphicsNextFrame`,
  `SetFractionalFramePosition`), so the engine blends between two stored frames
  **[likely]**. Models form a hierarchy (`SetSubModel`, `SetParentModel`) with named tag points
  for attachments (`GetTagPoint`, `GetTagPointName`). Level of detail is precomputed by edge
  collapse (`GELODMetaVertex::CollapseEdge`, `ComputeEdgeCollapseCost`,
  `GEModel::ComputeLODReduction`). The game side drives animation from `dbgraphics`: per
  animation, start and end frames, milliseconds per frame, looping, a loop delay, and two sound
  cues at given frames (`schemas/dbgraphics.graphic.tsv`, read by `EEUnitClass::virtual_47`).
- **Textures.** `GETextureManager` loads `.sst` files (2,095 in the install, about 147 MB).
  Their first bytes vary in a small set of patterns (1,995 start `00 01 01 00`, 35 `00 01 02 00`,
  22 `00 03 01 00`, and a few others), followed by what look like width and height
  **[guess: a version or format byte, then a frame count]**. `GETexture` has frames
  (`GetFrameWidth`, `GetFrameTopLeftCorner`) and a compressed flag (`GetIsCompressed`).
  `GESurface` reads and writes BMP, TGA and JPEG; 31 `.tga` files are cursors and palettes
  (`normal pointer.tga`, `colorpalette.tga`, `waterpalette.tga`).
- **Two-dimensional drawing.** `GEBitmap` draws textured quads with per-vertex color, opacity,
  rotation and depth; `GEText` and `GEFontBitmap` draw text; `GEScreen` and `GESurface` own the
  frame buffers. The UI is built from these.
- **Effects.** Game-side `EEGraphicEffect` and `EEGraphicObject`, configured from
  `dbgfxeffects`, `dbeffects` and `dbareaeffect` **[likely]**.

### 1.4 Camera and resolution

The engine camera is `GEViewport`: a camera transformation, field of view, front and rear
clipping distances, and both a perspective and an orthographic projection
(`ComputePerspectiveMatrix`, `ComputeOrthographicMatrix`, `SetOrthographicRectangle`). The
game calls `SetFieldOfView` once and `SetOrthographicRectangle` twice **[sure]**, so the world
view is perspective and the orthographic path serves 2D layers **[likely]**. The game's
`EECameraControl` plus the UI events `EEUIERotateCamera` and `EEUIERevolveCamera` and the
scenario effects `EESETSETPCameraFadeIn`/`FadeOut` and `EESEECenterCameraOnArea` show that the
camera can rotate and revolve, is not locked to one angle, and is scriptable **[sure]**. Its
default pitch, height and zoom limits are not yet read **[open]**.

`DX7Screen` enumerates display modes and asserts `theVideoModeIndex < GetModeCount()`, so the
original changes the display mode (exclusive full screen) **[sure]**. UI forms carry a designed
size of 800 by 600, 1024 by 768 or 1600 by 1200 (`dbuiforms.designed_width_pixels`), and font
heights scale by window height over designed height (`UIControlsTable::SetupFont`) **[sure]**.

### 1.5 Interface **[sure]**

The UI is data-driven. `UIManager` (91 methods) loads forms from `dbuiforms`, controls from
`dbuicontrols` (33 control types: bitmaps, buttons, check boxes, combo and list boxes, edit
boxes, sliders, scroll bars, text labels, graphs, a movie control, ...), backgrounds from
`dbuiback`, fonts from `dbuifonts`, events from `dbuiformevents`/`dbuicontrolevents`, and hot
keys from `dbuihotkey`. Layout is `UILayoutUtility`: four edge offsets, each with a type (from
left, centre plus, centre minus, from right, fraction of parent). Forms keep a stack
(`Push`, `Pop`, `PopTo`, `SwapForm`) and dirty rectangles (`AddDirtyRectangle`).

Fonts are Windows system fonts: `dbuifonts` names Arial, Times New Roman, Courier New and
Tahoma by string id and size, and `GEFont` passes them to GDI's `CreateFontA`, with
antialiasing as a quality flag; `GEFontBitmap::CreateNewFontTexture` then caches the glyphs in
a texture. The port cannot call GDI on other platforms, so text rendering is real work (§5).
The UI also handles input method editors (`UIIMECandidate`, `OpenIMECompositionString`).

### 1.6 Sound and music

- **Effects** go through `SESoundManager` (87 methods: categories, priorities, a channel
  limit, scavenging of low-priority sounds, pan and pitch) over `SEMixer`, whose back end is
  the Miles plug-in **[sure]**. The install has 758 `.wav` files.
- **Music is DirectMusic**, not MP3 **[sure]**. `SEConductor` holds an
  `IDirectMusicPerformance` (`GetPerformance`), `SEScore` wraps an `IDirectMusicSegment`, and
  the conductor has `SetIntensity`, `TransitionTo`, `Queue` and `SetReverbStyle`. The
  `Data/Music` folder holds 8 segments (`.sgt`), 8 styles (`.sty`) and 8 instrument
  collections (`.dls`), 45 MB. `dbmusic` gives each song its reverb parameters and the epochs it
  plays in; `EEMusicManager` picks songs by the player's epoch (`schemas/dbmusic.tsv`). This is
  generative, style-based music played through a DLS software synthesizer, which is the
  hardest piece of the audio work.
- **MP3** appears only as form music: `dbuiforms.music_file` names `sounds\EEIntro.mp3`, and
  the install has three `.mp3` files (`eeintro`, `arthurian`, `siege`). `UIManager::StartMusic`
  plays them, through Miles' file-based sample API (`AIL_set_named_sample_file`) and its MP3
  decoder **[likely]**.
- **Redbook CD audio** is supported by `SECD` over MCI **[sure]**, presumably unused by the
  retail game **[guess]**.

### 1.7 Movies and input

Movies are Bink: both display plug-ins import nine `binkw32.dll` functions (`BinkOpen`,
`BinkDoFrame`, `BinkCopyToBuffer`, ...) and play on a thread (`DX7Movie::PlayBink`)
**[sure]**. `Data/Movies` has three: `Empire Earth.bik`, `SSSI.bik` and `Sierra.bik`, the
logos and intro. The UI's movie control (type 29) uses the same path.

Input is DirectInput for keyboard and mouse (`ISKeyboard` and `ISMouse` take an
`IDirectInputDeviceA`), with buffered movement, key and button entities, double-press timing
(`ISSetDoublePressTimeDelta`) and IME text through `IMM32` **[sure]**. Timing uses WinMM
multimedia timers.

### 1.8 What the renderer must draw, by asset

| Asset | Count | Reader today |
| --- | --- | --- |
| Models `.cem` (SSMF v1 and v2) | 730 (+1 in `Data/Models`) | none |
| Textures `.sst` | 2,095 | none |
| Images `.tga` | 31 | none (TGA is simple) |
| Graphics table `dbgraphics` (835 used records: model, animations, sounds) | 1 | schema, framed |
| UI tables (`dbuiforms`, `dbuicontrols`, `dbuiback`, `dbuifonts`, `dbuihotkey`, events) | 7 | schemas, framed |
| Terrain tables (`dbterrain`, `dbterraintype`, `dbterraingraytextures`, `dbcliffterrain`, `dbcolortable`) | 5 | schemas, framed |
| Effects (`dbgfxeffects`, `dbeffects`, `dbareaeffect`) | 3 | schemas, framed |
| Sounds `.wav` / `.mp3`, `dbsounds`, `dbambientsounds`, `dbmusic` | 758 / 3 / 3 tables | tables framed |
| Music `.sgt` / `.sty` / `.dls` | 24 | none |
| Movies `.bik` | 3 | none |
| UI strings in `Language.dll` resources | 1 | none (needs a PE resource reader) |

---

## 2. A Vulkan and SDL3 design that fits the rules

### 2.1 Layers

The rule from `AGENTS.md` is that only `crates/platform` may use `unsafe` and FFI, that it takes
no third-party crates, that only the game executable depends on it, and that it makes no game
decisions. The design keeps almost everything out of it:

```
crates/rts_engine no_std  the RTS engine: ticks, numbers, map, paths
crates/game       no_std  Empire Earth's rules and world on the engine
crates/cem, sst   no_std  asset readers, like crates/ssa (checked against every file)
crates/view       no_std + alloc  snapshot -> frame description (draw lists, vertex data,
                          UI quads, sound cues); camera, picking, UI layout, interpolation
crates/platform   std, unsafe, FFI  SDL3 window/input/audio, Vulkan device, upload, submit
game executable   std     the loop: poll input -> commands -> sim ticks -> view -> platform
```

`crates/view` (the name is a placeholder; PORT.md's `renderer`, `interface` and `camera`
milestones live here) is the point of the design. It turns a simulation snapshot plus loaded
assets into a plain-data **frame description**: which pipeline variant, which textures, which
vertex ranges, which transforms, which UI quads and glyphs, and which sounds to start. That is
deterministic and testable byte for byte without a GPU. The platform crate translates a frame
description into Vulkan commands and samples into an audio stream, and nothing more.

### 2.2 SDL3 and the "no third-party crates" rule

SDL3 linked through hand-written FFI in `crates/platform` is not a Rust crate dependency, so it
does not break the letter of the rule. It is, however, a third-party C library of roughly
200,000 lines that the game would load at run time, which is the thing the rule exists to
avoid. **Whether SDL3 is acceptable is the owner's decision, not this note's.** The case for
it: one window, event, keyboard, mouse, IME, audio-device and Vulkan-surface API across
Windows, Linux (X11 and Wayland) and macOS; `SDL_Vulkan_CreateSurface` and
`SDL_Vulkan_GetInstanceExtensions` handle the per-platform surface, including the
`CAMetalLayer` MoltenVK needs on macOS; it is zlib-licensed; and it is what every port of this
kind uses, so its bugs are other people's bugs. The binding would be roughly 60 functions and a
dozen structs.

To keep the build free of SDKs, the platform crate should load SDL3 and Vulkan at run time
(`LoadLibraryW`/`GetProcAddress` on Windows, `dlopen`/`dlsym` elsewhere, both declared in the
crate's own `extern` blocks) rather than link them with `#[link]`. Then `cargo build` and
`cargo test` need nothing installed; a missing library is an error at start with a clear
message.

### 2.3 Vulkan through the system loader

Vulkan is reached through the system loader (`vulkan-1.dll`, `libvulkan.so.1`, and on macOS
`libvulkan.1.dylib` from the Vulkan SDK or bundled with MoltenVK), with every other entry point
fetched by `vkGetInstanceProcAddr` and `vkGetDeviceProcAddr`. The binding is hand-written:
perhaps 80 functions and the structs they take. Target Vulkan 1.2 plus dynamic rendering where
available (core in 1.3, an extension on MoltenVK), which removes render-pass objects and keeps
the code small. On macOS the instance must enable `VK_KHR_portability_enumeration` and the
device `VK_KHR_portability_subset`.

The renderer the game needs is modest by modern standards: a few thousand terrain triangles in
view, a few hundred models of a few hundred triangles each, alpha-blended effects, and a UI of
textured quads. One graphics queue, double-buffered frames, one big vertex buffer and one
uniform ring per frame, textures uploaded once at load, and a pipeline per fixed-function
variant is enough. No compute, no ray tracing, no bindless.

### 2.4 Shaders without dependencies

Vulkan takes SPIR-V. The options, from least to most work:

1. **Write GLSL, compile with `glslc` from the Vulkan SDK, commit the `.spv` files.** A
   `cargo shaders` subcommand would run `glslc` when present, and a test would check that each
   committed `.spv` records the hash of the source it came from, so a stale binary fails CI.
   The SDK is then needed only by whoever edits a shader. This is the quickest to bring up.
2. **Emit SPIR-V from Rust.** SPIR-V is a simple word-stream format, and the shader set is
   small (an uber vertex shader for D3D7-style lighting and fog, a fragment shader with a
   handful of combiner modes and alpha test, a UI shader). A `no_std` emitter in an xtask or a
   small crate that builds these few modules directly is perhaps 1,500 lines, removes the SDK
   entirely, and fits the project's character. It is harder to debug.

Recommendation: start with option 1 and keep option 2 as a later cleanup if the owner wants the
repository fully self-contained.

### 2.5 How the simulation feeds the renderer

The simulation steps in fixed 50 ms ticks (`crates/rts_engine/src/time.rs`) and is a pure function of
its commands. The renderer runs at the display's rate. The game loop keeps two snapshots, the
previous and the current tick, and draws at a fraction `alpha = time since tick / 50 ms`,
interpolating positions, facings and heights. A snapshot is a borrowed view of the simulation
state, not a copy of everything: the units' positions, orientations, classes, owners, health,
current action and animation phase, plus dirty flags for terrain and fog of war. Animation
frames are chosen from the tick time plus `alpha` and the `dbgraphics` timings, and the
renderer blends the two nearest frames like `SetFractionalFramePosition` does.

One subtlety needs reading: in the original, the animation step (`EEUnitClass::virtual_47`)
triggers sounds at given frames and holds non-looping animations at their end. If any
simulation outcome (an attack landing, a building completing) waits for an animation frame,
then animation is simulation state and must be advanced in `crates/game`, not in the view.
`notes/combat.md` and `notes/units.md` should settle this before models are animated
**[open]**.

Input flows the other way: SDL events become platform-neutral input events in the executable,
the view's UI and camera code turn them into simulation commands (`crates/game/src/command.rs`),
and those enter the lockstep queue like any other command.

### 2.6 Where the asset readers live

Each format gets a `no_std` reader crate in the style of `crates/ssa` and `crates/scenario`,
with simulation tests and a check against every file in the user's install: `crates/cem`
(models), `crates/sst` (textures, plus TGA), a PE resource reader for `Language.dll` strings
(it can share `tools/decomp`'s PE knowledge), a WAV reader, and later music and MP3 decoders.
The UI and graphics tables already have schemas in `crates/db`; what remains is typed records.
Readers produce plain data (vertices, indices, frames, pixels in a known format); the platform
crate only uploads it.

### 2.7 Audio through SDL3

SDL3's audio streams (`SDL_OpenAudioDeviceStream`) take whatever the game pushes and handle
device format conversion. The mixer belongs in `no_std` code: `SESoundManager`'s categories,
priorities and channel limits are game logic and port naturally into the view or an audio
crate, which outputs mixed `f32` samples per frame; the platform crate only queues them.

---

## 3. Alternatives

**SDL3's GPU API (`SDL_gpu`) instead of raw Vulkan.** SDL3 includes a modern, explicit GPU API
with Vulkan, Metal and Direct3D 12 back ends. With it, the platform crate binds one library
instead of two, roughly 50 GPU functions instead of 80 Vulkan ones plus the windowing glue, and
macOS uses Metal natively with no MoltenVK. Its model (command buffers, render passes, graphics
pipelines, transfer buffers) fits a renderer of this size well. The cost is shaders: each back
end wants its own format (SPIR-V for Vulkan, MSL for Metal, DXIL for D3D12). The companion
`SDL_shadercross` converts between them, but it is another, heavier third-party tool; the
alternative is to write each of the few shaders twice (GLSL and MSL) and use Vulkan on Windows
and Linux. It also deepens the dependence on SDL: if SDL3 is accepted at all, `SDL_gpu` is the
cheaper path; if the owner later wants to drop SDL, raw Vulkan code survives and `SDL_gpu` code
does not. *Decision it asks:* accept SDL3 as the rendering abstraction, not just the windowing
one, and choose how to produce Metal shaders.

**`wgpu`.** `wgpu` is a Rust crate implementing the WebGPU model over Vulkan, Metal, D3D12 and
OpenGL, with WGSL shaders translated by its `naga` crate, so there is no shader build step and
no SDK. Paired with `winit` for windows and input (or with SDL3 for windows, which works), it is
the most common Rust answer to this problem and would likely get pixels on screen fastest. It
breaks the rule outright: it pulls in on the order of a hundred transitive crates, and it is
safe Rust over a great deal of `unsafe`. It would need either the zero-dependency rule relaxed
for the edge, or a second exemption like the platform crate's (a crate that may depend on
`wgpu`, reachable only from the executable, enforced by `cordon.rs`). Its API also changes
between major versions every few months. *Decision it asks:* relax "zero dependencies" for the
presentation edge, and accept the update churn.

**Native APIs per platform, no SDL.** Direct3D 11 on Windows, Metal on macOS, Vulkan on Linux,
each with its own windowing (Win32, Cocoa via the Objective-C runtime, X11 or Wayland), input
and audio (WASAPI, Core Audio, ALSA or PulseAudio or PipeWire). Zero third-party code of any
kind, best behavior on each platform, and three to four times the platform code to write and
test. Cocoa through `objc_msgSend` from Rust without a crate is tedious but well trodden.
Wayland is the hardest: client-side decorations, the input-method protocol and keyboard
mapping through `libxkbcommon`. This is the purist route.

**Vulkan without SDL.** One renderer and three hand-written window, input and audio layers.
It saves the SDL decision but keeps most of the native route's platform work; the renderer
was never the platform-specific part.

**A software renderer first.** A `no_std` rasterizer that consumes the same frame description
and writes an RGBA buffer, shown by the platform layer as one texture (or with `SDL_Renderer`,
which needs no Vulkan at all). Depth buffer, perspective-correct texturing, Gouraud color, fog
and alpha test are a few thousand lines and plenty for 1024 by 768. It would give an early
playable build long before the Vulkan path is done, and, more valuably, it is a deterministic
reference: its output can be compared byte for byte in `cargo test`, which no GPU can promise.
It is worth building even if Vulkan ships, as the golden-image oracle.

**If third-party crates were allowed generally**, the natural stack is `winit` (windows and
input), `ash` (thin Vulkan bindings) or `wgpu`, and `cpal` or SDL3 for audio, plus decoders for
MP3 and images. That would save perhaps a third of milestone 1 and 2 effort, and none of the
terrain, model, UI or music work, which is where most of the time goes.

### Recommendation

Build `crates/view` and a software rasterizer first: they are `no_std`, need no decision, and
make every later choice testable. For the GPU and window layer, the recommended path is
**SDL3 via hand-written, run-time-loaded FFI for window, input and audio, with raw Vulkan for
rendering** (MoltenVK on macOS), shaders compiled by `glslc` and committed. It keeps the
renderer independent of SDL and needs one decision: accepting SDL3 as a run-time C library.
If the owner accepts SDL3 more fully, `SDL_gpu` is a reasonable, smaller alternative, at the
cost of Metal shaders. If the owner would rather relax the crate rule, `wgpu` is fastest to
bring up but is the largest departure from the project's style. If none of these is
acceptable, the native route works, at about three times the platform effort.

---

## 4. Work breakdown

Sizes are relative to each other: S is a few days of focused work, M one to two weeks, L
several weeks, XL a month or more. Estimates are rough and assume the decompilation reading
for each piece is part of it.

| # | Milestone | Depends on | Size | Tested by |
| --- | --- | --- | --- | --- |
| 1 | Window, input, timing | SDL3 decision | S | event translation (SDL scancodes to the game's DirectInput key codes, for `dbuihotkey`) tested in `no_std`; manual smoke run |
| 2 | Vulkan bring-up | 1 | M | headless: render a fixed frame description off screen with no surface and read it back; compare to the software rasterizer within a tolerance, on machines with a driver (Mesa's lavapipe works in CI) |
| 3 | Terrain | `crates/rts_engine` map, `.sst` reader, terrain and color tables, fog of war from line of sight | M to L | frame description of a campaign scenario's map hashed in `cargo test`; software-rendered golden images of small maps |
| 4 | Models and animation | `.cem` reader (v2, then v1), `dbgraphics` typed records, the animation-ownership question (§2.5) | L | reader checked against all 731 files; bounding boxes and tag points against `GEModel` behavior; golden images of single models at fixed frames |
| 5 | Textures and effects | `.sst` formats in full, `.tga`, effect tables, player colors (`colorpalette.tga`), selection and health bars | M | every texture decodes to its declared size; golden images |
| 6 | UI forms and fonts | UI tables as typed records, `Language.dll` strings, font rasterizer, control behavior from `UI*` | L to XL | layout computed for every form at 800x600, 1024x768 and 1600x1200, checked against the designed size and against screenshots from the original; event routing tests |
| 7 | Audio and music | WAV reader, mixer, `dbsounds`; MP3 decoder; DirectMusic player | M (effects) + S to M (MP3) + XL (music) | mixer output hashed deterministically; decoders against reference decodes |
| 8 | Camera, selection, minimap | `EECameraControl` read, picking (ray against terrain mesh and model boxes), `EEMiniMap`/`RTSMiniMap`, commands into `crates/game` | M | picking and camera math as `no_std` unit tests; minimap image as a golden |
| - | Movies | Bink decoder | L, optional | n/a for now |

Milestones 3 to 6 can overlap once 2 exists; 8 needs 3 and 4. PORT.md weights presentation at
18 points (platform 2, renderer 8, interface 5, audio 1, camera 2). Audio at 1 point looks low
now that the music is known to be DirectMusic, and the interface at 5 looks right only if a
font solution is cheap.

On testing: golden images from a GPU are not portable across drivers, so the plan is to test
at three levels. The frame description is deterministic and hashed like the renamer's traces.
The software rasterizer renders it to exact golden images. The Vulkan path is checked against
the software rasterizer with a tolerance, which catches pipeline-state mistakes without
pinning bits. Screenshots of the original (the user's own, never committed if they show game
art) are the reference for look, compared by eye.

---

## 5. Risks and open questions

- **macOS and MoltenVK.** MoltenVK is a portability layer, not a conformant driver: no
  geometry shaders, some format and feature gaps, and the portability extensions above. This
  renderer needs none of the missing features, so the risk is small but real, and the loader
  must be installed or bundled with the game. `SDL_gpu` would avoid it by using Metal directly.
- **Licensing.** SDL3 is zlib-licensed: free to use and ship, attribution appreciated but not
  required in binaries. The Vulkan loader, MoltenVK and `glslc` are Apache 2.0; only `glslc` is
  needed, and only at build time. `wgpu` and its dependencies are MIT or Apache 2.0. None
  conflicts with the project; the question is policy, not law.
- **The fixed-function look.** Direct3D 7 lit per vertex, fogged per vertex or per pixel
  depending on the card, and dithered to 16-bit color on many machines. A shader port that
  lights per pixel will look smoother and different. Matching the look means emulating
  per-vertex lighting and reading which combiner and fog modes the game sets. Whether to match
  2001 hardware quirks (16-bit banding, card-specific fog) is a taste question for the owner.
- **Fonts.** The original asks Windows for Arial, Tahoma, Times New Roman and Courier New.
  Without dependencies the options are a hand-written TrueType rasterizer in `no_std`
  (quadratic outlines and coverage, perhaps 1,500 lines, plus finding font files the user owns,
  since these fonts cannot be shipped), the platform's own text API inside `crates/platform`
  (DirectWrite, Core Text, and FreeType on Linux, three code paths), or `SDL_ttf` (another C
  library). The first fits the project best.
- **DirectMusic.** The in-game music is style-based DirectMusic with DLS instruments, not audio
  files. Playing it requires readers for the `.sgt`, `.sty` and `.dls` RIFF formats, a DLS
  sample synthesizer with envelopes and filters, and enough of the style engine (patterns,
  chords, intensity, transitions) to sound like the original. This is the largest single
  unknown in phase 7, and no open specification covers all of it. A fallback is to render each
  song once from the user's own files, if a complete enough player exists, and loop recordings;
  that loses the adaptive behavior.
- **MP3 without dependencies.** Only three files, all menu or intro music. MPEG-1 Layer III
  patents have expired, and a `no_std` decoder (Huffman tables, requantization, IMDCT,
  synthesis filterbank) is about 2,000 to 3,000 lines. Low priority; the menus can be silent
  at first.
- **Bink movies.** Bink is a proprietary RAD codec. The three movies are logos and the intro.
  Done (2026-11-28): `crates/bink` decodes them, written from the format's public description
  with binkw32.dll's tables, and the app plays them (`notes/movies.md`).
- **Threads.** The original runs movies, physics and AI on threads. The port's loop can be
  single-threaded at first: the simulation is cheap at 20 ticks a second and the renderer is
  light. Threads, if needed, live in the executable, never in `no_std` crates.
- **The platform crate's size.** SDL3 plus Vulkan bindings are perhaps 2,000 to 3,000 lines of
  `unsafe` FFI with `// SAFETY:` comments. That is larger than "small" may have meant in
  `AGENTS.md`, and `SDL_gpu` would roughly halve it.
- **Open readings** that block or shape the plan: the D3D7 combiner and fog modes the game
  sets (`DX7Rasterizer`), the camera's default pitch, height and zoom (`EECameraControl`),
  whether animation frames affect simulation outcomes, the `.sst` header variants, and how
  fog of war reaches the mesh.

---

## 6. Display and the mouse on macOS: what the original does and what the port matches

**The original's mouse [sure].** The engine's `ISInitialize` (1004a60f) creates the mouse
device with cooperative level 5, `DISCL_EXCLUSIVE | DISCL_FOREGROUND` (the keyboard gets 6,
non-exclusive). Exclusive foreground is the whole of its confinement: no binary imports
`ClipCursor`. While the game is in front, Windows hides its cursor and keeps the mouse, and the
game moves its own pointer (`RTSMouse`, x and y at +4 and +8 of `DAT_009197a8`) by DirectInput's
deltas, so the pointer cannot leave the screen. In the background DirectInput lets go. Going to
the online lobby, `FUN_0067dfc6` unacquires keyboard and mouse, sets the pointer blank (6),
`SetCursorPos`es Windows' cursor to the game pointer's place and shows it; `FUN_0067e542`
reacquires both and takes the pointer's place from `GetCursorPos`. The original holds the mouse
in its menus and dialogs as well, since it is always full screen with its own pointer.

**The port [sure for the code].** `platform::Window::set_cursor_confined` parts the mouse from
the cursor (`CGAssociateMouseAndMouseCursorPosition(0)`), warps the hidden cursor to the
pointer's place inside the window so clicks land there, and moves the pointer by each event's
`deltaX`/`deltaY` over the frame's scale, held inside the frame (`platform::glide`), so the
edges where the view scrolls are reachable on any monitor layout. Releasing warps the cursor to
the pointer's place first, as `FUN_0067dfc6` does. The window reports `Event::Focus` from
`isActive` and `isKeyWindow`, and releases on its own when focus goes (Cmd-Tab, another
window).

**When the port captures the cursor [sure for the code; the port's addition].** The original
holds the mouse whenever it is in front, menus and dialogs included, since it is always full
screen with its own pointer. A game in a window beside others should not take the mouse
unasked, so the port captures it only when the person clicks into a match's frame
(`app::display::Capture`): with the setting on (`confine=1` in `game/options.txt`, the default;
`--confine on|off`; Command-L turns it on or off), the frame showing a match whose pointer the
game draws, and no form open. Command-Escape lets it go, as do losing focus, turning the setting
off and leaving the match; each needs a new click to capture again. A dialog or the in-game menu
suspends the capture and closing it resumes it, since the person did not ask to be let go. A
click on the letterbox bars, the title bar or the menu bar captures nothing. The menu bar cannot
be reached while the cursor is captured; Command-Escape or Cmd-Tab frees it.

**Escape [sure for the bindings].** Escape is the game's key, never the window's: in play it does
what the original binds (`app::session::Escape`). A cinematic is skipped
(`EEScenarioManager::EndCinematic`); the chat line is closed, by the Escape hot key the chat form
adds as it opens (`EEUIECEOpenChat::ProcessEvent` 005c2496, scan code 1); over the game with no
form open, the main game form's `EEUIEMGCancelUpdateState` (00649fee) drops the mode under way
(the placement ghost and UI mode, when placing a building, aiming a power or picking a target;
with no mode it posts thread message 0x508, on which the physics shows the scenario's next
message in place of the one showing, `ShowNextDialogMessage_005a45ca`, unless the game stands
paused; **[port: not over the network, where the queue is every peer's]**). No other form binds Escape (the chat's is
the game's only `AddHotKey` on scan code 1; `dbuihotkey` holds letters), so over the options,
diplomacy and the menus it does nothing **[likely]**. It never quits: the options form's Exit and
the main menu's Exit Game quit, and Command-Q (the Mac's convention, the port's addition) quits
from anywhere, menus, play and the editor (whose Escape cancels a move, removal or addition
under way).

**Key repeat [sure].** The original's keys are DirectInput's buffered keyboard: each refresh
(`ISKeyboard::Refresh` 1004becc) reads the device's queued changes and bumps a key's counter
only when it goes down while up or up while down, so a held key reports one press and no
repeats; `ISKey::GetValue` (10007e1a) is whether it is down, `JustPressedAmount` (10007e48) the
presses since the last refresh. Typed characters come through `WM_CHAR`
(`UIManager::UpdateTranslatedKey` 10079211), which Windows repeats at the user's rate. The edit
box repeats its editing keys by a clock of its own (`UIEditBox::UpdateKeyboard` 1006e0d2, polls
made in `UIEditBox::UIEditBox` 1006a262): while Backspace, Delete, an arrow, Home or End is held
(`ProcessInput` 1006d5f8 tests each with `GetValue`), it acts the first update, then after a
500 ms poll, then on a 50 ms poll, once an update however many intervals `TMPoll::Poll` counts
(it moves the poll's start on by whole intervals); letting go of them all stops both polls.

**The port's key repeat [sure for the code].** The platform reports a held key's system repeats
as `Event::KeyRepeat` (`isARepeat` on macOS, bit 30 of `WM_KEYDOWN`'s `lParam` on Windows), never
as `KeyDown`, and their characters still type. `app::key_repeat` drops those and adds the edit
box's own `KeyRepeat`s for the editing keys held, at 500 ms and then every 50 ms; only the text
boxes (the chat line, the save name, the lobby and multiplayer boxes, the editor's text) take
them. One difference is kept: a second editing key pressed while one is held acts at once in
the port (its own `KeyDown`), where the original waits for the running poll.


**The original's resolutions [sure].** The settings screen's video tab lists the display modes
the chosen card reports, formatted `%u x %u x %u Bit` (`FillDisplayModeList_005c82ac`), and
`EESetVideoMode_0053590d` switches the screen's mode (asserting `theMode < theModeCount`). Its
forms are designed at 800 × 600, 1024 × 768 and 1600 × 1200, but laid out for the mode chosen:
every control and background of the in-game form (198 controls, 23 backgrounds) is placed by
fractions of the screen (kind 4, `notes/interface.md` 2), so on a widescreen mode the top bar,
the resource bar and the bottom panels span the width at the same heights, the minimap's
rectangle widens with the screen (its viewport keeps square units, `EEUIMiniMap::DrawPolygons`
0065e5a6 setting the view rectangle to the control's and drawing through the orthographic
projection, so the map keeps its shape in it **[likely]**), the frames' pixel sizes scale by the
screen's width over the form's designed width (`EEUIBGenericBackground::Open` 0063efec) and
fonts by its height over the designed height (`UIControlsTable::SetupFont`). The 3D view keeps
30° across at every aspect (`GEViewport::ComputePerspectiveMatrix` 10048c53: x scale
`1 / tan 15°`, y scale the aspect times it), so a wider mode shows the same width of map and
less of it down the screen.

**The resolution list, line by line [sure].** Each display plug-in's screen records every mode
DirectDraw enumerates with refresh rates (`DX7Screen::DX7Screen` 1000c195 calls
`EnumDisplayModes` with flag 1; `EnumVideoModeCallback` 1000cb74 keeps width, height, refresh
rate, bits a pixel and a pixel-format index, 20 bytes). The game then keeps, per screen of each
rasterizer (`FUN_0053bd15`): 16 bits a pixel, or 32 where the screen passed
`DX7Screen::Test32BitSupport` (1000cdb4); at least 640 × 480; not the same width, height and
depth as the mode enumerated just before (so of a run of refresh rates only the first stays);
and, when the rasterizer reports its video memory (taken as at least `0x3e8000`, 4,096,000
bytes), only modes whose `bits / 8 × height × width × 3` fits. Opening the screen
(`FUN_005c82ac`, through `FUN_005c7296`) copies the chosen screen's kept modes, sorts them with
`std::sort` (`FUN_005c86fe`) by the predicate `FUN_005c8ec0`, which holds when its first mode is
greater by width, then height, then depth, then refresh, so the list runs from the largest mode
down; prints each `%u x %u x %u Bit`; and selects the first line equal in width, height and
depth to the options' mode ("Game Window Width", "Height", "Bit Depth" in the registry,
`FUN_00527b5a`), else the first equal to the defaults (800 × 600 × 16, the options' constructor
`FUN_0052779d`), else the first line. OK (`FUN_005c76a2`) takes the selected line's mode into
`DAT_009193fc`, `DAT_009193f8` and `DAT_009193f4`. `EESetVideoMode_0053590d` returns when the
screen's current mode already has that width, height and depth; otherwise it finds the mode,
either the first match or, with its last argument set, the lowest refresh rate above 60 Hz
among the matches (a first match at exactly 60 Hz gives way to any rate above; a first match
under 60 keeps its place). The video tab's other controls are the card combo (151), the
rendering system list (153, the rasterizers' names, `FUN_005c843e`), graphics options and the
five quality presets with a custom sixth (`FUN_005c7338`, `FUN_005c74f4`, tables at 00830ae0
to 00830b40), and vertical sync (3029, `DAT_0091945c`).

**The port's video tab [sure for the code].** `app::video_modes` is the list above, as pure
functions with tests: the filter, the order, the lines, the selection and the refresh-rate
choice. The platform reads a screen's modes (`platform::Window::display_modes`: on macOS
`CGDisplayCopyAllDisplayModes` on the screen's `NSScreenNumber`, sizes in points, 32 bits, the
only depth it draws; on Windows `EnumDisplaySettingsW` on the monitor's device, every field as
DirectDraw gave the original), kept as the window starts or changes screen
(`app::display::screen_modes`). `app::video_tab` fills the rendering system list with the port's
renderers (software, OpenGL, Metal; the one chosen draws from the next start), the resolution
list as the original does (every screen taken to draw in 32 bits, no video memory reported),
and the vertical sync box from `vsync=`. OK changes only what was changed: a new resolution
line fixes the frame at that size (`resolution=fixed:WxH`, applied between frames as Command-=
applies a size) rather than switching the screen's own mode, since the port draws into a window
or macOS's full screen; with no line changed, a frame following the window keeps following it.
The graphics options and quality presets are `app::graphics_quality` (next paragraph); the card
combo is not ported.

**The graphics options and quality presets [sure].** The video tab's graphics controls are, by
`dbuicontrols` id and form place: the "Graphics Quality" radio buttons 3011 to 3015 (places 67
to 71, lowest quality first) and Custom 3016 (72, string 7070); Model Detail High, Medium, Low
(3019 to 3021, places 75 to 77) and Effect Detail likewise (3023 to 3025, 79 to 81); and the
check boxes Hi-Res Filter 3026, Hi-Res Lighting 3027, Hi-Res Textures 3028, Vertical Sync
3029, Shadows 3030, Clouds 3031, Weather Effects 3032 (places 82 to 88) and Fullscreen
Antialiasing 3287 (105). OK (`ApplyGameOptionsForm_005c76a2`) sets, in order of the boxes, the
options' "Trilinear Filter" (`DAT_00919459`, also `GETextureManager::UpdateMIPFilterMode` 2,
else 1), "Unit Lighting" (`DAT_00919462`), "MIP Levels to Drop" and "Terrain MIP Levels to
Drop" (`DAT_00919414` and `DAT_00919430`, both 0 when Hi-Res Textures is checked, else 1),
"Wait for VSync" (`DAT_0091945c`), "Display Shadows" (`DAT_00919454`), "Display Clouds"
(`DAT_00919453`) and the weather (`DAT_00919465`, which `EEEnvironmentManager::SetEnabled`
takes as a game loads, and which the registry never holds), "Model Detail" (`DAT_00919418`: 0
low, 1 medium, 2 high) and "Effect Detail" (`DAT_0091941c`, which every effect's creation
compares with its record's `detail_level_minimum`, `FUN_004fbd2a` and its siblings); it never
reads the antialiasing box and sets `DAT_00919468` to 0. The registry names are
`SaveOptionsToRegistry_0052aa81`'s; its `this` is the options' constructor's (`FUN_0052779d`)
less four bytes. The constructor starts every option at the "Best" preset. The presets are the
tables at 00830ae0 to 00830b44: two arrays of five words for model and effect detail, then
eight arrays of five bytes, one per check box in the order above:

| Preset | Model, effect | Filter | Lighting | Textures | VSync | Shadows | Clouds | Weather | AA |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 (3011) | low, low | | | | on | | | | |
| 1 (3012) | medium, medium | | | | on | | | | |
| 2 (3013) | medium, medium | | | | on | on | on | | |
| 3 (3014) | high, high | | on | on | on | on | on | | |
| 4 (3015) | high, high | on | on | on | on | on | on | | |

Opening the tab (`FUN_005c84cc`) shows the options and then checks the preset they match:
`FUN_005c7338` returns the first preset whose eight boxes and two details are the controls',
else 5, and the custom button is disabled unless it is the one. A click on a preset's button
(the handler at 005c70de, which finds the preset by the control's id) sets every box and
detail from the tables (`FUN_005c74f4`); a click on an option (005c715f) disables the custom
button, then checks the preset now matched, or enables and checks the custom one.

**The port's graphics options [sure for the code].** `app::graphics_quality` is the table, the
match and the two handlers, over the form's controls; the options are kept in
`game/options.txt` (`model_detail`, `effect_detail`, `hires_filter`, `hires_lighting`,
`hires_textures`, `shadows`, `clouds`, `weather`; vertical sync stays `vsync`). The custom
button is not greyed (the port's controls have no disabled state). The port does not yet act on
them: it draws at the highest detail, with every effect.


**The port's resolution [sure for the code].** By default the frame follows the window
(`resolution=window`, the port's addition, `app::display::Resolution`): it is drawn at the
window's content size in points, so resizing the window or going full screen re-lays the
interface out by the same fractions; the event loop reads the view's size each frame and makes
the frame's buffers again only when it changed, so a resize costs one allocation and a steady
window none. On a Retina screen a frame pixel is a point, 2 × 2 device pixels: the interface
keeps the size a person sees on any screen, and the frame costs a quarter of the device's
pixels. The perspective camera keeps the original's 30° across at every aspect, so by default a
wider window shows the same width of map and less of it down the screen, as the original's
widescreen modes do. With `wide_view=1` in the options (`--wide-view on`; the port's addition,
off by default) it holds 4:3's vertical field past 4:3 and widens the horizontal one instead
(`view::scene::Camera::wide`), so a wider window shows more map. A fixed size (`resolution=fixed:WxH`, any size from 320 × 240
to 4096 × 4096; `--resolution fixed:WxH`; the older bare `WxH` still reads) draws at that size
and scales it to the window, for exact comparisons with the original; Command-= and Command--
fix it at the next of 800 × 600, 1024 × 768, 1152 × 864, 1280 × 960, 1280 × 1024 and
1600 × 1200 (`app::display::RESOLUTIONS`), sizing the window to it, and Command-0 follows the
window again. Captures and benchmarks draw at 800 × 600 unless given `--resolution`.

**Scaling [sure for the code].** A fixed frame keeps its aspect, centred on black
(`platform::fit`). In software the frame is the layer's contents with `resizeAspect` gravity
and the nearest filter, which Core Animation draws straight to the screen's pixels. With
OpenGL the view asks for its best resolution (`setWantsBestResolutionOpenGLSurface:`), so the
drawable is in backing pixels, and the frame's texture is drawn with the nearest texel into the
fitted viewport; Metal draws it into the layer's drawable, sized in backing pixels. Either way
the frame is scaled once, frame pixels to device pixels, never drawn at points and scaled
again. A followed frame fits its window exactly, with no bars.

**The window.** It can be resized; its content place is kept in the options on exit (`window=`)
and restored when it is still on a screen (`app::display::on_a_screen`); following the window,
the game starts at that size. A fixed resolution sizes the window to it, shrunk to the screen
(`platform::content_for`). Full screen (`toggleFullScreen:`, Command-Return or Command-F at any
time, `--fullscreen` or `fullscreen=1` from the start) takes the screen the window is on;
`--monitor N` (or `monitor=`) moves it to screen N first, and Command-] moves it to the next.

`empire-earth --smoke-display` exercises these calls on the machine (screens, each resolution,
placing, confining and freeing, and the main screen's display modes with the video tab's lines
from them) and prints what happened; it opens a window and moves the cursor, so it is run by
hand, not by `cargo test`. Run on the user's Windows PC (2026-11-27, two 3840 × 2160 screens at
scale 2): `EnumDisplaySettingsW` gave 81 modes, all 32 bits, which the original's filter and
sort make 32 lines from 3840 × 2160 × 32 Bit down; every resolution sized the window, its place
read back the same, and the cursor confined and freed.

### 6.1 The original's mouse and key timing **[sure: read from the engine and the EXE]**

- **Double presses.** The game starts the input system as `ISInitialize(…, 100, 0xfa)`
  (`named` part-028, the start-up that also makes the window): 100 is the base of the keys'
  names in the resource file (`ISKeyboard::ISKeyboard` 1004aad4), 250 the double-press time
  (`gDoublePressTimeDelta`; `ISSetDoublePressTimeDelta` 1004a7f9 is never called). A mouse
  button's press is a double press when less than 250 ms has passed since the last press that
  was not one, measured on the engine's 32-bit millisecond clock (`ISMouseButton::CheckForDoublePress`
  1004c97f); a double press clears that time, so a third quick press is a single one again. A
  key's window is 200 ms longer, 450 ms (`ISKey::CheckForDoublePress` 1004aa8f), which is what
  a group's digit pressed twice uses (the form's double-pressed hot key event).
- **The lasso's drag.** The selection control (`EEUICSelectUnits`, vtable 00833f90) has its
  mouse move in slot 16 at 0064378e, a function Ghidra left out of the export, read from the
  binary: it clamps the point to the screen (`DAT_00919480..8c`), keeps it at `+0xb8`, and while
  the button is held (`+0x8 == 1`) and the drag flag `+0xd0` is clear, sets the flag once
  `GE2DPoint::DistanceTo` from the press (`+0xb0`) is at least 10.0 (00825ad0). The flag stays
  set until the release (`MouseLButtonUp` 0064366c clears it), which boxes with it set and
  clicks (`SelectAtMouse`) without it.
- **The edge scroll's rate.** `EEAScroll::SetEdgeScrollDirections_004051a0`, called as the
  cursor updates, steps the edge scroll at once when the cursor reaches an edge and then
  whenever its `TMPoll` (25 ms, made in 0040509d) reports one or more intervals passed; the
  step is always one `EEAScroll::Execute` (004050fc, the count `+0x40` set to 1), and the poll's
  start moves on by the whole intervals (`TMPoll::Poll` 1005e9a3). So the edge scroll steps at
  most once an update and at most 40 times a second: 40 at 60 frames a second, 30 at 30.
- **The arrow keys** are bound in the main game form with their scroll as the hot key's
  pressed event (`UIForm::AddHotKey` 1007001c, sixth argument; the up arrow, 200, in
  `EEUIFMainGame`'s constructor), which the form raises every keyboard update while the key is
  held: one keyboard scroll step a frame.
- **The pointer's speed.** The pointer is the game's own, moved on a thread every 25 ms
  (`MouseThreadLoop_005110fe`: `ISMouse::RefreshXY`, then `RTSMouse::UpdateFromDevice_00510e5d`)
  by DirectInput's relative counts: each axis moves by
  `count × (span / pixels × speed + 0.0625) × 4 / least` in `f32`, in that order (0.0625 at
  `0082c4f0`, 4.0 at `00825988`), where `span / pixels` is the pointer's rectangle (`+0x18` to
  `+0x1c` across, `+0x20` to `+0x14` down) over the screen's pixels (`+0x90`, `+0x8c`), 1 in
  play; `speed` the pointer's `+0x88`; and `least` the smallest nonzero count the axis has
  reported since the program started, from 100 (`DAT_008a84a0`, `DAT_008a84a4` in `.data`,
  logged as `MinXValue now %d`). A report with neither axis moving changes nothing; otherwise
  the pointer is held in the rectangle, a coordinate below its start put at the start and one at
  or past its end at the end less 1.0 (`RTSMouse::ClampPosition_00510dad`). While the grab
  scroll's button is held the pointer's `+0xa4` freezes it (the whole body of 00510e5d is
  skipped, the least counts too) and the grab reads the counts instead (`EEUIEGrabScroll::ProcessEvent`
  005c8f00: each axis's value, `ISMouseAxis::GetValue` 100080fa, the device state `RefreshXY`
  1004c7ed fills, times `(setting + 0.5)(zoom + 0.5)` and 0.07, Y negated) **[ported, input 6]**. Once an axis has seen a count of 1, which any slow motion gives, the law is
  linear, 4 × (speed + 0.0625) pixels a count (1.5 at the default).
- **The sensitivity [sure, corrects 2.0].** The options' constructor (`FUN_0052779d`) stores
  0.3125 (`0x3ea00000`) at the mouse sensitivity; the registry's object is the constructor's
  less four bytes, so `LoadOptionsFromRegistry_00527b5a`'s `+0x4fc` is the constructor's
  `+0x4f8` (its `+0x4fc`, 2.0, is the side scroll speed). The registry's `Mouse Sensitivity` is
  an integer, read as at least 1 (`< 2` becomes 1) times 0.01 (`008265b4`); absent, it keeps
  0.3125 and writes 31 (`FUN_0053ba92` rounds). The settings screen's interface tab shows it on
  slider 225 (form 5 index 56, 1 to 100, its record starting at 50) and OK stores the slider
  over 100, at least 0.01 (`00830adc`), at the pointer's `+0x88` (`ApplyGameOptionsForm_005c76a2`);
  the game's start stores the options' at `+0x88` too (part-028 near 6121), and Cancel restores
  the kept one (005c64d1).
- **Left-handed buttons [sure: settles the earlier open question].** "Right Hand Mouse
  Orientation" is the constructor's `+0x5b4`, 1, so the shipped default is right-handed; the
  game's start calls `UIManager::SetMouseLeftHanded(value == 0)` (10078fd1, part-028 near
  6141), which swaps the engine's left and right button entities. The interface tab's radio
  buttons are 222 (right hand, index 53, starting checked) and 223 (left hand, index 54); OK
  calls `SetMouseLeftHanded(right-hand unchecked)` and keeps the right-hand button's state, and
  the tab's show (`FUN_005c8026`) checks the one the option names.

**The port's pointer [sure for the code].** `platform::mouse` is the law and the clamp, the
rectangle being the frame (so `span / pixels` is 1), its least counts kept for the window's
life. A confined pointer moves by it: on Windows by raw input's relative counts (`WM_INPUT`,
`RegisterRawInputDevices` for the generic desktop mouse, `GetRawInputData`), DirectInput's own
source, the system's cursor clipped and hidden meanwhile and put at the pointer's place when
freed; a remote desktop's absolute positions, which carry no counts, leave the pointer following
the cursor as before. On macOS by the mice's own counts, read through the HID manager
(`macos_hid`: relative X and Y of the generic desktop page, before the system's acceleration, as
DirectInput's exclusive mouse); when the system refuses the manager (reading input devices may
need the person's permission) the events' whole deltas (`kCGMouseEventDeltaX`, `Y`) stand in
after ten silent polls, accelerated (`raw_counts::Source`). **The Input Monitoring prompt:** the first run on a recent macOS may ask the person to allow the game to monitor input (System Settings, Privacy and Security, Input Monitoring), because the HID manager reads the mouse devices. Allowing it gives the unaccelerated counts; refusing it, or ignoring the prompt, costs nothing but that: the manager opens without delivering anything, the window sees ten polls with a moving mouse and no counts, and keeps the system's deltas, so the game plays, scrolls and grabs as before with the pointer accelerated (`raw_counts::Source` tests this without a window). The grab scroll takes the same counts
(`Window::take_counts`) with the pointer frozen (`Window::set_pointer_frozen`). The law runs once a reported motion rather than once 25 ms, which once the least is
1 moves the pointer the same. `app::mouse_options` gives the window the options' sensitivity and
swaps the buttons of every press and release when left-handed, read again whenever the settings
screen writes the options; `app::preferences` keeps them (`mouse_sensitivity=`,
`right_hand_mouse=`) and shows and reads the tab's slider and radio buttons. Until the person
moves the slider the pointer keeps the constructor's 0.3125, the slider showing 31
**[port: the original's first OK makes it 0.31]**. Windows' own button swap (the system's
setting) applies to its messages, where DirectInput reads the buttons unswapped **[port]**.

The port (`crate::presses`): the two windows, which `crate::select` applies to a unit's double click and a group's double digit (each forgetting the press before), `dragged` and the sticky drag
in `crate::select`, and `EdgePoll`, which the event loop runs on the session clock each frame
(`hand::edge`, `Turns::edge`) in place of the earlier fixed share of a 60 Hz frame.

**A manual check for a person** (on macOS and on the Windows PC, a scenario such as Waterloo):
click into the window and check the pointer cannot leave it, Command-Escape (Windows: the same
shortcut) frees it, and focus loss frees it; rest the pointer on each edge and corner and check
the view scrolls at the same speed with the frame rate capped at 30 and at 120 (`max_fps`);
double-click a unit quickly (under a quarter second) and check its kind on screen is selected,
and that a slower pair is two clicks; press a group's digit twice within half a second and
check the camera jumps to it; press and move the left button under 10 pixels and check it is
a click, then 10 or more and back to the start and check it still boxes on release. The
pointer's speed (captured): move the mouse slowly, then quickly, and check the pointer moves in
proportion with no acceleration on Windows (a mouse's count is 1.5 frame pixels at the
default); set the settings screen's interface tab's sensitivity to 100 and to 1 and check it
moves about 2.8 times faster and about 5 times slower than at the default 31; choose the
left-hand radio button, OK, and check a left click orders and a right click selects, in the
menus too, until the right hand is chosen again.

---

## 7. What was built instead (2026-11-25)

Section 2 is the plan as it stood before the platform layer was written; it is kept as
history. The port did not take SDL3 or Vulkan. What exists:

- `crates/platform` binds the operating system directly, macOS first: AppKit through the
  Objective-C runtime for the window and input, Core Graphics to show a software frame, an
  OpenGL context (`NSOpenGLContext`) with the entry points looked up at run time, Core Audio's
  AudioQueue for sound, the monotonic clock, and Metal (`platform::Metal`: a device, its
  command queue, pipeline and depth states, samplers, textures and buffers, and a
  `CAMetalLayer` added over the window's view, whose `displaySyncEnabled` is vertical sync).
  It is still the one crate allowed `unsafe`.
- Drawing is recorded as a command list (`render::command`), the slice of Direct3D 7 the
  original used. The software rasterizer (`render::software`) executes it as the reference;
  on a GPU, `crates/app/src/device.rs` executes the same list for OpenGL (`opengl.rs`, over
  `platform::Gl`) and Metal (`metal.rs`, over `platform::Metal`), with each draw's state
  lowered once by `render::gpu`. Each GPU has its own shaders that reproduce the
  fixed-function pipeline: GLSL, and the same shaders written again in the Metal Shading
  Language and compiled at startup (`newLibraryWithSource`, fast math off).
- Metal differs from OpenGL in two of `render::gpu`'s conventions, because its window space is
  Direct3D's: rows run downward with the same top-left rule, so the frame is drawn the right
  way up (OpenGL's is drawn upside down), and clip depth is already `0 ≤ z ≤ w`. Its
  settings go to a render pass at each draw, a clear ends the pass, and a texture replaced in
  place waits for the GPU first, so textures that change every frame are made afresh.
- The renderer is chosen with `--renderer software|opengl|metal` or `renderer=` in the
  options; Metal falls back to OpenGL and OpenGL to software when it cannot start. Software
  stays the default until a GPU is chosen as one (Metal is the candidate on macOS: it matches
  software as closely as OpenGL and draws a frame in about half OpenGL's time). Other
  operating systems return `platform::Error::Unsupported` until they are bound.
- The window and its input (2026-11-26, section 6): the frame follows the window's size in
  points unless a fixed resolution is chosen (`app::display::Resolution`, read through
  `platform::Window::view_size`), full screen switches at any time on Command-Return, the cursor
  is captured on a click into a match and let go by Command-Escape (`app::display::Capture`),
  and Command-Q quits (`platform::KEY_Q`); Escape is left to the game.

`ARCHITECTURE.md` at the repository root describes the frame from input to present.

### 7.1 What is checked without a window (2026-12-02)

No test opens a window (on the Mac minis and the Windows PC the suite runs over SSH, and a
window there would be a person's), so the window's own calls are checked by hand (6, and below).
Everything between the system and [`platform::Event`] that needs no window is checked by
`cargo test -p platform` on each system:

- **macOS events** (`macos::tests`): key, modifier and mouse events are made with `NSEvent`'s
  factory methods (`keyEventWithType:...`, `mouseEventWithType:...`), and the middle button and
  the wheel as Quartz events (`CGEventCreateMouseEvent`, `CGEventCreateScrollWheelEvent2`) read
  through `eventWithCGEvent:`. None needs a window or the window server. They go through the
  same `translate`, `modifier`, `wheel` and `typed` that `Window::poll` uses, with the same
  messages, so the bindings' signatures are exercised as well as AppKit's meaning of each
  field. `isARepeat` gives `KeyRepeat`. Either side's Shift, Control and Option is a modifier's
  key going down while its flag is set and up when it clears, and Command and Caps Lock are not
  reported. The arrows' private-use characters and Return type nothing. A fourth button is
  nothing. A wheel's lines are not precise and a trackpad's pixels are.
- **Win32 messages** (`windows::tests`): `key_event` (`WM_KEYDOWN`'s bit 30 as a repeat,
  Alt-Return and Control-Alt with the shortcut keys as `Shortcut`, Alt-F4 left to the system),
  `typed_unit` (`WM_CHAR`'s UTF-16 units, surrogate pairs across two messages, a lone half
  dropped), `wheel` (`WM_MOUSEWHEEL`'s 120ths of a notch), and the window's place between the
  platform's bottom-up points and Win32's top-down rectangles.
- **Sound** (`tests/audio.rs`): each system's output (AudioQueue, `waveOut`) opens, takes
  whole frames, and plays at the rate it was opened at. 400 ms of the platform's clock takes
  400 ms of samples, to within its buffers.
- **Fonts** (`tests::bold_faces_are_found_from_regular_files`): the chat writes its speakers in
  the bold of its face (`FUN_00640c0b`). macOS names the files `Tahoma.ttf` and
  `Tahoma Bold.ttf`. Windows names them by no rule (`tahoma.ttf`, `tahomabd.ttf`,
  `arialbd.ttf`), so `platform::bold_font_file` finds the face that owns the regular file in
  the system's font table (`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`,
  `RegEnumValueW`) and looks up that face's bold by name. The HUD finds it once, as it reads
  the chat's style.
- **The clock** (`tests::the_clock_runs_forward_in_nanoseconds`): `mach_absolute_time` and
  `QueryPerformanceCounter` against the standard library's clock.

Each GPU's frame is drawn offscreen by `cargo bench-frame` and by the app's comparisons with
software (`opengl::tests`, `metal` on macOS). On Windows, WGL's context sits on a window that
is never shown. Waterloo at 800x600 on a mini (Apple M4, 2026-12-02, 120 frames): software
52.2 ms a frame, OpenGL 19.1 ms, Metal 23.0 ms. The draw is 32.5, 1.7 and 1.0 ms of those.
On the Windows PC (AMD Radeon through WGL, run over SSH), software took 44.5 ms a frame and
OpenGL 76.6 ms. Of OpenGL's frame, 17.2 ms is the draw and 38.0 ms the present, which waits for
the GPU's frame to be read back. That is several times the Mac's 1.7 and 1.4 ms. Whether an SSH
session's context is slower than the desktop's has not been measured: compare `EE_FRAME_TIMES=1`
on the desktop.

**macOS, what was closed on 2026-12-20.** Found by reading the window's code against AppKit's
documentation, and checked without showing a window (`tests/window.rs` makes one that is never
put on the screen, on the main thread, through `Window::unshown`):

- **Closing and quitting.** The program took a window off the screen for a closed one, and
  AppKit also takes one in the Dock or hidden with Command-H off the screen, so the yellow button
  would have ended the game **[likely]**. Now a delegate (`macos_delegate`) notes the question
  "may this window close". Quit in the Dock's menu and a logout ended the process on the spot,
  a network game's others left waiting; they are refused and end the game as Command-Q does (the
  test sends the real `terminate:`). Command-H and Command-M work.
- **The lobby's window** stayed behind the game's own, which a network game opens: it is closed.
- **Covered windows.** A window nobody can see (`occlusionState`) is paced by the clock and asks
  Metal for no drawable.
- **Awake.** While a game, its network lobby or the opening movies run, `NSProcessInfo`'s activity
  keeps the Mac and its screen awake and App Nap off (the test finds it in `pmset -g assertions`).
- **Focus.** Keys held as the window loses the keyboard are reported up (`held_keys`); before, a
  Shift or Control held through Command-Tab stayed held for the selection and the hot keys.
  Modifiers held on coming back are reported down.
- **The captured cursor** waits in the middle of the window, not at the pointer's place, which at
  the top of a full screen would open the menu bar; and it follows a window that moves.
- **Full screen** is kept in the options as it changes, so the game a menu starts opens as the
  menu was. Command-] moves a window in full screen to the next screen: it leaves full screen,
  moves, and takes it again. A second Command-F during the change does nothing.
- **The title bar.** A plain press starts the window server's own drag
  (`performWindowDragWithEvent:`, which returns at once), so a network game runs on as the window
  is moved.
- **The edges.** AppKit's own sizing holds the program until the button is let go, and a network
  game with it. A press on an edge is now the port's (`Window::size_by_edge`, with the arithmetic
  of `window_drag` that Windows uses): each poll puts the edge where the pointer is, and the
  frames go on. It reaches 4 points into the content (6 into the title bar) and 16 along an edge
  for the corners. A press on the content of a window that has the keyboard no longer goes to
  AppKit, which might begin its own sizing close to our edge. `tests/window.rs` drags an edge of
  an unseen window with events of its own. Holding the strip between the title bar's three
  buttons still holds the program, as does a press beside a corner of a window that does not
  have the keyboard yet **[likely]**.
- **The title bar's buttons** (2026-12-21). AppKit tracks a press on one until the mouse comes up,
  and held the program with it. The port presses them itself (`Window::press_title_button`): the
  button lights while the pointer is on it and is clicked (`performClick:`) if let go there.
  `tests/window.rs` does it with events of its own on an unseen window's close button; the yellow
  and green ones take the same path and were not pressed.
- **Sound.** An output that takes no samples for a second is opened again, on a thread of its own,
  ever more rarely while that fails (`output_watch`; the test pauses the AudioQueue by hand). The
  samples kept ahead start at a tenth of a second rather than a quarter, so a sound starts 150 ms
  sooner, and grow when the output runs dry; running dry fades over 3 ms rather than clicking.
- **A sound device that goes** (2026-12-21). Core Audio's listeners say when the device played on
  dies, and the output is opened again at once, and when the default output changes, which is
  looked at after a fifth of a second (`macos_audio`). Tested on a real device: a private
  aggregate one made, played on and destroyed. Nobody has pulled out a pair of headphones.
- **Text.** An accent typed as two keys (Option-E, then E) gives the plain letter **[likely]**: composing
  needs AppKit's text input protocol, which the port does not have.

**Windows, what was closed on 2026-12-20.** Found by reading the window's code against Win32's
documentation. Nobody has looked at a window since: what is checked without one is said, the rest
is on the list below.

- **The title bar and the edges.** `DefWindowProc` runs a loop of its own while a window is
  dragged, sized or has its menu open, and a network game stood still for everybody as long as
  it lasted. The title bar and the edges are now dragged by the port's own frame loop
  (`window_drag`, tested), and the menu's commands that would start that loop are refused. Lost
  with it: snapping to a side by dragging (Windows-Left and Windows-Right still do it), and
  pulling a maximized window down by its title bar (its button or a double click restores it).
- **Focus.** Keys and buttons held as the window loses the keyboard are reported up
  (`held_keys`); before, Alt-Tab left Alt held for the hot keys.
- **AltGr** is Control and Alt to Windows, so `@` on a German keyboard (AltGr-Q) was the port's
  Control-Alt-Q, which quits. AltGr is now told apart. Keys are named by their place on the
  keyboard, as DirectInput named them to the original, so hot keys do not move with the layout.
- **Screens of different scale.** A window remembered on one, or centred on one, kept its size in
  the other's pixels; full screen did not follow a change of resolution; and a window leaving
  full screen went to a screen that had been unplugged.
- **Awake and at full speed** (`windows_process`): a 1 ms timer, no slowing down in the
  background (Windows 11 slows a hidden program and coarsens its timer), no "Not responding"
  over a long load, and in a game or its room neither the screen nor the machine goes to sleep.
  All are the process's own requests and end with it. A minimized window's frames are paced by
  the clock, since no display paces them.
- **Sound.** A `waveOut` device that fails or stops (headphones pulled out) is opened again every
  second on the output's own thread, and samples are taken at their rate until one opens, so a PC
  with no output at the start gets its sound when one comes (tested with no device).
- **OpenGL that cannot do the job.** A window's pixel format can be set only once, and GDI on it
  afterwards is not promised to show, so the driver is first tried on a hidden window; one
  without OpenGL 3.2 leaves the software renderer an untouched window.
- **No Visual C++ runtime needed.** The program imported `VCRUNTIME140.dll`, which a PC without
  Visual Studio or some other game may lack: "the code execution cannot proceed". It is linked in
  now (`crt-static`), and a test reads the executable for the name.
- **A double click.** The program looks for `game` beside itself and in the folders above. Alone
  on the console Windows makes for it, it lets the console go and prints to `game/log.txt`
  (tested on a console with no window); an error is shown in a box, and a panic is kept in
  `game/crash.txt` first.
- **Broadcasts** (`lan::networks`, all systems): 255.255.255.255 leaves by one adapter only, which
  on a PC with a VPN or virtual machines may be the wrong one. The lobby now also broadcasts to
  each network by its own address. The address a host gives out is the one on a network card,
  over a tunnel's, also on a network with no router; the Network Adapter option decides when it
  is set, as `NPIMGetLocalAddress` has it.

Not done: the port's sockets do not set `SO_EXCLUSIVEADDRUSE` (the standard library cannot; a
second program that does not ask to share the port is refused anyway), and a laptop's graphics
card is Windows' choice (Settings, Display, Graphics).

**Linux.** `crates/platform` has a window through Xlib (`linux`), sound through ALSA
(`linux_audio`), font files by face name (`linux_fonts`), the clock and the network adapters. It
draws in software or, since 2026-12-21, with OpenGL through GLX (7.10). It was first built
and run on 2026-12-20, in a virtual machine (7.9).

**A manual check on Windows** (the PC, with the user's data in `game/`): run
`cargo game --scenario "game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn"`
(OpenGL by default; again with `--renderer software`), then:
- Press the arrows to scroll, and assign and recall a group with Control and a digit.
- Turn the wheel to zoom, and hold the middle button to grab-scroll.
- Open the chat with Enter and type a line with an accented letter and Backspace. Check that
  the speaker's name shows in bold.
- Check that the units' acknowledgements, the music and the briefing's voice (an MP3) play
  without crackle.
- Check that Alt-Return takes the screen and gives it back.
- Click into the window and check that the pointer stays inside, then free it with
  Control-Alt-Escape.
- Close the window with Alt-F4.

### 7.2 Frame time at 1080p (2026-12-03)

`cargo bench-frame SCENARIO 300 --renderer R --resolution 1920x1080` draws the whole game frame
at 1080p (`--resolution` is passed to the game; before, only `--size` timed the scene alone at
another size). With OpenGL the report adds a `gpu` line, the frame's time on the GPU's own clock
from timer queries (`platform::Gl::time_gpu`, `GL_TIME_ELAPSED`), which other work on the
machine does not inflate as it does the CPU's stages.

**The PC's present cost is real.** On the Windows PC's AMD Radeon, Waterloo's 1080p frame took
22.5 ms of GPU time, and the 23.4 ms present was the wait for it: nothing is read back but the
benchmark's last frame (`main.rs` `read_back`), and a window's present only draws the frame's
texture on a quad and swaps (`platform::Gl::present`). The time is the exact programs'
(`crate::opengl`, `CORNERS_GEOMETRY` and `CORNERS_FRAGMENT`, which draw the rasterizer's pixels
on drivers with a native geometry stage; Apple's OpenGL uses the plain ones). Measured by
replacing parts of the fragment shader (pixels then differ, so only to measure): the plain
programs 9.4 ms, the exact fragment shader returning at once 5.2 ms (the vertex and geometry
stages and rasterization), the bilinear filtering by hardware 15.1 ms, depth not written
20.4 ms. At 800x600 the exact frame is 12.1 ms of GPU time.

What changed, every frame hash the same (PC: OpenGL `3993aca3caab1b88` at 1080p and
`f375fd5e829feadf` at 800x600, software `0c40875745273047` and `3978f84d4ea36fcb`; snow: OpenGL
`eaeeb706819eda1c` and `23b8139c96644902`, Metal `0644926a1b28f86f` and `5c735640f380b877`):
- The exact filter (`filtered`) addressed each of its four texels with two integer remainders
  each; an integer division costs a GPU dozens of instructions. A power-of-two side now takes
  the low bits, which equal `rem_euclid` (`raster::address`), and the two columns and two rows
  are addressed once each, as the rasterizer does. And when alpha is the vertex's alone, the
  alpha test discards before any texel is fetched, as `raster::shade` decides it. GPU time
  22.5 to 17.2 ms at 1080p. Moving the winding and the area's reciprocal into the geometry
  stage changed pixels (the compiler contracts the area's products there otherwise), so it was
  not kept.
- Offscreen, a frame is sent and the one before it waited for (`Gl::finish_last`, OpenGL 3.2's
  fences; `Metal::present`'s `presented`), as a window's double buffering keeps a frame in
  flight: the frame then costs the slower of its CPU's and its GPU's work, as in the game,
  where before the benchmark added them.
- What changes only when the world ticks is made only then: the memory of units lost to the
  fog (`scene::Remembered::update` learns again only on a new tick, sight stamp or unit count;
  it was a third of the main thread's time on Waterloo), the units drawn
  (`scene::live_kept` copies the last placing), the fog of war's light (`fogged_tints`), and
  the picker's answer under the mouse (`select::Selection::under`, asked by the pointer, the
  help string and the hover each frame). The units stage 4.7 to 2.0 ms on the PC at 1080p; the
  fog 0.8 to 0.4 ms.

PC, Waterloo, 300 frames, best runs (the PC's CPUs are shared with builds, so the CPU stages
vary run to run by half): OpenGL at 1080p 40.4 to 22.1 ms a frame (GPU 17.2), at 800x600 27.6
to 15.3 ms (GPU 10.6). Software stays a CPU renderer: 71 ms of drawing at 1080p.

In the simulation (`cargo battle 300 4 1200`, checksum `fde6d974cdd7eb95` unchanged, best of
three on a loaded mini) 7.35 to 6.44 ms a tick: each unit's turn (`World::unit_turn`,
`update_unit`, `act`, the animation, the countdowns, `advance_animation`, the turret, cloak,
mana, garrison and ferry turns) copied the whole unit, a few hundred bytes, several times, and
those copies were most of Waterloo's tick (`_platform_memmove` 1,188 of 1,700 samples under
`World::step_with`). They now read the fields they use, or leave before copying; so does the
blockers' count (`World::count_blockers`), and the update's whole-table checks (every living
unit's hit points, `World::check_lookups`) run every 16th tick rather than every tick.

Left: the exact programs' GPU time on the PC (17 ms at 1080p), the simulation's tick, which
lands whole on every third frame (10 ms or so on Waterloo), and the software renderer's
drawing at 1080p.

### 7.3 Waterloo's tick by section, and where the exact programs' GPU time goes (2026-12-03)

`cargo bench-frame SCENARIO FRAMES --sections` adds a line for each `game::probe` section of
the world's tick (units, pathing, collision, combat, the computers' thinking in
`lockstep::Scenario::think`, the triggers, the rest), timed in milliseconds a tick by the
app's `timing::section_probe` while the ticks run. The probe costs a little, so these figures
are for comparing sections, not totals.

Waterloo with Metal on a mini (900 frames, 300 ticks, a loaded mini, so best of three; frame hash
`b4189a5c08a4f459` unchanged): units 7.8, pathing 1.9, collision 1.4, combat 4.5 and the rest
2.4 ms a tick before. Combat was the unit scan (`units::scan`) and the target scan
(`behavior::conditions`' `target_scan`) copying every unit before learning it had nothing to
do: the scan now reads the unit in place and copies it only once its timer fires, and the target
scan checks its countdown first and walks only the units the spatial grid puts within reach
(`World::near`, sorted back into slot order, so the same units are tried in the same order; all
units when the reach is unbounded). The attack, facing, regeneration, animation, collision,
wonder stamping, air traffic and deletion turns likewise read fields by reference. Combat 4.5 to
0.7 ms a tick; the rest 2.4 to 2.2. The PC's "simulation" stage at 1080p 6.3, 3.1 and 6.2 ms
a frame in three rounds before, 2.2, 1.5 and 3.0 after. `cargo battle 300 4 1200` keeps main's
checksum (`2cfe95402051cab2`) and ran 7.2 to 6.0 ms a tick. What is left of the units section
is `World::count_blockers` (`Map::add_blocker`), the class lookup's cache misses and `act`.

The exact programs' 17 ms of GPU time on the PC at 1080p (very noisy, plus or minus 3 ms
between runs): returning straight after the edge weights 7.9 to 11.8 ms; after the attributes
are interpolated 14.5 to 17.7; loading every flat attribute without using it 14.8 to 17.6;
the terrain left out 7.6, the units 11.6. So the time is in the fragment shader's interpolation
of the corners' 37 flat values and the filtered texel fetches after it, not in the geometry
stage; hardware filtering and skipping the depth write each save a millisecond or less, and
vectorizing the interpolation saved nothing. Left: fewer flat values a primitive (packing, or
the vertex's own interpolants where they round the same), which must keep every pixel.

### 7.3.1 The software rasterizer's per-pixel work (2026-12-14)

On a loaded PC (every lane's builds on its 24 cores; the minis' loads were 57 to 70), wall times
varied threefold run to run, so the benchmark now also reports its fastest frame
(`timing::Timings`), which other work disturbs least. Waterloo, software, 1920x1080, 240
frames, three alternating rounds each: fastest frame 73.8, 75.9, 108.1 ms before and 61.4,
63.6, 66.7 ms after; frame hash `f2b2634b87ea9e00` unchanged (Cavalry of the Sky
`efaca940de8fa0ea`, OpenGL Waterloo `cc2c2efa91ea912d` unchanged). The unloaded baseline that
morning: 87.7 ms a frame, of which the strips' drawing 79.4 (terrain 43.0, units 37.1 in the
slowest strip), overlay 3.8, units 1.4; OpenGL 20.6 ms a frame with 20.0 ms of GPU time.
What changed (`render::raster`, `render::software`, `app::scene`):
- No assertion runs per pixel, texel or channel (`pixel`, `byte`, `blend`, `shade`, `address`,
  the band index), as AGENTS.md asks of per-pixel loops.
- A triangle off the strip's band returns before its mip level is chosen.
- Each row tests only the columns its three edges can hold (`raster::row_span`): the columns cut
  are those where an edge's exact value lies below the most its single-precision value could be
  rounded up, with three columns of margin, so the per-pixel test and its pixels are unchanged
  (`row_spans_leave_out_only_pixels_outside` checks a million left-out pixels).
- Ground corners are treated once while they repeat and drawn indexed, so the transform cache
  meets a quad's shared corners (four transforms a quad, not six).
- The frame's and each strip's depth buffers are no longer scanned every frame.
Left: OpenGL is GPU-bound (the exact programs, 7.3); every strip still transforms and clips the
whole frame (render lane's review: transform once, bin by band).

### 7.3.2 The strips' threads, their recording and their balance (2026-12-15)

An outside review pointed at the threads made every frame and the scene recorded once a strip.
Measured in a throwaway build on the PC (Waterloo in perspective, software, eight strips, quiet
machine, microseconds a frame, mean of 600 frames):

| | 800x600 | 1920x1080 |
| --- | ---: | ---: |
| the strips' wall time | 23,390 | 61,843 |
| the slowest strip, of it recording | 23,172 (4,574) | 61,637 (4,517) |
| the mean strip, of it recording | 16,576 (4,520) | 40,153 (4,535) |
| creating and joining eight idle threads | 378 | 429 |

- **Threads.** Wall time past the slowest strip is 0.2 ms: kept workers could save about 1% of an
  800x600 frame (29.8 ms) and 0.3% of a 1080p one. Left as it is.
- **Recording** is 4.5 ms a strip, but every strip does it at the same time. One shared recording
  would have to be finished before the strips start, so it moves the time rather than saving it.
  Left as it is.
- **Balance** was the cost: the slowest of eight equal strips took 1.4 to 1.5 times the mean. Each
  frame now moves the cuts halfway to where the last frame's times say the strips would take the
  same (`app::bands`). Five and seven alternating rounds: 800x600 29.62 to 24.02 ms a frame
  (spread 29.41 to 29.73, 23.96 to 24.15), 1080p 65.97 to 49.88 (65.91 to 66.77, 49.43 to
  50.27). Frame hashes unchanged (`81220c4df9ac90a0`, `9490d7337e065d91`): the cuts follow the
  clock, the pixels never do, which `scene::tests::strips_draw_the_same_frame` checks with
  arbitrary cuts.

**OpenGL, tried and not kept (2026-12-14).** The exact programs write `gl_FragDepth`, so the
hardware tests depth only after the fragment shader. A conservative-depth variant
(`GL_ARB_conservative_depth`, `layout(depth_greater)`) gave the hardware, for its early test, each
triangle's nearest exact corner depth less a millionth, mapped back through the depth range: the
frame hash stayed `cc2c2efa91ea912d`, but the GPU time did not move (Waterloo at 1080p, three
alternating rounds: 20.7 and 20.8 ms before, 21.4, 20.1 and 21.2 after). The scene is drawn far
to near (terrain, then units), so little arrives already hidden. What the earlier measurements
(7.3) put the time into stays: about 8 to 10 ms of geometry stage, rasterization and edge tests
before any attribute is read, 6 of interpolating the 37 flat values, 3 of texel fetches. The
next step is the geometry stage's output: the corners could go to a buffer read by
`gl_PrimitiveID` instead of 37 flat values on each emitted vertex.

**The geometry stage's own cost (2026-12-20).** Cuts in a throwaway build (Waterloo, 1080p, the
PC, GPU milliseconds of 20.2) showed 8.9 spent with every triangle moved off the target, so in
the geometry stage, and only 4.0 of it left when its outputs went unread. Two changes there,
neither touching a pixel's arithmetic:
- A triangle wholly between the near and far planes, nearly every one, is drawn at once. The
  clipping loop gave it back unchanged, but its indexed arrays live in the GPU's memory: 3 ms.
- A triangle whose box holds no pixel centre, or lies off the target, is not emitted: 1.5 ms.

Medians of three alternating rounds (the PC shared with builds): 20.26 to 15.82 ms of GPU time
at 1080p, under a 60th of a second, and 16.01 to 6.56 ms at 800x600 (in the quietest round 10.97
to 6.69). Frame hashes the same, `635fe2047883ba66` and `e518b99cd514bd30`; `gpu_compare` passes.
Packing the level into a corner's spare component gave nothing. Working out the winding, the
area's reciprocal and the owned edges here too would save 1.5 ms more with the hash kept on the
PC, but that is the change of 7.5 that Apple's compiler rounded differently, so it was left.

### 7.4 The region cells as chains (2026-12-03)

The battle's hottest search was a projectile's step (`FindReplacementTargetNearOldTarget_0061f6a4`,
`game::struck`): every update of every shot in flight listed the units of its 3-tile region cell
by scanning the spatial grid 9 tiles round (a unit's anchor tile can stand that far from its
position) and sorting what it found by region stamp. The circle and box searches over the region
table (`FindUnitsInCircle_00635f39`, `FUN_0063a1ac`) did the same, then sorted by cell and stamp.
Now each region cell keeps its listed units as a chain in entry order (`game::region_cells`: a
first and last slot a cell, a next and a cell a slot, in the caller's tables), kept by
`World::region_moved`, the one place a stamp is given or taken: a renewed stamp is the largest
yet, so the unit goes to its new cell's end, which keeps each chain in the original's vector
order. A search walks only its cells, x outer and y inner, and turns each cell's kept units round
(the original walks each vector from its end). The chains are derived: never saved, rebuilt from
the stamps on load, and checked against them with the other lookups every 16th tick.

`cargo battle 300 4 1200` on a mini (loaded, so these vary by about a tenth): 6.16 to 5.32 ms a
tick, combat 1.33 to 0.85 ms; checksum `79b2a21f4996e65e` unchanged, and the four parity
replays agree on 112, 189, 204 and 204 ticks as before.

Then, from a profile of the same battle (`sample` on a mini): the grid's general search
(`World::each_near`, behind the cloak reveal, the unit scan, the placement and move-cost tests)
read every unit of every cell it covered, each a few hundred bytes, to let its caller test the
distance; it now tests the hot record's position against the rectangle and its margin first and
reads only the units within (a position off the map, which the grid clamps into an edge cell, is
still visited, as before). And four turns copied whole units, or a class, every tick: turning in
place (`World::turn_toward`, now with the turn controller from a given yaw,
`World::turn_at_yaw`, rather than a copy with the yaw changed), the push (`World::apply_push`,
which reads the unit before clearing the push, as the copy held it), and the cloak's turn, fade
and reveal. The checksum is unchanged (`8c4b8eac6b2acd0a` on main of 2026-12-03 evening, whose
battle plays differently from the morning's), and so are the replays. The figures on a mini
running other agents' builds move by a fifth between runs, so only the sections that a change
touches are worth comparing: combat 1.37 to 1.00 ms a tick on the same tree.

The tile lists' search (`World::listed_on`, behind the line of fire's wall test on every tile of
every ray, and some thirty other callers) once looked round the tile by where the units stand,
half the widest footprint away and 9 tiles near an edge. Since 2026-12-22 it reads the units the
tiles anchor (`crates/game/src/anchors.rs`), which is both fewer and right for a flier off the
map: that one is listed on the map's nearest tile, any distance from where it flies.

### 7.5 The exact programs' per-triangle work, and the battle's leftovers (2026-12-03)

The PC's GPU is an integrated Radeon, so the exact programs (`crates/app/src/opengl.rs`) are
bound by the fragment shader's arithmetic. Probes that cut the shader short at each stage (each
changes the hash, so they were only measured) put Waterloo's 16.4 ms at 1080p as 5.1 ms up to
the inside test, 6.6 with depth and `w`, 12.9 with the attributes interpolated, and the rest in
the exact filtering. Every fragment also worked out its triangle's winding, area and which edges
it owns under the top-left rule. These are the triangle's, not the fragment's: the geometry
stage now computes them once, swaps two corners so every triangle reaches the fragment shader
wound one way, and passes the reciprocal area, the owned edges as bits, and the level in the
corners' spare fourth components. The area keeps the fragment compiler's contraction
(`fma(dx1, dy2, -dy1 * dx2)`, marked precise): the plain product's difference changed the hash.
The fragment shader is unrolled without arrays. GPU time 16.43 to 15.79 ms, best of three, the
frame hash `3993aca3caab1b88` unchanged and `gpu_compare` passing; Waterloo's whole frame on the
PC 16.96 to 16.48 and 17.15 to 16.73 ms in paired runs. **Reverted** (port/perf4, 2c767957): on
macOS's OpenGL it broke `gpu_compare_unit_effects` (mean 0.054 against software, where main
matches exactly), so Apple's compiler rounds the moved winding or the swapped corners' edge
functions differently. It is a lead worth 0.6 ms at 1080p on the PC once the edge functions are
written so that swapping corners negates them exactly on every compiler. Tried and dropped: AMD's explicit
vertex parameters (`#version 450`, 17.95 ms), an instanced geometry stage (19.3 ms), a division
with one neighbour check (no gain). A program with `max_vertices = 3` for draws that need no
clipping would save about 0.6 ms more, but hardware culling then depends on emission order.

In the simulation, from `sample` on a mini over `cargo battle 300 4 1500`: the double root under
`UMArcTan2` (`rts_engine::scalar::sqrt_double`) took a 128-bit integer root by library
divisions; `integer_root` now estimates it by Newton's method for the reciprocal root
(multiplications only) and steps to the exact root, checked against `u128::isqrt`. The blocker
counts are cleared only on rows that were counted (`Map::clear_blockers`); a sight's stamp adds
to each row's on-map span of counters without reading the tiles (`Map::stamp_span`, the spans
indexed at load); a projectile's hit reads a model's children in turn (`Model::child_after`)
rather than from the first each time; and the push, head-on, priest, body, shot, group, area
and mailbox passes read units in place instead of copying them. `cargo battle 300 4 1200` on
the PC, paired: 2.72/2.76/2.85 to 2.63/2.71/2.70 ms a tick, then with the spans 2.70/2.91/2.92
to 2.63/2.81/2.76; checksum `8c4b8eac6b2acd0a` unchanged.

### 7.6 What the always-on assertions cost (2026-12-15)

Measured on the PC, quiet, by alternating release builds of one tree (72e2ce87): as it is, with the
collection-walking assertions below fixed, and with every production `assert!`, `assert_eq!` and
`assert_ne!` of the crates and xtask compiled out. `unwrap` and `expect` stayed, and so did 38
assertions whose argument changes state (found by compiling each inside a closure that may not
mutate). Medians of seven runs (five at 1080p) in milliseconds, with the spread; the checksums and frame
hashes were the same in all three.

| | As it was | Walks fixed | None |
| --- | ---: | ---: | ---: |
| `cargo battle` (300 a player), a tick | 2.500 (2.493 to 2.622) | 2.456 (2.448 to 2.474) | 1.701 (1.694 to 1.853) |
| `cargo battle 600 4 600`, a tick | 4.767 (4.752 to 5.151) | 4.670 (4.644 to 4.720) | 3.187 (3.172 to 3.718) |
| Waterloo, perspective, software, 800x600, a frame | 29.61 (29.40 to 30.04) | 27.40 (27.23 to 27.70) | 24.60 (24.48 to 24.70) |
| the same at 1920x1080 | 66.09 (65.78 to 66.52) | 64.05 (63.83 to 64.11) | 60.78 (60.50 to 60.95) |

- **In all**, assertions took 32 to 33% of the battle's time and 17% of an 800x600 frame's (8% at
  1080p).
- **The walks** were 2% of the battle and 7% of the frame. Timed one by one (the cycle counter
  around each): four over every unit for every player every tick, in `air_controls` and
  `behavior::airports`; `model::Model::material_triangles` counting a level's triangles by
  reading them; and `render`'s `Matrix::apply`, `Matrix::rotate` and `Lighting::shade`, a vertex
  at a time. The command queue's order (`Queue::insert`, `Queue::commands`) and the sorted
  neighbours (`lookup::near`), which a review suspected, are about 0.01% each. The whole
  checks of the lookups run every 16th tick and are under 0.1%.
- **What is left**, 31 to 32% of the battle and 10% of the 800x600 frame (5% at 1080p), is constant-time
  checks run very often: 4.5 million a tick in the larger battle. It is concentrated: turning off
  the 120 run most, in 69 functions, gave 3.511 ms against 4.772, four fifths of the whole cost.
  Most of those functions are one-line accessors (`World::units`, `unit_at`, `kind`, `map`,
  `Map::side`, `tile`, `Unit::tile`) or run once a tile of a sight's disk (`map::see`).

**The hot functions' assertions (2026-12-20).** 67 functions measured at 1,000 calls a tick or
more (`cargo battle 300 4 600`) are exempt from the two-assertion average, listed with their
figures in `metrics-hot.tsv`, and lost some 130 assertions. What those proved is checked at the
callers' edge instead: once a tick (`World::check_readers`), every 16th tick
(`game::hot_checks`), or in tests over a whole range. Against ec360d17 on a Mac mini, release
builds alternating, every round taken counted:

| | Rounds | Median before | after | Fastest before | after | Median of each pair's ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `cargo battle 300 4 600`, a tick | 20 | 3.57 | 2.19 | 1.99 | 1.51 | 0.75 |
| `cargo battle 600 4 600`, a tick | 16 | 5.89 | 5.00 | 3.81 | 2.97 | 0.78 |

The mini was heavily loaded by other builds (load 50 to 70), so the medians carry its noise and
only the fastest runs and the ratios are worth quoting: about a quarter less time a tick. The
checksums are the same, `d3b71a3a43f87ae7` and `644357af5ca5bad0`.

**Children read again (2026-12-20).** A profile of `cargo battle 600 4 3000` had a tenth of its
samples under `model::Model::child`: every hit test that passes a model's first sphere reads its
children from the file's bytes, and each read proved every triangle index once more. `parse` has
proved them, so a child read again skips its lists (`model::Indices`). Nine alternating pairs on
the loaded mini: combat 1.35 to 1.06 ms a tick (the pairs' median ratio 0.79, faster in all
nine), the whole tick 6.14 to 5.57 (0.93, faster in seven), checksum `293b048eb21feeeb` the same.
The 600-tick battles above, where little is shot yet, do not show it (0.94 and 1.01, noise).

### 7.7 A long game of eight players (2026-12-20)

`cargo endurance` plays a game through the app's own frames with no window, every seat a
computer's, one tick and one 1080p frame at a time, and prints every five minutes' frame and tick
times, the process's memory, and a line for each frame over 50 ms with where its time went. On an
M4 Mac mini (Metal, shared with other builds), an hour of game time, 72,000 ticks, of eight
players on a huge map:

| Game | Memory after the start | Frame: mean, 99th, worst | Tick: mean, 99th, worst |
| --- | --- | --- | --- |
| from the stone age, about 600 units | 247 to 353 MiB | 13 to 24, 20 to 41, 93 ms | 3.4 to 10, 11 to 23, 80 ms |
| from a late epoch, hard computers | 244 to 346 MiB | 18 to 34, 42 to 61, 160 ms | 7 to 17, 28 to 40, 144 ms |

Nothing grows: the memory falls and rises with what is in view, and the tick follows the number
of units. The peak, about 690 MiB, is while loading. Each period's figures are given as the
lowest and highest over the hour; the worst leaves out the first frame (110 to 140 ms, once:
the starting snapshot, every unit's first path and the first draw). What it found:

- **An automatic save of a game started from a file took 6 to 10 seconds** on Waterloo (12,000
  units): for each unit, `game::original::save_records` read every record of every player before
  its owner to find the owner's patrol groups. Read once, the same save takes 67 ms. All the
  machines of a game over the network save at once, so all of them stopped.
- Each unit made since the file added 1.3 ms more to that save, four readings of the whole chunk
  and a copy of it a unit; they are now added in one pass (`scenario::fresh::add_units_as`).
- The automatic save of a random map, in the port's own format, went from 55 to 90 ms to 21 to 51:
  its buffer began at 1 MiB, too small, so every save was written twice.
- Automatic saves of random maps were never deleted (`autosave::trim` listed only `.ees`), 12 MB
  every ten minutes.
- Left as they are, all in a computer player's turn and all under 100 ms but one: the search for
  a Dock's site that finds none (`computer::shore::shore_site`), over 18 ms 212 times in 48,000
  ticks of the late-epoch game and up to 42; a tower's, 16 times up to 28; a wonder's or a
  civic building's, 4 times up to 40; and one tick (40,371) of 79 ms in one run and 129 in another
  whose cause is not read. In the stone age game a building's placement took 49 to 68 ms every
  400 ticks or so from tick 42,437. Every machine of a network game meets these at once.

### 7.8 The ticks of a late eight player game (2026-12-20)

In a network game the slowest machine's slowest tick holds everybody, so these are the ticks of
`cargo randommap Continental 4 8 2024 OUT 72000 1600 --resources 3 --epoch 11 --difficulty 2
--person 10 --times` (`--times` prints each tick's time and a checksum every thousand ticks).
The machines were shared with other builds, so each tick's time is the least of two runs of the
same game. The two columns were not run side by side: before, both runs on the Windows desktop,
one of them with timing scopes compiled in; after, one there and one on an M4 mini at low
priority, to tick 60,000. Every checksum agreed, all 72 of the desktop's.

| Ticks | Before (72,000) | After (60,000) |
| --- | --- | --- |
| mean | 5.08 ms | 2.25 ms |
| 99th of a hundred | 14.89 ms | 6.93 ms |
| over 10 ms | 4,020 | 220 |
| over 20 ms | 229 | 38 |

- **Walks of the whole unit table.** A late game has made 7,000 units and keeps 4,500, 3,000 of
  them trees, and every healing building, transport and airport read them all each tick. The
  slots of each owner's units, and of those aboard, queued or grouped, are kept as bit sets
  (`game::rosters`), which `World::check_lookups` asserts. Code that puts a unit aboard another
  calls `World::moved`, and code that writes a unit's class calls `World::rostered`, as both did
  for the hot records: the sets follow there.
- **The computer players' sites** asked the same of every tile tried; the shore's list sorted
  2,048 tiles again for each one past its limit.
- **Blockers** were cleared and counted again every tick, though trees and buildings stand still:
  the map is counted again only when a blocker differs.
- **What was left, after those:** up to 69 ms every 210 ticks, gatherers whose trees have no
  standing point, each searching up to 64 times in one tick. Between such searches nothing moves,
  so they share what they found (`behavior::passes`), read the nearest rings first and only draw
  for the rings that can no longer matter. Eighty such searches in a packed wood take 7.1 ms
  instead of 30.8 in a test build; this and the blockers have not been timed in a long game yet.

### 7.9 Linux, built and run (2026-12-20)

Built and run in an Ubuntu 24.04 virtual machine (arm64, 4 cores, 6 GiB and 8 GiB of swap; Lima
on an M4 mini, `vz`), with Xvfb for a screen and the `snd-aloop` loopback card (and ALSA's `null`
device) for sound, on main 5d7fd076a and this change on top of it.

- **Building.** `cargo build --workspace` and `cargo clippy --workspace --all-targets -D warnings`
  passed as they were: nothing failed to compile for Linux. The X and ALSA libraries are opened
  at run time, so no development package is needed to build.
- **The suite.** `cargo test --workspace` passed but for three things. The app's tests, run four
  at a time, were ended by the kernel for want of memory in 6 GiB (the party tests); with swap
  and two at a time they ran. Most of the app's failures were text: no font was found, since
  `platform::font_file` had no Linux answer. Two were not Linux's: a campaign editor test asked
  for `British3_N1.mp3` where the folder holds `british3_n1.mp3`, which Windows and macOS match and
  Linux does not (`campaign_editor::loose_file` now compares names ignoring case, as the
  original's Windows does); and the party tests' joiners downloaded into a folder named by the
  process alone, so two parties played at once by `cargo test` (one process, several threads;
  nextest gives each test a process) read each other's half-written saves (`Truncated`).
- **Identical to macOS.** On the same commit in the virtual machine and on an M4 mini:
  `cargo capture replay` of neoee-29 agrees on all 269 checksums, and neoee-31 on 1,109 with the
  same first difference after tick 7,945 (the original 0x4d0d18d0, the port 0x025f5aad); `cargo
  battle` ends on 4a4a064b14eb6bba (computers 62d3f18701c35c2c); `cargo evidence` gives the same
  25 comparisons. `cargo bench-frame` of Waterloo through the software renderer ends on the same
  frame, 262733d12b79ba98, once the same font files are found (with no fonts it was
  68bf5c4b6cb1b884: the text differs). A random map's `--capture` after 1,800 frames differs only
  in the 1,020 pixels of the blinking briefing button and alert, whose opacity follows the wall
  clock (`Session::now_ms`) even in a capture, so two runs on one Mac differ there too.
- **Fonts** (`linux_fonts`). The game asks for its faces by name. Linux has no system table of
  them without fontconfig, so the folders are searched (`/usr/share/fonts`,
  `/usr/local/share/fonts`, the user's `~/.local/share/fonts` and `~/.fonts`, four levels down,
  20,000 entries at most): a face is a TrueType file named as it is, with `Regular` or nothing,
  its bold with `Bold` or Windows' `bd`, ignoring case, spaces, underscores and hyphens (the
  Microsoft core fonts package's `Times_New_Roman_Bold.ttf`, a Windows copy's `arialbd.ttf`).
  Arial, Times New Roman and Courier New are otherwise the Liberation faces made to their measure
  (fontconfig substitutes the same); any other face is none, and the game falls back to Arial as
  it does elsewhere. Liberation Sans is also the last resort (`hud::SYSTEM_FONT`). The faces of
  the Mac copied into `~/.fonts` gave the Mac's frame exactly.
- **Sound.** The loopback card plays at its rate (`tests/audio.rs`: 0.384 s of samples in
  0.405 s), and the menu's music recorded from the loopback's other end is sound (705,477 of
  705,600 samples not zero, peak 19,513). ALSA's `null` device takes every write at once, so the
  output's thread spun and drained the queue in no time; writes that run more than twice the
  device's buffer ahead without a wait are now paced by the clock (0.395 s in 0.401 s), and the
  game's two sound threads take no measurable time on it.
- **The window** (`linux::tests`, under Xvfb). A window never mapped is sent events from its own
  connection (`XSendEvent`), which come back through the real Xlib at this file's offsets: a key
  typed and let go with its character, a click placed on a frame twice the window's size, the
  wheel, a new size, the focus lost with a key and a button held, and the window manager's close.
  Without `DISPLAY` the test says so and passes. On Xvfb, by hand: the main menu draws with its
  text, a click (`xdotool`, through XTEST, as a mouse would) opens Single Player, a random map of
  eight seats plays, a box dragged selects the citizens, a right click walks them, and F10 opens
  the in-game menu over a paused game.
- **Not seen.** A desktop with a window manager (the title, moving and sizing by its frame, full
  screen through `_NET_WM_STATE`, the focus as it gives it), a real sound card, an input method
  (keys type Latin-1), screens told apart, a scale but 1, OpenGL (the window has none; software
  draws), and the LAN on a Linux machine.

**A manual check on Linux** (a desktop with the user's data in `game/`): run
`cargo game --scenario "game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn"`,
then:
- Check that the title bar names the game, the window can be moved and sized by its frame, and
  the frame follows its size.
- Press Alt-Return and check that the screen is taken and given back.
- Click into the match and check that the pointer stays inside the window; Control-Alt-Escape
  frees it.
- Press the arrows to scroll, turn the wheel to zoom, hold the middle button to grab-scroll.
- Open the chat with Enter, type a line with an accented letter and Backspace, and check that the
  speaker's name is bold.
- Check that the acknowledgements, the music and the briefing's voice play without crackle, and
  that Alt-Tab away and back leaves no key held.
- Close the window from the title bar.

### 7.10 OpenGL on Linux (2026-12-21)

`platform::linux_gl` makes a 3.2 core context (a legacy one otherwise) on a `GLXWindow` of the
game's window, or on a pbuffer of its own display connection. In the virtual machine of 7.9
Mesa's llvmpipe under Xvfb gives the core profile (run Xvfb with `-noreset`, or the server resets
when its last client leaves). llvmpipe read the interface quads' `v_normal[third]`, a computed
index in `opengl::QUADS_GEOMETRY`, as another corner's, and every mapped picture lost its rows:
the shader now chooses by value, on every system. The comparisons with software take llvmpipe's
own measured bounds; the other drivers' bounds are as they were. Not seen: a real GPU's Linux
driver, or OpenGL in a window a person looks at.

### 7.11 What a LAN night could trip on, and more of Linux (2026-12-21)

**Windows.** `DefWindowProcW` runs its own loop while a title bar button is held, as it does
while the bar is dragged, so a finger resting on Minimize stopped the game loop and with it a
LAN game's answers. `platform::windows` now holds the press itself (the mouse captured) and
posts the `SC_` command when the button comes up on the same button
(`window_drag::title_command`). Not seen: pressed by hand on a real desktop.

**File names that cross machines.** A saved game's name travels to every machine of a LAN game,
and macOS takes names Windows refuses (`?`, `:`, `CON`). New saves, the host's shared save and
a downloaded file's name are now held to `saves::portable`; games saved before are still found.

**Linux** (the machine of 7.9):

- `linux_screens`: XRandR's monitors are the screens, the primary first, each with the server's
  modes that fit it; `Xft.dpi` over 96 is the screen scale, so a 192 dpi desktop gets a window
  of twice the pixels for the same points.
- `linux_text`: characters are typed through Xlib's input method with `@im=none`, so dead keys
  and compose sequences work (seen in the chat line under Xvfb with the `us(intl)` map). The
  locale is taken once, or `C.UTF-8` where it is the plain C one. No input method for Chinese,
  Japanese or Korean.
- `linux_mouse`: XInput 2's raw motion moves a confined pointer by the original's law
  (`platform::mouse`), for devices whose axes are relative; a tablet or a virtual machine's
  absolute pointer leaves the system's pointer leading.
- The screen saver is put off while a game asks to stay awake.

Not seen: a window manager, two real monitors, a real mouse, a desktop with a scale but 1 (the
scale was set by hand on Xvfb's root window).

### 7.12 What each tick redoes, late in a long game (2026-12-21)

A profile of the endurance game of 7.7 at about tick 9,000 (Metal at 1080p; 6,918 samples of the
main thread, on a loaded mini, so shares and not times) gave: the scene's draw 20 %, the world's
step 15 %, the fog's memory 14 %, the units placed 13 %, the minimap 11 %, the rest of the
overlay 9 %. `cargo endurance` plays a tick every frame, where play at 60 frames a second has one
every third, so what a tick redoes weighs three times as much there. Changed, with the frame
hashes the same on Metal and OpenGL (Waterloo on Metal, and the late game's save on both):

- **The fog's memory** (`game::remembered::Memory::update`) asked of each tree, for each player,
  whether any tile of its footprint is seen. `Map::seen_among` looks each tile up once for all
  the players.
- **The minimap** (`minimap_layer`) kept its markers in a tree by id and rebuilt it each tick;
  both lists are sorted now and merged in one walk. Its picture is known by its pixels' digest
  and not by the tick, so a minimap that looks the same is not made and uploaded again.
- **The units placed** (`scene::live_kept`) worked out each unit's class's look again: now once a
  class a tick.
- **The fog of war's light** (`scene::fog_light`) and the minimap read a player's counters a row
  at a time (`Map::counters_row`).
- **The unit table's walks** for sounds, the farms, breath, splashes, the marks and what the
  pointer is over look at the living only (`World::living`): slots are never used again, so late
  in a long game most of the table is the deleted.
- **Objective-C selectors** (`platform::macos::send!`): every message to Metal looked its
  selector's name up, about a tenth of the draw stage's samples. Each place that sends one keeps
  its selector.

An automatic save's map chunk (`original_map::saved_chunk`) went through three trees keyed by
tile, with a buffer allocated a tile; it is written from flat arrays read in the file's own
order, the same bytes. The rest of the save's cost is outside this section's work.

Not measured yet: the gain in milliseconds. Every run so far shared its mini with other builds
(loads of 20 to 200). A second profile, of the late game's save with these changes but the unit
table's, at a tick every third frame, had the main thread waiting for the GPU 37 % of its samples.

Left, seen in the same profile: `World::builders_counted` looks through every unit not deleted,
the trees too, at each step of a builder (about 8 % of the tick). A set of the goals that count
themselves would do it, but the flag is set in five places and a goal moves between a unit and
its queue, and one missed would put the peers out of step. `citizen_condition` and
`physics_action` copy whole units (about 9 % of the tick).

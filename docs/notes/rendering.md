# Empire Earth rendering: design notes from the decompilation

Scope: how the original draws a frame, from the game's render passes down to the Direct3D 7
calls, as input for the `renderer` milestone and for a software rasterizer that reproduces the
look. The engine side is `Low-Level Engine.dll` (`decomp/src/low-level-engine/`, real exported
names such as `GERasterizer::SetFog`); the device side is the two display plug-ins
`DX7HRDisplay.dll` and `DX7HRTnLDisplay.dll` (`decomp/src/dx7hrdisplay/`,
`decomp/src/dx7hrtnldisplay/`), whose `DX7Rasterizer` methods are exported by name too. Game
addresses are in the base-game EXE (`named/src/empire-earth/`). Direct3D calls go through COM
vtables and were identified by `IDirect3DDevice7` slot offset (below). Constants were read from
the user's binaries in `binaries/`; a few points were settled by disassembly. Everything below
describes behaviour; it is not code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed; **[gap]** not found.

`IDirect3DDevice7` slots used, by byte offset: `0x14` BeginScene, `0x18` EndScene, `0x20`
SetRenderTarget, `0x28` Clear, `0x2c` SetTransform, `0x34` SetViewport, `0x40` SetMaterial,
`0x48` SetLight, `0x4c` GetLight, `0x50` SetRenderState, `0x7c` DrawPrimitiveVB, `0x80`
DrawIndexedPrimitiveVB, `0x8c` SetTexture, `0x94` SetTextureStageState, `0x98` ValidateDevice,
`0xb0` LightEnable. Nothing else on the device is called, in particular no `DrawPrimitive`
with user pointers, no state blocks, no clip planes, no second texture stage in use **[sure]**.

---

## 1. Architecture

### 1.1 One implementation, two devices **[sure]**

`GERasterizer` (engine, vtable `100948b0`, 78 slots) declares its virtual methods in
alphabetical order; most are pure (`_purecall`), and the state setters have base bodies that
only record the value in the engine's state block. `DX7Rasterizer` (vtable `10010334` in the
HR plug-in, 82 slots) implements all of them; `DX7TnLRasterizer` in the TnL plug-in derives
from it and overrides exactly three slots:

| Slot | HR (`DX7Rasterizer`) | TnL (`DX7TnLRasterizer`) |
| --- | --- | --- |
| `ActivateTheScreen` (71) | creates the device with the HAL device GUID (`84E63DE0-46AA-11CF-816F-0000C020156E`), so the D3D runtime transforms and lights on the CPU | creates it with the TnL HAL GUID (`F5049E78-4861-11D2-A407-00A0C90629A8`): the card transforms and lights |
| `CreateVertexBuffers` (79) | one vertex buffer, caps write-only plus system memory | the same buffer without the system-memory cap (driver's choice, normally video memory) |
| `GetIsScreenValid` (78) | enumerates devices for the HAL GUID | the same for the TnL GUID |

The TnL variant also skips the driver-name checks below and always reports that it can
modulate texture alpha. Every state setter, every draw method, every matrix and every vertex
is otherwise byte-for-byte the same code in both DLLs (same function sizes and call
sequences, offset by a constant) **[sure]**. So "the two DLLs differ" only in who runs the
fixed-function transform and lighting; the rendered result is meant to be identical.

Driver quirks recorded at activation (HR only): a per-device flag "can modulate texture alpha"
(`GetCanModulateTextureAlpha`) set from the driver description (the strings `RAGE` and `PRO`)
and whether video memory exceeds 8 MB **[likely, exact polarity not checked]**, and a
"dirty rectangle support" flag cleared for PCI ids 1002:5046 (ATI) and 121A:0009 (3dfx)
**[sure]**. The game uses the first flag to pick a translucency fallback (§10.4).

### 1.2 State records and redundancy filtering **[sure]**

Two records hold state, both indexed by screen (the engine supports several screens; the game
uses one, index `DAT_00919428`):

- The engine's per-screen block (`GERasterizer + 0x20`, one per screen) begins with the
  screen's `GEViewport` (so `SetViewport` copies a whole viewport into it) and then holds the
  logical state: fog colour `+0x288`, fog type `+0x294`, fog value `+0x298`, fog start/end/
  reciprocal `+0x29c/+0x2a0/+0x2a4`, render target `+0x2b4`, current texture `+0x2b8`, alpha
  reference `+0x2c0`, alpha test `+0x2e8`, alpha compare `+0x2ec`, antialiasing `+0x2f0`,
  blend source/destination `+0x2f4/+0x2f8`, colour key `+0x2fc`, dithering `+0x300`, draw style
  `+0x304`, fog `+0x308`, lighting `+0x30c`, projection mode `+0x310`, shading `+0x314`, shading
  colour source `+0x318`, specular `+0x31c`, z-buffer `+0x320`, z compare `+0x324`, profiling
  counters `+0x2c4..+0x338`, vsync `+0x33e`. Culling, ambient colour and intensity are on the
  rasterizer itself (`+0x4c`, `+0x4..+0x18`, `+0x3c`), not per screen; water ripple parameters
  are `+0x40/+0x44/+0x48`.
- The plug-in's per-device record (`DX7Rasterizer + 0x6c`, one per screen) holds the D3D
  viewport (`+0x0..+0x14`), the D3D device (`+0x1c`), the vertex buffer (`+0x24`) and its
  write cursor (`+0x28`), and a mirror of what was last sent to D3D: blend factors
  (`+0x60/+0x64`), blend enable (`+0x6f`), z enable and z write (`+0x68/+0x6e`), stage 0 colour
  and alpha operations and arguments, filters, addressing and bias (`+0x2c..+0x5c`), and two
  flags "the device is in 2D mode" (`+0x6c`) and "matrices are stale" (`+0x6d`).

Each setter returns early when the new value equals the engine's recorded value, then sets the
D3D state, then (when D3D returned success) calls the base to record it. A software
implementation needs none of this caching, but one consequence is observable (§11.1).

---

## 2. The `GERasterizer` interface

Every state setter takes the value and, last, the screen index (`SetCulling` takes no screen:
it is applied to every screen). The table gives each virtual slot (byte offset in the vtable,
which is how the game calls them), the arguments, and what the DX7 plug-ins send to D3D. Both
plug-ins behave identically for every row **[sure]** unless the row says otherwise.

### 2.1 State setters

| Off | Method | Arguments | D3D effect (render state = RS, texture stage state = TSS) |
| --- | --- | --- | --- |
| `0x94` | `SetAlphaTesting` | on/off | RS `ALPHATESTENABLE` = value |
| `0x98` | `SetAlphaTestingCompareState` | GE compare enum (§3.2) | RS `ALPHAFUNC` = mapped; see §11.1 for a filtering bug |
| `0x9c` | `SetAlphaTestingRefValue` | float 0..1 | RS `ALPHAREF` = value × 255, truncated (`_ftol`, checked in disassembly) |
| `0xa0` | `SetAmbientColor` | `GEColor` (r, g, b floats) | stores colour; RS `AMBIENT` = colour × ambient intensity, each channel × 255 rounded, alpha 0xff |
| `0xa4` | `SetAmbientIntensity` | float | stores intensity; RS `AMBIENT` recomputed as above |
| `0xa8` | `SetAntiAliasing` | 1 = on | RS `ANTIALIAS` = `SORTINDEPENDENT` (2) if 1, else `NONE` |
| `0xac` | `SetBlending` | source, destination (GE blend enum, §3.1) | RS `ALPHABLENDENABLE` = 0 only for the pair (one, zero), else 1; RS `SRCBLEND`, `DESTBLEND` = mapped |
| `0xb0` | `SetColorKeying` | 1 = on | RS `COLORKEYENABLE` |
| `0xb4` | `SetCulling` | 0 none, 1, 2 | RS `CULLMODE`: 1 → `CW`, 2 → `CCW`, anything else → `NONE`; applied to all screens |
| `0xb8` | `SetDebugColor` | colour | stored only (packed ARGB at `+0x78`); never reaches D3D |
| `0xbc` | `SetDisplayNoTextureMode` | bool | no effect (base does nothing) |
| `0xc0` | `SetDisplayOverdrawMode` | bool | no effect |
| `0xc4` | `SetDithering` | 1 = on | RS `DITHERENABLE` |
| `0xc8` | `SetDrawStyle` | 0, 1, 2 | RS `FILLMODE`: 0 → `SOLID`, 1 → `WIREFRAME`, 2 → `POINT` |
| `0xcc` | `SetFog` | 1 = on | RS `FOGENABLE` |
| `0xd0` | `SetFogColor` | colour | RS `FOGCOLOR` = channels × 255 truncated, alpha 0xff |
| `0xd4` | `SetFogRange` | start, end (floats) | RS `FOGSTART`, `FOGEND` (sent as float bits); base also stores 1/(end − start) |
| `0xd8` | `SetFogType` | enum | stored only; **no D3D state** (no `FOGTABLEMODE`, no change of `FOGVERTEXMODE`) |
| `0xdc` | `SetFogValue` | float | stored only (presumably a density); no D3D state |
| `0xe0` | `SetLighting` | 1 = on | RS `LIGHTING` |
| `0xe4` | `SetProjectionMode` | 0 orthographic, 1 perspective | not overridden: stored only, read by the plug-in when it builds the 3D projection (§9) |
| `0xe8` | `SetShading` | 1 = Gouraud | RS `SHADEMODE`: 1 → `GOURAUD`, else `FLAT` |
| `0xec` | `SetShadingColorSource` | 0 material, nonzero vertex | nonzero: material = diffuse (1,1,1,1), ambient (1,1,1,1), specular and emissive 0, power 0; RS `COLORVERTEX` = 1, `DIFFUSEMATERIALSOURCE` = `COLOR1`, `AMBIENTMATERIALSOURCE` = `COLOR1`. Zero: `COLORVERTEX` = 0, both sources = `MATERIAL` (material left as it is) |
| `0xf0` | `SetSpecular` | 1 = on | RS `SPECULARENABLE` |
| `0xf4` | `SetTexture` | `GETexture*` or null | §5 |
| `0xf8` | `SetViewport` | `GEViewport` | copies it into the screen block; D3D viewport = the view rectangle (integer pixels, floor), `dvMinZ`/`dvMaxZ` = the viewport's depth range (`GEViewport + 0x280/+0x284`); marks matrices stale |
| `0xfc` | `SetWaitForVSync` | bool | stored; used by `ShowScene` |
| `0x100` | `SetZBuffer` | bit mask (§3.3) | RS `ZENABLE` = 1 if any bit set; RS `ZWRITEENABLE` = bit 0 |
| `0x104` | `SetZCompare` | GE compare enum | RS `ZFUNC` = mapped |

Non-virtual engine functions complete the state: `SetWaterRippleEffect(speed, water amplitude,
shore amplitude)` stores three floats the plug-in reads in `TransformToCamera` (§8.4);
`SetScreenID`, `SetPolyAreaProfiling` are bookkeeping **[sure]**.

### 2.2 Lights

| Off | Method | D3D effect |
| --- | --- | --- |
| `0x8` | `AddLight(light, screen, out index)` | first free of 8 slots; `UpdateLight` then `LightEnable(index, TRUE)` |
| `0x110` | `UpdateLight(index, light, screen)` | `SetLight` with a `D3DLIGHT7` built from the `GELight`: type `DIRECTIONAL` if the light's directional flag (`+0x70`) is set, else `POINT`; diffuse = light `+0xc..+0x14` (colour already scaled by intensity **[likely]**), alpha 0; specular and ambient 0; position = `+0x18..+0x20`; direction = the negated vector at `+0x30..+0x38`; range `+0x58`; attenuation 0/1/2 = `+0x48..+0x50` |
| `0x90` | `RemoveLight(index, screen)` | `LightEnable(index, FALSE)`, frees the slot |
| `0x8c` | `RemoveAllLights(screen)` | `RemoveLight` for all 8 |
| `0x88` | `Light(terrain mesh, screen)` | software lighting of the terrain and water vertices (§8.3); no D3D state |

The slot table (`DAT_10016cec`, 8 entries) is global to the DLL, not per screen **[sure]**.

### 2.3 Frame, targets, resources

| Off | Method | D3D effect |
| --- | --- | --- |
| `0x0` / `0x4` | `ActivateScreen` / `ActivateRenderingSurface` | create surfaces and device; then force every state through its setter once (§4.1) and enter 3D mode |
| `0x10` | `BeginScene(target, screen)` | `SetRenderTarget` (if changed; also resets the D3D viewport to the whole target), `BeginScene` (retried while the device is busy) |
| `0x70` | `EndScene` | `EndScene` |
| `0x108` | `ShowScene` | profiling counters every 12 frames; full screen: `Flip` with the vsync flag; windowed: `Blt` of the back buffer to the window's client rectangle |
| `0x18` | `Clear(colour, rectangle)` | `Clear` of one rectangle, `D3DCLEAR_TARGET`, colour × 255 truncated, alpha 0xff |
| `0x1c` | `ClearZBuffer(z, rectangle)` | `Clear` of one rectangle, `D3DCLEAR_ZBUFFER` to the given depth |
| `0x14` | `CanDoCurrentState(texture)` | `SetTexture` then `ValidateDevice` |
| `0x28` / `0x2c` | `CreatePolygonArray` / `CreateVertexArray(kind, count)` | plain memory: kind 0 = 32-byte vertices without colour, kind 1 = 36-byte vertices with colour |
| `0x20` / `0x24` | `CreateMovie` | Bink playback (`DX7Movie`) |
| `0x74`..`0x84` | video memory, caps, `GetCanModulateTextureAlpha`, `GetDirtyRectangleSupport` | queries only; `GetCaps` always returns 0 |

### 2.4 Draw methods

| Off | Method | Primitive and transforms (details in §8) |
| --- | --- | --- |
| `0x34` | `Draw(polygon array, count, vertex array, vertex count, texture, screen, ortho)` | 3D mode, world = identity, clipping on; indexed triangle list |
| `0x38` | `Draw(GETerrainMesh&, screen, ortho)` | the terrain: per material, two indexed-free triangle lists (§8.2) |
| `0x3c` / `0x40` | `Draw(GEText*, …)` | GDI text onto a surface's DC (`ExtTextOutA`), optional one-pixel drop shadow (black or white by text brightness); bitmap fonts go through `GEFontBitmap::Draw` instead |
| `0x44` | `Draw(GERhombus*)` | 2D mode, untextured quad (two triangles, indices 0 1 2, 2 1 3) |
| `0x48` | `Draw(GEPoint*, count)` | 2D mode, point list |
| `0x4c` | `Draw(GEModel*, screen, LOD scale, ortho)` | 3D mode, `DrawModelHierarchy` (§8.1) |
| `0x50` | `Draw(GELine*, count)` | 2D mode, line list; both end points nudged by +0.001 pixel |
| `0x54` | `Draw(GEBitmap*)` | 2D mode, textured quad (same indices as the rhombus); UVs remapped into the texture's sub-rectangle when the texture is a sub-image (scale `+0x4c`, offset `+0x2c/+0x30`) |
| `0x58` | `Draw3DLine(points with distances, texture, start v, screen, ortho)` | world identity, line list, vertex colour red, `u` = 0 and `v` = running distance (texture scrolls along the path), material white, colour source material |
| `0x5c` | `DrawGridLines(mesh, tile pairs, texture, v, screen, ortho)` | line list along tile edges on the terrain surface, same vertex and material setup as `Draw3DLine` |
| `0x60` | `DrawSky(model, …)` | identical to `Draw(GEModel*)` |
| `0x64` | `DrawTerrainGrid` | the scenario editor's grid (T): red line pairs per visible tile |
| `0x68` | `DrawTerrainHighlight(mesh, tile rectangle, screen, ortho, colour, alpha)` | untextured triangle list, two triangles per tile, one ARGB for all (alpha × 255 in the top byte) |
| `0x6c` | `DrawWater(mesh, screen, ortho)` | the water surface, per water material (§8.2) |
| `0x10c` | `TransformToCamera(mesh, viewport, dt, …)` | CPU transform of visible terrain and water vertices into camera space, wave animation, clip outcodes (§8.4) |

---

## 3. Enumerations and how they map

### 3.1 Blend factors **[sure]**

The GE enum is D3D's minus one: 0 zero, 1 one, 2 source colour, 3 inverse source colour,
4 source alpha, 5 inverse source alpha, 6 destination alpha, 7 inverse destination alpha,
8 destination colour, 9 inverse destination colour, 10 source alpha saturate, 11 both source
alpha, 12 both inverse source alpha. The game uses only three pairs:

| Pair | Meaning | Used by |
| --- | --- | --- |
| (1, 0) | opaque, blending disabled | sky, terrain grid and lines, rhombus bars, overlays at the end of a pass |
| (4, 5) | standard alpha: `src·a + dst·(1 − a)` | terrain layers, water, shadows, units, most effects, UI |
| (1, 1) | additive | fire, explosions, lightning, projectiles, tracers, plasma; translucent units on cards that cannot modulate texture alpha |

### 3.2 Compare functions **[sure]**

Shared by `SetZCompare` and `SetAlphaTestingCompareState`: 0 never, 1 less, 2 less-or-equal,
3 equal, 4 not-equal, 5 greater-or-equal, 6 greater, 7 always (note the GE order differs from
D3D's between 2 and 6). The game uses z 1 (less) and 2 (less-or-equal), and alpha 6 (greater).

### 3.3 Z-buffer modes **[sure]**

`SetZBuffer` takes bits: bit 0 = write, bit 1 = test. Values used: 0 off, 2 test without
writing, 3 test and write. (1 would enable the buffer with writes, which in D3D also tests.)

### 3.4 Others

Culling 0 none, 1 clockwise, 2 counter-clockwise (D3D removes triangles whose screen winding
matches). Draw style 0 solid. Shading 1 Gouraud. Projection mode 0 orthographic,
1 perspective **[sure]**.

---

## 4. Fixed and default state

### 4.1 Set once when a screen is activated **[sure]**

`ActivateTheScreen` (both DLLs) sets, and nothing later changes:

- `SPECULARENABLE` 0, `EXTENTS` 0, `CLIPPING` 0 (the draw calls turn it on as needed),
  `NORMALIZENORMALS` 1, `LOCALVIEWER` 0, `FOGVERTEXMODE` `LINEAR`,
  `SPECULARMATERIALSOURCE` and `EMISSIVEMATERIALSOURCE` `MATERIAL`.
- Stage 0 `TEXCOORDINDEX` 0.
- `FOGTABLEMODE` is never set, so it stays at D3D's default (`NONE`): fog is **vertex fog,
  linear, by depth** (`RANGEFOGENABLE` is never set either) **[sure]**.

`ActivateScreen` then pushes every logical state through its setter: alpha test off, compare
"never", reference 0, antialiasing off, blend (one, zero), colour key off, culling none,
dithering off, solid, fog off, lighting off, perspective, Gouraud, colour source vertex,
specular off, z-buffer off, z compare "never"; and enters 3D mode.

### 4.2 The game's global setup **[sure]**

`Empire_Earth_cpp_0053529d` (after activating the rasterizer) sets: fog off with colour black
and type 0, ambient white at intensity 0, colour keying on, culling clockwise, lighting on,
Gouraud, specular off, z-buffer off, z compare less-or-equal, dithering on, antialiasing from
the options (`DAT_00919468`), alpha test on with compare *greater* and reference 0, vsync from
the options. With reference 0 and "greater", alpha test discards exactly the texels whose
alpha is 0. The passes in §10 change the rest per draw.

---

## 5. Textures and the texture stage **[sure]**

Only stage 0 is ever used; every `SetTexture` with a texture also sets stage 1's texture to
null and its colour and alpha operations to `DISABLE`. `SetTexture(null)` disables stage 0's
colour and alpha operations, so primitives take the interpolated vertex colour.

The stage state comes from the `GETexture` (one record per frame of an animated texture;
`GETexture::SetStage*` write all frames). `SetTexture` sends only what differs from the
device mirror:

| `GETexture` field | Values | TSS |
| --- | --- | --- |
| `+0x10` colour mode | 0 diffuse only (`SELECTARG2`, arg2 = diffuse); 1 texture only (`SELECTARG1`, arg1 = texture); 2 `MODULATE` texture × diffuse; 3 `MODULATE` texture × current | `COLOROP`, `COLORARG1`, `COLORARG2` |
| `+0x14` alpha mode | same four modes for alpha | `ALPHAOP`, `ALPHAARG1`, `ALPHAARG2` |
| `+0x18` addressing | 0 clamp, 1 mirror, 2 wrap (one state for u and v) | `ADDRESS` |
| `+0x1c` minification | 0 point, 1 linear, 2 anisotropic | `MINFILTER` |
| `+0x20` magnification | 0 point, 1 linear, 2 flat cubic | `MAGFILTER` |
| `+0x24` mip filter | 0 none, 1 point, 2 linear | `MIPFILTER` |
| `+0x28` mip bias | float | `MIPMAPLODBIAS` |

Engine defaults (`GETexture::GETexture` 100447ec): colour mode 1, alpha mode 1,
clamp, point, point, mip point, bias 0 **[sure]**. What the game sets, by count of call sites:
colour and alpha mode 2 (modulate) 19 times each, min and mag linear 18, mip point 14 or none
8, wrap 14 or clamp 11, bias −1.0 (11 sites) or −0.75 (4 sites, and the engine's own default
for some textures) **[sure for the counts; which texture gets which is not tabulated]**. So
the common game texture is: modulate with the vertex/lit colour in both colour and alpha,
bilinear, nearest mip level, sharpened by a negative bias.

The port's rasterizer (`render::raster`) does nearest-level mipmapping per triangle: with mipmapping on (`State::mip`), the level is `floor(½ log₂(texel area / pixel area))` plus the bias (`State::mip_bias`), clamped to the texture's levels (`Texture::levels`). Direct3D chooses per pixel; per triangle is a stand-in **[simplified]**. With the "Trilinear Filter" option (`DAT_00919459`, on by default; `SetStageMipFilterMode` 2 for every texture through `GETextureManager::UpdateMIPFilterMode`) the two levels around `½ log₂(t / p) + bias` are blended (`State::mip_linear`, set for a whole frame by `List::blend_levels`), the fraction as `2(r − 1) / (r + 2)` for the `r` texels a pixel left after quartering, which is `½ log₂ r` within 0.008 and the same on every backend; the clouds' texture, whose mip filter is otherwise none, is mipmapped then. A graphic's own bias (`texture_mipmap_bias`, `+0x2f8`: −1, −0.5 or 0) is added to its units' and buildings' (`LoadTextureWithStageModes` 004d2ed8, `view::model::sharpened`; in the user's data 719 graphics have −1, 58 −0.5, one −0.75 and 80 none), a part of a level moving where the levels change as Direct3D's does, to a quarter of a level (`raster::bias_share`); an effect's models have one level and take none. Terrain textures load every level their `.sst` holds and draw with mipmapping on and a bias of −1; model textures load theirs too and draw with mipmapping and their graphic's bias. The interface does not use levels.

Colour keying is enabled globally (§4.2); it matters only for surfaces that carry a DirectDraw
colour key (`DX7Surface` transparency colour) **[likely: the `.sst` textures carry alpha]**.

---

## 6. Lighting and materials **[sure unless marked]**

- D3D lighting is per vertex (Gouraud), with up to 8 lights. The game uses at most one
  directional light (the sun, `DAT_008d29f8`) plus the global ambient.
- Material: models get one `D3DMATERIAL7` per material group: diffuse = ambient = the
  material's colour (`GEMaterial + 0x18..+0x20`), diffuse alpha = model opacity
  (`GEModel + 0x12c`) × material alpha (`+0x44`), specular and emissive black, power 0. With
  colour source "material" this colour is what lighting multiplies; with colour source
  "vertex", the vertex colour replaces both diffuse and ambient and the material is white.
- Vertices from 32-byte arrays get diffuse white (0xffffffff); 36-byte arrays carry their own.
- Normals are renormalized by D3D (`NORMALIZENORMALS`), so scaled models light correctly.
- Specular is off everywhere; no emissive.

The resulting colour for lit geometry is D3D's: `ambient_global × mat_ambient +
Σ max(0, N·L) × light_diffuse × mat_diffuse`, clamped to 1, alpha = `mat_diffuse.a` (or the
vertex alpha with colour source vertex). The texture then modulates it (§5).

The port does this in the rasterizer (`render::raster::Lighting`, a field of the draw's
`State`): each vertex's normal goes through the draw's world-and-view matrix and is
renormalized, the light's direction is given in that same camera space (dot products survive
the view's rotation and the y/z swap alike), and the lit colour is interpolated across the
triangle (Gouraud) before texturing and fog. A zero normal gets the ambient alone **[likely:
Direct3D renormalizing a zero vector is undefined; the terrain's zero normals are drawn unlit
anyway]**. `view::model` lights every model so, with a white material, or the owner's colour
for "player color" materials (§8.1.1); its ambient and sun, once the terrain's guesses, are
replaced by the original's values below, and so is the sun's direction.

The game's lighting presets (all scale by a global brightness `DAT_008a7f68`, presumably the
gamma or brightness option **[guess]**):

| Function | Lighting | Ambient | Sun |
| --- | --- | --- | --- |
| `FUN_00504881` | off | intensity 0 | none |
| `FUN_0050496b` | on | white × brightness | none |
| `FUN_005048bf`, `FUN_00504915` | on | fixed colours `DAT_0091257c`, `DAT_00912594` × brightness | none (sky and clouds) |
| `FUN_00504a81` (buildings and objects list) | on | if the "sun" option `DAT_00919462` is off: `DAT_0091257c` × 0.6; else `DAT_00912564` × 0.6 × brightness × k, plus the sun with direction scaled so its vertical part is ×10 | optional |
| `FUN_00504ba4` (units list) | on | `DAT_00912564` × brightness × k | the sun, `DAT_008d2a70` direction, `DAT_00912570` colour **[sure that it is directional; values are runtime data]** |
| `FUN_00504c8b` / `FUN_00504d17` (per object) | — | restore normal, or the same at half intensity (sun and ambient × 0.5) for objects flagged `+0x145`/`+0x38` | — |

**Unit Lighting off [sure].** `FUN_00504ba4`
with `DAT_00919462` clear sets no sun and the ambient `0091257c`, which `PrepareRenderFrame_0050130d`
makes (part-024 ~3555) as the units' ambient plus, for each of three directions whose dot with
the sun's light direction `008d2a70` is positive, the sun's colour times its intensity times
`0082c354` (a third) times the dot, then `GEColor::Normalize`. The three directions are set by the
static initializer at 00500379 (`Empire Earth.exe` file offset `0xffc90`) from `DAT_00827b3c`
(-1.0): (0, 0, v), (1, 1, v) and (v, v, v), normalised. The port: `Sun::unlit_at`.

**The run-time values [sure unless marked].** An undecompiled static initializer (00500379,
read from the user's `Empire Earth.exe`) fills the tables `FUN_00509219` interpolates at time of
day × 16: the ambient colour `008d2b98` = (0.663, 0.784, 1.0); the sun's colour `008d2ba8` (17
keys): (1, 0.4, 0) at 0, 8 and 16, white for 1 to 7, (0.775, 0.475, 0.5) at 9 and 15, (0.549,
0.549, 1) for 10 to 14; the sun's intensity `008d2b4c`: 1 for 0 to 8 and 16, 0 at 9 and 15, 0.9
for 10 to 14; the terrain's ambient intensity `008d2b08`: 0.5 for 0 to 8 and 16, 0.7 at 9 and 15,
0.3 for 10 to 14; the units' ambient intensity `008d2ac4`: 0.7 at 0, 0.6 for 1 to 8 and 11 to
14, 0.7 at 9, 10, 15 and 16. So at 0.35 the units get ambient (0.663, 0.784, 1.0) × 0.6 and a white
sun at 1 (`SetLightingPresetUnits_00504ba4`, sun option `DAT_00919462` on, its default: the options' constructor 0052779d sets `+0x5b6`
from the base `00918eac` to 1),
and the terrain (`FUN_005049d6`) the ambient × 0.5 and the white sun at 1, clamped per channel by
`GEColor::Normalize`. The sun's direction is copied from `00918c8c` (day, time outside 0.5625 to
0.9375) or `00918c80` (night). Those are the world's `+0x98c` and `+0x980` (the world is the
static object at `00918300`), which `EEWorld::SetSunAngle` (00531292) writes through `this`
whenever the time changes **[sure]**: the day's light travels along (-1, 0, 0) turned about y by
the time times 2π (`00828018`), the night's along its opposite, and both are then turned about x
by 0.2π (`0082c844`) and about z by π/4 (`0082b668`), through the engine's `GEOrientation`
(`lle` 100472d3). So the light swings round with the day: at the start's 0.35 it comes from
(-0.079, -0.752, 0.655). The port: `view::day::sun_travel`, which
`view::model::Sun::{units_at, terrain_at, unlit_at}` turn toward the light;
`Sun::{UNITS, TERRAIN}` hold the start's.

**The tables in full and where they are mixed [sure].** `PrepareRenderFrame_0050130d` mixes them
each frame the time has changed (`009125b4` holds the last), as `FUN_00509219` mixes the sky's:
the key `⌊16 t⌋` times `1 − f` plus the next (at most key 16) times `f`, in x87 precision, stored
single: the sun's colour into `00912558` (copied to `00912570`), its intensity into `009125a4`
(`009125ac`), the terrain's ambient intensity into `009125a8`, the units' into `009125a0`. The
units' ambient colour `00912564` and the terrain's `0091254c` are `008d2b98` unchanged; each
pass scales them by its intensity (`FUN_005049d6`, `SetLightingPresetUnits_00504ba4`), and the
sun's colour by the sun's intensity. The sky's and the clouds' fixed ambient (`0091257c`,
`00912594`, half of it at `00912588`) is the units' ambient plus the sun's colour times its
intensity times `0082c354` times each of three fixed directions' cosine with the sun's, where
positive (`008d2aa0`, `008d2aac`, `008d2ab8`). The port (`view::day`, `Sun::units_at`,
`Sun::terrain_at`) mixes the four tables in `f64` and stores `f32`, so the start's 0.35 (keys 5
and 6, both day) gives the constants exactly; the units are lit by `Sun::units_at` at the
start's time, and the terrain keeps `Sun::TERRAIN`, its light computed once (the original
relights the terrain when the time changes). The world's clock has fed the view since
2026-11-28 (`view::scene::Camera::time_of_day`, from `game::world::World::sun`).

The half-intensity flag is for what stands out of sight (`view::model::Sun::halved`,
`crates/app/src/scene.rs` `units_suns`).

---

## 7. Fog **[sure]**

- Mode: D3D vertex fog, linear, distance = camera-space depth; `FOGSTART`/`FOGEND` from
  `SetFogRange`. `SetFogType` and `SetFogValue` never reach D3D, so exponential fog is never
  used.
- World fog (`FUN_005047b2`, called before terrain, water, shadows and units): on only in the
  perspective view (`DAT_00919461` = 0; the orthographic top view has no fog). Colour =
  `DAT_008d2a80..88` × brightness. Range: end = `_DAT_009196e0`, start = end − (4 ×
  `_DAT_009193c0` + 4) (`0082c304` and `0082c308` are both 4). Fog type 1 is recorded but has no
  effect.
- The range's terms **[sure unless marked]**: `009196e0` and `009196d4` are the rear (`+0x270`)
  and front (`+0x264`) planes of the game's viewport, a `GEViewport` at `00919470` that the
  frame setup in `FUN_0050130d` copies the camera into; so the fog ends at the rear plane, 35 in
  normal play (§9.4). `009193c0` is the option Zoom Lock (`notes/options.md` 2): no instruction in
  the user's `Empire Earth.exe` names it except this read (a byte search for the address finds one
  `fld`), but the options' loader 00527b5a writes it through its `this`, `00918ea8`, at `+0x518`,
  next to ZoomStyle at `+0x51c`, which 0058e26b reads as `009193c4`. Its default is 1.0 (0052779d),
  so the fog covers the last 8 units before the rear plane **[sure: read in the machine code, and
  seen in a picture]**. The loader runs in WinMain before the engine starts (00535e86) and takes a
  number in the registry as signed hundredths (005299a0), so a person's own value moves where the
  fog starts; no control of the game sets it. The picture is of Waterloo at the farthest zoom under
  NeoEE, whose rear plane is 50: its black top right corner carries a haze of (30, 38, 42) at line 24
  that is gone by line 60. The port at the same zoom draws (25, 32, 35) there, gone by line 60, and
  drew none with a depth of 4, as it did until 2026-12-25 (`view::scene::fog_depth`). A second one of
  NeoEE's, past the map's far edge, fades alike, and a test holds the port to it row by row
  (`skirt::tests::past_the_far_edge_is_black_as_neoees_picture_shows`).
- The colour **[sure]**: a static initializer (`005002a9`) sets it white, and `FUN_00509219`
  rewrites it whenever the time of day changes, interpolating a table of 17 keys `1/16` of a day
  apart at `00912910` (written by `LoadSkyAndAreaEffectAssets_0050750a`) at `time × 16`
  (`0082c358`), the next key clamped to 16. The time is the world's sun position
  (`EEWorld + 0xb74`, `DAT_00918e74`; 0.35 at start, `008254d4`; `notes/sound.md`). The keys:
  0, 8 and 16 red (0.773, 0.255, 0.051); 1 to 7 pale blue (0.698, 0.894, 0.984); 9 and 15
  (0.047, 0.22, 0.373); 10 to 14 night (0.023, 0.11, 0.185). So a game starts with fog of pale
  blue. The brightness `008a7f68` is 1.0 in the file's `.data` **[sure]**; only the
  triggers' fades change it (00504442 up, 0050448b down: `crates/app/src/presentation.rs`
  `Presentation::fade`).
- The factor is each pixel's own, from its depth, clamped there **[sure for NeoEE, by its picture; the
  original on a card of its day may have differed]**. Direct3D's own words for vertex fog would clamp
  it at each vertex and interpolate, and the port did so from 2026-12-21 to 2026-12-25. The two differ
  only on long triangles: the black skirt past the map's edge (8.2). There NeoEE's picture is black
  from the edge at row 126 up to row 75, then takes on blue at an even 1.2 of 255 a row, to 47 at row
  33. By each pixel's depth and 8 units the port gives 39 there with the same slope (its test's
  ground is at sea level); with the factor clamped at the corners the haze would begin at the edge
  and rise half as fast, and 4, 6 or 7 units give 0, 0 and 9.
- The port (`view::scene::Camera::fog`, `horizon_colour`) fogs the terrain, the water, the
  models and blended particles in the perspective view over 27 to 35, in the horizon's colour at
  0.35 (the port has no sun yet), and folds the fog into additive particles' colour as
  `FUN_004f8dd9` does (§10.9).
- Fog as a tint **[sure for the mechanism, likely for the purpose]**: units flagged `+0x146`
  are drawn with their own fog colour (`unit + 0x4c`) and a fog range 500 units wide placed
  relative to the unit's own camera depth d: start = d − 500 × t, end = start + 500, with t =
  `unit + 0x10c`. At t = 1 the model is entirely fog colour, at t = 0 it is untouched, and in
  between it is tinted by t: a flash whose strength is t (for example a hit or selection
  flash). The previous fog state is restored after.
- Effects save the current fog flag, draw, and restore it; the UI turns fog off.
- Whether the D3D 7 runtime applies `FOGVERTEXMODE` while `LIGHTING` is off (the
  terrain and water passes draw with lighting off). If it does not, terrain and water were
  unfogged and only lit models were. It does **[sure for NeoEE]**: the skirt in the
  second picture above is drawn with lighting off, and is fogged.

---

## 8. Geometry submission

### 8.1 Vertex format and buffer **[sure]**

One flexible vertex format everywhere: FVF `0x152` = position (3 floats) + normal (3 floats)
+ diffuse (ARGB dword) + one texture coordinate pair, 36 bytes (`D3DVERTEX_STD_COLOR`). There
are no pre-transformed (`XYZRHW`) vertices: even 2D drawing goes through the transform
pipeline (§9.3). All geometry is copied into a single dynamic vertex buffer of 2,442
vertices per screen, used as a ring: a lock appends with no-overwrite and wraps with discard
when the request does not fit. Draws are `DrawPrimitiveVB` (lists, strips are never used) or
`DrawIndexedPrimitiveVB` with 16-bit indices from the caller (model triangle lists, the
two-triangle quad of bitmaps and rhombi). Primitive types used: triangle list, line list,
point list.

Models (`DrawModelHierarchy` 100042d3):

- Chooses a level of detail from the model's projected size: with view height H, the model's
  pixel size P (`GERasterizer::GetPixelSize`) and the caller's LOD scale s,
  f = min(1, (800 / H) × P / s), index = round((1 − f) × LOD count), clamped to the last.
  Orthographic draws always use LOD 0.
  **What it comes to [sure].** The 800 is `DX7HRDisplay.dll`'s `10010600`, `H` the viewport's
  `+0x18` less `+0x14`. Only the root model chooses: a child (the transformation stack not
  empty) draws level 0. The scale `s` is the object draw's (`FUN_0050b4ac`): the graphic's
  `level_of_detail_scale` (`+0x2fc`) at model detail 0 (`DAT_00919418`), half of it at 1, and
  1.0 at 2, the default ("Best", `crates/app` `graphics_quality`). At 1.0, f falls below 1 only
  for a model under 0.75 pixels across at 600 rows: at the default detail every model the
  player can see is drawn at level 0. The lower details are ported (2026-11-28): the unit
  draws take `view::model::level_of_detail` (`scene::shown_units`, the root's sphere through
  `Projector::pixel_size`, the scale `lod_scale`), in the software draw and in the retained
  meshes (the mesh key holds the level) the OpenGL and Metal paths record.
- Visibility: `IsPerspectiveModelVisible` or `IsOrthographicModelVisible`; invisible models
  are skipped; models entirely inside the frustum are drawn with `CLIPPING` off, others with
  it on (an optimisation; the image is the same).
- World matrix = the model's transform composed with the engine's transform stack (parents
  first); then for each material group with triangles at that LOD: `SetTexture`,
  `SetMaterial` (§6), copy its vertices, and one indexed triangle list.
- Animation: when the model's fractional frame (`+0x130`) is nonzero, positions and normals
  are linearly interpolated between the current (`+0x134`) and next (`+0x138`) frames on the
  CPU; colour and UVs come from the current frame.
- Then sub-models, recursively (the hierarchy).

### 8.1.1 Model animation, facing, scale and player colour

How a unit's state becomes the model state that `DrawModelHierarchy` reads. The unit side is
the game's per-object render record, filled once per drawn object by `FUN_00502622` and drawn
by `FUN_0050b4ac` (called from the unit and object lists, §10.4). Unit offsets are bytes from
the `EEComplexUnit` (`notes/units.md` 1.4); graphic offsets are the loaded `dbgraphics` object
(`schemas/dbgraphics.graphic.tsv`, loader `FUN_004d1f6a`, models and textures `FUN_004d29bc`).

**The per-frame `f32` in a `.cem` is the frame's bounding radius [sure].** `LoadFrameChunk`
(1002e67b) reads it into the model's per-frame array at `GEModel + 0x124`, which the exported
`GEModel::GetBoundingRadius(frame)` (10004ff1) returns and `GetGraphicsBoundingRadius`
returns for the current frame. `SetGraphicsCurrentFrame` copies it alongside the frame's
bounding box, and `RemoveModelScale` multiplies it by the largest axis scale it strips, which
only makes sense for a radius. Consumers: `GERasterizer::GetPixelSize` (1003531d) projects a
sphere of frame 0's radius × the caller's scale around the model's centre point (`+0xc8`,
from `LoadMiscellaneousChunk`) to get the pixel size that chooses the level of detail (§8.1),
and the visibility tests. So the value varies by frame wherever the mesh moves (a pecking
chicken) and is constant for rigid models; it is not a time, and nothing in the draw uses it
for timing.

**Animation timing is simulation state, stepped per tick [sure].** (The rules in full, with what
the simulation ports, are in `notes/animation.md`.) A unit holds the
animation index (`+0x260`), current frame (`+0x178`), next frame (`+0x308`), the milliseconds
accumulated into the current frame (`+0x2fc`), a fraction (`+0x23c`) and a hold flag
(`+0x337`). `FUN_005efd6d(index, frame, hold)` starts an animation: it ignores a restart of 13
or of 2 while already playing, switches the unit's model to the animation's model
(`GEPhysicalModel::SetModel(graphic + 0x234 + 4·index)`), sets the frame to the requested one
or the animation's start frame, clears the accumulator, sets the hold flag, and plays the
animation's frame sound if the start frame is a sound frame. The step is
`EEUnitClass::virtual_47` (0062462b), called from each unit class's `UpdateUnit`, so it runs in
the simulation tick and advances by the tick's elapsed game milliseconds
(`DAT_00919774 + 0xa4`):

- Each animation has its own start and end frame, milliseconds per frame, looping flag, loop
  delay, two sound frames and a speed-scaled flag (all from the graphic's 716-byte block,
  copied to graphic `+0x350`, `+0x388`, `+0x3c0`, `+0x4c1`, `+0x318`, `+0x3f8`/`+0x430`,
  `+0x4b0`). There is no global frames-per-second: the rate is per graphic and animation
  (a Paleolithic citizen walks at 44 ms per frame, idles at 100 to 125 ms).
- Speed-scaled animations divide the frame time by the unit's current speed over its maximum
  (and the turn rate over its maximum, whichever is larger, floored at 0.5), so a walk keeps
  pace with movement.
- frames advanced = accumulated ms ÷ frame time; the remainder stays in `+0x2fc`. Looping
  animations wrap from end to start; when a wrap happens and the loop delay is nonzero, the
  animation holds at its start frame (hold flag) until the delay has passed. The idle pair
  7 and 8 re-pick between themselves after each delay with a synchronized `URandom` draw.
  Non-looping animations stop at the end frame, set the hold flag and stop their sound.
- The fraction written to `+0x23c` is remainder ÷ frame time, and the next frame `+0x308` is
  current + 1, the start frame after a looping end, or the end frame held.
- "Skip alternate frames" (graphic `+0x4cf`, for animations longer than 4 frames) steps two
  frames at a time **[sure]**. The loader `LoadGraphicModels_004d29bc` loads the model with a
  frame map (`std::map<ulong, long>`): every odd frame from the animation's start takes the
  frame before it, but when the count is even the end is kept and the frame before it takes
  the end; `GEModel::AllocateInternalData` (10030d54) points a mapped frame's vertex buffer
  and tag points at the other frame's, while its radius, transformation and box stay its own
  (`game::model_skips`, `model::skip_frames`; the engine keeps one model per file, so a file
  loads with its first graphic's map). The step (`0062462b`, 00624909 on) goes two frames on
  from an even frame, halves the fraction (but on the end of an odd count) and adds 0.5 on odd
  offsets, so the blend runs between the even frames (`World::animation_tween`). The odd
  frames' tag points and vertices are what the simulation's weapon mounts and hit tests read
  at the unit's frame, so the map reaches the checksum.
- **When a file gets its map (read 2026-12-14) [sure for the callers, open for the order].**
  `GEModelManager::LoadModel` keeps one model per file, so a file shared by graphics with
  different maps holds the map of whichever graphic loaded it first, until every graphic using
  it is released (`ReleaseUnitGraphicsMedia_004d343b` on the last reference) and it is read
  again. The first load of a unit graphic comes from the simulation's media references:
  `CreatePlayers_0052da13` (and its siblings 0052e329, 0052f327) references seven classes for a
  person (0x136, 0x132, 0x133, 0x168, 0x2cd, 0x20, 0x1e0); `EEPlayer::LoadMediaForOwnedUnitClasses`
  (00558c38) loads every class a player owns, by object type 0 to 0x2ff; a unit made
  (`EEUnit::RequestClassMedia_00616bf5` from `SetFoundationState`) references its class, either
  at once (`EEPlayer::AddClassMediaReference_00558cb6` → `UnitClassAddMediaReference_00627d0f`)
  or by a message to the loading thread (`FUN_004ceebe`, `EESELoadThread::Handle408` 00562afb);
  a class given a new graphic (`EEUnitClass::SetGraphic_00627fed`, an epoch's upgrade) loads it
  while referenced; `EETechTreeEpoch::AcquireAssets` (005bdae1) preloads an epoch's; and the
  references drop with the units (`EEPlayer::ReleaseClassMediaReference_0055c0a2`). But the
  draw loads too: `FillRenderRecord_00502622` and `FillObjectRenderRecord_005035ad` call the
  loader for a foundation's construction graphic, and the effects load theirs as they are made.
  So the order follows the simulation, except for the loading thread's timing and the draw,
  which differ between machines; the original can therefore in principle hold different maps
  on two peers. The port loads every graphic once in table order instead (`model_files::file_skips`)
  **[port]**. The order matters for 9 files only (graphics in table order, the first the
  port's): `men_bazooka_10` (Bazooka Inf. 40, Stinger Soldier 287, Grenade Launcher 851),
  `men_citizenone_10` (Citizen Atomic 56, Wealthy Citizen - Atomic 543, Fanatic 689),
  `men_citizenthree_10` (the same three), `men_hauptmanndurer_10` (649, 650, Russian Spy 838),
  `men_javelin_03` (Javelin 284, Pilum 285), `men_priest_07` (Priest09 149, Priest07 248),
  `men_renncav_07` (Royal Cuirassier Sword 86, Imperial Cuirassier Sword 395), `men_scout_03`
  (Cataphract 160, Horseman 264) and `men_shortsword_04` (Long Sword 203, ShortSword 265). In
  each, 5 to 20 frames show other vertices and other `attack` and `impact` points under the two
  maps, and in `men_bazooka_10`, `men_citizenthree_10` and `men_javelin_03` other
  `weapon_mount_00` points: a projectile's start and a hit test there differ with the order.
  Following the original exactly would mean modelling the media references and the loads in
  the simulation's order (the draw's and the thread's aside), with each file's map able to
  change when it is released and read again.
- **Who loads the nine first, by start (read 2026-12-14) [sure for the paths, likely for the
  scenario load's order].** All nine are soldiers' and citizens' models, so of the sources
  above reach them: a class's first unit, a class with units given a new graphic, and
  `CreatePlayers`' seven references, the construction objects (0x132, 0x133, 0x136, 0x168,
  0x2cd) and the citizen and female citizen (0x20, 0x1e0), which keep every player's
  citizens referenced from the player's creation, so their next graphic (Atomic, 56, which
  shares `men_citizenone_10` and `men_citizenthree_10` with the Fanatic) loads as the epoch
  gives it whether or not the player has citizens (`World::replace_graphic`); their first
  graphic loads with the player, after its units and its tree's start
  (`World::reference_citizens`). The epoch preload takes only families 3
  and 22 (`FUN_005bf041`, class `+0x4c4`), the buildings; the draw's loads are a
  foundation's construction graphic; and the loading thread is asked only for a unit made
  as a foundation (`EEComplexUnit::SetFoundationState_005ed737` passes its flag to
  `EEUnit::RequestClassMedia_00616bf5`, which posts 0x404 then and loads at once
  otherwise). A soldier or citizen is never a foundation, so its class's graphic loads on
  the simulation's thread the moment the class's first unit is set up
  (`UnitClassAddMediaReference_00627d0f`, mask 0x7f, the graphic `+0x68`), and
  `EEPlayer::LoadMediaForOwnedUnitClasses` (00558c38, from the loading thread's
  `Handle406`) finds those graphics loaded already. So in a scenario start, a random-map
  start and a saved game alike the first load follows the order the units are made: the
  file's units in order, the generator's start units, a save's units as they are restored;
  then units made in play, and a technology that gives a class with units a graphic
  (Atomic citizens, 56). The world records it (`models::Table::record_load` from
  `World::spawn_as` and `World::replace_graphic`, saved as `loaded_variants`), and the
  shared files' reads take the recorded variant (`Table::resolve`).
- **When such a file is freed (read 2026-12-14, corrected the same day) [sure].** The
  reference is a count (`class+0x154`): `UnitClassAddMediaReference` (00627d0f) adds one and
  loads the media at the first, `UnitClassReleaseMediaReference` (00628285) takes one off and
  releases them at the last. Every complex unit takes one as it is set up (`SetFoundationState`
  005ed737 → `RequestClassMedia` 00616bf5) and gives it back as it is deleted:
  `DeleteQueuedUnits` (0055f947) calls the unit's slot 1 (`EEComplexUnit::Invalidate` 005e91c3),
  which calls `EEUnit::RemoveFromWorld` (0061637d) unconditionally (005e93c3), which calls
  `EEPlayer::ReleaseClassMediaReference` (0055c0a2), or posts 0x409 to the loading thread for a
  unit made as a foundation (its `+0x345`). So a player's class holds its reference while a
  unit of it is not yet deleted (dead ones with bodies included), and the seven classes
  `CreatePlayers` references hold one for good; the tick's deletions of a class's last unit
  release its graphic, as does the old unit of a rebuild (`ReplaceUnitWithClass_0062f192`, an
  owner change), deleted at the tick's end after its new unit took the new class's reference.
  The other callers of 0055c0a2 are a player replaced (0052da13), the tech tree reloaded
  (0055a781), a building's work (below), an owner change's bracket around its rebuild (00638670), ghosts, the calamities'
  own resources, the editor and the shutdown. A graphic is released also when a class holding a
  reference is given another (`SetGraphic_00627fed` calls `ReleaseUnitGraphicsMedia_004d343b`
  on the old one), and its models go on its last load; `GEModel::Dereference` (10031758) then
  removes a model no graphic holds from the manager, and the next load reads the file again
  with its own map. The port keeps a bit per player's class (`World::media_references`, saved)
  and derives the rest (`crate::media_references`): a unit made or rebuilt references its
  class, every player's citizens are referenced as above, the tick's deletions clear the bit
  of each class no unit not yet deleted holds (`World::release_unheld`, all but the seven), and
  a referenced class given a new graphic releases the old one, each freeing every shared file
  no shown graphic holds (`models::Table::release`). The view loads the same variants of every
  model copy of these files and draws the one the world recorded
  (`app::scene::Units::shared_shown`, fed each frame by `follow_loads`). The
  releases of a replaced player (0052da13) change no file's map, so the port makes none: the
  copy's units are made, and hold their graphics, before the old ones are deleted; a graphic
  the tree gave goes with the old player, but then another graphic holds the file, or the same
  graphic reads it again as the copy's tree starts, in the order the old one's gave them. The
  tech tree is reloaded (0055a781) by the editor's player screen alone. Simple units take no
  reference in the original but do in the port, harmlessly, since no shared file is theirs.
- **What a building makes holds its media too (read and probed 2026-12-23) [sure].**
  `SetCurrentProduction` (005f077c) posts 0x40a to the loading thread for the tech it starts
  and 0x40b for the one it ends (`EEDataPreLoading::HandleMessage` 004cea02 → 004ceb47), and
  a loaded building with work under way posts 0x40a again (005e6024). The node's
  `AcquireAssets` (005bf168) takes a reference on the class the tech makes, on the class each
  kind 19 effect of its research event converts units into, and loads the graphic of each
  kind 6 effect; an epoch's (005bdae1) also takes its nodes' classes of families 3 and 22.
  `ReleaseAssets` (005bf592, 005bdf28) gives them back. So a soldier's graphic loads as his
  training starts, and a class's last unit deleted while another trains leaves it loaded.
  Probed at 00627d0f in party game 8001: 165 references in 12,000 ticks came from 005bf180,
  four of them the class's first (classes 0x14 and 0xaa). Ported:
  `World::load_production`, at each tick's deletions.

The render record copies current frame, next frame and fraction (`+0x12c`, `+0x130`,
`+0x104`); the draw passes them to `GEModel::SetGraphicsCurrentFrame`,
`SetGraphicsNextFrame` and `SetFractionalFramePosition` (all recursive over children), with
the fraction forced to 0 unless the smooth-animation option `DAT_0091944f` is on. The fraction
is therefore as of the last tick, not the moment of drawing **[likely]**. Objects that are not
complex units (buildings, trees, plain `EEUnit`) are drawn at frame 0, animation 0.

**Which animation [likely for the names, sure for the call sites].** The 14 indexes, from
the code that starts each and from the frame ranges in the data (AA Gun 88: 0 is frames 2 to 8
once, 4 is 9 to 20 once, 5 holds 20; Paleolithic citizen: 13 loops 0 to 15 at 44 ms, 7 and 8
loop 16 to 30 with 13 s and 7 s delays, 4 is 42 to 58 once, 5 holds 58):

| Index | Meaning | Started by |
| --- | --- | --- |
| 0 | attack (fires on its sound frame, `notes/combat.md`) | AttackEnemyUnit, WaitForReload |
| 1 | build or repair | RepairBuilding `FUN_0060cb04` |
| 2 | walk while carrying (citizens) | Advance, TurnToUnitFacing for a laden citizen |
| 3 | chop wood; also a special ability cast | GatherResource (wood); `EEUnitClass::virtual_51` |
| 4 | die (once) | `EEUnitClass::virtual_48`, the death entry; projectile and missile impact |
| 5 | decay, usually the last death frame held | ResourcesRotting; crashed aircraft |
| 6 | farm | GatherResource (Farm) |
| 7, 8 | idle, chosen at random; 8 is also the "high" attack of high shooters | Idle 5000, WaitForOpenPosition, pushes |
| 9 | mine (stone, gold, iron); priest conversion | GatherResource, `EEUCBasicPriest::EnterAction` |
| 10 | gather food (forage, butcher a carcass) | GatherResource |
| 11 | hunt a living animal; fishing boat | GatherResource, `EEUGCastCalamity` |
| 12 | none found, so nothing known is missing | no direct call site |
| 13 | walk, fly or sail; also the default | Advance, TurnToUnitFacing, aircraft and projectile init |

Each animation may have its own model and texture (dbgraphics' 14 pairs); an empty name
falls back to the graphic's base model (`+0x26c`) and texture (`+0x270`) **[sure]**. In the
install only 161 of the 12,012 slots (858 graphics × 14) name one, so nearly every unit
plays all its animations as frame ranges of one `.cem`.

**Facing [sure].** A unit's pose is the `GETransformation` at unit `+0x130` (translation in
the fourth column, `notes/units.md`). The render record copies it, and the draw makes it the
model's transform before `PrepareTransforms`. Rotation comes from
`GETransformation::SetOrientationYPR(yaw, pitch, roll)` (100472d3): yaw is a turn about the
vertical z axis, x' = x·cos(yaw) − y·sin(yaw), y' = x·sin(yaw) + y·cos(yaw). Turning to face
a point uses yaw = atan2(−dx, dy) (`FUN_005f0a7b`, `FUN_005f0ade`), so **a model faces +y in
its own space and yaw 0 faces +y in the world**. Classes with terrain-following flags (class
`+0x5f3`, `+0x5f4`) also get pitch and roll from the ground slope when placed
(`FUN_005ee7d7`, which keeps the yaw of the current matrix). The yaw at unit `+0x220` is
the physics heading (`notes/units.md`); the drawn rotation is the matrix. Objects that are not complex units are
drawn with yaw 0, unless class `+0x5fa` is set, in which case both kinds are turned toward the
camera **[sure]**: `+0x5fa` is `dbobjects` 0x1a0 (`faces_camera`), set for nearly every
building, mine and ambient object. `FillRenderRecord_00502622` then sets the orientation to
yaw = the camera's heading − π/4 (`009125c4`, written each frame as `UMArcTan2(−x, y)` of the
camera's forward, less `0082b668`), for a simple unit with no other rotation and for a complex
one keeping only its tilt; and `DrawBuildingsAndObjects_0050b235`, which despite its name draws only the objects of
resource type 3 (trees, class `+0x619`: `BuildObjectRenderQueues_00503b83` puts every other
object in the units' list), draws them at that yaw too. In play the heading is π/4 and the
yaw 0; when a cinematic turns the camera, the buildings turn with it. Their models rely on it:
they have only the faces the play camera sees, and a house's far sides are open, so before the port
turned them Waterloo's opening cinematic showed houses with sides missing (2026-11-26). The port turns them in `crates/app`
`scene::shown_units` by `view::scene::Camera::object_yaw`.

In scenario and saved-game files, plain `EEUnit` records carry no orientation (so placed
buildings and trees face +y). A complex unit's record, step 3 of `EEComplexUnit::Restore`
(`notes/scenario-players-format.md`), holds a position (zero in scenarios), the full 4×4
transformation (restored into `+0x130`), a byte, the scale, the current animation frame and
two orientations. `crates/scenario` skips these bytes today; the facing to use is the
rotation part of that matrix **[likely; which of the two orientation triples is what is not
read]**.

**Scale [sure].** `GEModel + 0x128` is a uniform scale: `PrepareTransforms` (100317f1)
multiplies the 3×3 part of (frame transform × model transform) by it, leaving the
translation, then applies the parent transform. Models are not drawn at native size. The
render record sets it from unit `+0x174`, which is the per-player stats value `+0x98`, itself
the class's `+0x42c` = **dbobjects `+0xe8`**, an `f32` not yet in `schemas/dbobjects.tsv`
(0.42 Citizen and Priest, 0.44 Clubman, 0.66 Horseman, 0.725 War Elephant, 1.5 Town Center,
1.9 Tank Factory; values at or below a small threshold become 0). A saved complex unit's own
scale overrides it unless the file stores 0. Aircraft shrink it with altitude (`FUN_005f0133`
and the landing code), and `FUN_005f010d` sets it to the class's tile size when it swaps the
model, which only the farm's effect does (`EEE3DFarm::Update` 004e76be); the port draws the farms
by their own (`crates/app/src/farms.rs`). Plain objects use the stats value directly. A separate
height-only scale, hit points over maximum, raises buildings under construction
(`GETransformation::Scale(1, 1, hp/max)` in `FUN_00502622`). That scale, and a second model, apply only to a
foundation being built (construction-finished `+0x340` clear and not waiting to begin, unit
slot 22): the record's `+0xe4` takes the owner's stats graphic (`+0x68`) of the class's
scaffolding object (class `+0x400`, `dbobjects` `scaffolding_object`: Scaffolding 1x1, 2x2,
3x3), which the draw (part 025, after the unit's model) puts at the record's place, turned as
the unit, at the unit's model scale (`+0xe8`), unscaled in height **[sure]**. A foundation still
waiting shows the construction object's graphic instead (`FUN_0062c5c3`, `notes/combat.md`).
The port draws all three (`crates/app/src/scene.rs`: `live`, `under_construction`) in every
renderer, and loads the models of what the loaded classes make, the construction objects and
the scaffolds up front (`buildable`).

**Player colour [sure].** There is no per-player texture and no colour key. When the graphic
loads, `FUN_004d2f81` walks every animation's model and its children and records each
material whose name is `player color` (several hundred `.cem` files have one). Each draw,
`FUN_004d33c5` writes the owner's colour (player `+0x438..+0x440`, the RGB read from the
scenario by `RTSPlayer::Load`, 0..1 floats) into those materials' colour (`GEMaterial +0x18`,
the D3D material's diffuse and ambient, §6). The texture then modulates the lit colour, so
team-coloured parts are the texture's (usually light) texels tinted by the owner's colour.

**Textures on unit models [likely].** The draw does not use the texture names stored in the
`.cem`: `GEModel::SetTexture` gives every material of the model and its children the
animation's texture (graphic `+0x1fc + 4·index`, falling back to the base texture), then
each material of the top-level model from the second on takes the frame of that texture named
by the material's `u32` (`GEMaterial + 0x3c`, the word after its name in `LoadMaterialsChunk`),
unless the texture is flagged animated (`GETexture + 0x50`). So one `.sst` per graphic holds
the skins, and the material's word picks one. (The `ulong` both `SetTexture`s take indexes an
array at `GEMaterial + 0x24` and is the global `DAT_00919428` at the unit draw, not a frame:
a slot per device or level **[likely]**.) Nearly every building,
wall and unit model names no texture of its own, so a draw that used the `.cem` names left
them untextured. The port does as the game does (`crates/app/src/scene.rs`, `add_model`): the
graphic's `.sst`, every frame loaded, frame 0 for material 0 and for children, the word's frame
for the top-level model's other materials, frame 0 when the word is past the last. It keeps the
`.cem` names only where the graphic names no texture (trees, rocks and other resources); a few
models have neither (a camera, dummies, the farm, a runway): most of those are never drawn
(next paragraph), the rest untextured. No texture
animates by itself: the one texture animation the engine exports is the water's
(`UpdateWaterAnimation` 1003cca1); the rest step as their unit or effect does.

**A graphic can say that its model is not drawn [sure].** `dbgraphics` 0x6c (`draws_model`,
graphic `+0x4bf`): `DrawRenderRecord_0050b4ac` skips a unit's model where it is 0 (0050b545),
and the second graphic's, the scaffold's, where that graphic's is 0 (0050b907, inside the
first's). Nine named graphics clear it: the Hurricane's and the Anti Matter Storm's (an effect
draws each funnel), the Volcano's, the Farm's, the runways', the scaffolding classes' own (an epoch's tech
puts another in its place) and the dummies'. It is the owner's current graphic that is asked.
Shadows and marks do not ask it. The port drew these models until 2026-12-20; now
`scene::modelless`.

**A material's triangles index from its own first vertex [sure].** After its per-level
triangle ranges, each material stores two words, `GEMaterial + 0x34` and `+ 0x38`
(`LoadMaterialsChunk` 1002e7c7): its first vertex and its vertex count. The triangles of
material `m` index `0..count` and mean vertex `first + i`, which is how a Direct3D indexed draw
takes a base vertex (`EEE3DFarm`'s procedural meshes, `FUN_004e6bcd`, fill the same fields:
`+0x34` 0, `+0x38` the vertex count). Every material after the first in the install starts past
vertex 0, so reading the indices from vertex 0 put the "player color" triangles and every later
material on the first material's vertices: houses painted wholly in the owner's colour, castle
walls reduced to a roof on posts, towers missing faces. `model::Model::material_vertices` reads
the pair; `view::model` adds the base (`crates/model/tests/users_models.rs` checks every index
of every model lies inside its material's vertices).

**The farm is an effect, not a model [sure for the class, likely for the details].** A Farm is
drawn by an `EEE3DFarm` (effect kind 0x29, made by the effect factory, 004fb3xx, constructor
004e4dc9): `FUN_004e6bcd` builds two meshes in code, "graphics farm ground model" (a grid of
`(n + 1)²` vertices over the farm's `n × n` footprint, `n` the class's tile size `+0x58c`) and
"graphics farm stalk model" (quads for the crop stalks, `+0x60` of the effect's record per
tile); `EEE3DFarm::virtual_2` (004e7399) draws the ground, and the stalks once the farm is
finished (`+0x340`), with the effect record's texture (`+8`, then `+0x300`);
`EEE3DFarm::Update` (004e76be) sways the stalks through a 64-entry offset table
(`DAT_008d240c`) at the record's rate (`+0x28`). The record is `dbgfxeffects` 67 ("Farm - effect
(unit)", type 41), the Farm's tenth graphic effect; its graphic (592, model `fx_dummy_farm`)
names no texture of its own, but its animation textures 0 and 13 are `Farm01` (crop rows with
transparent furrows) and `Stalk01`; the runtime record's `+0x18` and `+0x60` are the file's 0x7c
(0.3, the stalks' height) and 0x90 (3, stalk lines a tile) (`EEGraphicEffect::EEGraphicEffect`
004d11b5). The ground (`FUN_004e4f4a`): a vertex at each tile corner at the terrain's height plus
0.001 (`DAT_0082b7e4`), the texture once over the footprint from −0.5 (`DAT_0082ab5c`). The
stalks (`FUN_004e5ce1`): per tile row, lines at `y + 1 − k/3`, a card a tile from the ground to
0.3 above, `u` running 2 a tile (`DAT_00825784`), `v` 1 at the ground. Drawn blended (4, 5) under
its lighting with the graphic's alpha reference (`+0x300`, 50 %).

*Its normals* are the terrain mesh's: `GETerrainMesh::ComputeVertexNormal` (10038fde) at the corners,
each kept as one of the engine's quantized directions (10047b6c, 1004770e), and `GetMeshNormal`
(1003b584) between them; `view::slope` has them for the farm, the terrain's light and what bounces.
*Its sight* (`IsFootprintVisible` 004e71fb, `PrepareDraw` 004e69c6, `DrawGround` 004e7399): with any
tile of its footprint in the player's sight it is lit as the terrain is; else it shows only if the
player remembers it, as it was, under the remembered objects' half light. *Its sway* (`Update`
004e76be, the tops' offsets 004e68aa): at the record's rate the stalks' tops step through the 64
offsets, the odd columns half a turn behind the even. The port draws exactly
this (`view::farm`, `crates/app/src/farms.rs`) in the effects pass, and hides the class's plate
(`bld_farm_10`) **[likely: the original shows no plate]**. Not ported: the gallery, which has no
world to feed the effect. Compared on OpenGL and Metal (`gpu_compare_farms`: no pixel apart).

Also in the same pass **[sure]**: the loader records tag points by name prefix (`attack`,
`status_bar`, `weapon_mount`, `damage_trail`) for projectile origins, health-bar height,
mounted weapons and damage smoke; the graphic's shadow texture (`+0x278`) is queued for the
ground-shadow pass (§10.3). Where health bars stand is read in §10.4.

Animation 12 is never played **[sure]**: of the 53 calls of `StartAnimation` (005efd6d) none
gives 12, neither as a constant (0 to 11 and 13) nor through what the walls (0063842b), the
gates (006029ef) and the units that take another's animation compute.

Open: which flag `+0x345` is (set, the unit keeps its model on animation
change); which of the saved orientation triples is used; the threshold for the scale field;
whether the draw ever reads the base graphic's `.cem` texture names at all (other passes than
units were not checked).

### 8.1.2 Legacy models (`.cem` version 1) **[sure for the layout, checked on every one]**

`LoadLegacyVersion` (1002c248) reads the older layout, which a few shipped models still use,
all at subversion 3; `crates/model` reads every part of it:

- Counts (`LoadLegacyCountsChunk` 1002c365): frames, materials, points, polygons, polygon
  groups, vertices, then tag points from subversion 1 and children from 2.
- Miscellany (1002c88c): the name, the centre, a byte, and from subversion 3 one word per point
  (dropped).
- Polygons (1002ca42): three corners each, a corner being a vertex index, a texture
  coordinate, a colour (three `f32`, read into a local and dropped) and four `f32` (dropped).
  Texture coordinates are therefore per corner, not per vertex.
- Polygon groups (1002c904): a name, a count and that many polygon indices. Only groups of one
  name are kept, a string built at run time; in the install every group but one is named
  `player color` (the other, `staff`, is on the priest), so that is the name **[likely]**.
- Materials (1002c770): a count and that many polygon indices, a flag byte, and when set a
  texture name and a word. In every legacy model each polygon belongs to exactly one material.
- Vertices (1002cc2f): a point index and an `f32` (dropped). A vertex is a point with its own
  normal; several vertices share a point.
- Tag point names (`LoadTagPointsChunk`, as in version 2), from subversion 1.
- Frames (1002c634): the bounding radius, each point's position, each vertex's normal (three
  `f32` before subversion 3, after it a `u16` index into the quantized table below), each
  polygon's normal before subversion 3 (read and dropped), the tag points' positions from
  subversion 1, the transformation from 2, the bounding box from 3.

`ConvertLegacyModel` (1002a974, read in the decompilation) then makes a version-2 model of it
**[sure]**:

- *Vertices.* A vertex keeps the texture coordinate of the last corner that names it (the
  corners are walked in polygon order and each writes its own); a corner asking for another
  coordinate of that vertex gets a copy, one per distinct coordinate, made in order.
- *Materials.* Each stored material that lists a polygon becomes one, unnamed, with its texture
  and, as its texture's frame, its number among those that list any (the word in the file is
  dropped). Its polygons in a `player color` group (`s_player_color_100d6004`) become a second
  material of that name right after it, with the same texture and frame; when every one is in the
  group, the material itself takes the name.
- *Layout.* Each material's triangles and vertices are laid out together, the triangles' indices
  counted from the material's first vertex, at one level of detail.

The port does this as a file is read (`model::convert_legacy`; `world_builder::model_files`,
for the app's drawing and the simulation's `model_table`), into a version-2 file that every reader then takes
(2026-12-12). Before, the 11 legacy files (the modern Town Center, the 80 mm AA gun, the cruiser
Dardo, a priest, the balloon, the walrus, a street lamp, the three foundations and some debris)
drew all their triangles in the first material with no texture coordinates and no owner's colour.
Checked on each: the same triangles, corner for corner, with the coordinates the file gives.

**The quantized normals [sure for the table, likely to the last bit].**
`GEVector::LoadQuantizedIndex` (10048410) reads a `u16` and returns entry `index` of a table
of 10,086 vectors (`sQuantizedVectorArray`), or a fallback vector for an index past it. The
table's static initializer (`FUN_1004770e`) fills it as six faces of a cube, 41 × 41 points
each, from −1 to 1 in steps of 0.05 (constants 0.05 at 1009660c and 1.0 at 10094508 in the
user's DLL): entry `row · 246 + face · 41 + column`, with `a = row · 0.05 − 1` and
`b = column · 0.05 − 1`, is `normalize(−1, a, b)`, `normalize(a, −1, b)` or
`normalize(a, b, −1)` for faces 0 to 2, and faces 3 to 5 negate the face's axis of 0 to 2.
`GEVector::Normalize` (10001a71) multiplies by the reciprocal of `GetMagnitude`, which takes
the root in double precision and rounds it to `f32`. The port computes `a` and `b` rounded
once (so the centre row is 1.49e-8, not 0) and the sums in `f64`, which is what x87 code under
the C runtime's 53-bit precision gives **[likely]**. Every legacy normal in the install indexes
the table (all unit vectors).

### 8.2 Terrain and water **[sure]**

The terrain mesh keeps a window of up to 101 × 101 vertices around the view
(`GETerrainMesh + 0x8d6ec`, 36 bytes each; water vertices at `+0x121af0`). `Draw(terrain)`
sets world = identity and view = the axis swap only (§9.1), because the vertices were already
moved into camera space by `TransformToCamera`. Then for each terrain material (texture) in
the mesh's list: `SetTexture`; `CLIPPING` off and draw the material's polygons that are
inside the view; `CLIPPING` on and draw the ones that cross an edge (`DrawTerrainMaterial`).

`DrawTerrainMaterial` builds plain triangle lists: each polygon names three vertices and
carries, per corner, an alpha and a UV pair. Each output vertex has the camera-space position,
a zero normal, the UV from the polygon, and diffuse = (corner alpha × 255, vertex colour × the
vertex's fog-of-war brightness × 255). So **terrain texturing is splatting**: the same
triangles are drawn once per terrain type that touches them, each pass blending its texture in
by a per-corner alpha, with depth test less-or-equal so co-planar passes pass.

When no tile row is visible, `Draw(terrain)` instead fills the view with black triangles.

**The map's edge [sure, the front-right and back-left corners by analogy].** A tile on one of the
four lines that bound the diamond (`GetIs{Right,Left,Top,Bottom}EdgeTile` 1000633d to 10006383)
gets only the triangle inside it, terrain and water alike, so the edge is straight. Past it
`UpdateVisibleTerrain` (1003cd4d) closes the mesh with a black, untextured skirt
(`Generate{Front,Back,Left,Right}EdgePolygons` 1003ab3a, 100394a8, 1003aeae, 1003b210, vertices
from `CreateNewEdgeVertex` 100393c1): from each grid point of the edge down to sea level 5 tiles
out along both axes, then flat to `⌊rear − t + 1⌋` tiles out, `t` the eye's distance from the
edge's plane (the whole rear distance with the eye outside); at a corner a fan of six triangles
(`GenerateCorner*Polygons`, 10039d87 and 1003a22a read). So the original shows black past the edge,
not the sky. The port: `view::skirt` and `scene::quad_triangles`, recorded before the terrain, the
whole stretch in reach and every corner where the original makes only what its frustum test sees.
Until 2026-12-21 the port drew neither and the sky box's lowest rings, the horizon's pale blue,
showed there in every renderer (`notes/private/playtest.md`, item 8). The port still splits interior tiles
along the other diagonal, (x + 1, y) to (x, y + 1), where the original's run (x, y) to
(x + 1, y + 1).

`DrawWater` is the same per water material, using the water vertex window.

### 8.2.1 Terrain textures: from a tile's terrain to texture pixels

The polygons above are built on the CPU by `GETerrainMesh::UpdateVisibleTerrain` (1003cd4d);
the game supplies the terrain data through `GETextureSet` and a few mesh setters. Addresses
below are the base-game EXE unless they start with `10` (the engine DLL).

**Texture names and loading [sure].** Each `dbterrain` record is preceded in the file by a
length-prefixed string, read by `UString::Load` before the fixed 204 bytes in the terrain
loader `FUN_004d54a0`: the texture base path, such as `textures\BaseGrass_1` (Grass),
`textures\Rock_2` (Rock2) or `textures\Water_Ocean` (Ocean Water). It lands at terrain object
`+0x14`. `FUN_004d5934` loads `texture_columns × texture_rows` textures named
`"%s_%d"` (format at `008a6c68`) with the number running from 1 to columns × rows, so Grass
loads `basegrass_1_1` to `basegrass_1_4` and Rock2 `rock_2_1` to `rock_2_16`. Each number is
one separate `.sst` file, a whole texture (64 × 64 or 128 × 128 in the files looked at), not a
region of one larger texture. `FUN_004d59af` loads `"%s_1"` (`008a6c70`) once more as the
editor's list-box thumbnail (terrain `+0x30`). Every terrain texture is loaded by
`FUN_004d586f` with colour and alpha modulate, bilinear min and mag, mip bias −1.0
(`00827b3c`), **clamp** addressing (correct here, because a tile always spans the whole
texture, below) and point or linear mip filtering depending on option `DAT_00919459`.
Loading is lazy and reference counted: `FUN_00513941`, which sets a tile's terrain, loads the
new terrain's textures on first use (`FUN_004d579a`) and releases the old terrain's when its
count reaches zero (`FUN_004d5acb`).

**The texture set [sure].** `FUN_0051371f` registers one `GETextureSet` per terrain
(`GETerrainMesh::RegisterTextureSet`, id kept at terrain `+0x40`), built with
`GETextureSet(texture_columns, texture_rows, k)` where k is `dbterrain` `tiles_per_texture`
at `0x74` (terrain `+0x58`, 1 in every used record). The set is a grid of one `GETexture` per cell, column
first. The loaded files go into it with the column mirrored (`FUN_004d5a54`): file number n
sits at column c and row r with n = columns × (rows − 1 − r) + c + 1. So for a 2 × 2 terrain,
`_3` is cell (0, 0), `_4` (1, 0), `_1` (0, 1) and `_2` (1, 1).

**Which file a tile shows [sure].** `GETextureSet::GetTexture` (10006132) picks cell
((x / k) mod columns, (y / k) mod rows) from the absolute tile coordinates, so with k = 1 a
terrain's pieces repeat in a fixed world-anchored pattern every columns × rows tiles; there is
no per-tile randomness. Texture coordinates come from `GetTextureCoordinate` (10006167): each
corner gets ((x mod k) / k, (y mod k) / k), and a far edge that wraps to 0 is set to 1.0. With
k = 1 every tile maps its whole file, u running 0 → 1 along +x and v 0 → 1 along +y. The pieces
are cut from one larger seamless picture **[sure by measurement]**: comparing edge pixels of
`rock_2_*` and `basegrass_1_*` as `cargo texture` draws them, n + 1 continues n to the right
and n − columns continues n downward, both wrapping, which is the arrangement the formula
above produces with +x right and +y down. (The `grass_6_*` and `bricks_1_*` pieces gave no
signal either way.)

**Terrain is stored per grid point, not per tile [sure for the code; likely for the
interpretation].** The mesh keeps 4 bytes per tile (`GETerrainMesh + 0x17b57c`, rows of
{first x, count, data}): a reference count (`ReferenceTile`, u16), the texture-set id (`+2`,
`SetTextureSet`), and the water info (`+3`). But `UpdateVisibleTerrain` treats the entry at
(i, j) as the terrain of grid point (i + 1, j + 1): the quad from vertex (x, y) to vertex
(x + 1, y + 1) takes its four corner terrains from the entries (x − 1, y − 1), (x − 1, y),
(x, y − 1) and (x, y), for corners (x, y), (x, y + 1), (x + 1, y) and (x + 1, y + 1). The game
matches this: painting one map tile (x, y) (`FUN_00512d13`) writes the four entries
(x − 1 … x, y − 1 … y), which are exactly that tile's four corners. A painted tile is
therefore uniformly its terrain, and blending happens only in quads whose corners differ, i.e.
in the ring of tiles around a painted area. Entries outside the map count as the quad's own.

**Splatting passes and the per-corner alpha [sure].** For each visible quad:

1. Look up the `GETexture` of each distinct corner terrain at this quad's (x, y).
2. The **base** is the corner texture with the lowest address in memory. Both triangles are
   emitted for the base material with alpha 1.0 at every corner.
3. For each other distinct corner texture, once (own corner first, then (x, y + 1), (x, y),
   (x + 1, y)), both triangles are emitted again for that texture's material, each corner's
   alpha being 1.0 where that corner's texture is this one and 0.0 elsewhere.

Alpha is then interpolated linearly across each triangle, so a transition is a piecewise
linear ramp one tile wide, shaped by the diagonal. Terrain textures are 24-bit, so the
texture's alpha is 1 and the vertex alpha alone decides the blend (blend (4,5), §10.2).
The diagonal normally runs from (x, y) to (x + 1, y + 1); tiles on the diamond map's four
border lines (x + y or x − y equal to stored constants at mesh `+0x17b598..+0x17b5a4`) emit only
the one triangle inside the map, using the other diagonal where needed **[likely: these are
the playable diamond's edges]**; `Generate*EdgePolygons` close the border.

**Draw order [sure].** Materials are keyed by `GETexture` pointer in a `std::map` (mesh `+4`),
and `DX7Rasterizer::Draw(GETerrainMesh &)` walks that map in key order, so terrain materials
are drawn in ascending texture address. That makes step 2 consistent: a quad's opaque base is
always drawn before anything blended over it. The consequence is that which terrain lies
"under" another at a transition is decided by heap order, not by a priority field
**[guess: in practice roughly the order the textures were first loaded]**. A port needs some
fixed total order on terrain textures; the original's is not reproducible from data.

**Vertex colour [sure unless marked].** The colour index byte per grid point (`+8` of the
12-byte point record at mesh `+0x17b578`) selects one of 256 colours from
`GETerrainMesh::SetColorTable`. That table is not `dbcolortable`: `FUN_004d50bb`
(`EETerrainColorTable.cpp`) reads it from `textures\ColorPalette.tga`, entry i being the pixel
at column i mod 16, row i / 16, RGB / 255 (the user's file is 16 × 16); entries past the
table are white. Each `dbterraintype` owns a run of 8 entries (`terrain_color_first` to
`terrain_color_last`), registered as a colour set (`RegisterColorSet`) in `FUN_0051371f`.
When a tile is painted, each affected point gets `SetColorSet` (1003c3c2): the colour at index
round((count − 1) × f) of its type's run, where f is a 64 × 64 periodic diamond-square noise
(`U2DFractal`, values clamped to [0, 1], roughness 10.5, seed saved with the map) sampled at
(x mod 64, y mod 64). So each terrain type tints its texture with a slowly varying choice of
its 8 palette colours, and the result multiplies the CPU lighting (§8.3). Points below the
waterline (height < 0) instead get `SetWaterColorSet` (1003c45a): index =
trunc(height × (1 / water depth) × (count − 1)), clamped, into the water terrain's colour set,
so the sea floor darkens or shifts colour with depth (water depth = −`water_depth` × map
scale, from `GETerrainMesh::SetGlobalWaterState`). The `dbterraingraytextures` table plays no
part: nothing in the EXE loads it (schema evidence), and the terrain's `gray_texture` and RGB
are used elsewhere (the minimap reads the RGB).

The noise **[sure]**: `GETerrainMesh`'s constructor makes `U2DFractal(64, 0.0, 10.5, seed)`
(roughness at 10096560). `ComputeFractal` (1005f6da) runs diamond-square on the wrapping 64 × 64
grid: cell (0, 0) starts at 0; at each step `s` from 64 down to 2, a diamond pass (rows
outermost) sets each square's centre, then a square pass sets each square's two near edge
midpoints, every value from the mean (× 0.25, the constant at 10096600) of four neighbours as
`(r − 2 r u) × s / 64 + mean` with `u` a `URandom` draw (the Microsoft constants, modulo 2^31),
clamped to [0, 1] (`GenerateFractalValue` 1005f96e). `SetColorSet` (1003c3c2) indexes it
`[x & 63][y & 63]` and rounds `(count − 1) × f` with the x87's round to nearest even. The
constructor seeds it from the clock (`TMGetTime`); the port seeds it with the map chunk's mesh
seed, which `EEMap::Restore` reads **[likely: that the restored seed rebuilds the fractal is
not traced]**. The port is `view::fractal` and `view::scene::point_tints`; points below the
waterline take the water's run by depth: `SetWaterColorSet` truncates (as `_ftol`, 1006207c)
height × (1 / depth) × (count − 1), past the end the last, with depth `−(1/√6 × water_depth)`
= −1.633 for Ocean Water, as the game passes it to `SetGlobalWaterState`.

**Water [sure].** The water terrain (the record with `water` set, Ocean Water: 16 × 1 files
`water_ocean_1..16`) is passed to `SetGlobalWaterState` (1003c5a0) with its colour set, a
frame period (`dbterrain` `water_frame_milliseconds` at `0xa8`, terrain +0x44, 100 on Ocean Water, in milliseconds
**[sure that it is the period; unit from `TMGetTime`]**) and the depth. That function makes one
water material per texture in the set and fills a 33 × 33 table with random material indices
(a fixed-seed generator, seed 1, `URandom` with the Microsoft LCG constants). A water tile
(x, y) uses material table[x mod 33][y mod 33], and maps the whole texture with u along +x and
v running **1 → 0** along +y (flipped relative to land). `UpdateWaterAnimation` (1003cca1)
advances a phase every period and sets material i's texture to frame (phase + i) mod 16, so all
water animates at 10 frames a second with a random per-tile phase. Corner alpha comes from the
tile's water-info bits, set by `ComputeShorelines` (10038e18): a corner touching any non-water
tile is a shore corner with alpha 0; others get 0.5 (`100947d0`). Open water is thus a
half-transparent layer over the coloured sea floor, fading to nothing at the shore. Water uses
its own vertex window, moved by the waves (§8.4).

**Water as ported.** The offset table is filled 33 entries at a time from `URandom` seeded
with 1: each entry is the next draw times the frame count, rounded with the x87's round to
nearest even, with the count itself pulled back to the last frame (`SetGlobalWaterState`). In
the user's 37 campaign scenarios no tile carries the water terrain: tiles under the waterline
have sea-floor terrains (26 and 31 above all), and Ocean Water only lends the layer its
frames. The per-tile water flag `ComputeShorelines` reads is set elsewhere and not traced; the
port treats a tile as water when a corner is below the waterline **[likely]**. The layer is
drawn flat at height 0 and lit white, without the waves (§8.4) or the water's own light
(`view::water`).

**Open [gap].** Where the game fills the colour table vector (`FUN_005139bc` is presumed to
append each palette colour; not traced). Whether `Empire Earth.exe`'s random 33 × 33 table
matches `URandom`'s exact output needs `URandom::Generate` read. The base-texture order
depends on allocation, so it can only be approximated. `EE-AOC.exe` was not checked.

### 8.3 Terrain lighting on the CPU (`Light` 10006d19) **[sure]**

Done in the plug-in, not by D3D: the terrain pass draws with lighting off. For each visible
vertex:

1. Start from the rasterizer's ambient (colour × intensity).
2. For each enabled D3D light that is directional with a nonzero colour (read back with
   `GetLight`), add colour × max(0, N · (−direction)) using the vertex normal.
3. Normalize the colour (`GEColor::Normalize`, presumably clamping to 1 **[likely]**).
4. Multiply by the colour-table entry selected by the vertex's colour index byte (the
   256-entry table from `GETerrainMesh::SetColorTable`, read from `textures\ColorPalette.tga`,
   not `dbcolortable` (§8.2.1); white beyond the table).

Water vertices get one colour for the whole window: ambient plus each light weighted by a
per-light factor (`+0x14` of the read-back light, the up component of its direction
**[likely]**), times the water colour (`mesh + 0x80..+0x88`).

Fog of war is a per-vertex brightness (`vertex + 0x18`), written by
`GETerrainMesh::UpdateFogOfWar`: the sum over the four tiles around the vertex of 0.25 for a
tile currently visible (count ≥ 2), 0.125 for explored (count 1), 0 for never seen; so a
vertex amid visible tiles is 1.0, amid explored ones 0.5, and unexplored ground is black.
A "reveal all" path sets 1.0 everywhere **[sure]**.

### 8.4 Camera-space transform and waves (`TransformToCamera` 10007204) **[sure]**

For each visible vertex: compute the camera-space position, and a six-bit outcode against the
near, far, left, right, top and bottom planes (used to sort polygons into "inside" and
"crossing"). Waves: a global phase advances by `dt × speed` (`SetWaterRippleEffect` first
value); each vertex's wave value is `sin(x·y + phase)` (tile coordinates). Land vertices
slightly below the waterline (height < −0.5) drop by wave × shore amplitude (third value);
water vertices are displaced by wave × water amplitude (second value), offset downwards by
half an amplitude where the ground is above zero. The game sets the three values once at load
from constants `_DAT_0082c900..908`: π, 0.025 and 0.05, read from the user's
`Empire Earth.exe` **[sure of the values; likely of the order, speed then water then shore,
since the game's call is not named]**. `view::water` moves the water surface, and the terrain pass drops land below −0.5 by the
wave times the shore's amplitude (`view::scene::shore`).

### 8.5 Other primitives

- Bitmaps and rhombi: four vertices as given by the engine (positions in pixels, z = depth,
  colour, UV), indexed triangle list 0 1 2 / 2 1 3.
- Lines and points: as given, line list or point list. The port's `render::raster::draw_lines`
  and `draw_points` take 2D points (pixels, depth, colour) and nudge them by +0.001 as the
  engine does. A line covers the pixel centres along its major axis in `[start, end)`, with
  colour and depth interpolated: a stand-in for Direct3D's diamond-exit rule
  **[simplified]**. A point takes the pixel it falls in. Both go through the same depth test,
  alpha test and blending as triangles.
- The 3D path line and the grid lines: world-space points; the colour is red in the vertex
  but the material is white with colour source "material", so with lighting on (as it is when
  they are drawn) the visible colour is ambient × white × texture **[likely]**.

---

## 9. Transforms and camera

### 9.1 Conventions **[sure]**

`GETransformation` is a 4 × 4 matrix for column vectors (translation in the fourth column);
`ConvertToD3DMatrix` transposes it into D3D's row-vector layout. The engine's world is
z-up, and its camera looks along +y; the plug-in therefore inserts a fixed matrix that swaps
y and z between the camera transform and the projection, giving D3D's y-up, z-forward camera
space. The swap also flips handedness, which is why culling "clockwise" is the engine's
back-face setting **[likely]**.

In 3D mode (`Set3DMode` 1000a728): view = the viewport's world-to-camera transform
(`GEViewport + 0xf0`) followed by the swap; projection = `GEViewport + 0x1f0` if the projection
mode is 1, else `+0x1b0`. Terrain-type draws pick the projection from their `ortho` argument
instead (true → `+0x1b0`). Matrices are rebuilt only after `SetViewport` or a 2D draw.

### 9.2 Projections (`GEViewport::ComputePerspectiveMatrix` 10048c53, `ComputeOrthographicMatrix` 10048a6f) **[sure]**

Viewport fields: view rectangle `+0x10..+0x1c`, field of view `+0x25c` (radians, default
π/2), front `+0x264` (default 1), rear `+0x270` (default 10), aspect `+0x254` = width /
height of the view rectangle, depth range `+0x280/+0x284` (default 0..1).

- Perspective: x scale = 1 / tan(fov / 2); y scale = aspect / tan(fov / 2) (so the field of
  view is horizontal); depth row maps front..rear to 0..1 as `z·r/(r − f) − f·r/(r − f)`,
  w = z. This is D3D's usual left-handed perspective.
- Orthographic: x scale = 2 / (orthographic rectangle width), y scale = the same divided by
  the view's height-to-width ratio, depth = (z − front) / (rear − front), w = 1.

### 9.3 2D mode (`Set2DMode` 1000a5f6) **[sure]**

World and view identity, clipping on, projection mapping pixel x in 0..W to −1..1 and pixel y
in 0..H to 1..−1, z passed through (so a 2D vertex's z is its depth in 0..1). There is no
half-pixel offset; D3D 7 samples at pixel centres with integer pixel coordinates.

### 9.4 The game's cameras

- Perspective (normal play): the camera is interpolated between two keys (position lerp,
  orientation slerp, `FUN_0051d2f2`) and aimed by yaw and pitch from that; front clip from
  0.1 up to the nearest terrain distance, rear clip 35, 58 or 85 depending on mode
  (`_DAT_0082c704`, `_DAT_0082c70c`, `DAT_0082c6f8`) **[sure for the constants; the units are
  world units (tiles) **[likely]**]**. The field of view is set from `_DAT_0091328c` every
  frame (`FUN_0051ee75` → `GEViewport::SetFieldOfView`); it is 30° (§9.6). The zoom runs 0 to 1
  and sets the key's offset and pitch (§9.5).
- The perspective view's rectangle **[sure]**: `SetViewportRectangle_005351e8` with
  `0082c8f0..fc` gives rows 35 to 1085 of a 1200-row screen, the whole width, between the top
  bar and the lower panel (at 1080 rows, 32 to 976). Its centre is 1/30 of the screen above the
  screen's, and its width sets the scale. The port draws the whole target and centres and
  measures the view by those rows (`scene::PLAY_BAND`, `Camera::band`), the minimap's outline
  and the front plane too.
- Orthographic (the top-down view, `DAT_00919461` true): yaw 45° (π/4), pitch −30°
  (−π/6), camera offset −40, and an orthographic rectangle of half-width
  800 × 0.008418 × a zoom factor **[sure]**.
- The sky is drawn with the rear clip pushed to 20,000 (§10.2).

### 9.5 Zoom and scrolling **[sure, constants from the user's `Empire Earth.exe`]**

The camera keeps one zoom level, 0 (nearest) to 1 (farthest), in `DAT_00918db0`; a reset sets 1
(`FUN_0051e790`). The zoom setter (`FUN_0051f2f3`) rebuilds the camera key (`FUN_0051ddd7`):
the key's offset is `near + (far − near) × zoom`, with near 0.1 and far −20.5 normally, 0 and
−42 in mode 3 or when `DAT_0091986c` is set (`0082c6e4`, `0082c700`, `0082c6e8`, `0082c708`), the
far one also when `DAT_00919452` is; `DAT_0091986c` is the scenario editor's flag
(`EEUIFScenarioEditor::Open` 0058f363 sets it, `Close` 0058e26b clears it), and nothing writes
`DAT_00919452` by address, a byte of the zero-filled options block, so play keeps −20.5,
and the port's farthest zoom is the original's;
the yaw is π/4 (`0082c6e0`), and the pitch is `FUN_0051da2d(zoom, mode)`: for modes 0 and 1,
`low + (high − low) × (1 − (1 − zoom)^e)` with `e` 1 or 0.3 (`0082c728`), where `high` and
`low` (`DAT_00913284`, `DAT_00913288`) are −35° and −5° (§9.6) **[sure]**. In the top-down view the
orthographic half-width is `800 × f × 0.008418`, `f` from the key's offset `d`:
`(−d − 5) / 43`, then doubled when at least 0.5 and otherwise raised by 0.5 (`0082c6bc` −5,
`0082c6c0` −48) **[likely: which of the key's lerps supplies `d`]**.

- Wheel (`EEUIEWheelZoom::ProcessEvent` 005d9417): zoom −= notches × 0.05, clamped to 0..1.
- Zoom keys (`EEUIEHotKeyZoom::ProcessEvent` 005c913c): a step of
  `0.0035 + 0.0065 × clamp(cos(π/2 − zoom × π/2), 0, 1)`, in or out, clamped.
- Every scroll is `(zoom + 0.5) × (setting + 0.5) × base` world units, the setting being an
  options slider over 100 (`008265b4` is 0.01; part-039 near 2760 reads the sliders into
  `DAT_009193a8`, edge, and `DAT_009193ac`, keys and grab). The camera move
  (`FUN_0051e2e6`) turns the step by the camera's yaw and keeps its length.
- Edge scroll (`EEAScroll`, 0040509d, polled every 25 ms; `FUN_004051a0` sets the directions):
  only with the cursor on the screen's first or last column or row (the rectangle is 0 to
  width − 1 by 0 to height − 1, `EEUIFMainGame::Activate`); base 0.25 (`00825090`).
- Keyboard scroll (`EEUIEKeyboardScroll::ProcessEvent` 005c9070): base 0.05 per event
  (`00830b84`) **[open: how often a held key raises the event; a held
  arrow may scroll faster or slower than the original's]**.
- Grab scroll (`EEUIEGrabScroll::ProcessEvent` 005c8f00): base 0.07 per pixel the mouse moves
  (`00830b88`) while its button is held.
- The sliders' saved values live in the registry (`Side Scroll Speed`, `Grab Scroll Speed`,
  `Mouse Sensitivity` under `Software\SSSI\Empire Earth`); the sliders' records start them at 200 and 50 (`notes/interface.md` 10).

The port (`view::steering`) has the zoom steps, the scroll law and the edge rule; play is through
the perspective camera (§9.6), and its top-down view (the tools) maps the zoom level linearly onto half-widths from one to four times
`800 × 0.008418` **[guess]**, starts the sliders at their records' values (the edge 200 and the grab and keys 50, over 100; `notes/interface.md` 10) and takes the person's settings from `crate::preferences`, and raises a held
arrow or zoom key's event once a frame **[guess]**. The wheel zooms by whole notches (a mouse
wheel's line, or 40 points of a trackpad's precise deltas **[guess]**), and the grab scroll follows
the cursor's travel while the middle button is held (`crates/app/src/hand.rs`), where the original
reads the mouse's own movement, so the port's grab stops at the screen's edge.

**The farther zoom (the port's addition).** NeoEE players use dreXmod's `<Camera>` settings
(`dreXmod.config`: `MaxZ` 30, `FOV` 0.80, `Fog` 50, `Pitch` 35, `Style` 2). The port's farther
reach (`view::scene::Reach::FARTHER`, the preference `far_zoom`, on unless turned off,
`--far-zoom on|off`) takes `MaxZ` as the key's offset at the farthest zoom (30 for 20.5), `Fog`
as the rear plane (50 for 35), which picking, the selection box and the skirt follow
(`Camera::rear`), and 45 degrees as the field of view at every zoom. `Pitch` 35 is the
original's.

**The 45 degrees [likely: fitted to pictures; dreXmod's code is not read].** NeoEE's units in
pictures at 1920 x 1080 of one saved game were fitted to the port's camera, at the farthest zoom
and at the middle (both take 20 wheel notches from the nearest to the farthest). With the
viewport of 9.4, the offset 30 and the pitch at -35 degrees, a field of 45 degrees puts eight
units within 1.1 pixels at the farthest and 2.5 at the middle, the camera's point alone being
fitted. The configured 0.80 radians (45.8 degrees) leaves them 5 and 13 pixels out, the port's
picture being about 2% small. A shorter offset (29.4) would explain the same pictures; only a
picture with units at the nearest zoom could tell the two apart. `Style` 2 is the original's
isometric mode (F2 twice from the farthest zoom): with it the middle zoom's view matches too,
the pitch staying at -35 degrees; the port keeps starting in the normal mode. The minimap's view
outline is about a fifth narrower than NeoEE's **[open]**.
The simulation does not see it; a cinematic's camera keeps the original's.

### 9.5.1 The cinematic camera, zoom mode 3 **[sure for the constants, read from the user's `Empire Earth.exe`; likely for the rest]**

A camera effect (`FUN_005b007c`, `notes/triggers.md`) puts the camera in mode 3 when `+0x118`
is not 0, at zoom `(+0x118 − 1) × 0.02 − 1` (`0083079c`). In mode 3 (`BuildZoomKey_0051ddd7`)
the key's offset along the view is `0 + (−42 − 0) × max(zoom, 0)` (`0082c6e8`, `0082c708`), and a
unit's focus point is raised by `offset × −0.1` (`0082c734`). The pitch (`CameraPitchForZoom`
0051da2d) is `−35° × (1 − (1 − |zoom|)^0.5)` (`0091327c`, `0082c2a8`), negated for a negative
zoom, so Waterloo's 51, 41, 52 and 54 give level, 3.7° up, 0.35° down and 1.06° down. A key
looks from its focus toward the look-at unit (yaw `atan2(−dx, dy)`, pitch `asin(dz)`), or along
the unit's own facing when target and look-at are the same unit (`UnitViewOrientation_0051d95f`).
A unit's focus point is its tile centre 0.3 above the mesh without a graphic
(`CameraFocusPointOfUnit_0051d890`); with one (`unit + 0x30`) it is the graphic's point
(`graphic + 0xc8`, `+0xcc`, and a height from the model, scaled by `+0x174`) carried through the
unit's transformation (`+0x130`), and a key looking along a unit takes that transformation's
orientation, turned down further by the zoom's pitch (`UnitViewOrientation_0051d95f`) **[sure]**.
So a camera object stands and looks where the scenario's author put it: its saved
transformation (`scenario::players::Unit::transform`) holds a height and a tilt. Waterloo's
"wellington dolly in" keys (units 0x38c0, 0x38c5, 0x38c4) stand 5.2, 2.7 and 0.4 above the
ground, tilted 13.3°, 15.8° and 4.7° down; its messenger's (0x38bc, 0x38bd) 1.3 and 1.0 up,
8.7° down. Mode 3's own pitch (0° at Waterloo's zoom 51, 0.35° at 52) only adds to that tilt;
the opening is not shot from the ground. The port (`view::cinematic::Placement`) reads every
camera object's transformation from the file, and `crate::focus_points` gives the model's point:
its centre (`+0xc8`, `+0xcc`) and its height times the class's factor (`class+0xf8`), scaled and
carried through that transformation, or through the unit's stance as the scene draws it. A unit
without a graphic is looked at 0.3 over its tile's centre. The eye is kept 0.1 above the ground at itself and 1.1 ahead
(`FUN_0051cc45`, `0082c6d0`).

A camera object whose units are all of class 359 ("x Camera Object", tested as object id 0x167),
named as both target and look-at object, lays a path: one key per unit, the first a cut when
there are several, the rest over `+0x114` seconds, played in turn, each key on its unit's placement (above) (`StartCinematic_0051db3b`,
`AdvanceCinematicKey`, hold 0). Pacing (`SetTargetKey_0051e79c`, `UpdateFrame_0051ee75`): the key
is reached when `t` goes 0 to 1 at `dt × pace` a frame, with `pace` the least of `15 × rate /
Δoffset`, `15 × rate / Δpoint` (`0082c6c8`, `0082c6cc`) and `2.5 × rate` (`0082c6c4`), `rate =
1 / seconds`; changes under 0.001 (`00827ac4`) are taken at once; 0 seconds is a cut. Point and
offset are lerped, the orientation slerped. With `+0x18a` / `+0x18b` the key is rebuilt each
frame toward the followed units at 1 second. The port: `view::cinematic`, `crates/app/src/shots.rs`.

### 9.6 The perspective camera's numbers (static initializer 0051c9fc..0051ca94) **[sure]**

The globals the camera reads (`_DAT_0091328c` and its neighbours) are never written in the
decompiled pseudocode: they sit in uninitialised `.data` and are filled by a run of tiny static
initializers (one `fld`, `fmul`/`fsub`, `fstp`, `ret` each) that Ghidra left undecompiled
between `RegisterAtExit_2002_09_12_v2_00_0051c9e0` and `FUN_0051ca95`. Read from the user's
`Empire Earth.exe` (each multiplies a degree constant by π/180, `0082c6dc`):

| Global | Value | Constant | Use |
| --- | --- | --- | --- |
| `0091328c` | 30° | `0082c710` | field of view, across (§9.2: x scale `1 / tan 15°`) |
| `00913288` | −5° | `0082c714` | pitch at the nearest zoom (`low`) |
| `00913284` | −35° | `0082c718` | pitch at the farthest zoom (`high`) |
| `00913280` | 0 | `fldz` | mode 3's pitch at zoom 0 |
| `0091327c` | −35° | `0082c718` | mode 3's pitch at zoom 1 |
| `00913278` | 25° | `008278ec` | the slope below which `FUN_0051d04a` scales its clip distance |
| `00913274` | 0 | `0082c6f8 − 0082c6fc` (85 − 85) | that distance's extra reach |

The camera's mode (`camera + 0xf4`, from the option `DAT_00918dc4`, cycled by
`EEUIEMGTogglePerspective::ProcessEvent` 0064a20d) names its zoom law; the toggle's messages
(string-table ids 0x21a7 to 0x21a9 in `Language.dll`) are "Normal Zoom Mode" (0, the pitch linear
in the zoom), "Epic Zoom Mode" (1, exponent 0.3: the pitch flattens quickly as one zooms in) and
"\"Isometric\" Zoom Mode" (2: the pitch is left as it was). Mode 3 is the cinematic camera
on a unit (`part-001` near 1400). The option's default is 0 **[likely: the toggle's
order]**.

So in normal mode, at the farthest zoom the camera looks 35° down from 20.5 units behind the
point it looks at, and at the nearest 5° down from 0.1 in front of it. That point is set when
the camera is centred (`FUN_0051ec85`): 0.4 (`0082c6d4`; 0.1 in mode 3, `0082c6d0`) above the
terrain mesh's height there, or 0.4 above sea level where the ground plus 0.4 is below it, but in the
scenario editor (`0091986c`), whose point stays 0.4 above the bed (`view::scene::look_height`); the
top-down view (`00919461`) keeps the height given. The rear plane is 35 (§9.4); the front
plane is the nearest of three ground distances along the view's edges (`FUN_0051ce31`,
`FUN_0051d04a`), at least 0.1 and at most the rear **[sure for the rule; the port keeps 0.1,
which a float depth buffer can afford: with buildings lifted 0.01 (§10.4) their ground plates
stay whole at the farthest zoom,
`view::scene::tests::a_lifted_ground_plate_does_not_fight_the_terrain`]**. At 30° across and a 4:3 view, the farthest zoom shows
about eleven tiles across at the point looked at, comparable with the top-down view's 13.5
(§9.4), and its top edge meets the ground about 29 units away, inside the rear plane.

The default mode is 0, normal: `EECameraControl`'s constructor (0051ca95) clears `+0xf4`, and
only the toggle (and the editor's close, restoring the toggle's last choice `DAT_009193c4`)
changes it **[sure]**. It lasts from game to game of a run: a game's start (0051e3fa) only turns a
cinematic's mode 3 back to 0. The port hands it from each game's process to the next
(`crate::kept_options`). So in normal play the pitch is linear in the zoom: −5°, −12.5°, −20°,
−27.5° and −35° at zoom 0, 0.25, 0.5, 0.75 and 1.

The original plays only through this camera: the top-down view (`DAT_00919461`) is set
only while `EEGraphics::virtual_9` draws the whole map in tiles, and put back after. The port
(`view::scene::Camera::perspective`, `Lens::Perspective`) has the normal zoom mode and starts
every game with it, so the zoom keys and the wheel tilt it as in §9.5 (`--zoom Z` starts at
level Z); the top-down view stays for the tools and the tests (the editor had it until 2026-12-25; its
camera is now the original's, `Camera::editor`, `notes/camera_input.md`). The world fog it turns on is ported (§7), and the sky
dome (§10.2, `view::sky`).

The zoom modes are ported (`view::scene::ZoomMode`, F2 through `crate::hotkeys`;
`notes/interface.md` 9.2): `CameraPitchForZoom` (0051da2d) takes the pitch as `low + (high − low)
× (1 − (1 − zoom)^e)` with `e` 1 in the normal mode and 0.3 (`_DAT_0082c728`, a double) in the
epic, through the C library's `pow` on doubles; `FUN_0051ddd7` neither sets the pitch nor keeps
the zoom level in the isometric mode, so there the zoom keys and the wheel leave the camera as it
was. Turning the camera (`Rotate`, `Revolve`, `EEUIERotateCamera`) acts only in the isometric
mode inside the scenario editor, where the port has it (`crates/app/src/editor_camera.rs`).

---

## 10. The frame: passes and their state

### 10.1 Order **[likely]**

Rendering runs on its own thread: the game posts messages to it (`TSThread::Post`; 0x406
clears the list of render objects, 0x404 appends one). `FUN_00504daf` builds the list in this
order: `EEROEffects`, `EEROTerrain`, `EEROGroundShadows`, `EEROUnits`, `EEROWater`,
`EEROUserInterface` (`FUN_00504e21` is the same without the interface). Each has a
pre-pass slot and `Render` (slot 2). Pre-passes seen: `EEROEffects` clears the depth buffer to
1 over the view; `EEROUserInterface` clears depth to **0** over the interface panels, so later
3D drawing (all depth-tested less or less-or-equal) cannot land under the HUD; the
ground-shadows pre-pass clears colour (four rectangles) and runs `Light` on the terrain
(`FUN_0050130d`).

Every pass reads and restores the alpha reference; most restore what they change.

### 10.2 Terrain, sky, overlays on the ground (`EEROTerrain::Render` 00508390) **[sure]**

1. Terrain: blend (4,5), z test+write, z less-or-equal, alpha test off, colour source
   vertex, culling none, lighting off (`FUN_00504881`), world fog on (perspective only);
   `Draw(terrain)`.
2. Sky: fog off, blend (1,0), z test only, lighting on with white ambient; rear clip 20,000
   and depth range [1, 1] so the sky dome lands at the far plane and shows only where nothing
   was drawn; `DrawSky(sky model)`. The dome's colours follow the time of day as the fog's do
   (`FUN_00509219`, §7): it sets 20 vertex groups by four tables of 17 keys each, groups 0 to 3
   and 4 to 7 the fog's own colour (`00912910`), 8 to 11 from `009129dc`, 12 to 15 from
   `00912aa8`, 16 to 19 from `00912b74`. The "dome" is a box built in code
   (`LoadSkyAndAreaEffectAssets_0050750a`, the engine model "sky model", 20 vertices and 36
   triangles; `FUN_00509219` places it): five rings of four vertices, ring `r` being vertices
   `4r` to `4r + 3`, at heights −4500, 0, 150, 1000 and 10,000, each ring's corners 10,000
   (`00827c60`) out from the map's corners, one along each axis: `(−10000, H)`, `(W, N + 10000)`,
   `(N + 10000, W)`, `(H, −10000)`, with `W` the map's width (`+0x1816f8`), `H` its height and
   `N` their sum (`+0x1816fc`). The triangles: for corners `c` = 0 to 2 and rings `r` = 0 to 3,
   `(4r + c, 4r + c + 1, 4r + c + 5)` and `(4r + c, 4r + c + 5, 4r + c + 4)`; from corner 3 back
   to 0, `(4r + 3, 4r, 4r + 4)` and `(4r + 3, 4r + 4, 4r + 7)`; the top `(16, 17, 18)`, `(16, 18,
   19)`; the bottom `(0, 3, 2)`, `(0, 2, 1)`. The tables, read from the loader's stores (constants
   from the user's `Empire Earth.exe`): at 150, orange (0.941, 0.69, 0.259) at keys 0, 8 and 16,
   the horizon's pale blue for 1 to 7, (0.023, 0.11, 0.185) at 9 and 15, (0.008, 0.031, 0.125)
   for 10 to 14; at 1000, (0.302, 0.267, 0.349) at the turns, (0.2, 0.29, 0.659) by day,
   (0.008, 0.031, 0.125) at 9 and 15, black for 10 to 14; overhead, (0.008, 0.031, 0.125) at the
   turns, (0.1, 0.15, 0.325) by day, black for 9 to 15. `DrawSky` (10004784) is the plug-in's
   model draw. The port (`view::sky`, drawn in `crates/app` `scene::record_frame`) builds the
   same box and colours in the perspective view, but draws it first, depth off, under the
   terrain **[the port's order: the same picture, see the module]**, and with a front plane at
   1000. If clouds are enabled (`DAT_00919453`, on by default): blend (4,5),
   ambient `DAT_00912594`, `DrawSky(cloud model)`; the cloud model's UVs scroll each frame
   (`FUN_00508a49`). Restore the rear clip and depth range [0, 1].
3. Ground highlights: culling counter-clockwise, blend (4,5), z off, no texture, the fog off
   and lighting on with the sky's (or clouds') ambient and no light, colour from the vertices;
   `DrawTerrainHighlight` for the current form's brush rectangle (colour `DAT_00912c48`, white,
   alpha 0.5) and for the map's listed highlight areas. Read in full (renderer 16, ported as
   `view::highlight`): the form at `DAT_009197a0 + 0x130` keeps at `+0x244` an
   `EEUIFSEBrushGroup` whose first four floats are the rectangle (top `y`, left `x`, right `x`,
   bottom `y`) and whose byte `+0x2c` shows it; the render copies it (`GERectangle::operator=`),
   floors each bound and passes them as `U2DRectangle<long>` with the colour and `0082c3bc`
   (0.5). `DrawTerrainHighlight` (`DX7HRTnLDisplay.dll` 100061ca) walks the rows from the bottom
   bound to the top and the columns from the left to the right, all included, skips a tile
   outside the mesh's drawn window (its rows, their visible spans, and a flag for each of the
   four corners), and writes six unshared vertices a tile, `(x, y)`, `(x, y + 1)`,
   `(x + 1, y)`, `(x, y + 1)`, `(x + 1, y + 1)`, `(x + 1, y)`, at the mesh's camera-space
   positions (the shallows' drop included), no normal, no texture coordinates, one colour
   packed `a r g b` from each float times 255 rounded (`fistp`, ties to even: 0.5 is 128),
   0x197 tiles a lock of the vertex buffer. With no light and the colour source the vertices,
   the lit colour is the vertex colour times the ambient, white for the sky
   (`SetLightingPresetWhite` 0050496b) and at least white for the clouds, so the vertex's own
   **[sure]**. Who sets it: `EEUIFSEBrushGroup::SetHighlight` (0059051e) from a point and the
   brush's radius `r` (`+0x28`), each bound truncated (`_ftol`): centred, `x ± r`, `y ± r`;
   otherwise (`+0x2d` set) the point moved by a half (`00824ad0`) and the low bounds by a
   further 1 (`008254dc`), `x + ½ − r − 1` to `x + ½ + r`. `EEUIFSEElevation::UpdateMouse`
   (005910cf) passes the tile under the mouse, centred; `EEUIFSETerrain::UpdateMouse` (0059c905)
   passes the ground point under the mouse (`FUN_0066326e`), centred only when its paint-type
   button 0xca (mountains, `+0x28 +0x110`) is checked; `EEUIFSEPaint::MouseMove` (0059400b)
   passes its own `+0xb8`. Each hides it with the mouse off the map view (`GERectangle::Contains`
   on `00919480`). `EEUIFScenarioEditor::SelectTab` (0058f1e4) shows it on the tabs whose entry
   in the table at `008adfc0` (0x20 bytes a tab) has its byte `+0x1e` set: Elevation (0x213b) and
   Terrain (0x213c); `LeaveTab` (0058f188) hides it. The trigger area panel
   (`EESETSArea::HandleMouse_0056dccf`, `SetAreaHighlightRectangle_0056dfe4`) sets it to the
   area being picked, from its first tile to the dragged corner, and to a chosen area's
   rectangle. The map's list (`DAT_009183bc + 8`, 0x24 bytes: the rectangle, the colour at
   `+0x10`, the alpha at `+0x1c`) is walked from the last, an entry whose alpha is 0
   (`00824e64`) erased rather than drawn **[nothing found fills it, so nothing known is missing]**. The port draws
   the editor's (`crates/app/src/editor.rs` `highlight`): the elevation brush centred on the
   tile under the mouse, the terrain brush from that tile's centre **[port: the port picks
   tiles, not points]**, and the area being picked, in place of the outline it drew before.
4. Lines on the ground at depth range [0, 0] (always in front, but still masked by the HUD's
   zero depth): blend (1,0), z test only, z less; `DrawTerrainGrid` if the grid is on,
   `DrawGridLines`, `Draw3DLine` for each path; then z less-or-equal. Read in full (renderer
   16): the grid's flag is the pass object's `+4`, which its constructor (00506f7c) clears and
   the scenario editor's T key steps through 0 to 15 and round, Shift+T down (005089c2, called by
   `EEUIFScenarioEditor::UpdateKeyboard` 0058f997), the grid drawn while it is not 0: red lines
   (0xffff0000) from each drawn vertex to the next along each axis (`view::terrain_grid`,
   2026-12-12); the paths' list (`DAT_009128b4`,
   0x18 bytes an entry) is only ever cleared (`BuildObjectRenderQueues_00503b83` at
   00503c75..00503cae, its static initializer 004fff9e) and never filled, so `Draw3DLine` draws
   nothing; `DrawGridLines` draws `DAT_00912900`, which the pass's frame setup (00506fb9) copies
   from the map's `+0x1816c0` each frame (`Vector16_Assign_0049a2f3`), the selection's area
   effect outline that `EESelectedGroup::RebuildOutline_005f969d` builds, with the `AreaEffect`
   texture (`DAT_00912c54`) at the marching phase `DAT_008d2b90`. Ported as `view::area_lines`
   (its module notes give the squares, the segments, the draw and the phase) and
   `crates/app/src/area_lines.rs`: select a finished House and the outline of every House's
   morale reach marches round them.
5. Effects attached to the terrain list (each effect's own draw slot), then restore alpha
   test and reference.

### 10.3 Ground shadows (`EEROGroundShadows::Render` 00506ad8) **[sure]**

Lighting on with white ambient, world fog, alpha reference 0, blend (4,5), z test only,
colour source material, culling none. Shadows are not computed: each object's shadow is a
textured quad model (`StaticShadow`, `FUN_00506851`, 1 × 1, normal up) placed at the object,
lifted 0.01 off the ground (`_DAT_0082c38c`), scaled, given the object's shadow texture and
opacity (`FUN_00506c21`, `FUN_00506d14`). Only when the shadows option is on
(`DAT_00919454`). Then effects in the shadow list.

**The shadows in full [sure].** The square (`FUN_00506851`, the model `StaticShadow`): corners
(−0.5, 0.5), (0.5, 0.5), (−0.5, −0.5), (0.5, −0.5) at height 0 with texture coordinates (0, 0),
(1, 0), (0, 1), (1, 1), triangles (0, 3, 1) and (0, 2, 3), material white and opaque. Its
picture is the graphic's shadow texture (`dbgraphics`' last string, graphic `+0x188`, loaded to
`+0x278` by `LoadGraphicModels_004d29bc`; the string before it, `+0x184`, would load a shadow
model into `+0x274`, which the draw prefers, but no graphic in the install names one). 735 of
the 858 graphics name a picture, 448 of them `sha_unitdefault_00T`. Its size is the class's
`+0x468` = `dbobjects` 0x1f8 (`shadow_size`: 0.3 to 1 for most units, 2.6 to 7 for buildings;
`+0x46c`, 0x1fc, is copied beside it and never read).

Two lists, both maps keyed by the picture, so each draws in runs of one picture:

- Trees (class `+0x619`, resource type 3 **[corrected 2026-12-12: not every `EEUnit`]**), list
  `008d2cf4`, filled by `FUN_00501dff` and
  `FUN_00502224` (the static objects' render records), drawn by `DrawGroundShadows_00506c21`:
  the square unturned, at the object's drawn place and the ground's height there plus 0.01,
  scaled by the size, which is 0 (no shadow) when the tiles at (x − 1, y − 1) and (x + 1,
  y + 1) both hold a tree (`FUN_00502200`: any unit there whose class has `+0x619` set).
- Units (`EEComplexUnit`), list `008d2cd0`, filled at the end of `FillRenderRecord_00502622`
  (`mov ecx, 0x8d2cd0` at 0050359c), drawn by `DrawGroundShadows_00506d14`: skipped for unit
  class 10 (submerged ships) and when the record's size (`+0xf0`, the class's while the unit has
  hit points, else 0) is not above 0; turned by `UMArcTan2` of the record matrix's first column
  (the unit's facing, or the camera's turn for a class that faces it); placed at the unit's x
  and y and the record's ground height (`+0xf8`) plus 0.01; scaled by the unit's scale over its
  class's (`+0xe8` over class `+0x42c`) times the size times `min(1 − (z − ground) · 0.1, 1)`
  (`DAT_008254dc`, `DAT_0082c390`), so an aircraft's shadow shrinks as it climbs (and turns
  inside out past 10 tiles: nothing clamps it below); opacity the record's (`+0xfc`).

The state as set by the pass: blend (4, 5), z test without write (2), colour from the material
(white, lit by the white ambient), alpha reference 0, culling none, world fog.

**The trees' scatter [sure].** The same two record builders place each tree
off its footprint's centre by an eighth of its size (`DAT_0082b380`) times (id mod 3) − 1 across
and ((id ÷ 3) mod 3) − 1 up, `id` its unit id, and draw it at its class's scale times
1 + (id mod 11) · 0.025 (`DAT_0082c2f4`), so that a wood is neither a grid nor one size. They
also sway a tree whose model has two frames or more: a fraction
(cos(π/2 − ((t + 8 · id) mod 360 − 180) · π/180) + 1) / 2 between frames 0 and 1, `t` a counter
`DAT_009128e8` that `BuildObjectRenderQueues_00503b83` raises by 2 whenever more than 33 ms have
passed since it last did **[sure]**. The record's current frame is 1 and its next 0 (the second
builder, for a remembered object, its own frame and the one after), and the fraction is passed
to `SetFractionalFramePosition` whatever the smooth-animation option. The port sways them
(`view::model::sway`, `Pose`; `crates/app` `scene::shown_units`): each vertex's position and
normal moved the fraction from frame 1 toward frame 0, the counter stepped by 2 every 34 ms of
the clock rather than by frames drawn, and the fraction rounded to 32nds so the GPU path can
keep each step as a retained mesh **[port]**.

The port (`view::shadow`, `crates/app` `shadows`, drawn in `scene::record_frame` after the
terrain and before the water and the units) does all of the above but the shadow-list effects
and the record's opacity (always 1: the port fades no units), and draws only when the options'
Display Shadows is on. It scatters and sizes the trees as the original does.

### 10.4 Units, buildings, markers (`EEROUnits::Render` 0050d90e) **[sure for state; roles likely]**

1. Ground markers (`FUN_0050b348`, `FUN_0050ac6d`, `FUN_00509e00`): depth range [0, 0], z
   test only, z less, colour source vertex, blend (4,5), culling none, lighting on, white
   ambient (`SetLightingPresetWhite` 0050496b: white times the scene's brightness, no sun).
   There are no target rings **[sure, corrected 2026-11-27]**: `DrawGroundMarkers_0050ac6d`
   draws the selected units' rings (list `008d2d14`; the ring model `00912d44` of the size
   band that holds the record's selection size `+0xec`, thresholds 0.75 and 1.5 at
   `008a8194`, scaled by 1.3 times it, at the unit's own transformation; a class with `+0x5d4`
   bit 0, one that flies, waits for step 4),
   then, only while the debug flag `00918e9c` is set, a ring of the inner collision sphere
   (`class+0x474`) under every unit; `DrawGroundMarkers_0050b348` draws the selected objects'
   rings (list `008d2d24`, at the object record's place and its ring scale `+0x14`); and
   `DrawGroundMarkers_00509e00` draws the **morale gauge**: under every unit drawn whose
   record's `+0x140` is not 0 and whose selection size is above 0, the `area effect` model, a
   half disc of radius 0.5 in seven wedges of π/7 (`_DAT_0082c454` = −π/7) on its −y side,
   turned by the camera's heading (`009125c4`, so it lies toward the viewer), scaled by the
   selection size, textured `UnitAreaEffectCircle` at `(x + 0.5, 0.5 − y)`. Its triangles,
   in the model's order, are the wedges between spokes 3–4, 4–5, 2–3, 5–6, 1–2, 6–7 and 0–1
   (spoke `k` at `k` steps from +x): the draw colours the first `+0x140` of them green
   (`00912d00`, (0, 1, 0)) and the rest pale blue (`00912d10`, (0.537, 0.678, 1)), so the
   gauge fills from its middle outward; three more triangles have every corner at the centre.
   `FillRenderRecord_00502622` sets `+0x140` from the unit's received effects (`+0x100`): slot 6
   of the first of kind 2, 5 or 6 (morale, morale from buildings, from military heroes), its
   strength, while the unit has hit points; 0 otherwise. The port draws it (`view::markers`,
   `crates/app` `scene::gauges_of`) from the unit's received morale (`game::areas`), first in
   the units' pass.
2. World fog. Colour source material. Trees (class `+0x619`, records made by `FUN_00501dff`;
   `FUN_0050b235` over two lists, culling none) and everything else, buildings and resources
   among it (records of `FillRenderRecord_00502622`; `FUN_0050b9a4` over two lists, culling
   clockwise) **[sure]**. A sail is two faces in one place, one each way round: drawing both
   fights for the depth, as the port did until 2026-12-23. Per object: lighting preset
   (§6); alpha reference = the object type's value (`class + 0x300`), or 0.03 while the
   object is fading; z test only when opacity ≤ 0.6 (`_DAT_0082c418`), else test and
   write; `GEModel::SetOpacity`, texture and per-material textures (player colours come from
   swapping material textures **[likely]**), animation frames; `Draw(GEModel)` with the
   type's LOD scale (halved or forced to 1 by the detail option `DAT_00919418`). Nothing in the
   pass keeps a building's ground plate (the flat dirt and stone at its model's foot) off the
   terrain: no `ZBIAS` (neither plug-in ever sets render state 0x2f), no decal pass, the same
   less-or-equal test and depth writes as the terrain. The placement does it: a building that
   levels the ground stands 0.01 above the level (`FlattenGroundUnderBuilding_0061d80b` adds
   `DAT_00832078`, `notes/world.md` 5.1), and the granaries 0.01 above their ground's mean
   **[sure]**. The port lifts the same buildings by `game::units::BUILDING_LIFT` when it
   places them for drawing (`crates/app` `scene::live`); without it plate and terrain fight.
   Translucent
   objects (opacity < 1) use blend (4,5) when the card can modulate texture alpha; otherwise
   additive (1,1) with ambient intensity × 0.59 × opacity, a fallback. Optional per-unit fog
   tint (§7).

   **Projectiles (2026-12-20).** Complex units like any other, so each is its class's model under
   its own transformation (`u+0x130`: the arc's pitch and yaw, or the way a missile points),
   seen by its own tile, in flight and, lying where it fell, until it has rotted
   (`notes/combat.md` 2.5.5): whole, then fading over its class's rot time. In the user's data
   arrows and spears rot in 10 seconds, the flaming and big spears, rocks and citizens' tools in
   1, everything else in none, and animations 4 and 5 are one frame, so only those lie to be seen.
   Without hit points they cast no shadow. As one lands its class's effect 0 is made where it is
   (the ground's height if it is under its tile's lowest corner), or effect 5 at height 0 when it
   fell in water, and `sound_5` plays there (00607b11, 00605e9b). `crates/app/src/projectiles.rs`;
   until then the port drew each shot on a made-up 45° arc toward where its target stood, let one
   whose target had died vanish in the air, dropped it as it landed, and landed it in silence.

   **The opacity (`ComputeObjectDrawOpacity_005044d7`) [sure for the branches read].** 1,
   except: with the see-through option `009125c8` at 2, a class with `+0x618` at 0.35
   (`DAT_0082c2f0`), and at 1 a test through the class's slot 16 (a tree with a unit behind it: `crates/app/src/see_through.rs`); a unit in
   UnitRotting (action 6002) at its rot timer over its class's rot time (`u+0x2a8` over
   `class+0x548`, `notes/units.md`), so a body fades out as it rots; a cloaked unit (not in
   the editor, `0091986c`) at its own fade `u+0x218` (`game::cloak`: toward 0.6 hidden, 1
   seen, 0.4 / 750 a game millisecond), as it is for its owner, a player its owner is allied
   with (`owner+0x9e4` toward the viewer 0) or a defeated viewer (`+0x467`), and for anyone
   else `(o − 0.6) / 0.4 × 0.6` (`DAT_0082c314`, `_DAT_009128c0` set at 004fff7a) clamped to
   [0, 0.6]; then, for a building (class slot 21 is true for `EEUCBuilding` alone), outside
   cinematics and through the perspective camera, the lesser of that and the distance from the
   near plane to the nearest point of the sphere round the model's centre over half a tile
   (`_DAT_0082c30c`), not below 0 **[sure]** (`view::model::near_opacity`). A unit is drawn below 1 through `DrawUnits_0050b9a4` and
   `FUN_0050b4ac`: `GEModel::SetOpacity`, the alpha reference 0.03 (`_DAT_0082c414`) when the
   opacity is under the graphic's (`+0x300`), depth not written at 0.6 and below
   (`_DAT_0082c418`). Its shadow takes the same opacity (§10.3). The port draws the cloaked
   fade (`view::model::{cloaked_opacity, translucent}`, `crates/app` `scene::drawn_opacity`),
   with peace standing for alliance, and the rot fade (`view::model::rotting_opacity`).

   **What the port drew otherwise until 2026-12-12, read from the pass's callees [sure].**
   - *Every* model is blended (4, 5), whole ones too, and tested above its graphic's alpha
     reference (`+0x300`, `dbgraphics`' `alpha_test_reference_percent` over 100: 703 graphics at
     50 %, 43 at 90 %, the trees among them, 110 at 0), or above 0.03 when its opacity is below
     that reference (`DrawObjectModel_0050ae59`, `DrawRenderRecord_0050b4ac`): `view::model::tested`.
   - The objects' lists hold trees only: class `+0x619` is set where the resource type (`+0x568`)
     is 3 (`EEUnitClass::EEUnitClass` 0061c35b). The scatter and size by id, the sway, the shadow
     a thick wood drops and the objects' light are the trees'; mines, bushes, rocks and the rest
     go with the units.
   - The trees' light (§6) keeps the units' colours, because `RestoreObjectLighting_00504c8b`
     puts them back for each object; only the sun's direction differs, its vertical part ten
     times over: `Sun::over_trees`.
   - Half light (`SetObjectLightingHalf_00504d17`) goes to everything drawn from memory
     (`FUN_00502224`, `FUN_005035ad`) and to nature's animals and resources on explored tiles out
     of sight: `Sun::halved`, `scene::Placed::dim`.
   - The order: trees, units, fading units, fading trees (`scene::pass_of`).
3. Blend (4,5); per-player overlays drawn by `FUN_0050a4a1`: fog switched to a per-call
   setting, colour source vertex, depth range [0, 0], z test only, z less, then 64-segment
   screen-space line loops (`Draw(GELine*)`, count 0x40) **[likely: selection outlines]**.
   **Corrected 2026-12-12:** the overlays are the placement ghosts (`DrawPlayerOverlays_0050a4a1`
   over the records at `008d2d04`) **[sure]**: the ghost's model whole, under red fog (1, 0, 0)
   at strength 0.6 where it may not stand (record `+0x144` 0), then, for a building (class slot
   21), its footprint's outer edges in green (`00912cb8`) and, over them, the edges of its
   blocked tiles (record `+0x388`, a byte a tile) in red (`00912ca8`), each tile toggling its
   four edges so that one between two blocked tiles is not drawn. The lines follow the terrain's
   corner heights, textured `DottedLine` (texels whole, dim, dim, whole, whole, dim, dim, whole,
   dim being 0x59) three times a tile (`_DAT_00825ac4`) from the marching phase `008d2b90`.
   The port: `crates/app/src/placement.rs` (`footprints`, `draw_footprint`, `BLOCKED_TINT`).
4. The flying units' rings (`FUN_00509d0b`): depth range [0, 1], z test only, the rings' state
   otherwise: each selected flier's, after the units, at its transformation in the air, scaled
   by the selection size alone, always the first ring model **[sure, corrected 2026-12-12: it
   was read as a health bar pass]**. Health bars (`FUN_0050bc0b`): depth range [0, 0], z test
   only, blend (1,0), culling none; 2D rhombi (`GERhombus`) for bar background and fill
   (`FUN_0050af9b`), sized from the screen (minimum 24 pixels wide).

**Where a health bar stands and its colours (`DrawHealthBar_0050af9b`) [sure].** The bar's
point is the graphic's `+0x170..+0x178` times the unit's scale (render record `+0x10`), carried
through the unit's transformation and projected (`FUN_0050dd81`); the bar is centred on it
across and raised by its fixed height above it. The graphic's point is set as the graphic
loads (`FindPlayerColorMaterials_004d2f81`, run for each of its 14 animations' models): each
model of the hierarchy is placed by its own first frame's transformation in its parent's, and a
model with a tag point whose name starts `status_bar` puts the point there (frame 0's position,
transformed); any other model raises the point's height to the top of its first frame's
bounding box (`GEModel + 0x110`, the box's greatest z at `+0x14`), placed the same way, so an
untagged graphic's bar stands over its origin at its tallest part. The walk is a node, then
its children first to last (the recursion at the function's end), and every tag in a node
whose name matches sets the whole point, so across the nodes and the 14 models in slot order
(each slot's own model, or the graphic's for a slot with none) the last `status_bar` tag walked
sets the point and later boxes only raise its height (`view::model::status_bar_walk`,
`app::scene::bar_heights`). No model in the user's install names a `status_bar` tag (the
boxes decide). The colours are static: the rhombus
`00912d58` takes `00912cb8` = (0, 1, 0) and `00912d5c` takes `00912ca8` = (1, 0, 0) (the
`mov ecx` before each `GERhombus::SetColor` at 0050b031 and 0050b042, read from the bytes; the
triples set by static initializers 00509bb5 and 00509be5). Full health draws only the green
rhombus, none only the red, and in between green from the left over the health's share and red
after it. The plain bar's red does not end at the bar's end: its left is the green's right,
`left + width × share` unrounded, and its right is `left + width − round(width × share)` (the
machine code at 0050b1a1 to 0050b1c7: `fistp` of the product, then `fadd` of the left to the
width and `fisub` of the rounded product), so below half health a gap of background is left at
the end and above half the red runs back from the green's right over all but the green's first
`width − round(width × share)` pixels; drawn with culling off and depth not written, the
inside-out rhombus is filled all the same **[sure for the arithmetic; the look is the port's
reading of the device state]** (`select::plain_bar`, 2026-12-14). Only a selected tree shows
this bar. `FUN_00509fdd` stacks further bars upward (one bar height each), with the same
pair for health and a dark blue (0, 0, 0.7) over white (`00912c78` from 00509c75; `00912c68`
= (1, 1, 1) from 00509ca7, read as black until renderer 13) for a second measure. The second measure is mana **[sure]**: `FillRenderRecord_00502622` sets the record's
`+0x100` to the unit's mana (`+0x2d0`) over its maximum when its class regains mana (`+0x57c`
not 0), else −1, and `FUN_0050b41f` draws that bar at row 0 when it is not negative, then the
record's list of health shares (`+0x5c`: its own first, then its passengers' when the viewer
owns it or is allied with its owner, `select::Selection::passengers_health`) at
rows 1 and up; a row is the bar's lift (`008a81b4`) higher, and row 0 stands at the point
itself (the plain bar of `DrawHealthBar_0050af9b` one lift above it). `FUN_00509fdd` floors the
bar's left (the point less half the width, `width >> 1`) and top, and draws each part of a bar
as two rhombi, three quarters (`0082c420`) of the part then the rest, each at least a pixel
wide; the first has its top right corner in `00912c88` = (0.9, 0.9, 0.9) (static initializer
00509c45), the second its top left, so a highlight sits where they meet. A rhombus's corners are
top left, top right, bottom left, bottom right (`GERhombus::ComputeRotation` 10036844: `(left,
top)`, `(right, top)`, `(left, bottom)`, `(right, bottom)` from the rectangle's four floats),
coloured by `SetColorPerVertex` in that order and drawn as triangles (0, 1, 2) and (2, 1, 3).
A full or empty bar is its colour's two rhombi; a partial one the filled part's two, then the
rest's. `DrawHealthBars_0050bc0b` draws these status bars (`FUN_0050b41f`) for the selected
complex units (list `008d2d14`) and the plain bar for the selected simple ones (`008d2d24`).
The port (2026-11-28, renderer 13: `crates/app` `select::health_bars`, `shaded_bar`,
`gouraud`) does the same (the plain bar for trees alone since 2026-12-12: another simple
object's record joins `008d2d14` with no mana and an empty health list, so a selected mine or
bush has a ring and no bar), filling each rhombus's two triangles at whole-pixel centres (left and
top edges in) with the corners' byte colours interpolated and rounded as `render::raster`
rounds, and the plain bar for simple units.

Then (`DrawHealthBars_0050bc0b`'s end) the single hovered unit's: `FillRenderRecord_00502622`
keeps in `DAT_00912530` the record of the unit under the mouse (its `param_4`) when the viewer
has not selected it, outside the editor, with its health shares and mana filled as a selected
one's, and the draw gives it `FUN_0050b41f`'s status bars after the selection's; its simple
counterpart `DAT_00912534` is cleared every frame (00500d10) and never set, so a hovered object
shows none **[sure]**. The port (renderer 14, `select::health_bars`'s `hovered`, the unit
`Selection::under` the mouse finds over the world, not over the panels or a form, and in
sight) draws them so.

The port (`view::model::status_bar_point`, `crates/app` `scene::bar_heights`) walks the class's
model and its animations', keeps only the point's height (the sideways offset is zero without a
tag), and draws pure green over pure red. Since 2026-12-12 the point is carried through the
place the unit is drawn with (`select::bar_point`): its height in the air, its pitch and roll,
a hull's bob and a site's rise. Before, a flier's bars stood over the ground beneath it.
5. Culling none; effects in the unit list; restore the alpha reference.

### 10.4.1 The text over units (`EEROUnits` slot 3, 0050dc3a) **[sure unless marked]**

Outside the editor's camera flag (`00918ea0`) slot 3 runs `FUN_0050bd9d` over the frame's 512
render records (`008d2d30`, 0x148 bytes each, `DAT_00912538` of them), then calls slot 3 (`+0xc`)
of each effect in the list at `008d2c88` (only `EEE3DGoal` writes there, which is never made). For each
record:

- Nothing unless `+0x11c` is not 0: `FillRenderRecord_00502622` copies the unit's current
  action's id there (`u+0x1e8` → `+0x24`, 0 with no action or for a plain object).
- The record's text (`+0xc8`, a `UWideString` cleared every frame) is compared with the empty
  string (`008cf49c`): a text that is not empty and starts with a space is drawn at the record's
  place (`+0xc`, `+0x1c`, `+0x2c`). No record is given one: the record of the unit under the
  mouse gets its class's name (`u+0x34` → `+0x4c`, 00502d8a), and `DAT_00912d60`, which would give
  every unseen record its class name (00502f2a), is never written. So this branch draws nothing.
- Otherwise only the record kept in `DAT_009128a4` draws: the hovered unit's (`*param_4`, the
  same record `DAT_00912530` keeps for its status bars, §10.4) when its owner is neither player 0
  nor the viewer (`00918374[00918e84]`, 00502ed4). Its text is `sprintf("%s")` (008a6a60) of
  `DAT_00912890`: the owner's name (`player+0x24`) when `EEPlayer` slot 29 (`IsHuman`) says so or
  its civilization is untouched (`FUN_00521b3b`: `EECivilization +0x3d`, set by the constructor,
  cleared by `Buy` and `SetName`), else the civilization's name (`player+0x488`).
- It is drawn through a `GEText` (`GEText::GEText` 10007759: the location, background and
  foreground colours, the extent rectangle `+0x20..+0x2c`, the text `+0x30`, the font `+0x44`,
  the alignment `+0x48`, transparency `+0x4c`): the font `gFontTahoma9` (`DAT_00919818`), or
  `gFontTahoma12` (`00919820`) from 1280 pixels across, `gFontTahoma16` (`00919828`) from 1600
  (0050bec7). The fonts are `UIFontTable::FindOrCreateFont(string 4 of the language DLL, 0, 2,
  size)` (00537d7c..00537e38), a `GEFont` whose `CreateFontA` height is `-size` (an em of that
  many pixels), weight 400, anti-aliased (quality 4). Alignment 1, transparent, the foreground the
  record's colour (`+0x40`, the owner's `player+0x438`).
- Its place: the status bars' point (the graphic's `+0x170` times the record's scale `+0xe8`,
  through the record's transformation, projected by `ProjectPointToScreen_0050dd81`) across, and
  down `(y − n × 5) − 10` (`DAT_00825acc`, `DAT_00825ad0`), `n` the record's health rows
  (`+0x5c`, reset to one every frame by 00500d10; the unit's own, then its passengers' when the
  viewer is its owner or allied with it). `DX7Rasterizer::Draw(GEText *, GERectangle const &, ...)`
  (dx7 display 100035ff) takes half the GDI extent from x for alignment 1 and hands x and y to
  `ExtTextOutA` truncated (`FUN_1000ee9e`), with `ETO_CLIPPED` and the rectangle floored.
- Its clip (`UIForm::DrawClippedText` on the game form, `DAT_009197a0 + 0x12c`): with the panel's
  line at `height × 0.7135` (`DAT_0082c44c`, 548 of 768) and the side panels `width × 0.1807`
  (`DAT_0082c450`, 185 of 1024) wide, a text whose `top + extent` is above the line is clipped to
  the screen above it; one whose `top − extent` is not above it is clipped to the band below the
  line between the side panels (the left one only while `DAT_00912ff0`, set at 0050deba when the
  viewer has a selection or a default unit); one across the line is drawn in both. (A
  `GERectangle` is bottom, left, right, top; the screen's is `008d2778`.) In the editor the whole
  screen and the editor's form (`+0x130`).

The port (renderer 17, `crates/app/src/unit_names.rs`, `view::font::draw_text_within`) draws
the hovered unit's owner's name so, in the in-game form's Tahoma, over the same point its status
bars stand on (`select::Selection::bar_point`), with one health row, as its bars have **[port:
an ally's passengers' rows are not counted, as their bars are not drawn]**; GDI's measures are
taken from the TrueType file (each glyph's advance rounded, the ascent and descent rounded).
The civilization's untouched flag is not kept: a computer player's name is its civilization's
when that has one, else its own **[port]**.

### 10.4.2 The tint (`DrawUnits_0050b9a4`) **[sure]**

`FillRenderRecord_00502622` copies a complex unit's `+0x33d` into the record's `+0x146` and, when
set, its colour `+0x1ac..+0x1b4` into `+0x4c` and the strength 0.6 (`_DAT_008257cc`) into `+0x10c`.
`DrawUnits_0050b9a4` draws such a record with fog switched on in that colour over the range
`start = d − 500 × 0.6`, `end = start + 500` (`_DAT_0082c410`), `d` the camera depth of the
model's centre (the animation's model's `+0xc8` through the record's and the camera's
transformations), and restores the world's fog after: so the model is 60 % its colour, in either
camera (the world's fog is perspective only). Who sets `+0x33d`: the gate placer
(`FUN_0060331e`) on every wall piece a gate can replace, with green (`009416e0`, (0, 1, 0), static
initializer 00601f6f), cleared with white (`009416d0`) by `FUN_00603135`; and Time Warp
(`EECCTimeWarp::Update` 004ad00d) on its target from its first graphic on, blinking the colour
between purple (`008cf8e8`, (0.484375, 0, 0.734375)) and black (`008cf8d8`): the flag is set
in the tick that crosses the class's `+0x44` (600 ms in the data); from then each tick counts
the instance's `+0x5c` down by its milliseconds and, at 0 or below, swaps the colour (black when
it is purple, else purple, `FUN_004ad296`) and starts the count again at a tenth of `+0x48`
(`DAT_008254f0`), a fortieth (`DAT_00825534`) once the elapsed time passes half of `+0x48`
(`DAT_00824ad0`): 300 ms, then 75 ms, with the data's 3000. The unit's constructor sets the colour white (005e8504) and `Reset` clears the
flag (005ecf8e).

The port (renderer 17): `view::model::tint_fog` and `tinted`, the scene's placed units carrying
a tint (`scene::Placed::tint`), the gate placer's marked pieces tinted green
(`crates/app/src/main.rs` `tint_marked`); compared on OpenGL and Metal (`gpu_compare::tints`).
Time Warp's blink (renderer 18, `crates/app/src/warp_blink.rs`) replays that count from the
calamity's elapsed time at the world's present tick length **[port: a speed changed during the
warp shifts it]**, and tints the warped unit as the gate's pieces are tinted.

### 10.5 Water (`EEROWater` slot 2, 0050e1f4, read from disassembly) **[sure]**

Alpha reference 0, blend (4,5), z test only, z less-or-equal, colour source vertex, culling
none, lighting off, world fog; `DrawWater`; then effects in the water list. Water is drawn
after units so submerged parts of ships show through it. The port draws it there too
(`crates/app` `scene::record_frame`).

So a ship must stand on the water: `FillRenderRecord_00502622` copies a complex unit's
transformation whole, and `EEUCNaval::InitializeUnit` (006064c7) commits a new ship at height 0,
`EEPMNaval::ApplyHullBob` (0054ecf5) moves it between there and its class's bob under it, and it
sinks from there. A submarine or a sea animal is at its own depth. Only the ground shadow takes
the mesh's height (record `+0xf8`, 00506d14), so it lies on the sea's floor. The port stood ships
on the floor until 2026-12-20, under all of the water, so they looked half transparent; they now
stand, are picked and carry their gauges at `focus_points::afloat`'s height.

### 10.6 Effects (27 `EEEffect` subclasses, `Draw` slot 6 and siblings) **[sure for the pattern]**

The common pattern: alpha reference from the effect's type record (`+0x300`) or 0; z test
only (2), or test and write (3) for solid ones (vortex, disease, farm, hurricane, nuclear
cloud, shield, teleport, time warp, virus, volcano); blend (1,1) for glowing effects or (4,5)
for smoke-like ones; colour source material; lighting on with ambient = the effect's current
colour (`FUN_0050fb71` derives it from the effect's colour ramp and the fog state); one or
more `Draw(GEModel)` of camera-facing or shaped quads (texture frame chosen per particle,
`GETexture::SetFrame`); restore fog. Command confirmations and marching lines turn fog off
and use z less. Some effects briefly turn alpha test off (teleport, time warp) or set
culling (hurricane). A particle system (`FUN_004f83a7`, `FUN_004f9569`, `FUN_004f9658`)
uses polygon and vertex arrays (`Draw` slot `0x34`) with colour source vertex, culling none,
z test only, and blend (1,1) or (4,5).

### 10.6.1 The selection's goal marks (`EEGraphicalGoalManager`) **[sure unless marked]**

`EEGraphicalGoalManager::Update` (004fd6c5) runs once a frame: `FUN_004fcdf9` walks the
viewer's selection and, for each unit, its four goal queues, asking `AddGoal` (004fcd9c) for a
mark of one of six kinds, each an effect record: 0 the marching line (record 0x60,
`EEE3DMarchingLine`, type 45), 1 the waypoint (0x62, a 3D icon, type 2), 2 the building's rally
flag (0xd2), 3 to 5 the Airport's fighter, bomber and atomic flags (0xd4 to 0xd6). The `i`th
mark of a kind takes the `i`th effect of the kind's list, a new one appended when the list is
short; `FUN_004fcc29` moves each to its goal's points (a line's two ends, an icon's end) and
`TrimGoals` (004fd659) drops effects from each list's front down to the frame's count. Which
marks a unit asks for depends on its sort: an airplane (unit class 3) every queue's line and
waypoint; the Airport (object 0x42) its queues 1 to 3 (the same rally list) as lines and the
fighter, bomber and atomic flags (the atomic only from epoch 10), spread 0.4 tile (`DAT_0082c238`)
apart along x; a carrier its line and waypoint in the shift mode (player `+0xb49`,
`EEMEnterShiftMode` 004b5f36), its fighters' flag; a building its rally flags and, once the
manager already holds two flags (`GetGoalCount(viewer, 2) >= 2`, a frame late), the lines
between them; any other unit, in the shift mode only, its queue 0's lines and waypoints. A point
is the goal's, lifted 0.02 (`DAT_0082c23c`) and never below 0; an attacked building's is its
footprint's corner, `x + size/2 − 0.25`, `y − size/2 + 0.25` (`DAT_00825450`). The effects are
made visible to their player alone (`+0x2d`, `+0x20`). Ported as `game::graphical_goals` (the
marks) and `crates/app/src/goal_marks.rs` (the lists); a goal the port keeps no point for is
left out, the next line starting from the last point **[port]**.

**The 3D icon** (`EEE3DIcon`, `view::goal_marks::Icon`): `Initialize` (004e89df) takes its
graphic's animation 13 (`+0x384` start, `+0x49c` count, `+0x3f4` milliseconds a frame; the flags,
graphics 819 to 822, step frames 0 to 2 at 275 ms). `Update` (004e8f7d) swings the scale between
the record's two radii by `+0xc4` a frame, carries milliseconds and steps the frame by the
rounded quotient, and ends at the lifetime unless it is 0; `PrepareDraw` (004e8893) tweens by
the carry; `Draw` (004e8c55) draws the graphic's model at the point plus the record's offset
(`FUN_004e9107`), scaled, at the record's opacity: solid when the record's byte `+0xdc` is set
(blend (4, 5), depth written, `SetLightingPresetFixedAmbient_005048bf`), else glowing (one and
one, depth tested, white with the fog's share, turned to the camera's yaw). Every mark's record
is solid. No owner's colour reaches an icon: the draw writes none, and the flags' models
(`models\flag_building`, `flag_fighter`, `flag_bomber`, `flag_atomic`) have no `player color`
material, so a rally flag is its texture's red for every player **[sure]**. The graphics' spinning parts (`FUN_005f8fcc` over the graphic's `+0x18`) turn as the
models' other ones do (`view::orbitals`: the building flag's has one).

The conversion indicator is such an icon on a unit (record 0x5e, "Priest Conversion Indiator",
radii 0.1 and 0.15, no lifetime). `AttemptConversion_005fff1b` makes it on the target
(`CreateEffect_004fae07`) at the first update the priest has the mana for and keeps its handle at
the priest's `+0x2bc`; `FUN_005e9641` ends it on each entry of ConvertEnemyUnit, as the target
converts, on any update with another action, and as the priest dies. Its place is its unit's,
lifted while the unit has hit points by the top of its model's box at the first frame
(`FUN_005ec90c` with 0) and then by the record's offset **[sure]**. The port:
`crate::goal_marks::State::feed_conversions`.
Until 2026-12-12 the record reader (`view::effects::Kind::read`) gave types 2, 35, 36, 66 and 69
no kind, so the live game drew none of the icons, nor the disease, hurricane, virus and shield.

**The marching line** (`EEE3DMarchingLine::DrawPass4` 004ea0ae, `view::goal_marks::draw_lines`):
both ends projected to the screen, a `GELine` white from opaque to 0.3 (`DAT_008254e8`), blend
(4, 5), fog off, colour from the vertices. Compared on OpenGL and Metal
(`gpu_compare_goals`).

### 10.6.2 The effects on units and the spinning parts **[sure unless marked]**

Four of the 3D effect classes stand on a unit and follow it (`view::unit_effects`,
`crates/app/src/unit_effects.rs`). The effect factory (`CreateEffect_004fae07`) makes them for
types 35 (`EEE3DDisease`), 36 (`EEE3DHurricane`), 66 (`EEE3DVirus`) and 69 (`EEE3DShield`). Who
makes them: the plague's functor (004afc69) makes each newly infected unit's class effect 22
(class `+0x3cc`: "Plague (small)", "(med)", "(large)", records 39, 43, 44, or the Nano Virus,
190, on a machine) and the famine's (004afa8f) its class effect 21 (`+0x3c8`, "Leprosy", 40, 45,
46); neither keeps them, so they end by their lifetime or with their unit. `EECCMorale::Update`
(004abc90) makes the Shield Battery's target's class effect 23 (`+0x3d4`, record 153), keeps it
at `+0x74`, and its `End` (004abba1) takes it away. `SpawnStormUnit_004aad83` makes the
hurricane's and the anti-matter storm's second graphic (records 41 and 198) on the storm unit.
The port sees a unit join a contagion as a unit new in its calamity's list **[port]**.

- **The disease** (`Initialize` 004e3816, `PrepareDraw` 004e374e, `DrawPass5` 004e391b,
  `Update` 004e3c55): animation 13 of its graphic (start `+0x384`, count `+0x49c`, time
  `+0x3f4`); while the unit has hit points its progress gains the frame's milliseconds over the
  lifetime, and it ends past 1; it stands at the unit's place; the frame moves by the rounded
  quotient of the carry. It draws at scale radius, depth 3, blend (4, 5), colour from the
  material, the units' light, whole until 0.9 and then `(1 − p) · 10`.
- **The virus** (`Initialize` 004f400e, `DrawPass5` 004f40e0, `Update` 004f44fd): the disease,
  standing at the unit's first `blast_wave` tag (kind 18) through its transformation scaled by
  its scale, or at its place without one (`PlaceEffectAtUnitTagPoint_004ef319`), its texture
  scrolled across by the record's `+0x24` a millisecond, wrapped into [0, 1], added to the
  root's `u`s for the draw (the model's first vertex array, `GEModel + 0x104`).
- **The shield** (`Initialize` 004ef4a5, `DrawPass5` 004ef512, `Update` 004ef85d): at the
  blast-wave tag; no frames; its `v` scroll swings between the record's `+0x28` and `+0x2c` by
  `+0x24` a millisecond; its opacity starts at `+0x34`, jumps to `+0x38` in an update after the
  unit lost hit points, and otherwise falls by `+0x30` an update to `+0x34`.
- **The hurricane** (`Initialize` 004e7f9b, `Draw` 004e80a9, `Update` 004e83d8,
  `GetSpawnPoint` 004e7ed2): a share from 0.1 that grows by 0.0005 a millisecond to 1 while the
  storm has hit points, then shrinks to 0.1 and ends; drawn at radius × share, culling clockwise.
  As its countdown runs out it makes its first child (the anti-matter storm's sparks, 199) at a
  drawn `impact` tag of its own model and draws the next countdown as
  `(0.5 − r) · spread + interval`. The tag's pick, `round(r · n)`, is **[likely]**.

The disease's and the virus's sounds (`FUN_0053bfa4`) are played by
`crates/app/src/effect_sounds.rs`, and each is drawn above its graphic's alpha reference
(10.6.5).

**Spinning parts.** `EEGraphicObject::CollectParts` (004d1ad4) walks a graphic's model, each
node before its children, and lists the nodes `IsOrbitalModel` (005f8e3f) accepts: a name
starting `orbital_`, any case. Each one's rate (`FUN_005f8e8a`) is read from its name: after
`orbital_cw_` (case-sensitive) the number up to the last `_` in degrees a second, negative, or
after `orbital_ccw_` positive, times π/180. Each update steps them (`FUN_005f8fcc`): the angle
gains the clock's seconds (`+0x8c`) times the rate and is wrapped into [−π, π]. The draw turns
the node about its vertical by its angle (`SetOrientationYPR(angle, 0, 0)` as its own
transformation, `GEModel + 8`, applied before its frame's). The 3D icons (`EEE3DIcon::Update`
004e8f7d: the building flags have `orbital_cw_90_1`, a quarter turn a second), the disease, the
virus and the virus and the hurricane step theirs (`view::orbitals`). Compared on OpenGL and Metal
(`gpu_compare_unit_effects`: max 1).

**A unit's moving parts [sure unless marked]** (`view::parts`, `crates/app/src/moving_parts.rs`).
`CollectParts` puts each node on one list: a turret (`turret_`, with case), else a spinning part,
else a wheel (`EEIsWheelModel` 0062890f: a name starting `wheel`, any case). The lists are at the
unit's body (`+0x2ec` the spinning parts'); a unit that changes its graphic keeps its angles by
their places (`FUN_005f1463`); `FillRenderRecord_00502622` copies them into the render record and
`DrawRenderRecord_0050b4ac` sets them on the model before its transformations are prepared.

- *Spinning parts* step in `FUN_005fe930`, called by the updates of airplanes, ships, helicopters,
  priests, helicopter transports and buildings: a land unit's stand still.
- *Wheels* step in `FUN_006054ad` and `FUN_00628935` while the physics action walks, stops or
  turns to a facing (`+0x264` of 0, 4, 5): back by the distance rolled over the radius (half the
  height of the wheel's first frame's box, `EEWheel` 006288a2, at the unit's scale), the distance
  from the top speed times the larger of the speed's and the turn rate's shares (`stats+0xd0`,
  `+0xcc`), none under a tenth; below −π, π is added. Drawn `SetOrientationYPR(0, angle, 0)`.
- *A gate's door*: the first child of a post's model is moved by its frame's translation times
  minus how far the gate stands open (record `+0x147`, `+0x108`), so it slides into the post.
- The port steps the parts of the units it draws, so one out of the fog starts at rest **[port]**.

**When a class's model is there [port].** The original reads a graphic's model when the first
reference to its class's media is taken (`game::media_references`) and lets it go with the last,
so a unit of any class has its model. The port reads them as a game loads: the classes standing on
the map, those inside others, those a scenario's triggers name (`scene::waiting_classes`), and all
they lead to (`scene::buildable`): what they make, what that makes and so on down the tech tree,
what a tech turns them into, the debris and bursts they leave, the calamities' storms, the eagles,
an Airport's runway pieces (class 240, which `game::runway_pieces` lays beside it and no table
names), the citizen of the other sex, and the projectiles. Every caller of `World::spawn_as` and
every write of a unit's class was held against this list on 2026-12-20, and
`a_games_first_units_lead_to_all_it_can_make` pins it: of the game's own buildings, warships,
airplanes and machines only the Tank Obstacle (328), which nothing makes, is left to a map. Until 2026-12-20 only one step was followed, so most units trained from a
building laid in play were a health bar over bare ground. Should a unit of any other class appear,
`crates/app/src/late_models.rs` reads its model in that tick, says so on the error stream, and
fails an endurance run. Every drawable class's sounds are read at the start.

**Each animation's own model and texture [sure].** `LoadGraphicModels_004d29bc` loads, for each of
a graphic's fourteen animations that names them, a model (`+0x234 + 4 · animation`) and a texture
(`+0x1fc + 4 · animation`); one that names none plays on the base's (`+0x26c`, `+0x270`). The port
draws them (`scene::Units::animated`): the citizens at their work, the walls' corners, steps and
posts, the gates' doors, the dead in their own texture. `cargo gallery KIND --animation N` shows
one. A child node stands where its own transformation at the *current* frame puts it
(`PrepareTransforms` 100317f1 reads `GEModel + 0x134`), never between two frames. The wall and
gate placements' ghosts take the same models (`EEGhostUnit::SetWallPiece` 005f4db7, from
`EEShapeWall` 006383e9 and `FUN_006029ef`), in the game (`crates/app/src/ghosts.rs`) and in the
editor, whose units stand on the animation and frame their file saves; a gate's middle ghost faces
north, for `CreateGatePlacementGhosts_005f47f4` is passed 0 by each caller and no door is turned.
Tests: `ghosts::tests::wall_and_gate_ghosts_are_drawn_as_the_built_ones` and
`editor::walls::tests::walls_gates_and_their_ghosts_are_drawn_as_the_games`, every gate of the
user's data and its wall in the four ways.

### 10.6.3 The explosions drawn with models, the pulse, the shots and the trails **[sure unless marked]**

- **The nuclear explosion** (40, `EEE3DNuclearExplosion`: `Initialize` 004ea90a, `Draw` 004ea9e7,
  `Update` 004eaf5f; the death of the ICBM and the nuclear bomb) and **the blast wave** (24,
  `EEE3DBlastWave`: 004e2264, `Draw` 004e228b, `Update` 004e253b): `view::blasts`, whose head gives
  their arithmetic. The smoke's and the dome's textures are scrolled on every node; the user's
  models have one each.
- **The pulse wave** (47, `EEE2DPulseWave`: `Initialize` 004def2e, `Draw` 004def54, `Update`
  004df1e8): a level quad 0.05 (`DAT_008254ec`) above its unit, its strength dropping to its least
  when the unit is hurt and growing back: `view::unit_effects` `Sort::Pulse`.
- **The linear projectile** (48, `EEE2DLinearProjectile`: constructors 004dc137 and 004dc446,
  `Initialize` 004dc771, `Draw` 004dc86d, `Update` 004dca77): Time Warp's and the Ion Pulse Cannon's
  shots, `view::effects` `step_shot`.
- **The fire trail** (14, `EEE2DFireTrail`: 004d9ff9, `Initialize` 004da122, `Draw` 004da184,
  `Update` 004da278): class effect 3 (`+0x388`), made by `FUN_00624ced` from `EEUCMissile`'s slot 46
  (006062c4) while the missile has hit points and a height: one puff each wait (`Kind::Trail`).
- **The calamities' graphics in time** (`crates/app/src/calamity_timing.rs`): Time Warp's "out" and
  the Ion Pulse Cannon's wave as the first graphic's lifetime ends, Time Warp's sound with its "out"
  (`PlayEffect` 004acb8a, `game_sounds`); Time Warp's fourth graphic
  (`dbcalamity` 0xa0) at half the unit's height at the lift and the put-back.
- **Never made [sure]**: `EEE2DVortex` (49) and `EEE3DTimeWarp` (68): no `dbgfxeffects` record has
  either type. Records 28 and 37 have type 26, made only along a line
  (`FUN_004fbc68`).

Compared on OpenGL and Metal (`gpu_compare_blasts`), to the unit effects' limits.

#### 10.6.5 Emitters that move, and what falls **[sure]**

- **An emitter's own motion** (`EEE3DParticleEmitter::Move` 004ec4f0): the particles' drag, gravity,
  wind, rise and bounce, from its record; off the map it ends. One made on a unit and fixed
  (`dbgfxeffects` 0xdc) stands at its unit's tag or place each frame; it runs until the unit is dead,
  however long (0xdd), or ends with the unit's hit points (0xe0). `view::effects`
  `Motion::advance`, `Effects::follow`.
- **An effect of several on a unit** (`EEE3DMultiEffect` 004ea745): each child is made on the unit,
  so its emitters follow it (`Effects::spawn_on`). The battle cry's (class effect 25) are made so,
  and the triggers'.
- **A building falls tilting** (`EEPMBuilding::UpdateCollapse` 0054bf34, `FillRenderRecord_00502622`,
  which keeps a camera-facing unit's pitch): `World::collapse_pitch`, drawn at its sunk height by
  `scene::live_moving`; ships as they sink likewise.

- **The Cyber Furies' bomb** shows its blast whatever becomes of it **[sure]**: the last thing
  `FUN_006238f3` does, in the kill itself, is to play the explosion class's effect 2 at the spot
  (`FUN_004fb842`), so a bomb that lands within the tick, before any frame, has still shown. The
  port's world keeps the last blasts for the view (`World::blasts`, outside the state).
- **A foundation that waits to begin is its owner's alone to see [sure]**: `FUN_005008b8` asks slot
  22 (`+0x345`) and draws it only when its owner is the person (`scene::waits_unseen`). The pick and
  the minimap follow (below, part 12).

Compared on OpenGL and Metal to the effects' limits: the emitters in `gpu_compare_farms`, the falling
buildings in `gpu_compare_falls` (10 and 60 ticks into the fall, from above and in perspective: at
most 1 level of 255 apart), and the Furies' blast wave with the others of 10.6.3 in
`gpu_compare_blasts` (at most 1 apart).

### 10.7 Interface (`EEROUserInterface::Render` 0050e012) **[sure]**

Fog off, colour source vertex, lighting off, alpha reference 0, z off, culling none; the
viewport becomes the whole window (`GEViewport::SetViewRectangle`); `UIManager::DrawPolygons`
draws the forms in 2D (bitmaps, rhombi, lines, text). Then fog and the reference are
restored. Bitmap fonts are textured quads (`GEFontBitmap::Draw`); system-font text is GDI on
the surface (§2.4).

### 10.8 What the panels draw themselves

Not found in the first pass, read since: the minimap is §10.10; movies are `notes/movies.md`; the
lighting's colours through the day are `view::day` (§6). Of the two panels that draw models or
lines, `EEUICCommandUnits::DrawPolygons` (00641630) draws the facing arrow of a right-button drag,
one quad turned on the ground (`view::facing_arrow`), and `EEUICUnitIconBar::DrawPolygons`
(00643c7f) only bitmaps, rhombi and lines: each icon, its health bar, its frame and its outline
(`crates/app/src/icon_bar.rs`) **[sure]**.

### 10.9 Particles, emitters and what spawns them

Ported as `view::effects` (presentation only; the app feeds it in `crates/app/src/effects.rs`).
Constants were read from `binaries/Empire Earth.exe` `.rdata`.

**Records.** `FUN_004d1340` loads each `dbgfxeffects` record whose id is at least 1 into an
`EEGraphicEffect` (`004d11b5`), which copies the record's words to fixed slots; the meaning of
a slot depends on the record's `effect_type` **[sure]**. The effect manager's factories
(`CreateEffect_004fae07` on a unit, `FUN_004fb842` at a point, `FUN_004fbb82` at a point with a
velocity) switch on the type, and skip any record whose `detail_level_minimum` exceeds the
effects detail option (`DAT_0091941c`) **[sure]**. Types read here: 46 particle
(`EEE2DParticle`), 58 emitter (`EEE3DParticleEmitter`), 59 multi-effect (`EEE3DMultiEffect`),
30 destruction smoke (`EEE3DDestructionSmoke`), 62 damaged (`EEEDamagedEffect`), 6 and 7 sprites
(sparks and blood, below).

**What triggers them [sure].** The unit class keeps its `dbobjects` graphic effects in order
from class `+0x378` (`EEUnitClass::EEUnitClass` 0061c35b): effect 0 is the death effect, which
`EEUnit::Kill` (00616c31) spawns on the unit when it dies in the open (most buildings: record
100, destruction smoke); effect 1 is the damage effect, spawned once when a hit takes the
unit's hit-point share from at or above the record's `+0xb0` to below it, only for a unit with no
complex part or one whose construction is finished (`+0x340`), and only while it lives
(`EEUnit::SetHitPoints` 006172bc; the conversions 0062f2e5 and part-046 ~13800 test the same
byte), so a foundation never burns as it is built **[sure]** (`part-045` ~550;
buildings: 175, fire damage at 0.25; vehicles and aircraft: 91 and 95, type 44, below);
effects 8 and 9 are spawned on every hit (sparks 15, blood 16, types 6 and 7, below). A shot
is a projectile unit, so its landing plays its own class's death effect (often 126, an
explosion multi-effect) **[likely**: the port spawns the projectile class's effect 0 where the
target stood**]**. A splash on water uses `GetGraphicEffect(0xf)` at a tile through
`FUN_004fb842` (`part-045` ~5500) **[likely]**; type 27 is the water splash
(`view::model_effects::Look::Splash`).

**Damaged (62, `EEEDamagedEffect::Update` 004f8048) [sure].** Every frame: the share is hit
points over the class's maximum; above the threshold (or dead) no fires; otherwise
`⌈(1 − share / threshold) · n⌉` fires, `n` the number of the model's tag points of the kind
in the first child's `+0x70` (the record's `+0x88`: 5, `2dfire`, for the fire emitter; 1 when
the model has none). Each fire runs the record's first and second children (fire emitter 174,
smoke emitter 179), created or released one by one as the count changes. The port burns at the
model's tag points of that kind (below, "Tag points"), or at the unit's place on a model
without them. The view sees no hits, so it
makes the effect when one frame's hit points against the last cross the threshold downward
under the same tests (`crates/app/src/effects.rs`, `damage_effect`) **[port: several hits in a
frame count as one change]**; a unit first seen damaged (a loaded game) does not burn.

**Emitter (58, `EEE3DParticleEmitter::Update` 004ec812) [sure unless marked].** The frame time
is converted to milliseconds (`× 1000`, `DAT_008265c4`) and added to the age. A free-standing
emitter runs while its age is within `lifetime`; one on a unit follows the unit (and its tag
point, `+0xdc`) while it lives. A countdown loses the frame time; at or below zero the emitter
emits `+0x98` particles at once (one batch per frame) and draws its next countdown as
`interval + (0.5 − r) · spread`, both whole milliseconds at `+0x90` and `+0x94`. Each particle:
the emitter's position jittered by `(0.5 − r) · s` on x and y, and on z unless `+0xdf` is set
(`s` at `+0xd8`); a pitch `(0.5 − r) · b0 + ac` and a yaw `(0.5 − r) · b8 + b4` turn the up
vector (`GETransformation::Revolve`; the exact axis order is **[likely]**), times a speed
`(0.5 − r) · c0 + bc`; then the first child is spawned there with that velocity. Fire emitter
174: one flame every 175 ± 12.5 ms, jitter 0.07; smoke emitter 179: one puff every 200 ms.

**Multi-effect (59) [sure].** Spawns its first and second children at the same place
(`EEE3DMultiEffect` constructors 004ea68d, 004ea6e9, 004ea745).

**Destruction smoke (30, `EEE3DDestructionSmoke::Initialize` 004e3423) [sure].** A radius `R`
of half the unit's model scale (class `+0x42c`); `round(R / ac · count)` particles of the first
child (`ac` at `+0xac`, count at `+0x90`), each at `(1 − r·r′) · R` from the centre at a
bearing `r″ · 2π`, at the unit's height, moving outward at `b0` times its offset.

**Sprites: sparks (6) and blood (7) (`FUN_004da371`, `FUN_004da522`, `FUN_004da894`,
`FUN_004da572`) [sure unless marked].** One class makes both (blood sets another vtable over it,
`FUN_004fae07` case 7). It plays the graphic's texture frames once: its frame starts at the
graphic's first animation's start frame (graphic `+0x350`, record `+0x7c`), the frame's
milliseconds are added to what it has carried (an integer, `+0x70`), and once that reaches the
frame time (`+0x3c0`, record `+0x84`) the frame advances by the quotient and the rest stays carried;
past the end frame (`+0x388`, record `+0x80`) the effect ends, unless the record's byte `+0xdc`
(effect `+0x84`) says it starts over. Impact Sparks (record 15, graphic 210) is one frame of
80 ms, so a flash of 80 ms; Impact Blood (16, graphic 416, three frames of 200 ms) lasts 600 ms.
The draw sets the alpha reference from the graphic (`+0x300`), depth test without write, blend
(1, 1), and draws the shared quad model (`DAT_008d2668`) scaled by the record's radius
(`+0x7c`, 0.25 for sparks and 0.2 for blood) at the effect's position, with the frame's texture
(`PTR_00823734`); the quad faces the camera as the particles' do **[likely]**. A hit makes one:
`EEUnit::SetHitPoints` (006172bc) spawns the class's effect 8 (`+0x398`), else effect 9 (`+0x39c`),
on the unit before the new hit points are stored, so sparks (155 classes) and blood (142) play on
every hit, the killing one too. The original places it at the impact tag `round(r · n)` of the
`n` of the unit's model (`EEE2DImpact::PickTagPoint` 004da7b2, `FUN_004d291f`), through the
unit's transformation scaled by its scale (`crates/app/src/effects.rs` `impact_point`; the last
tag when the draw rounds up to `n` **[likely]**; the unit's middle, half its model scale up, on a
model without impact tags **[port]**); the port sees the hit as a loss of hit points between two
frames (`burn`), so several hits in a frame play one. The types the classes name beyond these,
by the number of classes: splashes (27, 79 classes; `Look::Splash`), the earthquake's crack (26,
`view::crack`), the teleports and the beams (63 and 64; `Look::Teleport`, `Look::Beam`), all
ported. The factories (`FUN_004fae07`, `FUN_004fb842`, `FUN_004fb4df` and `FUN_004fb6d4`) are
`view::effects::Kind::read` and `Effects::spawn`, with `crates/app/src/strike_effects.rs`
`strikes`. Ripples, muzzle flashes, light glows, lightning and
shockwaves are (below), and the plasma pulse: class effect 12 (`+0x3a4`, records 20 and 31 on
three classes) is made on each projectile the class launches (`LaunchProjectile_0062028b`,
`FUN_00623a53`); `EEE2DPlasmaPulse::Update` (004dec3e) keeps it at the projectile's place and
ends it with the projectile's hit points, and `Draw` (004dea38) draws the shared quad of side
`+0x7c`, blend (1, 1), its ambient the fog's share, at texture frame `+0x68`, which only
`Initialize` (004de9bf) sets, to 0 (the frame `Update` steps is `+0x64`, which the draw never
reads). Ported as a glow at each shot's place (`crates/app/src/effects.rs` `pulses`,
`projectiles::flights`).

**Additive pass (39, `EEE3DAdditivePass`: constructor 004e1bc7, `Initialize` 004e1d36,
`PrepareDraw` 004e1c9e, `DrawPass5` 004e1db9, `Update` 004e1fd3) [sure unless marked].** Made
on a unit through the factory (`FUN_004fae07`, refused without a unit); the user's one record,
50 (Fireball, graphic 187), is effect 12 of the flaming arrows, spears and cannon balls, the
Flame Projectiles and the volcano's projectiles, so it rides each such shot as the plasma pulse
does. It keeps nothing of its own to draw: each frame it copies the unit's frame (`+0x178`),
animation (`+0x260`), transformation (`+0x130`) and scale (stats `+0x98`, set on the animation's
model `+0x128`), and ends when the unit has no hit points. The draw redraws the unit's model
for that animation with the effect's graphic's texture on it (`PTR_0082374c` with the graphic's
`+0x1fc`), the alpha reference the graphic's (`+0x300`), depth tested only (2), blended one and
one, fog off, lit white with the fog's share at the effect as its ambient (`SetLightingPresetWhite`,
`SetEffectAmbientColor_0050fb71`), at opacity 1. The port (renderer 14) draws it as
`view::model_effects::draw_passes` over each shot in flight whose shooter's effect 12 is one
(`crates/app/src/effects.rs` `pulses`, `projectiles::matrix`: the projectile class's model at the
place, facing and scale the units' pass gives it, frame 0), after the model effects;
the one record's graphic (187) has the alpha reference 0, so nothing is tested away. Software against OpenGL (AMD Radeon) and
Metal (Apple M4), max 0 on both: `crates/app/src/model_effects.rs`'s model effects comparison, now with a pass.

**Tag points [sure unless marked].** As a graphic loads, `FindPlayerColorMaterials_004d2f81`
lists each model's tag points by kind: a tag is of kind `k` when its name starts with the
`k`th of 70 names at `00829924` (strides of 0x40: 0 `damage_trail`, 5 `2dfire`, 6 and 7 `impact`,
9 `weapon_mount`, 12 `water_splash`, 13 `light`, 34 `water_ripple`, and others; "invalid" names
none). An effect asks `FUN_004d291f` for its kind's list in the unit's animation model
(`+0x260`) and places a tag with `EETagPoint::GetPoint` (004d4ec4): the tag's position at the
unit's frame (`+0x178`) through its model's transformation and each parent's to the root, then
through the unit's transformation (`+0x130`) with its turn scaled by the unit's scale (`+0x174`,
`FUN_004daa16`). Ported as `view::tags::points` and `place`, fed with `World::body_of`; the
list's order is the hierarchy's, depth first **[likely]**.

**Light glow (13, `EEE2DLightGlow`: `Initialize` 004db2df, `PlaceGlows` 004db8e7, `Update`
004db854, `Draw` 004db78a) [sure unless marked].** Class effect 10 (`+0x374`, record 93 or 107 on
65 classes) is made on each unit as it is placed (`FUN_0061f59a`'s end). It keeps a spot per light
tag of the unit's model; a tag named `light_R_G_B_ON_PERIOD_OFFSET` (the A-10's
`light_128_0_0_500_1000_0`) gives the spot its colour (each over 255, `DAT_0082aae8`) and its
blinking: each field from after one `_` to the next, the offset to the end; a colour field with
no `_` after it is 1, `ON` 500, `PERIOD` the `ON`, `OFFSET` 0. A model without light tags gets one
white spot at the unit's place, lit 500 of every 500 milliseconds. Each frame the glow's clock
(`+0x60`) gains the frame's milliseconds, and a spot is lit when the clock is at least its offset
and `(⌊clock⌋ − offset) mod period ≤ on`, then placed at its tag; none shows on a unit whose
construction is not finished (`+0x340`) or that is cloaked from another player, and the glow
ends with its unit's hit points. The draw adds each lit spot to the additive particle batch
(`AddAdditiveParticleVertices_004f8e65`): a camera-facing quad of side the record's radius
(`+0x7c`, 0.03 or 0.08), unrolled, in the spot's colour times the fog's share. Ported as
`Kind::Glow` and `view::effects::draw_glows`, the schedule as `view::tags::Blink`, fed in
`crates/app/src/effects.rs` `light` **[port: the clock starts as the view first sees the unit; a
period of 0, which the original would divide by, stays lit]**.

**Ripples (34, `EEE2DWaterRipple`: constructor 004e0fdb, `Initialize` 004e1165, `Update` 004e12f1,
`DrawPass5` 004e11c1) [sure unless marked].** Class effect 4 (`+0x390`, 245 classes: the naval
ripple, record 4, and the land ripple, 13) is made by `FUN_00624d47` (not the missiles'
`FUN_00624ced`, 10.6.3, read again 2026-12-12) for a unit with hit points on a water tile (the
tile at `+0x14`, class 1 or 10): when the unit's clock `+0x2b4` has reached `still - (still -
moving) * speed / top speed` (record `+0x88` and `+0x84`; the inverse top speed is
`GetInverseMaxVelocity` 00626391) it is set to 0 and `FUN_00620830` makes one ripple at each
`water_ripple` tag point (34) of the model that is under the water line, over a tile that is too;
until then it gains the tick's milliseconds. So a ship at rest ripples as well, less often. The ripple keeps
the place it is made at. Each frame its progress grows by the frame's milliseconds (`+0x8c`
times `DAT_008265c4`, the clock's seconds to milliseconds) over the lifetime (record `+0x8c`,
5000 ms for both, 2000 for rain splashes), ends once past 1, and while it lives it stays only if
the tile under it (the position floored) has height under zero (`FUN_004ac74e`): a ripple made
on land ends the same frame, so the land ripple shows only where land dips under water. The draw
sets the alpha reference, z test only (2), blend (4, 5), lighting off, and adds one quad
(`FUN_004f90d9`, the blended batch) flat in the ground's plane (corners `(∓s, ±s)` in x and y at
yaw 0, texture (0,0) at `(−s, s)`), white, of side `lerp(+0x78, +0x7c)` by progress (halved for
the half side), alpha 1 until progress reaches 0.5 (`DAT_00824ad0`) and `2 · (1 − progress)`
after. Ported as `Kind::Ripple` (`view::effects`, `step_ripple`, `flat` in `particle_colour` and
`quad`); the app makes them in `crates/app/src/effects.rs` `ripples` **[port: the clock runs by the
frame's milliseconds]**.

**Muzzle flash (9, `EEE2DMuzzleFlash`: 004dd740, `Initialize` 004dd7a5) [sure].** Its vtable's
draw and update slots (`004dd90e`, `004dd93b`) are jumps to the sprite's `FUN_004da572` and
`FUN_004da894`, so it is a sprite (above) whose place is the unit's weapon tag point (frame 0 of
the model's `+0x130` transform, the graphic's attack point at `+0x158`). Class effect 2
(`+0x380`, 66 classes) is played as an attack starts (`FUN_00621019`). `Initialize` places it at
the unit's weapon mount `+0x2e8` of its animation at its frame (`+0x114 + 4 · animation`), through
its transformation scaled by its scale, turned by its turret where the mount sits in one. Ported
as a `Kind::Sprite`; the app plays the source's flash for each shot new this frame at the mount
that fired, the one before the mount the shot moved the unit on to, where the shot leaves
(`World::fired_muzzle`) **[port: without the turret's turn, as `World::muzzle` places a shot]**. The lightning (8, 004dbb79), plasma pulse (10, 004de914) classes are sprites too
(the lightning plays once on a unit's aim point, `+0x158`; the pulse wraps its frames and ends
with its unit), and the app makes both (`crates/app/src/effects.rs`): `hurricane_lightning`, and
`pulses` for the pulse, class effect 12, which rides its shot. The splash (27)
is a model effect (below).

**Lightning (8, `EEE2DLightning`: `Initialize` 004dbc3d, `Update` 004dbf84, `Draw` 004dbd79)
[sure unless marked].** A sprite in all but its place and draw: its frames play once from the
graphic's first animation and it ends past the last, as the sparks' do; `Initialize` puts it at
its unit's aim point (the graphic's `+0x158`, the last `attack` tag at frame 0) through the
unit's transformation, unscaled, or at the point it is made at, then raises it by half the
record's `+0x7c`; `Draw` draws the shared quad scaled by `+0x7c`, depth test only, blend (1, 1),
lit white with the ambient the fog's share (`SetEffectAmbientColor_0050fb71`, as additive
particles fold it). What makes them: no class names one; the calamities do. The hurricane
(`EECCHurricane::Update` 004ab020) makes its third graphic (`dbcalamity` 0x9c, record 47,
`Hurricane Lightning (unit)`) on each unit a pulse blows on, when that graphic's type is 8 (else
it makes it between the storm and the unit); the fire and the volcano name record 21 among their
graphics. Ported as a `Kind::Sprite` with a `lift`; the app makes the hurricane's on each unit it
sees lose hit points within a cracked storm's reach (the class's radius and the unit's outer
collision sphere) at war with the storm's player (`crates/app/src/effects.rs`
`hurricane_lightning`) **[port: any loss there counts as the storm's]**, and a calamity's start
graphic that is a lightning plays at the point.

**Model effects: splash (27), teleport (63), beams (64) [sure unless marked].** These draw their
record's graphic's model (`dbgraphics` `graphic_model`, graphic `+0x26c`, which
`LoadGraphicModels_004d29bc` loads; `PickEffectGraphic_004d1516` picks the graphic) with the
graphic's texture on every material (graphic `+0x1fc`). Ported as `view::model_effects`; splashes
and teleports live in the particle pool, beams are kept by the app (`crates/app/src/model_effects.rs`).

- *Water splash (`EEE3DWaterSplash`: 004f7aa0, `Update` 004f7db8, `Draw` 004f7bdd).* It keeps the
  point it is made at. Its progress `p` grows by the frame's milliseconds over the lifetime and it
  ends past 1. The draw takes `e = 1 − (1 − p)²`, scales the model by `lerp(+0x78, +0x7c)` at `e`
  (0 becomes `0x3727c5ac`), squashes the transformation's height to `1 − p²`
  (`GETransformation::Scale(1, 1, 1 − p²)`, `p` read before it is overwritten by `e`), and sets the
  opacity to 1 below `e` 0.9 (`DAT_00825530`) and `(1 − e) · 10` (`DAT_00825ad0`) after; alpha
  reference from the graphic, depth test only (2), blend (4, 5), the units' lighting preset
  (`SetLightingPresetUnits_00504ba4`). Record 2, `Water Splash`, is every aircraft's class
  effect 5 (79 classes; record word `+0x260`, class `+0x394` by `EEUnitClass::EEUnitClass`'s
  mapping, which is not the records' order: effect 0 `+0x378`, 1 `+0x37c`, 6 `+0x380`, 7 `+0x384`,
  3 `+0x388`, 2 `+0x38c`, 4 `+0x390`, 5 `+0x394`, 8 `+0x398`, 9 `+0x39c`, 10 `+0x374`). It is made
  by the crashes: every tick that a crashing airplane or helicopter (`EEPMAirplane::UpdateCrash`
  0054b540, `EEPMHelicopter::UpdateCrash` 0054cc8c) is at or below height 0 over a tile whose
  height `RTSTile+0x10` is below 0, at its place at height 0 (`CreateEffectAtPoint_004fb842`).
  The port crashes only helicopters (`game::crash`); the view reads `Unit::crashing` and counts the
  ticks by the frame's game milliseconds **[port]**. (`FUN_006238f3`, the dying unit's explosion
  object, plays its class's `+0x38c`, effect 2: the Furies' bomb's, a blast wave, type 24, record 203;
  `crates/app/src/strike_effects.rs` `explosions`.)
- *Teleport (`EEE3DTeleport`: 004f1e10, `Initialize` 004f204f, `Update` 004f227e, `DrawPass4`
  004f20af).* Made on a unit: the teleport calamity makes its first graphic (149, the "out") on its
  caster at the cast (`EECCTeleport::Begin` 004ac171) and its second (180, the "in") where the
  caster comes down (`PlaceCasterNearPoint_004ac2d8`). It stands at the unit, lowered by
  `H = +0x7c ·` the graphic's model height (`graphic +0x234 → +0x110 → +0x1c`, the port the top of
  the model's first-frame bounds **[likely]**) when the record's byte `+0xdc` is clear, and at the
  unit otherwise; its two children are made at the unit (or `H` above it) with velocity
  `(0, 0, ±(+0xac))`. Each frame its age grows by the frame's milliseconds and it ends past the
  lifetime; while it lives its height moves by `±(+0xb0)` times the frame's seconds (up when
  `+0xdc` is clear). Drawn at scale `+0x7c`, depth test and write (3), blend (4, 5), lit white
  (`SetLightingPresetWhite`) with the ambient the fog's share (`SetEffectAmbientColor_0050fb71`),
  after `GEModel::SetOpacity(0)` (read as no opacity set **[likely]**).
- *Beam (`EEE3DTracerBeam`: 004f27e3 and 004f2878, placement `FUN_004f295f`, `Initialize`
  004f2de8, `Update` 004f347d, `Draw` 004f2e1e).* Between a unit and a unit or a point. Its start is
  the source's impact tag (kind 6) when the record's `+0x90` is 1, its weapon mount in use when 0
  (`+0x114 + 4 · animation`, the mount `+0x2e8`, turned by its turret), else the graphic's attack
  point `+0x158`; its end the target graphic's `+0x158` through the target's transformation. The
  model stands at the middle, turned by `SetOrientationYPR(atan2(−dx, dy), acos(−dz) − π/2, 0)` of
  the unit direction (`DAT_00825984` = π/2), scaled by `+0x7c`; the draw stretches each vertex's
  `y` and texture `v` by the length times 1.15 (`DAT_00826c90`), multiplies `u` by the width and
  adds the scroll (children's `+0xf0` likewise). Each frame (`+0x98` of the clock, milliseconds)
  the scroll gains `dt · (+0xac) / length`, wrapped into 0..1; the width (from `+0xb8`) gains
  `dt · (+0xb0)` and drops to `+0xb4` once past `+0xb8`; when the record's byte `+0xdc` is clear,
  the progress gains `dt / lifetime` and it ends past 1. Depth test only, lit white; byte `+0xdd`
  set: blend (1, 1) with the ambient the fog's share; clear: (4, 5). A healer's class effect 6
  (`+0x380`) is played each time `EEUnitClass::HealUnit_00621019` heals in range: the Mech Apollo's
  Healing Beam (150) toward the healee (`CreateEffectBetweenUnits_004fb4df`), the priests' sparkle
  emitter (138) on the healer. The port keeps one beam (or emitter) while a unit heals (its target
  a heal, its animation the healing one), from its first `weapon_mount` tag **[port]**.
  The calamities' beams (2026-11-28, part 11) **[sure for the makers, likely for the ends]**:
  the Shield Battery's first graphic (152, `EECCMorale::Begin` 004abaf2, class `+0x28`) from
  its caster (`+0x48`) to its unit as it is cast (`CreateEffectBetweenUnits_004fb4df`); the
  anti-matter storm's third (193, `EECCHurricane::Update` 004ab020, class `+0x30`) from the storm
  to each unit a pulse blows on, where a type-8 third is the hurricane's lightning on the unit;
  and beams made at a point with a unit (`FUN_004fb6d4`'s type 64, `EEE3DTracerBeam` 004f2878,
  only for a unit with a complex part) from the unit to the point: the Resonator's first (202,
  `EECCAreaEffect::Begin` 004a98ed, the caster to the cast point at its ground height) and its
  second (154, `EEAreaEffectFunctor::Infect` 004a7486, the caster to each afflicted unit's foot),
  and the anti-matter storm's first (193) to its point. Each runs from its source's weapon mount
  to its target's aim point or the point, following its units, until its lifetime ends
  (`crates/app/src/model_effects.rs` `shots`). The Mech Virus's first (191, "Calamity - Nano
  Virus (attack effect)", type 64; the plague's own first, 39, is type 35) is made by
  `EECCPlague::CreateSpreadEffect_004ac025` (2026-11-28, part 12): with the class's graphic of
  type 64 a beam from the caster (`+0x48`) to the target (`CreateEffectBetweenUnits_004fb4df`),
  with type 35 an effect between the two units' points through `FUN_004fbc68`, which makes
  nothing for it: that factory builds only types 26 (`FUN_004e3ef4`), 37 (`FUN_004e921c`) and
  45 (`FUN_004e99e2`) and returns 0 for any other, so the plague's spread shows no effect in the
  original **[sure, renderer 13]** (type 35's class, `FUN_004e35f9`, is made only on a unit
  with a complex part, by `CreateEffect_004fae07` and the effects' `Restore` 004fbf64); the port
  makes the virus's as the Shield Battery's, once as it is cast, from the caster's weapon mount
  (the record's `+0x90` 1 would start it at the impact tag **[port]**).

**Command confirmations (65, `EEE3DCommandConfirmation`: 004e26be on a unit, 004e2731 at a
point, `Initialize` 004e2855, `DrawPass4` 004e2b9c, `Update` 004e2e1e) [sure unless marked].**
Five records (184 Move, 185 Attack, 186 Gather / Other, 209 Mouse Click No Unit, 211 Mouse Click
Unit), all of graphic 770 (`Command Confirmation`), of which only the frames and the alpha reference count:
its model `waypoint` is never drawn, for both constructors hand the ring the shared level square one
unit across (`EEEffect::sHorizontalPlane`, `DAT_008d2664`, 004f852a), so a size below is a width,
800 ms, from 0.1 to 0.35 (0.7 for 209); the record's `+0x90` (the graphic effect's `+0x60`) is the
mode, 0 to 4 in that order, and its byte `+0xdc` says whether the frames start over (clear only
for 209). *Colour* (`Initialize`), from six colours the static initializers 004e2598 to 004e2696
store (`DAT_008d23b0` green 0.37, 1, 0.37; `008d23a0` orange `0x3f70a3d7`, `0x3f1c28f6`,
`0x3e851eb8` = 0.94, 0.61, 0.26; `008d2390` red 1, 0.15, 0.15; `008d2380` yellow 1, 1, 0.1;
`008d2370` blue 0.05, 0.05, 1, which nothing reads; `008d2360` pink 1, 0.5, 1; the minor channels
are the constants 0.37 `0082b60c`, 0.15 `00825504`, 0.05 `00825508`): mode 1 red, 2 yellow, 3
green, 4 yellow but red when the unit's owner is another player than the person, not the world,
and the person's `+0x9e4` entry for it is set (at war); mode 0, on a unit with a complex part, by
the back of its goal queue `+0x88`: a place to go (`EEUGLocation`) red when the ring's floored
tile is one the unit cannot stand on (`IsTilePassableForUnit_0062c7c8`) and the unit's player
has explored it (`TileIsExploredByPlayer_00404a8a`), else green when the goal's byte `+0x30` (a
forced move) is set, else orange; no place: yellow when the unit's goal is to unload (kind 8),
else pink, as it is with no unit. A ring on a unit (every mode but 0, and mode 0 for queue 0
only) is the unit's selection size (class `+0x464`) × 1.25 (`DAT_00827588`) at full size and
that times the record's at first. *Life* (`Update`): the age grows by the frame's milliseconds
(the clock's `+0x50` × 1000) and it ends past the lifetime; but in mode 0 it stands on its unit,
at a tree (`+0x619`) on the spot `(id mod 3 − 1) · size · 0.125 + size · 0.5` past its tile on
each axis (`id / 3` for the second), at a body with a complex part on its model's top point
**[port: at the unit]**; the frame steps by the graphic's frame time (`+0x3c0`), the frames
counted to nearest (`fistp`) and the rest carried, and past the last (`+0x388`) it starts over
at the first (`+0x350`) or ends. *Look* (`DrawPass4`): `s = cos(π/2 − age / lifetime · π)` held
to 0..1, the size `start + (full − start) · s` (nothing at 0 or less), the opacity `s`; the
model at the ring's place, turned `SetOrientationYPR(camera yaw − π/4, 0, 0)` (`_DAT_0082b668`),
scaled by the size, its first material's colour the ring's, alpha reference the graphic's, fog
off, depth test only with z less, blend (4, 5), colour source material, lit white
(`SetLightingPresetWhite`); the texture `textures\PathCommandConfirmation` (`DAT_00912d34`) for
mode 0, `textures\ClickCommandConfirmation` (`DAT_00912d38`) at the ring's frame for mode 3,
`textures\UnitCommandConfirmation` (`DAT_00912d30`) otherwise, all three loaded by
`LoadUnitOverlayAssets_0050c1a2`. *Made by* `EEAMouseClick::IssueRightClickOrder` (00403cf1) at
the end of every order it gives a selection: 211 on the unit under the cursor when it lives, or
holds a resource (`+0x40`) and is not of unit class 6 or 22 (`class+0x4b4`), else 209, at the
point clicked on the ground there (`GetMeshZ` on the map, 0 off it, held at 0 or above) through
`FUN_004fb6d4`, shown only to the person (the effect's `+0x2d` set, `+0x20` the player); the
minimap's orders go through it with no unit (00403542). And by `ShowOrderMarkerEffects_004b12a2`
(2026-11-28, part 12, `game::order_markers`, read from the code): after an order gives a group
its goals, for the members its formation picks (the group's formation object `+0x58`: a short
line, 0, the slots `u+0x298` below 15; the other lines and the wedges, 1 to 5, below 20; the
circles, 6 and 7, every `⌈n · 0.05⌉`-th member, `DAT_00828574` the single 0.05, so 20 members
step 2), by the goal at the back of the member's queue (the one the caller names, 0 or the
rally's 1; a carrier's or an Airport's the queue whose back goal was made last, goal slot 14,
004a8a2c, giving the game time `+0x10` every goal's constructor 006283ab writes: of several made
at once the last queue, and none older than the one the member before it chose, else that
member's queue again; `Unit::goals_made`, saved, in no checksum): none, nothing (the member counts as answered); a move (0xb8) to a place on the
map, record 184 on the member at the place on the ground (`PointWithTerrainHeight_004c0201`,
then the member's class slot 1, held at 0), and on; an attack (0xb9) on a unit, the pass ends; on
the ground, 185 at the goal's point and the call ends; anything else (0xba, or the others'
other goals), 186 at the goal's point on no unit, or on the order's unit unless the goal builds,
gathers or loads a garrison, and the pass ends. With no member answered, an attack or another
order rings 184 on the first member whose back goal is a place. A 184 on a unit is coloured by
`Initialize`'s mode 0 as above, the goal's `+0x30` being the message's no-engage byte `+0x1c`:
green for a plain move, orange for a Control move that may fight on the way (the port reads
`Facing::engage`, 2026-12-14). The class slot 1 **[sure, read from the binary's vtables,
2026-12-14]**: nothing for most classes (0054a4c7, `ret 4`); buildings (`EEUCBuilding`
00600a31, unit classes 2, 19, 24, 25) add 0.001 (`DAT_00831668`) to the height, or set it to 0
for the Dock and the Navy Yard (objects 0x24, 0x41); ships (`EEUCNaval` 006072b2, classes 4, 18,
22) hold it at 0 from below; carriers (`EEUCNavalBuilding` 00606972, class 21) set it to 0;
submarines and sea animals (`EEUCSubmergedNaval` 0060860e, classes 10, 27) raise it to the
ground's height (`GetMeshZ`) when that is not below it; the ambient object 0x234
(`EEUCAmbient` 005fe9d6) sets it to 0 and the other ambient units leave it
(`order_markers::World::class_point`). Callers: `EEMPathTo::Execute` (0xb8,
each kind's group after its goals), `EEMAttackGround` and `EEMAttackUnit` (0xb9),
`EEMGatherResource` and `EEMPatrol` (0xba), `EEMSetRallyGoal` (its own record, queue 1),
`EEMUnloadTransport` (0xb8), `IssueMoveGoals` for an unload goal (0xbb, which rings 184 on up
to ten members, at a type-29 transport's slot-23 point), `DispatchGoal`'s build branch (0xba or
0xb8) and the group splitters (005de545 to 005dee6a). The port runs it for the group move and
attack ground (`World::show_order_markers`), the rally, and the unload with its 0xbb variant
(renderer 14, `World::show_unload_markers`: record 184 on each ringing member with a back goal,
at the goal's point, or a unit class 29 transport's own position, at most ten, no second pass);
the world keeps the rings for the view as it keeps the flares, and
`crates/app/src/confirmations.rs` makes those of the person's orders. Read from the code
(renderer 14): the attack on a unit and the gather ring nothing for the members they keep (each
holds its attack or its work, which ends the pass, and the second pass finds no place); their
rings come from their splitters' move groups (`FUN_005de545`, `FUN_005de859`, `FUN_005deb70`),
run by `game::selection_orders` (`split_attack`, `execute_gather`, `split_workers`); `EEMPatrol` has no message in the port. Skipped while the communications object's
byte `+0x2d` is set: the network game's pause (`NESynchronousCommunications::SetIsGamePaused`,
`lle` 1000a0c1, `notes/interface.md` 9.3), in which no tick, so no order, runs.
Ported as `view::confirmations` and `crates/app/src/confirmations.rs` (the clicks from
`crates/app/src/select.rs`; the click's point is where the view meets the level of the tile under
the cursor **[port]**).

**Shockwave (18, `EEE2DShockwave`: `Initialize` 004df448, `Draw` 004df572, `Update` 004df7d1)
[sure unless marked].** Its progress grows by the frame's milliseconds over the lifetime at
`+0x8c` and it ends past 1. The draw lays the horizontal plane (`CreateHorizontalPlaneModel_004f852a`:
a unit square at z 0, `DAT_008d2664`) at its place, turned by the camera's yaw
(`SetOrientationYPR(yaw, 0, 0)`), its scale from `+0x78` to `+0x7c` by `1 − (1 − p)⁴`, or by
`(1 − p)⁴` when the record's byte `+0xdc` is set; depth test only, blend (1, 1), fog off, lit white
with the ambient the fog's share, opaque to half its life and `2 · (1 − p)` of it after. On a unit
`Initialize` places it at a random tag of kind 4 (`2dexplosion`) as the impacts pick theirs
(`round(r · n)`, the last when that is `n`), at the unit without such tags; the port does so for a
death effect that is a shockwave (`crates/app/src/effects.rs` `picked_tag`). Records 25 and 63 (two classes' death effect) and the calamities'
area graphics (155 Inferno, 195 and 197 the time warp's vortices, 196 the pulse cannon) are
shockwaves. Ported as `Kind::Shockwave` (a flat additive `ParticleKind` with `Ease` and `turned`).

**What a weapon makes as it fires (`UnitFireWeaponOnce_0061e11c`) [sure].** After it launches
the projectile or lands the hit, the firing function takes the attacker's animation's weapon
mounts (`+0x114 + 4 · animation`, a list) and, when there is at least one, makes the class's
`+0x38c` (the record's graphic effect 2, `dbobjects +0x254`: the muzzle flash) on the attacker
(`CreateEffect_004fae07`), and the class's `+0x3c4` (graphic effect 20, `+0x29c`, 100 classes:
muzzle smoke, tracers, the towers' shots, six beams) between the attacker and its target
(`CreateEffectBetweenUnits_004fb4df`: types 20, 22, 33, 38, 48, 64), or, firing at the ground,
from the attacker toward the aim point (`FUN_004fb6d4`). The class slots follow
`EEUnitClass::EEUnitClass`'s mapping (0061c35b: `+0x254` to `+0x38c`, `+0x29c` to `+0x3c4`).
The world keeps each strike for the view (`game::strikes`, `World::fired_weapons`: the tick,
the attacker, the target or the ground, the aim point, whether the animation has mounts and
whether the weapon fires over obstacles or high), never saved or hashed, as it keeps the
flares; `crates/app/src/strike_effects.rs` makes the flash and the attack effect from them. The
muzzle flash used to play for each new projectile only; it now plays for every weapon with
mounts, direct ones too, as the original's does.

**Smoke plume (11, `EEE2DSmokePlume`: constructor 004e0197, `PrepareDraw` 004e02de, `Draw`
004e037f, `Update` 004e04b7) and velocity particle (12, `EEE2DVelocityParticle`: 004e07ea,
`Update` 004e088e) [sure].** Made at a point (`FUN_004fb842`, or with a velocity
`FUN_004fbb82`). The constructor rolls `r · 2π` and then draws a brightness
`((b + a) − (a − b)) · r + (a − b)`, `a` and `b` the record's `+0xac` and `+0xb0`, held to
0..1. Each frame its progress gains the frame's milliseconds over the lifetime (`+0x8c`) and
it ends past 1; the plume drifts by the wind (`DAT_00918c98`, `(0, 0.001, 0)` turned by the
wind's yaw, `UpdateWindAndSun_00547b6b`) times its progress times a quarter of the milliseconds
(`DAT_00825450`) and rises by `(1 − p) ·` its rise (`+0xb4`) `·` the milliseconds; the velocity
particle drifts by the wind times an eighth of the milliseconds (`DAT_0082b380`) and moves by
its velocity (per frame, not per millisecond) times `1 − p · lifetime / +0x90`, held at 0. The
draw adds one quad to the blended particle batch (`FUN_004f931c`): white times its brightness,
its size from `+0x78` to `+0x7c` by progress, opacity `(1 − p) · +0x80`. Record 92, Black
Smoke, is the vehicles' and aircraft's damage smoke's child (91, 95; 93 classes), which drew
nothing in the port until now; 36, 105 and 171 are the others; 99 (Velocity smoke, type 12) no
class reaches. Ported as `view::smoke::PlumeKind`.

**Muzzle smoke (20, `EEE2DSmokeMuzzleBlast`: between units 004df853, toward a point 004dfb0d,
`PrepareDraw` 004dfd51, `Draw` 004dfdd8, `Update` 004e0053) [sure unless marked].** The
constructor stands it at the attacker's weapon mount of its animation at its frame (through its
transformation scaled by its scale, turned by its turret where the mount sits in one) and keeps
the unit direction toward the target's aim point (its graphic's `+0x158` through its
transformation), raised by 15 (`DAT_0082b24c`) when the attacker's class fires over obstacles
(`+0x5e9`) or may shoot high and does (`stats+0x15c`, `+0x342`), or toward the point; and a
roll `r · 2π`. Each frame its age gains the milliseconds and it ends past the lifetime; with
`f = 1 − age / +0xb0` held at 0 it moves along its line by `f² · seconds · +0xac`, by the wind
times a tenth of the milliseconds (`DAT_00827810`), and up by `0.00035` (`DAT_0082b2b0`) times
that tenth more. The draw adds up to three quads to the blended batch, white, each of opacity
`1 − ((1 − c) + c · p)` (`c` the record's `+0xb4`, `p` its age over its lifetime): the first at
its place and roll, of size `lerp(+0x78, +0x7c, p)`; once its age passes the delay `+0x84`, a
second `+0x80` back along its line, 0.7 the size (`DAT_00825538`), π/3 more roll (`DAT_0082b2ac`);
past twice the delay a third as far back again, 0.55 the size (`DAT_00827918`), 2π/3 more
(`DAT_0082b2a8`). Records 81 to 83 (infantry, small, naval) and 135 (sniper), the attack effect
of 43 classes. Ported as `view::smoke::MuzzleKind` **[port: at the mount without the turret's
turn, as the muzzle flash]**.

**Tracers (33 and 38, `EEE3DTracers`: constructor 004f35a8, `PrepareDraw` 004f3a08, `Draw`
004f3a86, `Update` 004f3d0a) [sure unless marked].** Made only between units. Its line runs
from the attacker's weapon mount (when its animation has mounts, as the muzzle smoke's) or its
graphic's aim point `+0x158`, to the target's aim point (a `GE3DLine`); the model is turned
once along it (`SetOrientationYPR(atan2(−dx, dy), acos(−dz) − π/2, 0)` of the unit line, as
the beam's) and its rate is the record's `+0x8c` times 0.00001 (`DAT_00825f50`) over the
line's length (`GEVector::GetMagnitude`), so `+0x8c` is a speed: 2,600 for the tracers and tank
shells, 26 tiles a second; 800, 500, 1,000 and 1,500 for the towers' arrow, stone, cannonball
and shell. Each frame its progress gains the milliseconds times its rate and it ends past 1;
the model stands at the line's point there (`GE3DLine::GetPointAt`, the start plus the line
times the progress **[likely]**). The draw: the graphic's model (`+0x26c`) scaled by `+0x7c`,
the graphic's alpha reference, depth tested only (2), one and one, fog off, lit white
(`SetLightingPresetWhite`) with its ambient the fog's share at its point, and from half its way
on `2 · (1 − p)` of that; the graphic's texture, or, with the record's byte `+0xdc` set, its
first material in its player's colour (`player +0x438`) (no record of the user's sets it, so nothing is
missing; not ported). The tracers (19), the lasers (27 to 34, 183), the plasma pulse (57), the
flies (189) and the towers' shots (48, 62, 65, 87, 200) are tracers; the attack effect of 51
classes. Ported as `view::model_effects::Look::Tracer` and `tracer_matrix`.

**Debris (57, `EEE3DParticle`: at a point 004eb15d, with a velocity 004eb20d, `Initialize`
004eb33c, `PrepareDraw` 004eb0f5, the move `FUN_004eb498`, `Draw` 004eb951, `Update` 004ebc73)
[sure unless marked].** The 3D twin of the particle: its record's words mean what a particle's
do, and its move (`FUN_004eb498`, from `PrepareDraw`) is the particle's (`FUN_004dde48`, below)
line for line: drag, gravity, wind, rise, the ground's bounce when it collides, progress its
age over its lifetime. `Initialize` turns it at random once, yaw, pitch and roll `r · 2π` each,
unless the record's `+0x90` is set (all 0), and draws its brightness as a particle's. The draw
places the graphic's model (`+0x26c`) at its place, turned by `SetOrientationYPR(yaw, pitch,
roll)` (the roll's axis **[likely: the model's `y`]**), scaled by `lerp(+0x78, +0x7c, p)`, its
first material coloured by the record's `+0xbc` to `+0xc4` (white again after), the graphic's
texture and alpha reference, depth tested only (2), fog off; byte `+0xdc` clear: blend (4, 5),
the units' light (`SetLightingPresetUnits_00504ba4`) with its ambient the brightness, at
opacity `(1 − p) · +0xac`; set: one and one, lit white with its ambient `(1 − p) ·`
brightness `·` the fog's share at its place, at opacity `+0xac`. The emitters make them with
their launch velocity (`FUN_004fbb82`): the burning debris (119, from Death Debris 122 and 123,
the death effect of 123 classes, through their emitters), the buildings' rubble (158, 161, 164,
165) and the artillery's (222, 229). Ported as `view::model_effects::Look::Debris`, its move
the particles' (`view::effects::step_particle`) **[port: every material coloured; the
graphic's alpha reference not applied]**.

**Particle (46): birth (`EEE2DParticle::Initialize` 004ddd5e) [sure].** A roll `r · 2π`
(`DAT_00828018`) unless `+0x90` is set; a brightness `(b0 − b4) + 2 · b4 · r`, clamped to 0..1;
a graphic: the record's, or a random one of the type's group when unset (`FUN_004d1516`; no
record that is ever made leaves it unset, `notes/random_draws.md`).

**Particle: update (`FUN_004dde48`, from `PrepareDraw` 004dda4a) [sure].** With the elapsed
game milliseconds `dt` (ignored within ±0.0001, and while the clock's flag `+0xe6` is set,
presumably the pause **[likely]**): the age grows by
`dt`, and past `lifetime` the particle ends. Otherwise, with `step = dt · 0.001`
(`DAT_00827ac4`):
`v.xy −= drag · v.xy · step`; `v.z += (−gravity − drag · v.z) · step`; then
`p += v · step + wind · wind_factor · step`, and `p.z += rise_speed · step`. The wind is
`(0, 0.001, 0)` turned by a yaw the simulation random-walks every tick
(`EEPhysics::UpdateWindAndSun_00547b6b`) **[sure]**: `World::wind_yaw`, from the draw the port always made, for the view alone (not saved, as the original's is not checksummed **[port]**). When
`collides_with_terrain` is set, a particle off the map ends, and one at or below the ground
moving into it (`v · n < 0`) is put on the ground and its velocity gains
`n · (−1 − bounce) · (v · n) / |n|²` (`DAT_00827b3c` = −1): the speed along the normal
reverses and keeps `bounce` of itself. Progress is `age / lifetime`. Whether the effect's own
position (`+0x40`) follows the particle's each frame is **[likely]** (the update starts from it,
and `Save` resyncs it); the port integrates the particle's position.

**Particle: draw (`EEE2DParticle::Draw` 004de279) [sure].** The size grows linearly from
`radius_start` to `radius` with progress; the quad's half side is `size · 0.5`
(`DAT_00824ad0`). The fade is `(1 − progress) · alpha_start` (`+0xac`). Byte `+0xdc` picks the
path:

- Blended (`FUN_004f931c`, batch `ParticleSystemDrawBatch_004f9658`): vertex colour = colour
  (`+0xbc..+0xc4`) × brightness, vertex alpha = the fade; blend (4, 5), source alpha.
- Additive (`FUN_004f8e65`, batch `_004f9569`): vertex alpha 1 and colour = colour × fade ×
  brightness × a fog factor computed on the CPU (`FUN_004f8dd9`: 1 inside the fog start,
  falling linearly to 0 at the end), with fog off; blend (1, 1).

Each particle is a camera-facing quad: `GETransformation::SetOrientationYPR(camera yaw, camera
pitch, roll)` at the particle, corners `(∓h, 0, ±h)` in that frame with texture coordinates
(0,0) top left to (1,1) bottom right. Particles are queued by texture (`PrepareDraw`) into
batches of up to 2048 vertices (`0x800`); a full batch is flushed, and at the end the blended
batch is drawn before the additive one (`FUN_004f9716`). Both batches: culling none, z test
without write, colour from the vertices, alpha reference the smallest of the graphics'
`+0x300` **[sure]**; lighting presets white and fixed ambient **[likely**: they leave the
vertex colour as is**]**. The texture is the graphic's `dbgraphics` texture (for example
`sfx_smokepuff`, `sfx_firetrail`, `sfx_fiery explosion`) **[likely**: the batch texture
argument `DAT_008d2660` was not traced**]**; no particle's
texture animates: every record's graphic has the one frame, 0.

**Data.** Fire particles (173 true fire, 116, 124, 224) are additive; smoke (101, 114, 178,
225) is blended. Destruction smoke particle 101: 0.5 → 2 tiles over 20 s, rise 0.05, drag 0.6,
wind 50, tan (0.87, 0.79, 0.68).

**Damage smoke (44, `EEE3DDamageSmoke::Update` 004e30fc) [sure unless marked].** The
vehicles' and aircraft's damage effect (records 91 and 95), made as type 62's is. Each frame it
adds the frame's milliseconds to what it carries (`+0x78`). At or above its threshold (`+0x28`,
the record's `+0xb0`) of hit points, or while the unit's current action is 0x1773
(Dead, 6003), it puffs nothing. Below, the interval is
`round(share / threshold · (b − a) + a)` with `a` and `b` the record's `+0x84` and `+0x88`
(`EEGraphicEffect` `+0x6c`, `+0x70`, `004d11b5`), so it puffs faster the worse the unit is; once
it carries that much it spawns its child (`+0x9c`) once, still, at the unit's place, each axis
moved by `(0.5 − r) · jitter` (`+0xac`), and carries the rest; a model with `damage_trail` tag
points (kind 0) puffs at each instead. Ported in `view::effects` (`Effects::smoke`, `step_smoke`),
fed with those points, or the unit's place at a flier's height (`crates/app/src/effects.rs`).
Those two are all that end it (`Update` returns 7 to be removed), not the unit's death: a wreck,
or an aircraft on its way down, that smoked as it died goes on at its fastest until its body is
Dead (`wreck_smokes`, 2026-12-20; until then the port's stopped at the death).

**Port deviations.** The pools are fixed (2048 particles, 256 emitters) and drop what does not
fit (the original allocates each effect, so more than 2,048 particles at once show fewer here); randomness is a generator per effect, never the
synchronized one; the alpha reference is the batch's (10.6.5); the additive fog factor is the
world fog's (§7: 1 nearer than 31, 0 past 35, none from the top-down view), blended particles
drawing through the fog itself; fire points stand in for the model's tags where it has none.

### 10.10 The minimap's ground and fog (`EEMiniMap`) **[sure unless marked]**

**Colour** (`MiniMapTerrainColorAt_00514c21`). For a minimap pixel the minimap walks the mesh
vertices its square covers (through its transformation, `MiniMapSetupTransform_00514536`). For
each it takes the terrain record of the tile at the vertex (`FUN_004d5d21`, the tile record's
byte 2; the tile left of it, below it, or below-left where the vertex is past a row's end), its
colour `+0x24..+0x2c` (`dbterrain`'s, **[likely]** over 255), the world's colour table by the
vertex's colour byte (`+0xa8 + byte · 12`, the tint the terrain is drawn with), and the vertex's
quantized normal (§`notes/world.md` 1.8). Where the normal's product with the minimap's light
(`DAT_00913020`: the constructor 00513d83 sets `(0, 1.5, 1)` and normalizes it in place, ECX
0x913020, to `(0, 0.832, 0.555)`; the port took it as not normalized until 2026-12-20, and its
minimap was almost twice as bright as the original's pictures) is positive, it
adds terrain × tint × product; it averages over the vertices and adds the ambient
`(0.1027, 0.1325, 0.1882)` (`DAT_00913010`, static initializer 00513d57), clamped
(`GEColor::Normalize`). A pixel covering no vertex takes the one under its centre, black where
the product is not positive. The port (`view::terrain_colour`, `view::minimap_terrain`) lights
a tile a pixel by its low corner and keeps the ground until the map changes.

**Placement** (`EEMiniMap::MiniMapSetupTransform_00514536`) **[sure]**, read with the disassembly
(`objdump -D -j .text`, which shows the `ecx` the decompilation hides). Four matrices sit in the
minimap object, each `GETransformation` 0x40 bytes: map point to ground pixel (`+0x24`), pixel
to map (`+0x64`), map point to cell (`+0xa4`), cell to map (`+0xe4`). With `a` = the map's height
(`+0x1816f4`), `b` its width (`+0x1816f8`), `n = a + b` (`+0x1816fc`) and `m` the larger of
`a` and `b`: `s = basis / (m · √2)`, `basis` 127 for the pixel pair and `cells − 1` for the
cell pair, `cells` being 64 or the shorter side where that is less. The forward matrix is
identity, `Rotate(−π/4)`, `Scale(1, −s, 1)`, a translation that puts the image of `(0, a)` at the
origin, `Scale(s, 1, 1)`, and half the room left over on each axis (`total − image of
(n + 0.5, b + 0.5) − 1`, halved when at least 4; `total` 128 or `cells`). The turn stands the
diamond square: the corner `(0, a)` is the origin and the whole texture is ground. The inverse
is built by the same operations in reverse with `Rotate(+π/4)`. A ground pixel covers
`⌈|x(B(1,1)) − x(B(0,0))|⌉` vertices across and `⌈|y(B(1,0)) − y(B(0,1))|⌉` down (`+0x12178`,
`+0x1217c`; 3 by 3 on a 128 map, 5 by 5 on a 256 map). `Scale` and `Rotate` compose in front
(`new · old`, rows scaled with the translation). A cell is `round(x) · 64 + round(y)` of the
image of a tile's centre (`fistp`, ties to even), through the cell matrix. The arithmetic is the x87's
(read 2026-12-14 at 00514604 and 005148b9): the pixel pair's `s` is `127 / (m · √2)` with the
product left on the stack, the cell pair's `(cells − 1)` over the product stored (`local_48`);
each half of the room is `((total − x) − 1) · 0.5` on the stack, compared with 4 there, stored
once; `Rotate` and `Scale` are `GETransformation::Apply` of two transformations (each entry a
sum of products, stored once; the turn's sine and cosine the engine's tables), and a point's
image `(x·m00 + y·m01) + m03`, `(y·m11 + x·m10) + m13`, stored (10004a85). The port follows it
(`view::minimap_cells`, `rts_engine::transformation`). The cell-to-map matrix at `+0xe4` is
built and never read: no `GETransformation::Apply` in the executable takes `this + 0xe4`;
`MiniMapTerrainColorAt` reads `+0x64`, `RTSMiniMap::MarkAttackAlertCell` (00519bc1) `+0xa4`,
and the view quad and `RedrawTiles` `+0x24`.

**Colour** (`MiniMapTerrainColorAt_00514c21`) **[sure]**. For ground pixel `(px, py)` the minimap
walks the mesh vertices in the box from `⌈x(B(px − ½, py − ½))⌉`, `⌈y(B(px − ½, py + ½))⌉` over its
footprint, keeps those whose image through the forward matrix lies in the pixel's unit square
(`GERectangle::Contains`, taken as inclusive **[likely]**), and for each adds, where its
normal's product with the light is positive, terrain × tint × product, counting every vertex
kept. The terrain is the tile's: at the vertex, else left of it, below it, else below-left (the
tile's record byte 2, `dbterrain`'s `+0x24..+0x2c`), the tint the world's colour table by the
vertex's colour byte (`+0xa8 + byte · 12`), the normal the vertex's quantized one
(§`notes/world.md` 1.8), the light `(0, 0.832, 0.555)` (`DAT_00913020`, `(0, 1.5, 1)`
normalized by the constructor 00513d83). The sum over the count plus the ambient `(0.1027, 0.1325, 0.1882)`
(`DAT_00913010`, static initializer 00513d57) is clamped (`GEColor::Normalize`, taken as a
clamp **[likely]**). A pixel covering no vertex takes the one under its centre (the pixel through
the inverse, rounded), black where it is missing or the product is not positive. The port
(`view::minimap_cells::ground_image`, `ground_pixel`) computes the 128 × 128 texture once per
map, and the app takes each tile's colour from the pixel its centre lands on.

**The cell layer** (`EEMiniMap::UpdateCellPixel_005154d9`) **[sure unless marked]**. Over the
ground lies a 64 × 64-cell layer of 4-bit colours with alpha (a 64 × 64 texture of 16-bit
words, drawn stretched over the control). Each cell has a count of sight (`FUN_0051426e`: 0
becomes 2, else up by one; `UnseeWorldPoint_005141e9` down by one; the callers pass a tile's
centre) and two lists: the units the person sees (`+0x15c`, the first entry's colour word shown)
and a second (`+0x815c`) whose entries show only to an observer or under the map-revealing flag
(`FUN_0044e46e`, `DAT_0091986c`). A cell shows its first marker, else its own colour entry, else
by its count of sight: 0 opaque black (`0xf000`), 1 black at 7 of 15 (`0x7000`), more nothing
(`0x0777`). A marker is `{player number, packed colour, flag}` (`FUN_00513eea`, the unit's tile
plus half its class's size `+0x58c` through the cell matrix; the colour the player's `+0x444`
(its dark colour, the colour times 0.6 that `RTSPlayer::SetColor` 00526b3a and `Load` 0055fc01
keep, `app::minimap_layer::player_marker`) when its `+0x45c` is set, else the class's minimap colour, `005169f5`; the flag for object 0x37 or
classes 4 to 6; an Airport, object 0x42 (`class+0x4b8`, the flag its callers 0040e70f and
0040e41e pass), plots three more, its footprint moved one, two and three sizes along its
runway's layout, the complex part's `+0x26c`: 0 +y, 1 −y, 2 +x, 3 −x). The tile is the unit's
`+0x1c`, `+0x20`, its footprint's low corner. It goes
at the head of its cell's list (`FUN_00516117`, `FUN_005160bd`) when the unit comes into the
person's sight (`FUN_0040e41e`, `FUN_0040e70f`, `FUN_0040e85e`, `FUN_0040e926`) and leaves
(`FUN_00514305`: the first entry equal in player and colour) when it leaves sight or dies; the
other players' units are tracked in the second list by `FUN_00515d68`. The port
(`view::minimap_cells::Cells`, `crates/app/src/minimap_layer.rs`) keeps one list: each tick it sets
every cell's count from the tiles in sight (`1 + n` for `n` seen, 1 for ground seen before,
what the events leave) and moves the markers of the units the person sees by diffing them from
tick to tick, so a cell shows the last to arrive as the original's does. The layer's colour
words go over the ground one tile at a time in the port's own turn of the minimap, not in the
original's fixed diamond. **Marker colours (2026-11-28, part 7).** A class's colour index is its
record's word at `+0x334` (class `+0x5ac`; 68 of the 70 colour table entries are used, `0x44` is
`Nocolor`, which 165 classes carry: trees, and the like, plot nothing). Nature's units wear the
colour table's minimap colour at `+0x78` times 0.6 (`FUN_004d0508` stores it times `_DAT_008257cc`
at entry `+0x1c`, which `FUN_005169f5` returns) packed to 4 bits a channel; a player's wear the
player's colour. The flag is set for a class kind 1 (resources) that is object 0x37 or whose
resource type is 4, 5 or 6 (stone, gold, iron). The port (`crates/app/src/minimap_layer.rs`
`Mark`) reads all three. **The Airport's cells (2026-11-28, part 11)** are ported
(`minimap_layer.rs` `squares_at`, for a remembered Airport, with `game::World::runway_layout`, a read-only accessor over the
layout the simulation derives, `FacingTowardMapCentre_00600e64`), and markers now stand at the
footprint's corner plus half its size, as the original's do (the port took the floored centre
before). **The second list, read again** (`UpdateCellPixel_005154d9`): it is consulted first,
not only for observers: the cell shows its first entry whose own tile (the entry's `+8`, `+0xc`)
the person sees (`TileIsVisibleToPlayer_0044e46e`: a count of 2 or more, or the player's see-all
`+0x465`) or every entry under the reveal flag `DAT_0091986c`; only without one does the first
list (or the fog) show. `FUN_00515d68` keeps it for every unit as its tile changes (from
`-10000` for none), whatever its owner, unless its class is `Nocolor` or it is another player's
complex unit whose slot 22 (`+0x58`) says it is a foundation waiting to begin **[sure]**
(`EEComplexUnit::PartFinished` 005ec237 marks such a site for the others as it begins, passing
`-10000` for its old tile). A unit entering a cell goes to the front of the list, or right
behind its first marker when that one is flagged (005161b0, 00516209; the first list alike,
005160bd and 00516117), so a mine stays on show; it leaves by its player, colour and tile
(`MarkerEquals_00516a47`), and a step inside the cell only rewrites its marker's tile
(`Cells::add`, `remove`, `rewrite`) **[sure]**. It plots one marker
for each unit: an Airport's runway pieces are units with their own, and only the first list
plots the runway's three squares for the Airport remembered. The first list is fed by the
person's sight events (`FUN_0040e41e` and the others), which the remembered images also take
(`game::remembered`). **The two lists, ported (2026-11-28, part 12).** The port's layer keeps the
second list for every unit on the map whose class plots one, but another player's cloaked unit
hidden from the person (`World::hidden_from`) or waiting foundation, each marker carrying its footprint's low corner, by which it is seen; a cell shows its first marker whose tile the person
sees (`view::minimap_cells::Cells::value_seen`), else the last unit the person remembers there
(`game::remembered`, the first list, a marker on each square of its footprint and runway), else
the fog. **Two brightnesses (2026-12-12)** **[sure]**: the second list, the units where they
stand, wears full colours, the player's `+0x438` or the class's minimap colour unscaled
(`MiniMapCategoryColorAlt_00516a1e`, called by `FUN_00515d68` alone); the first list, the
remembered ones, the dark pair (`+0x444`, `005169f5`), as `FUN_00513eea` and `Recolor` 00515404
have it. The port gave both lists the dark colour until then. **The view's outline
(`MiniMapComputeViewQuad_00515611`, 2026-12-12)** **[sure]** is not what the camera shows: the
viewport's camera is rebuilt with its yaw, a pitch of −30° whatever the zoom and the eye no lower
than 5, its corners' rays are met with height 0 and carried onto the 128-pixel texture, and each
side is cut to the near edge's length or 32 pixels, whichever is more, from the near corner
(`view::view_quad`). **The fixed diamond (part 12).** `EEUIMiniMap::DrawPolygons` (0065e5a6) stretches the
ground texture and the layer (its `side / 64` share, `SetupForMap_0065ec44`: `DAT_00827920` 64,
`DAT_008358ac` 1/64) over the control through an orthographic viewport; the port draws the
128 × 128 picture (each ground pixel under its cell) over the largest square the area holds,
centred, the map in the placement's fixed diamond whatever the camera's turn, and the mouse, the
view's outline and the flares go through the same placement (`hud::Orientation::fixed`, from the
map's two sides). The four lines of the view's
outline alone go through a viewport a pixel inside the control on every side (`DAT_008254dc`, 1;
a rectangle is bottom, left, right, top, `SetViewRectangle` 10049701), while their points count
from the control's own corner (0065df8a) and a 2D point from its viewport's
(`DX7Rasterizer::Set2DMode`): they stop a pixel short of the edges and stand a pixel right and
down **[sure]**, as the port draws them (`hud::draw_outline`, 2026-12-20). **The attacks'
alert cells are never drawn (2026-11-28, renderer 13) [sure].** `RTSMiniMap::MarkAttackAlertCell_00519bc1`,
called from `EEUnit::TakeDamage` when the damaged unit is the person's and not a resource, sets
its cell in a 64 × 64 byte grid (`+0x134`, which the constructor's assert calls
`mBattleFlags`) to 8 and appends the cell to a list (`+0x14c`) when the byte was clear. Nothing
reads either: no function of `Empire Earth.exe` touches the minimap's `+0x134`, `+0x14c`,
`+0x150` or `+0x154` (as fields or as `param_1[0x4d]`, `[0x53]`, `[0x55]`) but the constructor
005197dd, the destructor 00519b5e (which frees the grid and, through `FUN_004cba83`, the list)
and this function; the list's helpers `FUN_00519c8d` and `FUN_00519ce5` have no other minimap
caller; `RTSMiniMap`'s vtable (0082c628) has only its destructor and a pure slot, and
`EEMiniMap`'s (0082c5a8) `InvalidateAll` and `RedrawTiles`, neither of which reads them;
`EEUIMiniMap::DrawPolygons` 0065e5a6 draws the ground, the layer and the flare. *Art of
Conquest* is the same (`RTSMiniMap::Ping` 00524497, called once from 00629de2). The grid is
never cleared, so it would not even flash: the feature was left unfinished, and the port draws
nothing for it, as the original.

---

### 10.11 The volcano's mountain (`EEE3DVolcano`, effect type 32) **[sure unless marked]**

The volcano calamity's first graphic (`dbgfxeffects` record 35, "Volcano - effect") is not a
picture but a mesh the effect builds over the ground and raises, read from the disassembly of
`BuildModel_004f494b`, its clock (004f6e2c) and its update (004f6838). The port is
`view::volcano` and `crates/app/src/volcano_view.rs`.

- **The square.** `EEE3DVolcano::EEE3DVolcano` (004f4744) takes the point `EECCVolcano::Begin`
  (004ad79f) makes it at (half a tile left and a tile and a half below the cast's point) and
  spans `x0, x1 = x ∓ 3`, `y0, y1 = y ∓ 3` (`DAT_00825ac4`, fields `+0x98`, `+0x9c`, `+0x94`,
  `+0xa0`); its centre is `(x0 + (x1 − x0)/2, y1 + (y0 − y1)/2 + 1)` (`+0xa4`, `+0xa8`), and
  `+0xac` is a height the builder overwrites as it measures.
- **The picture.** `textures\Volcano.tga`, 19 × 19 (the loops' `0x13` whatever its size): texel
  `(c, r)` gives grid point `c + r·N` its colour (red, green, blue over 255) and its height share
  (alpha over 255 times the record's `+0x18`, `dbgfxeffects` 0x7c, 2.5).
- **The grid.** `n = ⌊x1 − x0⌋` tiles, `N = 3n + 1` points a side (`GEModelManager::CreateModel`
  with `n²·18` triangles and `N²` points, "volcano model"). Tiles are walked from row `⌊y1⌋`
  down while above `⌊y0⌋`, and from `⌊x0⌋` to `⌊x1⌋ − 1`. A tile's corners `(x, y)`, `(x, y+1)`,
  `(x+1, y+1)`, `(x+1, y)` take the terrain colour (`EETerrainTable::Get`'s `+0x24`) of the tile,
  of the tile above, above right and right where the map holds them (else the tile's own), times
  the corner's tint (`TileCornerColorEntry_00518b3c`, the world's colour table by the vertex's
  colour byte), times 0.65 plus 0.35 (`DAT_0082c03c`, `DAT_0082c040`). Colours and heights are
  interpolated bilinearly at the thirds (`j` down from the tile's top edge, `i` along x), and
  each third's quad writes points `A` (below left, index `b + N`), `B` (`b`), `C` (`b + 1`),
  `D` (`b + N + 1`), the triangles `(A, B, D)`, `(B, C, D)`, texture coordinates half a unit a
  tile (a third is a sixth), an alpha `4 − 4·d/h` held to 0..1 (`d` the 3D distance from the
  centre at the height `+0xac` held before the quad; `h` the centre's distance to
  `(cx, y1 + 1, 0)`, 3), and a colour `f·picture + (1 − f)·ground`, `f = 3 − 4·d/h` held to 0..1
  with `+0xac` set to each point's own height first (so `d` is the flat distance). A point shared
  by several quads keeps the last one's.
- **The mountain.** Each grid point's height is `(highest + share)·(1 − w) + w·ground`, `highest`
  the highest corner under the square (from `FLT_MIN`), `w` the squared distance from the grid's
  middle `((N−1)/2, (N−1)/2)` over that to `((N−1)/2, 0)`, held to 1
  (`GE2DPoint::DistanceToSquared`). Normals come from `GEModel::ComputeModelNormals`; the port
  sums area-weighted face normals **[likely]**. The texture is the graphic's (0x74) animation
  texture 0 (`GEMaterial::SetTexture` of the graphic's `+0x1fc`), which its record leaves empty,
  so the graphic's own, `sfx_volcano_00T` (`LoadGraphicModels_004d29bc`).
- **The clock** (004f6e2c, each frame by its milliseconds `m`, the step `max(1, round(m))`):
  while rising, the shake timer `+0xc0` grows by the step and the share risen `+0xb8` by
  `m / +0x6c` (0x84, 10000); at 1 it is risen (`+0xc4`) with `+0x74 + +0x6c` (0x8c 300000 plus
  the rise) left (`+0xbc`). Once risen the step comes off what is left; below `+0x6c` it sinks
  (`+0xc5` cleared, the share `left / +0x6c`), and below 0 the effect ends (7).
- **The shaking** (004f6838). Unless standing still (`+0xc5`), when the timer passed `+0x70`
  (0x88, 50 ms) it is zeroed and every point is placed at its ground point plus
  `(2u − 1)·(1 − rise)·w·a` on x and on y, `u` from `URandom::NextInSeries` and
  `URandom::Generate` of a generator of the effect's own (`DAT_008d25b0`: state 1, made on first
  use, shared by every volcano), `w = 1 − d²/1.8²` held to 0..1 (`d` flat from the centre to
  `(cx, y1 − 0.2)`, `DAT_008254ec`), `a` the record's `+0x1c` (0x78, 0.05); otherwise only the
  heights move. Every update sets each height to `(1 − rise)·ground + rise·mountain`, then the
  bounds and normals again, and once the share is exactly 1 it stands still.
- **The draw** (004f6bf5): the graphic's alpha test reference (`+0x300`), alpha blending
  (4, 5), lit with the material taking the points' colours **[likely]**. The port draws both
  faces **[port]** and does not keep the bounding radius `+0x70` the original culls by.

### 10.12 Pictures of the game (F9) **[sure unless marked]**

F9 pressed afresh, with no control holding the keyboard (`UpdateKeyboard` 0065c99d), calls
`EEPostF9Key` 006632e9 with the modifiers' bits (Shift 1, Control 2, Alt 4), which posts 0x41b
(00661b04) to the graphics thread (`HandleMessage` 004fedef). `SaveScreenshot` 004ff00f saves the
frame as `EE000`, the first number free, a bitmap or (the option "Take JPG Screenshots", `00919467`) a JPEG; with Shift alone the
frame is drawn without the interface (00504e21). Control and Alt draw the whole map instead, 1,024
or 4,096 pixels wide (`CaptureWholeMapImage` 004ff1c1), through the top-down camera with the map's
diagonal across the picture. `crates/app/src/screenshots.rs` does each at once, in one drawing where
the original puts the map together from screenfuls **[port]**; `texture::jpeg_writer` writes the JPEG.

A beam's start (`FUN_004f295f`, each frame): the record's `+0x90` is 0 for the weapon mount in use
(turned with its turret), 1 for the first impact tag (kind 6) and anything else for the aim point,
which also serves a unit with no mount (`crates/app/src/model_effects.rs` `beam_start`).

### 10.6.4 The last effect classes (2026-12-12)

Each class's law is at its Rust; this says what makes it.

- **Winter breath** (22, `EEE2DWinterBreath`): record 86, as the idle animation of a unit of set
  110 with `winter_breath` tags starts over (`AdvanceAnimation_0062462b`), at a time of day outside
  0.075 to 0.45 or on snow. The muzzle smoke's law with other shares. `crates/app` `breath`.
- **Linear projectile** (37, `EEE3DLinearProjectile`): the famine's flies, one from its source to
  each tile of its square (004ab812). `Look::Swarm`.
- **Smoke generator** (43, `EEE3DSmokeGenerator`): the volcano's second graphic (record 104), made
  with its third on the volcano's unit as it appears (004ade18), and triggers'. `Kind::Generator`.
- **Shells** (38) are blended and lit as the units are, where the tracers (33) glow, and **blood**
  (7) is blended, red (0.8, 0, 0) under the units' light.

No record the retail game reaches is of type 3, 4, 5, 15, 16, 17, 31, 60 or 67 (the exhaust trail, the
2D explosion and fire, the marching icons, the 3D goal, the pulse cannon ball): no object,
calamity, area effect, child record, hard-coded id or campaign trigger names one, so those classes
are not ported. A custom scenario whose trigger names such a record shows nothing.

### 10.6.5 The effects' alpha reference (2026-12-20) **[sure]**

Every effect's draw begins with `SetAlphaTestingRefValue` (rasterizer slot `0x9c`) of its
graphic's `+0x300` (`dbgraphics` `alpha_test_reference_percent` over 100; 0 without a graphic),
and the test ("greater") is on throughout, but for the teleport (004f20af), which turns it off
for its own draw. So a texel no more opaque than the reference, the effect's fade counted in,
neither shows nor writes its depth. These draw at a half: the plague's rats (39, 43, 44), the
earthquake's crack (28, 37; `EEE3DEarthquake::DrawModel` 004e4abb), the Mech Priest's, the Shield
Battery's and the inferno's beams (150, 152, 154, 202, 216), the inferno's and the Time Warp's
shot and twinkle (155; 151, 201), the rings of a click and of an order (184 to 186, 209, 211), the towers'
shots (62, 65, 87), the burning debris (119), the floating dollar bill (136, 187) and the waypoints' marching lines
(96, 97, 127 to 129; 004ea0ae), whose opacity runs from 1 to 0.3, so that each stops five
sevenths of its way. Particles
(type 46) share a batch, drawn at the smallest reference in it (`008d2620`, `008d2630`), so a
dollar bill beside smoke is tested at 0. The port drew every effect but the farm and the volcano
at 0, with soft fringes the original cuts; each kind now carries its graphic's
(`view::effects::Kind::set_alpha_above`, filled by `crates/app/src/effects.rs`
`Library::load_dropping`; the rings' and the crack's are read beside their looks).

## 14. What the original draws that the port does not, or draws otherwise (2026-11-27)

Read against `crates/view`, `crates/render` and `crates/app/src/scene.rs` as they stand. Each
item names the functions behind it; "the port" is the live game's frame (`scene::record_frame`).

**The frame's passes (§10.1).** The original: the effects' depth clear, terrain (with the sky,
the clouds, the ground highlights, the lines on the ground and the terrain list's effects), the
ground shadows, the units (markers, objects, units, overlays, bars, the unit list's effects),
the water (and its list's effects), the interface. The port draws them in that order, each pass
its own effects last (below; until 2026-12-12 every effect came at once after the water, so the
marching lines and the click rings lay over the units standing on them). It drew the water before
the units until now, so a ship's hull below the waterline showed unwatered (`EEROWater`
0050e1f4 draws after the units, testing depth without writing it).

**Which pass draws an effect [sure].** `FUN_005010a9` files each effect in view on five lists
(`008d2c7c` on), and each pass calls its own vtable slot for the effects of its list; a class draws
in the slot it overrides, the rest return 0. Read from every effect class's vtable:

| Pass | List | Slot | Classes |
| --- | --- | --- | --- |
| Shadows, after the shadows | `008d2c7c` | 2 (`+8`) | earthquake (004e4abb), farm (004e7399) |
| Text | `008d2c88` | 3 (`+0xc`) | `EEE3DGoal` (004e7a4d), never made |
| Terrain, at depth [0, 0] | `008d2c94` | 4 (`+0x10`) | command confirmation (004e2b9c), marching line (004ea0ae), teleport (004f20af), time warp (never made), volcano (004f6bf5, which puts [0, 1] back for itself) |
| Units, after them and the bars | `008d2ca0` | 5 (`+0x14`) | ripple (004e11c1), additive pass (004e1db9), disease (004e391b), shells (004ef0d6), shield (004ef512), virus (004f40e0), the swarms (004e95b8) |
| Water, after it | the last | 6 (`+0x18`) | every other class |

The port: `view::effects::Pass`, `Live::draw` in `crates/app/src/effects.rs`. The teleport writes
its depth at the near end, so it hides the units behind it, as the confirmation's ring lies over
any hill between it and the eye but under the units.

| Item | Original | Port |
| --- | --- | --- |
| Ground shadows | `EEROGroundShadows::Render` 00506ad8, `DrawGroundShadows_00506c21`/`_00506d14`, `FUN_00506851`, `FUN_00502200` (§10.3) | **ported** (`view::shadow`, `crates/app` `shadows`), but the shadow list's effects and the units' opacity |
| The trees' scatter and size | `FUN_00501dff`, `FUN_00502224`: an eighth of a footprint by unit id, 1 + 0.025 · (id mod 11) | **ported** (`view::shadow::plain_place`, `plain_scale`) |
| The trees' sway | the same: a fraction between frames 0 and 1 from `DAT_009128e8` (+2 every 33 ms, `BuildObjectRenderQueues_00503b83`) | **ported** (`view::model::sway`), in 32nds of the fraction |
| Animation blending | `GEModel::SetFractionalFramePosition` with the record's `+0x104` when the smooth-animation option `DAT_0091944f` is on (§8.1.1); it is on by default: the options' constructor `FUN_0052779d` (base `00918eac`, model detail `+0x56c` = `00919418` = 2 and the clouds and shadows at `+0x5a7`, `+0x5a8` checking the base) sets `+0x5a3` = `0091944f` to 1 **[sure]**; `DrawRenderRecord_0050b4ac` reads it at each draw, and the plain objects' draw does not (part-025, line 716), so their sway goes on without it | **ported** (2026-11-28): `game::World::animation_tween` gives the next frame and the fraction as `EEUnitClass::virtual_47` 0062462b leaves `+0x308` and `+0x23c` (carried milliseconds over the frame's time; at a looping end the start, at a held end none); the software path blends on the CPU (`view::model::place`), the GPU path draws whole-frame retained meshes tweened in the vertex stage (`render::command::Tween`, a second vertex stream, `render::gpu::TWEEN`), and the plain objects' sway is drawn unrounded through the same |
| Level of detail | `GERasterizer::GetPixelSize` 1003531d against the graphic's `level_of_detail_scale`, the model detail option `DAT_00919418` halving or forcing it (§8.1, §10.4) | **ported** (2026-11-28, `view::model::{lod_scale, level_of_detail}`, from the options' model detail): level 0, the finest, at the default detail |
| Sky dome and clouds | `EEROTerrain::Render` 00508390 step 2: `DrawSky(sky)` at depth [1, 1], the box `LoadSkyAndAreaEffectAssets_0050750a` builds, coloured by `FUN_00509219`'s four 17-key tables; clouds (`DAT_00919453`) with scrolling UVs (`FUN_00508a49`) | the sky **ported** (`view::sky`, drawn first, under the terrain); the clouds **ported** (2026-11-28, `view::clouds`: the layer `FUN_00507029` builds and `FUN_00508a49` places, scrolled by the frame's milliseconds times the weather's drift, `EEEnvironmentManager +0x34`) |
| Time of day | `FUN_00509219` and `PrepareRenderFrame_0050130d` re-colour fog, sky, ambient and sun as `EEWorld + 0xb74` moves | **ported** (2026-11-28): the camera carries the world's sun (`game::day`, `view::scene::Camera::time_of_day`), and the fog, sky, units' and terrain's light follow it; the terrain's light, baked into the GPU's retained ground, steps a 1024th of a day (`view::day::terrain_time`) **[port]** |
| Sun direction | `00918c8c` / `00918c80`, `SetSunAngle` 00531292 (§6) | `view::day::sun_travel`, with the time of day |
| Lighting presets per list | `FUN_00504a81` (objects: ambient × 0.6, the sun's vertical × 10), `FUN_00504ba4` (units), the half-intensity variant `FUN_00504d17` for flagged objects (§6) | **ported** (2026-12-12): the trees' steep sun (`Sun::over_trees`) and the half light out of sight (`Sun::halved`), `scene::units_suns` |
| Ground highlights | `DrawTerrainHighlight` for the editor's brush or area rectangle (`DAT_00912c48`, alpha 0.5) and listed areas (§10.2 step 3) | **ported** (renderer 16, `view::highlight`): the elevation and terrain brushes' squares and the trigger area being picked; the map's list, whose filler is not found, is not |
| Lines on the ground | `DrawTerrainGrid` (the scenario editor's T key), `DrawGridLines` (the selection's area effect outline), `Draw3DLine` paths (a list nothing fills) at depth [0, 0] (§10.2 step 4) | **ported** (renderer 16, `view::area_lines`): the area effect's outline, its texture marching, and the editor's red grid (2026-12-12, `view::terrain_grid`); the paths draw nothing in the original |
| Selection rings and the morale gauge | `FUN_0050b348`, `FUN_0050ac6d`, `FUN_00509e00` at depth [0, 0] (§10.4 step 1; there are no target rings) | **ported**: the rings (2026-12-12, `view::rings`, placed by `select::Selection::rings`) and the morale gauge (`view::markers`) |
| Placement ghosts | `DrawPlayerOverlays_0050a4a1`: the ghost's model, red where it may not stand, and a building's footprint in marching dashes (§10.4 step 3) | **ported** (2026-12-12, `crates/app/src/placement.rs`) |
| Health and second bars | `DrawHealthBar_0050af9b`, `FUN_0050b41f` and `FUN_00509fdd` stacking the mana's dark blue over black bar under the health (§10.4) | **ported** (renderer 13): the selected complex units' shaded status bars, mana then health (`select::shaded_bar`), and the simple units' plain bar; the single hovered complex unit's too (renderer 14); the point they stand on is the drawn model's top |
| Text over units | `EEROUnits` slot 3, 0050dc3a, `FUN_0050bd9d` (`GEText`, §10.4.1) | **ported** (renderer 17, `crates/app/src/unit_names.rs`): the hovered enemy's owner's name, clipped as the original clips it; the effects' slot 3 not read |
| Fading and translucent units | `ComputeObjectDrawOpacity_005044d7`: cloaked units' fade, rotting bodies, the near-plane fade, see-through; alpha reference 0.03 while fading, z test only at opacity ≤ 0.6, blend (4, 5) (§10.4 step 2) | the cloaked fade **ported** (`game::cloak` `fade`, `view::model::translucent`); the rotting bodies', the buildings' near-plane fade and the alpha reference **ported** (2026-12-12, `view::model::{rotting_opacity, near_opacity, tested}`); see-through is `crates/app/src/see_through.rs` |
| Per-unit fog tint | record `+0x146`, colour `+0x4c`, strength `+0x10c` (§7, §10.4.2) | **ported** (renderer 17, `view::model::tint_fog`): the gate placer's green on the marked wall pieces; Time Warp's blink (renderer 18, `crates/app/src/warp_blink.rs`) |
| Fog of war on the terrain | the terrain's light under the fog, read in `PrepareRenderFrame_0050130d`'s `Light` call (§8.3) | **ported** (2026-12-12, `scene::fog_at`): a quarter for each tile in sight round the point, an eighth for each explored |
| Effects | 27 `EEEffect` classes (§10.6): sparks (type 6) and blood (7, **ported** 2026-11-28 as sprites, §10.9), splash (27), debris (57), vehicle damage smoke (44), the 3D effects (vortex, disease, hurricane, nuclear cloud, shield, teleport, time warp, virus, volcano), command confirmations and marching lines | particles (46), emitters (58), multi-effects (59), destruction smoke (30), damage fires (62), the vehicles' and aircraft's damage smoke (44, 2026-11-28), the farm (41), the sparks and blood of a hit (6, 7, 2026-11-28, part 7), the ripples (34) and muzzle flashes (9, part 8), the light glows (13), lightning (8), shockwaves (18) and plasma pulses (10), with hits, fires and muzzle flashes at their models' tag points (part 9); the effects drawn as models (part 10, `view::model_effects`): the crashing helicopters' water splash (27), the teleport's going and coming (63) and the healers' beams (64), and shockwaves at their units' explosion tags (§10.9). The command confirmations (65, 2026-11-28, part 11, `view::confirmations`): a right click's ring on the ground or the unit clicked, and (part 12, `game::order_markers`) the rings at the members' goals of a group move and an attack on the ground (`ShowOrderMarkerEffects_004b12a2`), and of a rally on the selection (renderer 13: queue 1, the rally's last goal); its other callers' not; the calamities' beams (part 11): the Shield Battery's, the anti-matter storm's and the Resonator's, and the Mech Virus's (part 12) (§10.9). The earthquake's crack (26, `EEE3DEarthquake::CreateModel` 004e4089 and `PrepareDraw` 004e4720, drawn by `view::crack` and `crates/app/src/quake_view.rs` from the cracks the world keeps, `notes/calamities.md` 4.2). The plague's spread effect (type 35 through `FUN_004fbc68`) is nothing the original makes (§10.9, renderer 13). the unload's 0xbb rings (renderer 14). What a weapon makes as it fires (renderer 15, `game::strikes`): the muzzle flash for every weapon with mounts, the muzzle smoke (20), the tracers and the towers' shots (33, 38) and the attack beams (64); the smoke plume (11, the vehicles' damage smoke's puffs) and the velocity particle (12), `view::smoke`; the debris (57, `view::model_effects::Look::Debris`). The volcano's mountain (32, sweep 4, §10.11, `view::volcano`). The selection's goal marks (renderer 18, §10.6.1): the 3D icons (2: rally flags, the Airport's flags, waypoints) and the marching lines (45). The effects on units (renderer 19, §10.6.2): the disease (35), the hurricane (36), the virus (66) and the shield (69), with the spinning parts. Not: the 2D and 3D types no class or calamity the port feeds names (3 to 5, 14 to 17, 22, 24, 31, 37, 43, 47, 48, 60; rain and snow, 42 and 61, only a storm makes, and no storm is ever made: `notes/weather.md` 3); the additive pass (39, the flaming shots' Fireball) is drawn (renderer 14, `view::model_effects::draw_passes`) |
| Weather | `EEEnvironmentManager` (rain, snow; `DAT_00919465`) | **ported** (2026-12-12, `view::weather`): rain and snow (effect types 42 and 61, `FUN_004fbd2a`) as scenario triggers make them over an area (`notes/weather.md` 6), but for the rain's sounds; the manager's own storms (`CreateStormUnit_00523211`) never come in the retail build (`notes/weather.md` 3); the weather's drift moves the clouds, which are drawn (renderer 18) |
| Zoom modes | epic and isometric (§9.5) | **ported** (`view::scene::ZoomMode`, F2): normal, epic, isometric, and the cinematic camera on a unit (`view::cinematic`) |
| Minimap | `EEMiniMap` / `RTSMiniMap` (§10.10) | mostly ported (2026-11-28, part 6): the 128 × 128 ground averaged over each pixel's vertices, the 64 × 64 cell layer with its fog and unit markers (`view::minimap_cells`, `crates/app/src/minimap_layer.rs`); with the class colours and flagged resources (part 7) and the Airport's runway cells (part 11); since part 12 drawn in the original's fixed diamond (`hud::Orientation::fixed`), its cells picked from the two lists as `UpdateCellPixel_005154d9` picks them (every unit, the first seen; the remembered units in the fog); the attacks' alert cells (`MarkAttackAlertCell_00519bc1`) have no reader in either build, so the original draws nothing from them (renderer 13, §10.10) |
| 3D in the panels | `EEUICCommandUnits::DrawPolygons` 00641630, `EEUICUnitIconBar::DrawPolygons` 00643c7f (§10.8) | **ported**: the facing arrow of a right-button drag (`view::facing_arrow`), the only model a panel draws; the icon bar's (`crates/app/src/icon_bar.rs`) are bitmaps, rhombi and lines |

**Measured: the frame's features, counted.** For the renderer milestone (`progress.toml`
`[renderer]`), the original's frame as this note reads it comes to 40 features; each counts 1
when the port draws it as the original does, a half when it draws part of it, 0 when not:

- Drawn (38): terrain textures and corner blends (8.2.1); the colour noise tint; terrain
  lighting on the CPU (8.3); terrain mipmaps; open water with its waves (8.4, 10.5); the sea
  floor by depth; the water after the units (10.5); ground shadows (10.3);
  models, hierarchies, materials and textures (8.1); model lighting (6); player colours; the
  animation frames (8.1.1); plain objects' scatter and size (10.3); buildings turned with the
  camera; the buildings' lift; selection rings; projectiles in flight; the sky (10.2); the
  morale gauge (10.4, counted where the checklist had "target rings", which do not exist);
  plain objects' sway (10.3); the time of day (the world's clock, 2026-11-28); the clouds
  (10.2); animation blending (8.1.1); the minimap (10.10: its ground, fog cells, both marker
  lists and the remembered units in the fixed diamond; the attacks' alert cells, which nothing
  reads, are not drawn by the original either, renderer 13); status bars (10.4: health and
  mana, shaded, renderer 13); lines on the ground (renderer 16: the area effect's outline,
  the only lines the build draws there); text over units (renderer 17: the hovered enemy's
  owner's name, 10.4.1); the per-unit tint (renderer 18: Time Warp's blink, 10.4.2); weather
  (renderer 18: the original draws none, `notes/weather.md` 3); the 3D effects (renderer 20: the
  nuclear explosion and the blast wave, 10.6.3, with the teleport, disease, hurricane, shield and
  virus before; the vortex and the time warp are never made); and since renderer 21 the fog of
  war's light on the terrain (8.3), the outlines (the rings' band and the ghosts' footprint, 10.4)
  and fading units (the cloaked, the rotting, the see-through and those near the camera, 10.4),
  and the lighting presets and sun (6: the trees' steep sun, half the light out of sight, and the
  unit lighting option's off branch).
- And, recounted 2026-12-20 against the code (this list had fallen behind it): particle effects
  (every type a record of the retail game reaches; 3, 4, 5, 15, 16, 17, 31, 60 and 67 are named
  by none, §10.6.4); the zoom modes (normal, epic, isometric, cinematic); the level of detail (the
  three model details); 3D in the panels (the facing arrow, the only model one draws).
- Partly (2): ground highlights (renderer 16: the editor's brushes and areas, not the map's
  list, whose filler is not found); and the world fog (7: whether the original fogs the ground and
  the water, which draw with the lighting off, is not settled).

That is 39 of 40, 97.5 % (39.5 for an hour on 2026-12-20, before every mark in this note was read
again: that found the effects' alpha reference, 10.6.5, and the wrecks' smoke, 10.9, both ported
then, and the fog's, not settled). What is left, none of it a feature of its own: the filler of the map's
highlight list; effects in flight in a game the
original saved, which are not read (they last seconds); and the ground triangle a pick is tested
against. Before, 37 of 40, 92.5 % (renderer 21: the fog of war, the outlines, the fades and the presets whole);
before, 35 of 40, 87.5 % (renderer 20: the 3D effects whole); before, 34.5 of 40, 86.25 % (renderer 18: Time Warp's blink, and the weather, which the original
never draws; the goal marks fill out the effects, counted partly); before, 33 of 40, 82.5 %
(renderer 17: text over units, and the per-unit tint, partly); before,
31.5 of 40, 78.75 % (renderer 16: the ground highlights, partly, and the lines on the
ground); before, 30 of 40,
75 % (renderer 13: the minimap, whose last gap turned out to be nothing the
original draws, and the shaded status bars); before, 29 of 40, 72.5 % (part 12's goal rings, the Mech Virus's beam, the minimap's fixed diamond and its two lists fill out features already counted partly: the effects keep unported types and the minimap the attacks' alert cells; the command confirmations' click rings, the calamities' beams, the earthquake's crack and the Airport's minimap cells, 2026-11-28 part 11, fill out features already counted partly; none finishes one); before the model effects (2026-11-28, part 10), 28.5 of 40, 71.25 %;
before the world's clock, the clouds and the blending
(2026-11-28, part 5), 26 of 40, 65 %; before the morale gauge, the cloaked fade and the sway (2026-11-27,
part 4),
23.5 of 40, 58.75 %; before the sky, the day's colours and the level of detail's
reading (2026-11-27, part 3), 22 of 40, 55 %; before the shadows, the scatter and the water after the units, 19 of 40, 47.5 %. The count weighs every feature alike, so terrain and models, most of the
work, weigh as much as a ring: it measures what is left to see, not the effort.

---

## 15. The GPU backends against the rasterizer (2026-11-28)

The software rasterizer (`render::raster`) is the reference the GPU backends are measured
against: it follows the original's Direct3D 7 path (sections 2 to 7). What separated a GPU's
frame from it, measured offscreen on an Apple M4 (`crate::opengl::tests`, `crate::metal::tests`,
`crate::gpu_compare`), and what the Metal backend now does about each:

| Cause | Where it showed | Metal now |
| --- | --- | --- |
| The GPU snaps corners to its sub-pixel grid (1/256 of a pixel) and interpolates from the snapped triangle. On a minified texture (the terrain's 128-texel pieces over a tile of about 25 pixels, no mip levels) a thousandth of a pixel moves the sample by a level. | Waterloo top-down: 43 % of pixels one level apart in some channel, in horizontal bands (corners in a row share their rounding); mean 0.26 a channel. | Every triangle draw reads its index buffer in the vertex function, so each vertex carries the triangle's three corners (pixel position, `1/w`, and fog, colour and texture coordinates over `w`, as `raster::Screen`) as flat values; the fragment function interpolates from them with the rasterizer's own edge weights at the pixel's integer position (`raster::fill`, `raster::pixel`). |
| Which triangle owns a pixel centre on or within rounding of a shared edge: the rasterizer decides by its floats, the GPU by its grid. | Seams in the terrain and on model edges (max 205); the features' blended triangle's edge (max 166). | The fragment function applies the rasterizer's inside test and top-left rule (`raster::top_left`) and discards the rest; the vertex function widens each triangle by `render::gpu::REACH` (a 32nd of a pixel, mitred, at most half a pixel) so that the GPU reaches every pixel the rasterizer could give it. |
| Depth interpolated by the GPU. | Units against the ground (about 170 pixels top-down). | The fragment writes the rasterizer's depth (`[[depth(any)]]`). |
| Filtering: the GPU weighs texels by a few bits of fraction. | Magnified textures, a level on some pixels. | Texels fetched and weighed in single precision in the rasterizer's order (`raster::sample`), for every textured draw (`render::gpu::sampling`; OpenGL 3.2 too). |
| The mip level per pixel from derivatives. | Levels at a boundary. | The triangle's level from its corners' texture coordinates over its area (`raster::level_for`). |
| Blending in the GPU's own precision, and the frame's conversion of a float to a byte. | Not measurable on Waterloo once the above were fixed; kept as the rasterizer does it. | `fragment_alpha` and `fragment_additive` blend in the shader from the frame's colour (`[[color(0)]]`), and every channel is rounded as `raster::byte` rounds it. |
| The fog of war's light scaled the colour in floats; the rasterizer scales bytes, rounding down (`software::treated`), before lighting, at the grid point `floor(x), floor(y)`. | Wherever the light is under full. | The same, in both GPU backends' vertex stages. |

Measured, Metal against software: features max 166, mean 0.043 → max 0; Waterloo top-down
max 205, mean 0.273 → max 1, mean 0.0000 (7 pixels a level apart); in perspective max 107,
mean 0.044 → max 1 (7 pixels); the effects (blended and additive particles, sprites, ripples,
shockwaves, glows, each with the user's record and texture) mean 0.0005 → exact. The GPU path's
recording (retained ground and unit meshes) executed in software is software's frame to a level
(`scene::Frame::record_retained`): every difference left is the backend's. Left on Metal: the
interface's quads (the in-game form mean 0.083, menus up to 0.40), which software draws through
its own picture mapping rather than the rasterizer, at texels on a tie. Triangles across the
near plane and OpenGL's corners: 15.1.

### 15.1 OpenGL's corners and the rasterizer's clip (2026-11-28)

OpenGL 3.2 core has a geometry stage, which sees a triangle's three corners together, so it
needs neither texture buffers nor the index buffer: triangles in the world go through a second
program (`crate::opengl`'s `CORNERS_GEOMETRY` and `CORNERS_FRAGMENT`; 2D points, lines and the
interface's quads keep the plain one, as does OpenGL 2.1, which has no geometry stage). The
vertex shader passes each corner's clip position, camera depth, lit colour and texture
coordinates; the geometry shader does what `raster::draw_triangles` does with them:

- `raster::clip`: Sutherland–Hodgman against `0 ≤ z`, then `z ≤ w`, a corner kept where its
  distance is `≥ 0`, each cut made as `a + (b − a) t` with `t = da / (da − db)` on the position,
  the camera depth, the colour and the texture coordinates alike;
- `raster::to_screen` for each corner of each fan triangle `(0, i, i + 1)`: the pixel position,
  `1/w`, the depth after the range, the fog factor from the cut camera depth, and the
  attributes over `w`; a fan triangle with no area (or one whose area is not finite) is dropped,
  as `raster::fill` drops it, and one with a corner where `w ≤ 0` after clipping is not drawn;
- `raster::level_for`'s ratio of texel area to pixel area, quartered down, a triangle;
- the triangle widened by `REACH` and emitted with all of that as flat values.

The fragment shader is Metal's `interpolated`, at the pixel's integer position: OpenGL's frame
is drawn upside down, so its window rows are the rasterizer's rows. Two OpenGL details matter
for the last level: the GLSL compiler may fuse a multiply into an add, which Metal's
`fp contract(off)` forbids and GLSL 1.50 cannot, so every value the stages hand on is
`precise` where the driver has `GL_ARB_gpu_shader5` (`platform::Gl::prelude`'s `PRECISE`;
before it, Waterloo top-down had 9,343 pixels apart, mean 0.009 a channel; after it, 0.000);
and the depth
buffer is 32-bit float on OpenGL 3.2 (it was 24-bit), with depth clamping on while the program
draws, since the fragment writes the rasterizer's depth and the clipping is the shader's.

Metal has no geometry stage. A triangle wholly between the planes is drawn as before; one
across either plane, or behind the camera, hands its three corners in clip space to every
fragment, and the fragment function clips it (`clipped_polygon`, the same arithmetic), maps
each fan triangle to pixels, culls it by its own area's sign as the state says (the fragment
constant `render::gpu::BLEND[1]`: 0 none, 1 a positive area, 2 a negative one, as
`raster::fill` culls), and interpolates from the first that covers the pixel. The GPU draws a
triangle over the box the fan covers (within two pixels of the frame), wound as the fan is.
Before, Metal treated a triangle with every `w > 0` as whole, so one between the camera and the
near plane kept its unclipped corners (and so another mip level), and one with a corner behind
the camera kept the GPU's interpolation.

Measured against software on an Apple M4 (`crate::opengl::tests::clipped` is a new scene: a
fogged, mipmapped ground from behind the camera to past the far plane and a lit, blended
triangle through the near plane):

| Scene | OpenGL before → after | Metal before → after |
| --- | --- | --- |
| Features | max 166, mean 0.043 → max 0 | max 0 |
| Clipped | (not measured) → max 0 | max 11, mean 0.0016 → max 0 |
| Waterloo top-down | max 205, mean 0.264 → max 148 on a few pixels, mean 0.000 | max 1 |
| Waterloo in perspective | max 107, mean 0.029 → max 1 | max 1 |
| Effects, top-down | max 29, mean 0.0024 → max 29, mean 0.0009 | max 0 |
| Waterloo with the HUD | mean 0.262 → 0.024 | mean 0.023 |

What OpenGL keeps apart from Metal is blending: OpenGL 3.2 cannot read the frame in the fragment
stage, so blended draws round in the fixed-function blender (the effects' 29 on a few pixels).

### 15.2 The interface's texels and OpenGL's arithmetic (2026-11-28)

Software lays a picture on its pixels by `view::interface::blit_oriented`'s mapping: the texel
of the pixel at `(x, y)` is `left + ((x + ½ − target left) / width) · span` across (the same
down, turned and mirrored as the orientation says), truncated and clamped to the picture. A
GPU that interpolates the corners' coordinates rounds otherwise, and where a pixel's centre
falls on a texel's edge takes the texel on the other side: the in-game form was mean 0.083 a
channel, the menus up to 0.40 (max 255). The mapping is now a value (`Mapping`, whose `texel`
both software and the recording use) that a sprite carries; the device puts it on the quad's
second and third corners (`push_quad`); Metal's vertex function reads them from the vertex
buffer and OpenGL 3.2's quads program from its geometry stage, and the fragment computes the
expression above and reads that texel. The interface, the HUD over Waterloo and every menu
form: max 0 on both GPUs (Apple M4). `crate::quads::Batch::replay` uses it too, so the replay
is software's exactly.

GLSL lets a driver divide within 2.5 units in the last place and take square roots as loosely;
Metal with fast math off rounds both correctly, as the rasterizer does. The interface's mapping
on Apple's OpenGL and an AMD Radeon's `1 / w` moved texels and mip levels by it (AMD: features
max 43). OpenGL's shaders now divide and take roots through `divided` and `rooted`, which check
the quotient and its two neighbours by exact `fma` remainders and keep the nearest (where the
driver has `GL_ARB_gpu_shader5`), and convert fetched texels from their bytes as
`raster::channels` does. On the AMD Radeon (WGL, driver 25.10): features max 43 → 1, the
interface 241 → 1, every menu form max 1, Waterloo in perspective max 1, mean 0.008. What is
left there is blending: its fixed-function blender rounds `src · a + dst · (1 − a)` its own way
(Apple's agrees with the rasterizer), and OpenGL 3.2 cannot read the frame in the fragment stage
to blend in the shader as Metal does.

Metal's lists no longer make two buffers each: they are written one after another into a ring
of three shared buffers, one a frame in flight (`platform::Metal`'s `Arena`), each waited for
before the ring comes round to it again and doubled when a frame outgrows it.


### 15.3 A pixel or two apart on an Apple M1 Max (2026-12-03) **[gap: not reproduced]**

On the user's M1 Max (Apple7 GPU family), `metal_gives_shared_pixels_to_the_rasterizers_triangles`
and `metal_draws_waterloo_as_software_does` fail by a pixel or two at a triangle's edge, while
both pass on the M4 (Apple9). Read from the rules, only two things in the Metal path can differ
between GPU families, and the fan (eight triangles whose corners all lie on pixel centres, so
every shared edge runs through centres the top-left rule alone decides) is the scene that shows
either:

- **The arithmetic of the corners.** The fragment decides coverage itself, from the corners'
  pixel positions the vertex function computes (`1 / w`, the viewport's scale and offset). A
  corner one unit in the last place off a pixel centre moves that centre to the other side of
  the edge, and the pixel to the neighbouring triangle. The M4's compiler, with fast math off,
  divides and takes roots correctly rounded, which is what the port relies on (§15.2); the Metal
  Shading Language promises that per family only within its accuracy table, and OpenGL drivers
  were found not to (§15.2). If the M1 Max's wrong pixels carry a neighbouring triangle's
  colour, this is the cause, and the cure is OpenGL's: `divided` and `rooted` (the quotient's
  two neighbours checked by exact `fma` remainders) in `crate::metal`'s `SHADERS` wherever a
  corner's position, `1 / w` or a level is computed.
- **The reach.** The vertex function widens each triangle by `render::gpu::REACH`, a 32nd of a
  pixel, assuming the GPU snaps corners to at least a 256th; a GPU that snaps coarser can leave
  a centre on the original edge outside the widened triangle, so no fragment runs for it. If
  the wrong pixels are the clear colour (black in the fan), this is the cause, and a larger
  `REACH` (the fragment still decides, so only cost changes) is the cure.

The port has no M1 to tell which. The fan's test now names each pixel apart with both colours,
which tells them apart on that machine.

### 15.4 The effects on an AMD card (2026-12-03, renderer 16)

Renderer 15's effects, which it could compare only on the Apple M4, run through OpenGL 3.2 on
the user's Windows PC (`AMD Radeon(TM) Graphics`, driver 25.10.30.02) with every other
comparison in `crate::gpu_compare` and `crate::model_effects`: the effects of every kind from
the user's records, the smoke plume (record 36) and the muzzle smoke (81) among them, in
perspective max 2, mean 0.0035, none past 8, and from above max 48 on three pixels (0.00004 of
them past 8), mean 0.0007; the model effects (the splash, the teleport, the tracer, the two
debris pieces, the healing beam and the additive pass) exact, max 0; the rings max 1; Waterloo
with the HUD top-down max 191, mean 0.008, under 0.01 % past 16, and in perspective max 1. Every
bound holds, so the effects need nothing of their own on that card. The ground highlights
(`view::highlight`, `gpu_compare::highlights`) agree on the AMD card to a level (max 1) and are
exact on the M4's Metal and OpenGL but one level on a pixel. The area effect's outline
(`view::area_lines`, `gpu_compare::area_lines`) is exact on the M4 and within a level on the AMD
card (max 1 in perspective, 0 from above), once its points name their pixels by the corner: at a
pixel's centre, which the GPU's 2D path moves on by half a pixel, a point fell on the edge
between two pixels, and the AMD driver drew every one a pixel right and down of the M4's.

### 15.5 Lines on the GPU (2026-12-21)

The editor's terrain grid (`view::terrain_grid`, drawn as `Command::Lines`) had no comparison,
and as a GPU's line list it was wrong: OpenGL and Metal follow their own diamond rule, and 9 to
11 % of the frame's pixels differed (max 223). `app::device` now draws each line as the pixels
`render::raster::draw_lines` covers, one point each (`raster::line_points`, the same walk), with
the points' nudge of 15.4. `gpu_compare::terrain_grid` is exact (max 0) on the Apple M4's Metal
and OpenGL and on the AMD Radeon's OpenGL 3.2, and passes on Linux's llvmpipe (mean under 0.05
a channel, under 0.2 % past 8).

# The game's options in the registry

How the original keeps its options, and what the port does with each
(`crates/app/src/registry_options.rs`, `preferences.rs`). Functions: `LoadOptionsFromRegistry_00527b5a`
(the loader), `SaveOptionsToRegistry_0052aa81` (the saver), the options' constructor `FUN_0052779d`
(the defaults), `FUN_0053ba92` (`_ftol`: a float rounded to the nearest whole, here ties to even).

## 1. The shape

- Values live under `HKEY_CURRENT_USER\Software\SSSI\Empire Earth` (`008a9da0`). The loader reads each
  one, and for each that is missing (or of the wrong type) takes the default and writes it back.
  The saver writes them all out (not five of them, section 3). `FUN_0052a19a` (the loader) and
  `FUN_0052b80c` (the saver) do the same for the lobby's `Game Options` subkey (`008a9d78`); the
  port's skirmish and lobby settings are elsewhere and these are not ported (section 5).
- **The defaults are the constructor's [sure].** The loader's object is the constructor's less four
  bytes: the loader's offset `X` holds what the constructor's `X - 4` holds. The loader's defaults
  (`DAT_009138e0` to `DAT_009139a6`) are the loader's object at `0x9133e4` constructed by
  `FUN_0052779d` (`DAT_009138e0 - 0x4fc`, and `DAT_00913984 - 0x5a0`, both give `0x9133e4`), so each is
  the constructor's value at the loader's offset less four. That gives every default below. They
  differ from the settings screen's records' starts (the music slider starts at 100, the grab
  scroll at 50; the options are 65 and 20), which Restore Defaults shows (`Preferences::default`);
  an option absent from the port's file takes the original's (`Preferences::original`).
- A float option is stored as an integer, a hundredth: read as the integer times 0.01 (`008265b4`),
  written as the float times 100 rounded. The mouse sensitivity is read as at least 1 (`< 2` becomes
  1); it, the side scroll and the grab scroll are written the same way (`< 2` becomes 1). A missing
  value writes the default float times 100 rounded with no floor (the mouse's 0.3125 gives 31).
- A yes or no is written as 0 or 1 and read as true when it is exactly 1 (Wait for VSync alone: when
  it is not 0). The two details are read as signed and held down to 2.

## 2. The options

Name, default (read as the constructor's, the loader's offset in brackets), range as read, and what
the port does. "Field" is a `Preferences` field that already existed; "extra" is kept in
`Preferences::extra` and the file as `reg.<name>=<value>`; "wired" says the port acts on it.

| Name | Default | Read | Port |
| --- | --- | --- | --- |
| Mouse Sensitivity [0x4fc] | 0.3125 (31) | hundredths, at least 1 | field, wired (`mouse_options`) |
| Side Scroll Speed [0x500] | 2.0 (200) | hundredths | field, wired (edge scroll) |
| Grab Scroll Speed [0x504] | 0.2 (20) | hundredths | field, wired (grab and arrow scroll) |
| Game Bit Depth [0x54c] | 16 | as stored | extra (section 5) |
| Network Adapter [0x578] | 0 | as stored | extra, wired (`network_adapters`) |
| Game Window Height [0x550] | 600 | as stored | extra, wired (`display`) |
| Game Window Width [0x554] | 800 | as stored | extra, wired (`display`) |
| Screen ID [0x580] | 0 | as stored | extra, wired (`display`) |
| Texture Bit Depth [0x58c] | 16 | as stored | extra |
| Wait for VSync [0x5b4] | on | not 0 | field `vsync`, wired |
| Music Volume [0x50c] | 0.65 (65) | hundredths | field, wired |
| Sound Volume [0x508] | 1.0 (100) | hundredths | field, wired |
| Reverb Enabled [0x5b3] | on | is 1 | extra, the music quality radio buttons, wired (the songs' reverb) |
| AutoSave In Milliseconds [0x594] | 600000 | as stored | extra, the autosave minutes slider, wired (`autosave`) |
| Number Of AutoSaves [0x590] | 10 | as stored | extra, its slider, wired (the trim) |
| Max PTs per Second [0x560] | 125 | as stored | extra |
| Min PTs per Second [0x564] | 15 | as stored | extra |
| PT Rate Tuning Threshold (percent) [0x57c] | 30 | as stored | extra |
| Max CT Send Interval [0x568] | 2250 | as stored | extra |
| CT Send Interval Step Down [0x55c] | 10 | as stored | extra |
| CT Send Interval Step Up [0x558] | 125 | as stored | extra |
| Enable Animal Herds [0x5b0] | on | is 1 | extra, not saved |
| Ambient Sounds [0x5b5] | on | is 1 | extra, its check box, wired (`game_sounds`) |
| UseAreaEffectOverlays [0x5bb] | on | is 1 | extra |
| UseCandidateWindow [0x5bc] | off | is 1 | extra, not saved |
| Show Blood [0x5b6] | on | is 1 | extra, its check box, wired (`FUN_004dab41`: `effects::Gate`) |
| Right Hand Mouse Orientation [0x5b8] | on | is 1 | field, wired |
| Music Enabled [0x5b7] | on | is 1 | field, wired |
| Max Number Of Sounds (percent) [0x510] | 1.0 (100) | hundredths | extra, its slider, wired (the mixer's channels) |
| ZoomStyle [0x51c] | 0 | as stored | extra, wired (`kept_options`) |
| Starting Keyboard Layout [0x584] | 0 | as stored | extra, not saved, default not written |
| Unit Scale Factor [0x514] | 1.0 (100) | hundredths | extra, not saved |
| Unit Lighting [0x5ba] | on | is 1 | graphics check (Hi-Res Lighting), wired |
| Model Detail [0x570] | 2 | held to 2 | graphics field, wired |
| MIP Levels to Drop [0x56c] | 0 | as stored | extra, set from Hi-Res Textures, wired |
| Zoom Lock [0x518] | 1.0 (100) | hundredths | extra, wired (the fog's depth) |
| Effect Detail [0x574] | 2 | held to 2 | graphics field, wired |
| Trilinear Filter [0x5b1] | on | is 1 | graphics check (Hi-Res Filter), wired |
| Button MIP Levels to Drop [0x52c] | 0 | as stored | extra |
| Terrain MIP Levels to Drop [0x588] | 0 | as stored | extra, likewise |
| Animation Smoothing [0x5a7] | on | is 1 | extra, wired |
| Display Shadows [0x5ac] | on | is 1 | graphics check, wired |
| Display Clouds [0x5ab] | on | is 1 | graphics check, wired (2026-11-28; before, the clouds always drew) |
| Computer Player Difficulty Level [0x548] | 1 | as stored | extra, wired (the menus) |
| Debug OOS Handling [0x5be] | on | is 1 | extra |
| Take JPG Screenshots [0x5bf] | off | is 1 | extra, wired (`screenshots`) |
| Take End Game Screenshots [0x5c1] | off | is 1 | extra |
| Show Auto Waypoints [0x5c2] | off | is 1 | extra, not saved |
| Last Open Post Game Stats Page [0x598] | 1 | as stored | extra, wired (`kept_options`) |

The strings: Rasterizer Name (`Direct3D`, `s_Direct3D_008a9870`, which the constructor sets), Installed
From Volume, Installed From Directory, Player Name, WonNet Password, Host Game Name, Sierra.com User
ID, Sierra.com Game Name, Last Quick Save, Last Auto Save, Load Game Name (read only: its absence
writes nothing), Last Game File, Last Scenario File. Player Name, Host Game Name and the two
Sierra.com names default to string 0x771b, "Unknown" (`EEInitializeDefaultSettings` 00527ae7, run just
before the loader); the rest to the empty string. The port keeps
them as `reg.<name>=<text>` lines, which a save of the numbers leaves as they are
(`registry_options::{read_texts, write_texts}`).

## 3. What the saver leaves out and the loader forces

- The saver does not write Enable Animal Herds, UseCandidateWindow, Starting Keyboard Layout, Unit
  Scale Factor or Show Auto Waypoints, so a run starts with their defaults.
- After reading, the loader stores constants of its own, which are not options: `+0x5a0` (a word,
  the constructor's 1), `+0x5a4` 1, `+0x5a5` 1, `+0x5a6` 1, `+0x5a9` 1, `+0x5ad` 1, `+0x5ae` 1,
  `+0x5af` 1, `+0x5b2` 1, `+0x59c` 0, `+0x5a8` 0, `+0x5aa` 0, `+0x5bd` 0, `+0x5c0` 0, the six words
  at `+0x530` to `+0x544` 0, the timer at `+0x520` (`0x36c4`) and `+0x524` 0.
- Show Blood is forced off when `FUN_00527ac5` finds the Korean language (`0x412`): the port is
  English, so it is as read.
- The `Installed From` values default, when absent, to the current directory's drive and path
  (`GetCurrentDirectoryA`); the WonNet password is held in a form `PTR_00823970` produces. Neither
  does anything in the port: they are kept as plain text and default to empty.

## 4. The port's file

`game/options.txt` keeps the existing lines (`sound=`, `music=`, `side_scroll=` and the rest, which
are the sliders' own units) for the options that were already fields, and `reg.<name>=<value>` lines
for every other saved option, in the registry's own units. `Preferences::to_registry` and
`from_registry` are the saver and loader over those fields and the extras, for the fields too, and
the tests round-trip every option against its default and range (`registry_options` tests).

Which control of the settings screen sets each option, and when the game uses it, is
`notes/interface.md` 10.1; `crate::settings_screen` reads and shows the controls this table
calls extras, and puts the options in force over a game.

## 5. Options with no control of their own

Each option's address was looked for in all of the original's machine code (2026-12-25).

Four that the game itself changes, or that only the registry does, act in the port as in the
original:

- **Zoom Lock** (009193c0), despite its name, sets how deep the distant fog is and nothing else
  (0050482f; `notes/rendering.md` 7).
- **ZoomStyle** (009193c4) is the zoom mode F2 last chose (0064a284). Only the scenario editor's close
  reads it (0058e27a), which puts the camera in it: it is not a mode for the game to start in. A run
  starts in the normal mode and keeps F2's from game to game.
- **Last Open Post Game Stats Page** (00919440) is the summary's tab, held to 1 to 7 (005d3b0b).
- **Computer Player Difficulty Level** (009193f0) is the difficulty last chosen in the setup screen
  (005cf60a) or as a campaign started (005c1ecc, which writes the game options' `Difficulty Level`
  too). The menus open on it, and a scenario's triggers compare it (005aac26; `notes/combat.md` 1.3).

The port writes the last three to its file as they change, or as a game starts, where the original
waits for its next save of every option **[port]**.

The rest the port reads and writes back, so that nothing is lost, and does not act on:

- **No instruction reads them**, only the loader, the saver and the options' copy, so they do
  nothing in the original either **[sure]**: Unit Scale Factor, UseAreaEffectOverlays, Show Auto
  Waypoints, Enable Animal Herds, Button MIP Levels to Drop, Starting Keyboard Layout.
- **Debug OOS Handling** (00919466) is only returned by a function of the server (004c5327, slot 20 of
  its vtable 00829718), and we found no call of that slot on a server in the game or the engine
  **[likely nothing]**.
- **Take End Game Screenshots** (00919469) is read as the summary closes (005d39da), but no build
  writes the pictures (`notes/interface.md`).
- **Game Bit Depth** and **Texture Bit Depth** (0053529d, 00537467, 005392e9, and the texture loaders)
  choose 16 or 32 bits a pixel, to save a 2001 card's memory. The port always uses 32, which looks the
  same or a little smoother (`notes/missing_logic.md` for the ground's, 004d586f).
- **Max and Min PTs per Second, PT Rate Tuning Threshold, Max CT Send Interval** and the two **CT Send
  Interval steps** (all read in 004c2536) bound how a host tunes its rate. The port's host does not
  tune yet: it always updates 20 times a second (`notes/missing_logic.md`).
- **UseCandidateWindow** (0065f6ad, 006609f6, 00661946) shows the window of an input method for typing
  Chinese, Japanese or Korean, which the port has none of. It is off unless the registry says so.

`FUN_0052a19a` and
`FUN_0052b80c` (the `Game Options` subkey) are ported as `crate::game_options` (2026-11-28): sixteen
values, all DWORDs but the map type's name. Names and the loader's defaults: `Map Size` 1 (`+0x3e0`),
`Map Type` "Continental" (`+0x3ac`, a string), `Starting Resources` 5 (`+0x3f0`), `Starting Epoch` 0
(`+0x3e4`), `Ending Epoch` 13 (`+0x3e8`), `Game Unit Limit` 500 (`+0x3f4`), `Wonders For Victory` 3
(`+0x3f8`), `Game Variant` 2 (`+0x3ec`), `Difficulty Level` 1 (`+0x3fc`), `Game Speed` 1 (`+0x3d8`),
`Record Game` 0 (`+0x409`), `Reveal Map` 0 (`+0x407`), `Allow Custom Civs` 1 (`+0x40a`), `Lock Teams` 0
(`+0x405`), `Lock Speed` 0 (`+0x406`), `Cheat Codes` 1 (`+0x408`); a flag reads true when stored 1. The
port keeps them in `game/game_options.txt`, loads them as the lobby opens and saves them as Start is
pressed; the setup screen's option boxes hold the flags (`lobby_messages::Check`, `notes/interface.md` 8).

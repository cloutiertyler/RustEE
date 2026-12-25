# Movies

The original plays Bink movies (`.bik`, RAD Game Tools) in two places: the logos and intro at
start, and a scenario's briefing movie. The install has three, all in `Data/Movies`:
`Sierra.bik` (270 frames at 30 a second), `SSSI.bik` (240 at 30) and `Empire Earth.bik` (1,471
at 15, the intro), each 640 by 480, revision `i`, with one stereo 44,100 Hz audio track coded
with the real FFT variant. No campaign in the install names a briefing movie that exists: all 37 scenarios carry one `<Campaign>N_Introduction` name, in the sound slot as Waterloo's (its movie slot is `<NONE>`), and the install's `Movies` folder holds only the three intro movies. The port decodes
them with `crates/bink` and plays them in the app (section 3).

## 1. How the original plays a movie

**The player [sure].** Both display plug-ins (`DX7HRDisplay.dll`, `DX7HRTnLDisplay.dll`) hold
`DX7Movie`, the engine's `GEMovie`. Its constructor (`DX7Movie::DX7Movie` 100023f5, or 10002470
with a rectangle) builds the path, then `DX7Movie::Initialize` (10002616) starts a thread on
`DX7Movie::PlayBink` (10002835). That thread hands the game's DirectSound object to the library
(`BinkSetSoundSystem(BinkOpenDirectSound, ...)`, once per sound object), opens the file
(`BinkOpen(path, 0)`), makes a texture of the movie's size (`DX7Movie::CreateFrameBuffer`
10002553: the movie's width and height from the `BINK` header's first two words; without a
rectangle the destination is the whole screen, from the display's width and height), then
loops until stopped: waits while `BinkWait` says it is early (a 1 ms sleep each time), decodes
(`BinkDoFrame`), locks the texture and copies the frame into it in the surface's own pixel
format (`BinkCopyToBuffer` with `BinkDDSurfaceType`), and moves on (`BinkNextFrame`). The
library plays the sound itself, in step with the frames. Unless the movie loops, reaching the
last frame (`BINK +0xc`, the current frame, equal to `+0x8`, the frame count) stops it.
`DX7Movie::RenderFrame` (10002747) draws the texture stretched over the destination each
display frame and returns 7 once the movie has stopped; `DX7Movie::Stop` (10002a32) stops it.
So the movie keeps its own clock (the file's frame rate) whatever the display's rate.

**At start [sure].** `PlayIntroMovies_00538867`, called from WinMain after the engine
starts and before the command line is read, switches the display to 640 by 480, lists
`Movies\Sierra.bik`, `Movies\SSSI.bik` and `Movies\Empire Earth.bik`, and plays each in turn
over a 640 by 480 rectangle, polling input every pass: Escape (DirectInput key 1), Space (key
0x39) or the mouse's button 3 entry ends the movie at once and goes to the next. It then
restores 1024 by 768 and the earlier thread priority. Each movie is skipped alone; there is no
"skip all".

**The briefing [sure].** The scenario intro form's Movie button (`notes/interface.md`, "The
Movie button") shows when `Movies\` + the story's text 3 + `.bik` opens
(`OpenMovieFile_005d6a51`); its press (`EEUIESIEMovie::ProcessEvent` 005d717b) plays the movie
(`EEUserInterface::PostPlayMovie` 00661d17, message 0x41c) with the form's group disabled,
then the briefing sound and the Briefing page. The message's handler (`FUN_00660c45`) asks the
graphics thread to play it (`RTSGraphics::PostPlayVideo_0051042b`, message 0x40c), whose
handler (`RTSGraphics::HandleMessage` 0050ff22) makes a full-screen movie through the display,
keeps two volumes (the sound manager's `+0x6c` and the music's, slot 0xbc) and sets both to 0
while it plays; `RTSGraphics::PostStopVideo_00510510` (0x40d) stops it and restores them. The
port does the same (`speaker::Speaker::quiet_for_movie`, `restore_after_movie`, and the music's
volume beside them).

**Nowhere else [sure].** The UI's movie control (`control_type` 29, `UIControlsTable::CreateMovie`
1006963f, which opens its `normal_texture_file` as the movie) appears in no record of the
user's `dbuicontrols.dat`, and nothing else posts `EEUserInterface::PostPlayMovie` (00661d17)
or makes a `GEMovie`: the campaigns' movies are the briefings' movies.

## 2. The format, as `crates/bink` reads it

The container and the codecs' outline are public (the MultimediaWiki's Bink pages); the details
were worked out against the files, and an installed decoder (FFmpeg 8.1) served only as an
oracle for the output. The constant tables are binkw32.dll's own (`bink::tables`, each with its
address, checked against the user's copy by a test).

- **Container.** A 44-byte header, three groups of audio track fields, an index of frame offsets
  (bit 0 a key frame), then frames: each track's packet behind a 4-byte length, then video
  (`bink` crate root).
- **Video** (`bink::video`, `bink::video::blocks`). Revision `i` skips a 32-bit word, then codes
  luma, then (from revision `h`) red difference, then blue, each in 8 by 8 blocks drawing on nine
  bundles of Huffman-coded values refilled a block row at a time. The library's dequantizer
  tables are in pixel order (the coefficients are coded in scan order). Additions of a residue
  or an inter block's transform wrap at 256 rather than clamp; the oracle shows the wrap where
  a sum leaves the byte.
- **Audio** (`bink::audio`). The real FFT variant: stereo coded as one interleaved signal at
  twice the rate in windows of 4,096, a sixteenth overlapped and cross-faded linearly, 25
  critical bands each with a quantizer from an exponential table, coefficients in runs of 8 at
  one width.

**Checked [sure].** Every frame of the three movies matches the oracle's planes exactly (1,981
frames, `crates/bink/tests/movies.rs`); the audio has the oracle's sample count and differs by
at most one step (99.9% of samples equal; the rest are the rounding of float to 16 bits).
`cargo movie FILE --hashes` prints the per-frame checksums the oracle's `-f framehash -hash
adler32 -pix_fmt yuv420p` prints.

**Colour [sure], read from `binkw32.dll`.** The game copies each frame with
`BinkCopyToBuffer` (30004b80) after `BinkDDSurfaceType` (300036d0) has looked at the movie
surface's pixel format: a 32-bit surface with no alpha mask and red in the high byte is type 3,
which calls `YUV_blit_32bpp` (3000dc00), 24-bit types 1 and 2, 32-bit with alpha 5 and 6, and the
16-bit formats 7 to 12. The port is 32-bit. The blitter builds its tables once in `YUV_init`
(3000bf20; the same loop for every type) and works two rows and four pixels at a time through
function pointers it picks by CPU (the MMX routines at 300204d0 and 30020720, the scalar
`3000d140`/`3000d210` for the up to three edge pixels of an unaligned row; a timer, `rdtsc`,
adapts only how many head pixels the scalar routine takes). The arithmetic of the MMX path, which
every aligned frame takes (the surface's rows are 4-byte aligned, 640 pixels wide):

- luma: `(max(y - 16, 0) * 4 * 0x4a85) >> 16` (`psubusw 16`, `psllw 2`, `pmulhw 0x4a85`), which
  is `floor((y - 16) * 1.1644)`: studio white 235 gives 254, and luma is not limited to 235;
- each difference through a table of 15-bit fixed-point products rounded toward zero (`cdq; and
  edx, 0x7fff; add; sar 15`): red from V `(v - 128) * 52299`, blue from U `(u - 128) * 66101`,
  green from U `(128 - u) * 12837 - 1024` plus from V `(128 - v) * 26639 + 1024` (1.596, 2.018,
  0.391 and 0.813: BT.601 with the chroma's 255/224 scale), the tables' accumulators exactly as
  the loop steps them;
- each channel `clamp(luma + terms, 0, 255)` (`paddsw`/`psubusw` with 0x7f00 saturate to the
  byte), the chroma sample shared by the two-by-two square of pixels, no smoothing.

`bink::color` is this. Checked against an emulation (Unicorn) of the library's own MMX routine
over every luma, U and V (33,554,432 pixels, no difference). The scalar edge routine differs
only in limiting luma to 219 over 16 and in a table read below the clamp table when luma is
under 2 with U 0 (it reads the red table, giving a wrong blue); the port has the MMX arithmetic
throughout. The earlier 8-bit-matrix BT.601 differed on three quarters of random pixels, by up to 19 on a channel.

**Stretching [sure for the filter, likely for the rounding].** `DX7Movie::RenderFrame`
(10002747) calls the movie surface's `CopyTo` (`DX7Surface::CopyTo` 1000e13b) onto the
renderer's target with the source rectangle (0, 0, width, height) and, with no rectangle given,
the destination the whole screen (the rasterizer's width and height): one
`IDirectDrawSurface7::Blt` with only `DDBLT_DONOTWAIT` (0x08000000) set and no arithmetic-stretch
or filter flag (the retry loop sleeps while the answer is `DDERR_WASSTILLDRAWING`). DirectDraw
stretches such a blit by replicating source pixels, so the port's nearest-texel stretch is the
original's filter. Nothing keeps the movie's 4:3 shape: it fills the screen (1024 by 768 for
the intro at 640 by 480, 4:3 too), so on a wider frame it is stretched, as the port does.
The original's destination rounding (the driver's) is not read; the port picks the texel
`x * width / frame width`.

## 3. In the port

`crates/app/src/movies.rs` plays a movie (`Playing`): the file read whole, its sound decoded
whole and queued a tenth of a second ahead on an output of its own, its frames decoded as its
clock comes due (the wall clock from the first frame shown; at most 8 frames caught up a display
frame), each picture converted (`bink::color`, the library's own arithmetic) and stretched over the
frame with the nearest texel (with a GPU, as a frame-sized snapshot image), as the original's
Blt does (section 2).

- **The intro** (`Intro`): when the menus open, the install's `Sierra.bik`, `SSSI.bik` and
  `Empire Earth.bik` play in that order before the main menu shows and its music starts, each
  ended by Escape, Space or a mouse button. Headless runs (captures, benchmarks) and
  `--no-intro` (the port's own flag) start at the menus; a run straight into a scenario has no
  menus and no intro.
- **The briefing's movie** (`main::play_briefing`, `main::held_back`, `main::top`): the Movie
  button plays `Movies\` + text 3 + `.bik` over the whole frame, the form taking no input, then
  the sound (`main::briefing_sound`). No scenario in the install names a movie, so this path is
  checked only with the intro's files.

## 4. Where else a movie could be named

Checked (cinematics2): the media effects have four kinds (play a sound, change a scenario text,
a message, an on-screen text; `notes/triggers.md` 4.4), none a movie. `RTSGraphics::PostPlayVideo`
(0051042b) has one caller, `EEUserInterface::PostPlayMovie` (00661d17), which only the briefing's
Movie button posts; nothing at a campaign's end does. The briefing's movie is therefore the only
campaign movie there is, and in this install it never opens.

## 5. Checks by eye

What the code cannot settle is left to a person watching the port and the original (NeoEE or
base 1.13) side by side, at the same resolution. Each says what to look for and what it would
overturn.

1. **The intro's pace and sound.** Start both with nothing skipped and watch `Empire Earth.bik`
   (15 frames a second): picture and sound should stay together to the end in both. A port that
   drifts against its sound points at `movies::Playing`'s clock.
2. **The colours and the stretch.** Pause both on the same frame of `SSSI.bik` (a frame with
   flat colour and a sharp edge) and compare: the colours should match (`bink::color` is the
   library's arithmetic, checked by emulation), and the edges should be blocky in both (a
   DirectDraw blit with no filter). Smoothing in the original would mean the driver filtered.
3. **Skipping.** Escape, Space and a mouse button each end only the movie playing; the next
   starts. A key that skips every movie in one of them is a difference.
4. **Waterloo's opening cinematic** (`notes/triggers.md` 4.5). Start the battle of Waterloo
   and watch the opening: the band closes over 3 s, the camera follows the same path through
   the same keys at the same pace (the cinematic's speed 1.1), the subtitles come at the same
   moments, and Escape ends it with the band opening over 3 s and the pointer in the middle of
   the screen. F3 pauses it; F9 saves the picture with the band.
5. **A briefing's movie.** No scenario in the install names one; a scenario of one's own whose
   story text 3 names `Sierra` shows the Movie button, which should play `Sierra.bik` over the
   whole screen with the game's sounds and music silent, then the briefing's sound.

# The interface

How the original lays out and draws its menus and in-game panels, read from the engine's `UI*`
classes in `Low-Level Engine.dll`. Tags as elsewhere: **[sure]** read from the code and checked
against the user's data, **[likely]** read but not checked, **[guess]** not read.

## 1. The databases

The interface is data. `dbuiforms` holds forms (a screen, a dialog, a panel): a name, music, a
designed size in pixels, four edge offsets with their kinds, and flags for tabbing, tool tips
and exclusive coordinates. `dbuicontrols` holds the controls of every form: buttons, labels,
lists and the rest (`control_type`), each with its form, its group, four edges, three textures
(normal, pressed, focused) with their source rectangles, sounds, colours, opacities, a font and
a range of the string table. `dbuiback` holds backgrounds drawn behind a form's controls: a
texture and its source rectangle, a colour and opacity, a draw priority, and four edges.
`dbuifonts` names the fonts (face from the string table, height, weight, style). `dbuihotkey`,
`dbuiformevents` and `dbuicontrolevents` tie keys and events to them. The schemas are in
`schemas/`. 38 of the 40 forms have a designed size (800 × 600, 1024 × 768 or 1600 × 1200).

## 2. Layout [sure]

Every form, control and background places itself inside a parent rectangle the same way
(`UILayoutUtility`; `CalculateRectangle` 10076012, `GetHorizontalPoint` 10076099,
`GetVerticalPoint` 10076127). Left and top are the near edges, right and bottom the far ones,
and y grows downward. Each edge has an offset and a kind:

| Kind | The edge lands at |
| --- | --- |
| 0 | the parent's near edge plus the offset, in pixels |
| 1 | the parent's centre plus the offset |
| 2 | the parent's centre minus the offset |
| 3 | the parent's far edge minus the offset |
| 4 | the parent's near edge plus the offset times the parent's extent (a fraction) |
| 5 | this rectangle's own near edge plus the offset (a width or a height) |

Any other kind places the edge at 0. Kind 5 on a near edge would make the lookup call itself
forever; the data never does it, and the port places such an edge at 0. The centre is half the
extent (the constant at 100947d0 is 0.5). The four points are then rounded as
`GERectangle::RoundToNearest` (10003d96) rounds: the floor of the value plus a half, so halves
round up. With exclusive coordinates, 1 (the constant at 10094508) comes off the right and the
bottom. A form without them is laid out in a parent one pixel smaller (the screen's extent less
1 as the parent's far edges, `CalculateRectangle`'s callers in `UIControlsTable`), so either
way a rectangle's far edges name its last pixels, and the engine draws through them:
`DrawTiledBackground` (1007d00f) spaces tiles a tile's extent plus one pixel apart, so each
reaches the pixel before the next. The port draws and hit-tests half-open pixel rectangles, so
it puts the pixel back on the far edges of both kinds (`Layout::pixels`); leaving it off
showed the scene through one-pixel lines between the in-game form's panels. Until 2026-12-20 the
port laid a form that is not exclusive (all but 11 and 23) out on the whole screen, which put some
of its controls and centred captions a pixel right or down; hinted text showed it.

Full-screen forms use kind 0 with offset 0 on the near edges and kind 3 with offset 0 on the far
ones; dialogs use fractions (kind 4), such as 0.25 to 0.75 across. Placing every form on a
screen of its designed size and every control inside its form, 1,362 of 1,368 controls fall
inside their form, 5 overhang it and one has no area (`crates/view/tests/users_interface.rs`).
The port is `view::layout`.

**Other aspects [sure for the data].** Every one of the in-game form's 198 controls and 23
backgrounds places all four edges by fractions (kind 4), so at any display mode the panels span
the screen at the same heights: a widescreen mode stretches the top bar, the resource bar and the
bottom panels across, and widens the minimap's rectangle, whose viewport keeps the map's shape
(`EEUIMiniMap::DrawPolygons` 0065e5a6) **[likely]**. The port lays its frames out the same way at
whatever size the window gives (`notes/platform.md` 6; `crates/app/src/hud.rs`,
`the_in_game_form_lays_out_at_every_aspect`).

A form's backgrounds and controls are laid out against the screen, not against the form: the
chat form's background has the chat form's own offsets (0.633 to 0.726 down the screen, 0.23
to 0.77 across), and diplomacy's nearly so, which would shrink them to slivers inside the form
**[likely: from the data; the engine's placement of children is not read]**. For full-screen
forms such as the in-game panel the two agree. The frames' scale is the screen's width over 1024
across and its height over 768 down, each by itself (`EEUIBGenericBackground::Open`, 0063efec).
The options form's
"full" parchment has full-screen offsets, but `UIBFull::DrawBackground` (10063fc0) intersects
its rectangle with the one it is asked to draw, which is the form's, so it shows only inside
the dialog and the game stays visible around it **[likely: the caller's rectangle, the form's
dirty rectangles in `UIForm::DrawPolygons` 10070eeb, is not traced to its source; the
original's screenshot agrees]**. It is the only background in the data that reaches outside a
dialog form; the in-game save, load and game settings screens (forms 3, 4, 5) are full-screen
forms, so their parchment fills the screen in the original too.

## 3. Backgrounds

`UIManager::CreateBackgrounds` (77cd6) builds one background per `dbuiback` record on its form,
by `background_type` **[sure]**:

| Type | Class | Fills its rectangle with its texture region |
| --- | --- | --- |
| 0 | `UIBitmapBackground` | once, scaled to fit **[likely: the draw routine is inherited and not read]** |
| 1 | `UITiledBackground` | tiled |
| 2 | `UIBFull` | in `column_count × row_count` pieces |
| 3 | `UILRTiledBackground` | tiled left to right |
| 4 | `UITBTiledBackground` | tiled top to bottom |
| 5 | `UIStretchedTiledBackground` | in `tile_count_x × tile_count_y` tiles |
| other | the game's own (`UIManager` virtual `+0x14`) | drawn by the game: 101 marks the minimap's and similar regions |

Opacity is not passed to any of them; many plainly visible pieces store 0.

A stretched tiled background (`DrawBackground` 1007b749, `DrawTiledBackground` 1007d00f)
divides its rectangle's width by `tile_count_x` (record `+0xd8`, a float) for a tile's width,
and its height by `tile_count_y` (`+0xdc`) for a tile's height **[sure]**. Tile `c` starts
`c × (tile width + 1)` from the left, its corners rounded as rectangles are, and every tile gets
the whole texture region, clipped to the background's rectangle, so a fractional last tile is
cut rather than squeezed. The counts are the designed size over the region's size: the top
bar's 12.7 is 1,600 pixels over a 126-texel region, so tiles keep their texels' size at the
designed resolution.

The in-game form is form 11 ("Scott Main Game Form", designed at 1600 × 1200): 30 backgrounds,
16 bitmaps, 7 stretched tiled and 7 of the game's own; 18 of the bitmaps and tiles are visible
at the start. The port draws those 18 over the live view (`view::interface`,
`crates/app/src/hud.rs`), lower draw priorities first **[guess]**.

**The in-game form's art follows the epoch [sure].** The records name only the Stone Age's
pair (`ingamebackground_01a`, `_01b`); `FUN_0064df36` gives backgrounds 100 and 103 to 106 the
local player's interface graphic's second texture (graphic `+0x21c`) and 107 to 124 its first
(`+0x20c`), keeping each record's region. Tech effect kinds 12 to 14 set that graphic
(`TechEffectSetTreeGraphic_005ba383`); five epochs' events carry one (dbgraphics 365, 366, 490,
634, 637: pairs `_01` to `_05`), so Waterloo's Industrial Age shows the Renaissance's riveted
metal. A record whose far texture edge lies before its near one (the right-hand bookends, the
minimap's edges: `texture_left` 185, `texture_right` 58) is the region read backward, a mirror.
The tree starts with no graphic (`+0x4f4` −1), and `FUN_0064df36` would fault on one, but no
player is ever without: every start replays the epochs' events up to its own, and the first
epoch's sets 365 (tests over random maps, the campaigns' scenarios and the user's saves).
The port: `crate::skin`, `Hud::skinned`, and mirrored regions sampled backward by `blit`.

**The status box and the message box [sure for the controls].** The status box's texts are the
form's hidden controls "SRMSB: Civ Name" (330), "Civ Unit Name" (272), "Left Status" (269) and
"Portrait" (271); its stat icons are 80-texel cells of `unit improvements_01`, the heart a
cell of `_02` (`EEUIFMGStatusBox`, 006548.. and 00655b..). Scenario messages show in the
scrolling label "SRMDialogMessage" (832, `form_index` 211: 0.3125 to 0.688 across, 0.033 to
0.201 down, border 3, black at 0.65, Tahoma 14 white) with "SRMDialog Portrait" (892) to its
left holding the speaker's class's button icon (`FUN_0064e711`); `UITLScrolling::ScrollText`
waits half the shown lines' share of the time, then scrolls half a line a second. The port:
`Hud::draw_unit_info`, `Hud::draw_dialog`, `stage::scrolled_by`.

**The chat lines [sure unless marked].** The main game form shows chat and game messages in six
controls, "SRMChat Line 2" to "7" (`dbuicontrols` 430..435, type 1010 `EEUICChatLine`, built by
`FUN_00640c0b`): full width to 0.925 across, from 0.0575 down in steps of 0.0283, Tahoma 14 white,
background black at 0.45. An entry (`EEUserInterface::AddChatLogEntry` 00661e91) has a colour, a
speaker's name, a text and a duration. A player's chat (`EEMInGameChat::Execute` 004b78c7) is the
player's name in the player's colour and the audience ("(All)", "(Allies)", "(Enemies)",
"(Custom)", `Language.dll` 0x1c03..0x1c06) and the words, for `dbworld` row 25's integer (6500 ms);
a game message (`AddChatLogEntry_00661f79`) is white, without a name, for three times that.
`EEUIFMainGame::DisplayChatLine` (0064dd8d) puts a line below the lowest one showing (the top when
none shows); when the bottom slot shows a line, the lines under the lowest empty slot move up into
it (or all do, losing the top), and the new line takes the bottom. `EEUICChatLine::Display`
(006410d8) cuts the text where it fits (`UIGetStringCutOffIndex`) and the rest, less a leading
space, becomes a line of its own with no name, for the same time. A line draws its name in the
font's bold (the font asked with bit 0 of its weight set), its words 5 pixels after it
(00833d50), and a backing from its left to the end of the words (`CopyData` 00640ef1), while more
than a millisecond of its time is left (`DrawTextA` 0064120f). While a scenario message shows,
`ShowMessage_0064e711` moves the lines down by the message label's height plus 5, rounded
(`SetChatTop` 0064fb04). The port: `crate::chat_log` (the slots, from the entries each frame),
`Hud::draw_chat_log`, `Session::announce` and `Session::hear`; the duration is read from
`dbworld` row 25 as the game starts (`Session::chat_milliseconds`, 6500 in the user's data and
the fallback without the table; test `chat_log::tests::the_chat_time_is_the_databases`); the person's own line shows as it is sent (the original's comes back
as its chat message). Whom a line reaches is the original's (`lockstep::original_chat`): the
chat form's radio buttons (`dbuicontrols` 415 allies, 416 all, 417 enemies, 418 custom; form
indexes 2 to 5, which `EEUIECEOpenChat::ProcessEvent` 005c2496 checks from the player's
`+0x9e0`) choose the person's chat type, which goes to the other peers as the port's chat
audience message (`wire::KIND_CHAT_TYPE`, the original's 0xa1 and 0xa2 in one); each peer keeps
every player's audience (`won::peer::Peer::listen`) and shows a line only when
`Channels::hears` lets it, after the channel's string (`Language.dll` 0x1c06, 0x1c03, 0x1c04,
0x1c05) or, for a speaker who is out, 0x1c22, which the original reads into the same string after
the channel's **[likely: so it replaces it]** (`Session::chat_prefix`). The custom recipients
are the diplomacy form's chat boxes (`D Custom Chat Checkbox N`, rows 2 to 16, the row's first
control): ticked from the person's flags, toggled by a click and held until OK, which, as
`EEUIEDSOKButton::ProcessEvent` (005c5995) sends an `EEMSelectCustomPlayerForChat` for each box
that differs from `+0xb2c + index`, makes them the person's recipients
(`Session::choose_recipients`) and tells the others in the chat audience message with the chat
type (`won::peer::Peer::choose_audience`). The form's opening (`EEUIECEOpenChat::ProcessEvent`
005c2496) for a player who is out (`EEPlayer+0x467`, the port's `defeated`) checks "All" (the
control at form index 3) and calls slot `0x68` with 0 on all four radio buttons, which hides
them (the same slot hides the options form's Resign and the setup screen's ready boxes); the
port's `Widgets::set_hidden`, `Session::person_out`, test `widgets::tests::hidden_radio_buttons_
do_not_show`. Capture:
`game/compare/port-chat-log.bmp`.

The minimap has no background of its own: four of the game's regions frame it (`dbuiback` 101,
143, 144 and 145: left, top, right and bottom bars), and the port draws the minimap in the
space between their inner edges, one pixel per tile scaled to fit **[likely: the game's drawing
of it is not read]**. A click on any background, region or the minimap is the interface's and
never reaches the world; a left click on the minimap moves the camera to that point.

## 4. Text

The game ships no fonts. `dbuifonts` names each font by a face-name string id (in the language
DLL's string table), a height in pixels, and bold, italic, underline and shadow flags; the
engine asks Windows for the face by name **[likely: the font creation is not read]**. The
string table is read (`db::strings`): face 1 is Arial, 2 Times New Roman, 4 Tahoma, so the
resource bar's font 25 is 10-pixel Tahoma. The port reads TrueType files itself (`view::font`, written from
the published format): the table directory, `head`, `maxp`, `hhea`, `hmtx`, `cmap` format 4,
`loca` and `glyf` (simple glyphs and one level of composites), with outlines flattened into
lines and filled by exact area coverage where text is not a whole size, and hinted and filled as
Windows does where it is (4.3). On macOS it draws with the system's Arial
(`crates/view/tests/system_font.rs`).

The unit information panel: four of the in-game form's backgrounds are hidden at the start
("SRM Unit Info Translucent BG", "Top Edge", and the two right-edge bookends: 100, 111, 112,
113), and "SRM No-Unit-Info Background" (124) fills their place. The status box shows the four
while it shows a unit and hides them while it shows none, and shows 124 either way
(`EEUIFMGStatusBox_cpp_006549c1`'s end, and `EEUIFMGStatusBox::HideBackgrounds` 006557a2 when
the form opens; both skip it during a cinematic, `DAT_00918ea0`) **[sure]**. 124 has the same
draw priority as 100 (1) and a later record, so it draws under the panel: `UIForm::AddBackground`
(1006f976) puts a background before the first whose priority is not lower, so of equals the later
record goes first and lies lowest (`Hud::add_backgrounds`; the port had it the other way round,
which drew the resource bar's strip over the box's foot: the original's 1024 × 768 picture of a
Long Sword, 2026-12-20). The port keeps 124 always shown (`hud::shown_of`). A gate's name in the box is followed by "(Locked)" or
"(Unlocked)" (0x7c7c, 0x7c7d, by the lock `+0x33c`), with no space (`panel::lock_caption`). The box's contents are the
status box's (`EEUIFMGStatusBox_cpp_006549c1`; `notes/command_panel.md` 8): the port draws the
civilization, the unit's name, its portrait, the bars and the stats' buttons there
(`Hud::draw_unit_info`, `Hud::draw_status_bar`, `Hud::draw_upgrades`), a bar's pieces where
`EEUIFMGStatusBar`'s constructor (006526e7) puts them (`hud::bar_pieces`).

**Compared again (2026-11-28, screens 9)** against `original-hud-industrial.png`, scaled to
1024 × 768, beside the port's Waterloo captures: the minimap's frame (the pillar at its left,
the top bar, the foot) agrees in place and art. The command buttons did not: the original shows
the round Action buttons over the world with only their ring, where the port had laid every
button on a dark square with a drawn bevel; they now draw as the status button does
(`notes/command_panel.md` 4). The chat lines and the scenario messages' box have no counterpart
in the screenshot, so are not compared.

**The bar's two labels are one size [sure]** (screens 10). `EEUIFMGStatusBar`'s constructor
(006526e7, read in full from the disassembly) makes the bar (`+0x13c`, a `UIStatusBar`) between
0.46 `h` below the top and above the bottom (the constant at 00834c18; 0.43 at 00834c1c for the
vertical kind), then the value's label (`+0x134`, 00652a68) from 2 (00825784) below the bar's
bottom to `b` above the control's, and the bonus's (`+0x138`, 00652b95) from `b + 2` below the
top to the bar's top; each label's font is `CreateClosestFont(1, _ftol(its height))`. The two
heights are equal (0.46 `h` − `b` − 2), so "+ bonus" and "now/most" are one size. Measured on the
original's Industrial Age screenshot at 1024 × 768: "+ 0" and "655/655" are both 9 pixels tall,
as the port's "+ 0" and "100/100" are (`game/compare/ui-screens/port-waterloo-panel-s10.bmp`);
the earlier "smaller" came from NeoEE's screenshot and from a port capture made before the labels
took their rooms. `UpdateUpgradeButtonText_00655e96` writes `"%d/%d"` (008b706c) into `+0x134`
and `"+ %d"` (008b7414) into `+0x138`.

**The status box against two pictures (2026-12-20, ui2).** The constructor works from the
control's rectangle as the engine keeps it, its far edges the last pixel's, and takes the labels'
heights before rounding: the bar is 4 rows at 1024 × 768 and 3 at 800 × 600, the labels Arial 12
and 9 (the port had 3 and 2 rows, 13 and 10). "SRMUpgrade Text N" are text labels with
`scale_font`, sized as 4.1 says, where the port drew every one at 12 pixels. A button's border
has an opacity (`UIControl` `+0x90`, `DrawBorder` 100673c9): `ApplyDimmed_00640aa3` gives it three
times the background's 0.15, so 0.45, and the background leaves the last row and column bare
(measured). Compared with a battleship's box at 1024 × 768 and a hero's at 800 × 600; whether the
dark lines of the border show at all is not settled by the picture.

**The civilization's name [sure]** (screens 10). The status box writes the owner's
`player+0x488` into "Civ Name" (00654b5c). That is the name (`+0x20`) of the player's
`EECivilization` at `player+0x468` (`LoadCivilization_00521b50` is called with `ecx = player +
0x468` at 005579fa and stores the name at `+0x20`, 00521c20). Waterloo's player records leave it
empty for every player but the French two; the original still shows "British" because a campaign
game renames the person's civilization: the briefing's Start (`EEUIESIEStart::ProcessEvent`
005d77db, with the manager's `+0xa3`) copies the campaign form manager's strings into the lobby's
options (`+0x3bc` from its `+0xf0`, which the campaign screen fills from the archive's
`RequiredCivName`, `+0x9c` of the campaign `OpenCampaignArchive_00672f9f` reads, 005c37d1; `+0x3fc`
the campaign's checksum, `UpdateChecksum` 00675d8d), and `EEWorld::SetUpGame` (0052f0e4) hands
`+0x3bc` to `EECivilization::SetName_00521eb4` on the local player (`world+0x74 + 4 ×
world+0xb84`) when `EEGameOptions::GetCampaignMapName` finds the strings set, after
`LoadCampaignCivilization_00675f8a` applied the carried file. So a scenario played on its own
shows its record's name (empty in Waterloo); a campaign game shows the campaign's
(`campaign_progress::Game::civilization_name`, `main::name_civilization`; test
`a_campaign_game_names_the_persons_civilization`). `EELoadCivilization` (00668553) and
`EEMCivUpgradesPurchased` (004b53f9) also name it. A saved
campaign game keeps the name in its player record (the civilization's name, written twice:
`scenario::players_fields` field 17), so an original save loads with it (`Sim::player_labels`
reads the record). The port's own save (`game::save`) holds no text, so the app wraps it
(`saved_labels::wrap`, magic `EELB`, every slot's two names, then the save): the load screen
puts the saved names back, and a file without the wrapper loads as before **[port]**; test
`saved_labels::tests::labels_ride_in_front_of_a_save`.

**The wonder countdowns [sure unless marked].** With victory allowed (the game's `+0xb96`,
`DAT_00918e94`'s third byte), the main game form's update (`FUN_0064fd4e`) asks
`GetWonderVictoryLeader_0052c3f9` of each of the world's teams (`+0x9b4`, 0x18 bytes each) in
order; each team holding the wonders needed gives its leader (the player of the N-th earliest of
the members' first N wonders, sorted by time then player) and the seconds left of the half hour.
The entries are sorted by the seconds left (`std::sort` on a key at `+8`, its insertion sort for
so few: ties keep the teams' order), and the first five fill "SRMCountdown Clock 01" to 05 (253 to
257, form indexes 14 to 18), each shown in the leader's colour (`+0x438`) with 0x7a32 "Time left
until %s wins a Wonder victory: %d " of the leader's name (`+0x28`) and the seconds; the rest of
the five are hidden; clocks 06 and 07 are never shown. The port: `game::victory::World::
wonder_countdowns`, `Hud::draw_countdowns` (the names from the scenario's labels). Test
`victory::tests::the_countdown_names_the_team_leader`.

**The in-game form's labels, compared (2026-11-28).** The title (264), the status box's names
(330 "Civ Name", 272 "Civ Unit Name"), the resource bar's numbers (239..243, 263) and the
win/lose label (246) are text labels (types 15 and 20) with `scale_font`, which the status box
and the form fill with `SetText` (`EEUIFMGStatusBox_cpp_006549c1`), so 4.1's rectangle rule
sizes them and 4.2 places their line: at 1024 × 768 the title is 17 pixels, the civilization
15, the unit's name 13 and the numbers 14 (corrected 2026-12-20 against four pictures of the
original in Tahoma at that size; `original-hud-industrial.png` was taken where Windows had put
another font in Tahoma's place, so it measures nothing of the text). The port had drawn them at their font records' sizes
(12, 18, 10) and placed by eye; against the original's Industrial Age screenshot
(`game/compare/original-hud-industrial.png`, a 1024 × 768 game shown at 2000 wide) the title
and the unit's name were too small and too large, and the numbers too small. They now follow
the records (`Hud::status_text`, `Hud::draw_labels`, `Hud::draw_coded`); the population
number is centred, its record's alignment 1, where the port had put it flush right. The status
bars' "+ bonus" and "now/most" are the bar's own labels (`EEUIFMGStatusBar`'s constructor
006526e7, read from the disassembly at 00652969..00652977): white, flush right, in
`UIFontTable::CreateClosestFont(1, _ftol(height))`, the label's height as points in Arial
(the first argument is a font record: `dbuifonts` 1), not the record's Tahoma 24 (`Hud::status_text`). The
captures: `game/compare/ui-screens/port-hud-industrial-before.png` and `-after.png`. NeoEE's
own screenshot (`original-waterloo-overview.png`, 1280 × 720) draws these smaller; it is not
the base game's arithmetic, so it is not the reference.

### 4.1 Text sizes and the comparison with the original's screens

**Sizes [sure].** `UIControlsTable::SetupFont` (10069eea) gives a control its font. Without the
record's `scale_font` it takes the font record as it is (`UIFontTable::GetFont`), whose height
`GEFont`'s constructor (1002711c) passes to `CreateFontA` negated: an em height in pixels, the
same on every screen. With `scale_font`, combo boxes (3, 4), edit boxes 5 and 7, lists (9, 10),
the multi-line label (16), labels 21 and 22 and types 25 and 26 take the record's height times
the window's height over the form's designed height (`+0x188`); every other kind, buttons and
plain labels among them, takes its own rectangle's height less twice its border. Both are
rounded down and handed to `UIFontTable::CreateClosestFont` (1006f179), which treats them as
points: `size × 72 / LOGPIXELSY + 1`, so `size × 72 / 96 + 1` on the usual screen, again an em
height. The height the lists' kind scales is the made font's `tmHeight` (`GEFont` `+0x2c`), not
the record's em height (`font_size::Scaling::pixels`).

**A font's own widths and lines (2026-12-20).** Windows does not place small text by the outline's
scaled widths: a TrueType font carries the widths a hinted glyph has at each small size (`hdmx`)
and the line's height above and below the baseline (`VDMX`), and Windows uses them, which the
original's pictures show to the pixel: the title "Middle Ages" 102 pixels wide, the population
"35/150" from 782 to 817, a list's rows 17 apart at Tahoma 12. `view::font` reads both
(`Font::advances`, `Font::width`, `Font::line`); a size without them has
the advances the glyphs' own programs leave (4.3).
Tahoma's `VDMX` group is measured over every glyph and not the Windows set (its first byte 0), and
the pictures have Tahoma's rounded line (14 pixels at 12), so only a group of the Windows set
counts **[likely: from the pictures, not from Windows' rule]**. The glyphs' shapes are
hinted, black and white or grey, as the original's (4.3). A list's row is the line and a pixel, its text inset
by the border, and its page is counted in the size the form is drawn at (`Hud::list_page`). An edit
box writes from its content's top left, types 7 and 8 wrapping, with a caret as tall as the line
(`UIEditBox::DrawTextA` 1006c5ae). So the in-game options form's buttons (type 1, border 2, `scale_font` set, font 27 at 14
pixels) draw at 18 pixels on an 800 × 600 screen and 23 at 1024 × 768, not at 14; the main menu's
gold buttons (type 28, no `scale_font`) draw font 35 at its 22 pixels on any screen
(`crate::font_size`; test `font_size::tests`).

**The capped buttons [sure].** `UIControlsTable::CreateButton` (10068776) makes type 28 with
the class `FUN_10079bfb` constructs, which keeps the three texture regions; its draw
(`FUN_10079d86`) lays its texture in three pieces: the columns left of the region (the left
cap) at one pixel a texel against the control's left edge, the columns right of it (the right
cap) against its right edge, and the region stretched between, all three over the region's rows
scaled to the control's height. The main menu's and single-player menu's gold buttons are
`eegenericbutton_gold`'s whole 256-texel button with the region 84 to 147, so they show their
rounded ends and arrow ornaments; the port had stretched only the region, a plain band with gold
lines. The engine's pieces use inclusive coordinates and overlap by a texel; the port's meet
(`view::interface::blit_capped`).

**Compared side by side (2026-11-27).** Two of the original's screens are on file as
screenshots: its main menu (`game/compare/original-main-menu.jpg`, 1024 × 768 shown in a
window, an Art of Conquest build's version label) and its in-game options form over a paused
Atomic Age game (`game/compare/original-pause-menu.png`, cropped at the bottom). Against them,
the port's forms at the same screen (`menus::tests::the_menu_forms_draw_for_comparison`,
`game/compare/ui-screens/port-form-<form>-<width>.bmp`; `hud::tests` for the options form, in
`game/options.bmp`):

- Main menu: the frame, the logo, the five buttons' places (left edge 0.305 of the width, the
  first button's middle at 0.344 of the height) and the captions' size (Single Player 0.135 of
  the width at 1024) agree. Fixed: the buttons' caps (above), and Single Player opening focused,
  its caption yellow while the pointer is elsewhere **[likely: from the screenshot]**. Left:
  the version label at the top left, which the screenshot's build draws.
- Options form: the dialog's rectangle (0.225 to 0.776 across, 0.086 to 0.518 down), the eight
  buttons' places, Resign hidden, Return to Game in yellow, "GAME PAUSED" at the top right
  agree. Fixed: the captions' size (above), 0.115 of the width before against the original's
  0.148, now 0.15.
- Setup screen (no screenshot; from the code): `FUN_005cc14a` hides every slot's ready box in a
  single-player game (control slot `0x68`, which also hides the options form's Resign, 5), which the port drew with the engine's caption
  string 1 ("Arial") down the left (`widgets::READY_BOXES`).

Not compared, for want of the original's screens: every other menu and dialog. Each is drawn
headless at 1024 × 768 (`menus::tests::the_other_forms_draw_for_comparison`: options, diplomacy,
chat, briefing, chat log, save, load, summary, setup, campaign and scenario screens, to
`game/compare/ui-screens/port-form-<form>-1024.bmp`), and the text in them now follows the
engine's code, read for this (4.2). Any screen a game can reach is drawn without a window by `empire-earth ... --input FILE
--capture FILE` (2026-12-20, `crate::input_script`): clicks, keys and text at given frames, and
the frames to write. There is no objectives form: the shipped forms (`dbuiforms`)
have none, and a scenario's objectives are part of its briefing text (section 5).

### 4.2 How the engine places a control's text **[sure unless marked]**

**Each control its own font.** `UIControlsTable::SetupFont` (10069eea) gives every control the
font its record's `font_index` names, so a check box, radio button, list, edit box, text area or
diplomacy row draws in its own face, size (`crate::font_size`) and colour, not the form's first
caption's (as the port had it). `UIFontTable::Create` sets style bit 1 for bold, 2 italic, 4
underline and 0x10 shadow, and `GEFont`'s constructor (1002711c) asks `CreateFontA` for weight
700 when bold; `+0x2c` keeps the font's `tmHeight`, the height of a line.

**Check boxes and radio buttons** (`UICheckBox::UICheckBox` 10065675, `SetText` 10065a59; the
engine's `GERectangle` is bottom, left, right, top). Without `scale_font`, the button's rectangle
is the control's, except that a control 20 pixels high or less gets 20 (19 past its top) and one
20 wide or less gets 20 across; the picture is centred down it (`+0xe0`, half the height less
both borders, less 10). The caption is a `UITextLabel` from 20 pixels (or, with `scale_font`, the
control's height) past the left border to the right border, between the borders down. A control
20 wide or less therefore has a label with no width, and since a label's text is clipped to it
(`UIForm::DrawClippedText`), its caption never shows: that is why the settings screen's graphics
quality radios, whose string 1 is the face name "Arial", show no text in the original
(`widgets::caption_place`). `UIForm::DrawClippedText` (10070ae6) hands the text and the label's
rectangle to the display's text drawing as its clip, so a character crossing the right edge is
cut at the pixel; the port does the same (`view::font::draw_text_clipped`, which keeps only the
cut glyph's columns left of the edge and draws nothing after it; `hud::shadowed_text_clipped`)
**[likely: that the display honours the rectangle by pixel is from its use as a clip]**.

**Text labels** (`UIControlsTable::CreateTextLabel` 10069c63, `UITextLabel` 1007b966, `CopyData`
1007c1af, `DrawTextA` 1007c4ec). Types 15, 20 and 24 are single-line, 16, 21 and 25 multi-line
(20 and 21 start empty); the record's `text_alignment` and `fit_rectangle_to_text` go to `+0x11c`
and `+0x120`. The text rectangle is the control's less its border and one more pixel on each
side. Across: alignment 0 from its left, 1 centred, anything else against its right; with the
fit flag, 3 pixels (half of 6) further in at the left or the right. A single line is centred
down: its cell, `tmHeight` high, centred on the rectangle's middle, the baseline the ascent below
the cell's top (`hud::centred_baseline`). A multi-line label holds the height less both borders
over `tmHeight` lines (at least one, `+0x110`) and stacks them `tmHeight` apart from the text
rectangle's top; it does not centre them down. Its text rectangle always ends 21 pixels short of the
right edge, the scroll bar's 20 and one (1007b966), whether the bar shows or not, so its lines wrap
there and a centred text stands ten pixels left of the middle (`hud::LABEL_BAR_ROOM`; the original's
briefing breaks its lines so). `ReadLine` (1007c7bc) counts the space after a word in the line's
width and keeps the text's blank lines and double spaces (`stage::wrap`); a word wider than the line
it cuts, which the port leaves whole **[port]**. The message box's label (`EEUIFError`, no border,
centred, multi-line) is one: its lines start one pixel inside its top. A single-line label with
the fit flag also takes its own rectangle from its text (`ComputeTextLabelRect` 1007bfb0,
`SetLocation` 1007cc12): 6 pixels wider than the text and one `tmHeight` high, centred down the
record; its left edge the record's (alignment 0), the record's middle less half the text (1), or
the record's right less the text (2, so it ends 6 pixels past the record). The label's background
and border fill that rectangle, and the text stands 3 pixels inside it (1 and 2: on alignment 2
less the border and a pixel more). The clock (797, black, sunken border), the "GAME PAUSED" and
win/lose label (246, black at 0.3) and the wonder countdowns (253 to 257, black at 0.7) are the
in-game form's; the port drew their text with nothing behind it until screens22
(`TextPlacing::fitted`). The clock's box was measured in `original-waterloo-overview.png` (NeoEE's,
1280 × 720): x 1007 to 1080 and y 3 to 15, the rule giving 1008 to 1082 and 3 to 16 for its text. The
port: `TextPlacing`,
`Hud::draw_text_area` (the briefing and the chat log), `Hud::draw_message_box`.

**Lists** (2026-12-20). A line is `tmHeight + 1` high (`UILBString`'s constructor 1000eea0),
stacked from the list's top inside its border, as many as fit whole (`CopyData` 1001457f); its
text starts at the line's top left (`DrawTextA` 100762c7), clipped to the line, so a Tahoma T loses the
pixel it reaches left of its place, and the selection fills the line but for its last row of
pixels (1.0 off its bottom, 0059cdfa and its like; `original-campaign-greeks.png` shows 33 of 34;
`view::controls::fill_line`), its outline only while the form tabs to the list. A list of type 9 or 10 takes its record's colours
(`CreateListBox` 10069522); the game's own type 1011 (`EECBUIListBox` 00665930: the Civilization
Builder's and the chooser's) keeps the engine's white selection, yellow outline and black text
(10014102), draws its record's background and border, and starts its text 2 pixels further in (its own
text, vtable slot 7, 00666186, which Ghidra made no function of; the 2.0 at 00825784). Its lines are sorted by their words
(`SortListBoxIfSortable_00666bc1`, `UIListBox::Sort` lle:10014dd9), headings with the bonuses under
them. The port: `Hud::list_look_of`, `Catalog::shown_codes`; against the original's pictures of the
builder and the chooser at 1024 × 768 every row stands on the same pixels.

**The shadow** (DX7HRDisplay's text `Draw` 100033c0). When the font has bit 0x10, the text is
written once more one pixel right and one down before it, in white when the text's three channels
sum to 0.1 or less, black otherwise; ten of the sixty fonts have it, the titles and the gold
buttons' among them, which the original's main menu screenshot shows (`hud::shadowed_text`).

### 4.3 How Windows draws the letters (2026-12-20, ui1)

**Which path [sure].** `GEFont`'s constructor (Low-Level Engine 1002711c) makes a font with
`CreateFontA`: minus the height, weight 700 or 400, character set 1 and, last, a quality from the
font record's `+0x74`: 2 becomes `ANTIALIASED_QUALITY` (4), 0 the default. Every `dbuifonts` record has 2
but 57 and 58 ("Tahoma 12 - Low Quality", "Tahoma 24 - Low Quality"). A form whose `GetUseGDIForText`
(`UIForm+0x19b`, the constructor's last argument; `UIManager::CreateForm` 1000f66a passes true) is set has its text
drawn by `UIManager::DrawTextA` (1007817e) through `DX7Rasterizer::Draw(GEText *, GESurface *)`
(10003430): `ExtTextOutA` on the surface, the shadow first, a pixel right and down. A form without it
draws from `GEFontBitmap`'s textures (1002724e), which the same GDI path fills in white on black, its
green taken as the alpha (`CreateSurfaceAlpha` 1002790a) **[which forms those are is not known: the
game's own callers of the constructor were not found]**. NeoEE keeps this code, and its DirectX layer only
shows the finished frame, so a NeoEE player sees the same letters on the forms **[likely: from the
code, not from a capture of both]**. The WON lobby is another path: `WONAPI::MSFont` (007ba0d0) asks for
quality 0 and draws with `TextOutW`, so it follows the player's own Windows setting; NeoEE's picture
(`original-lan-room-host.png`) shows ClearType's coloured edges (4.4).

**What GDI does with it [measured].** A small program on Windows 11 drew every character of the code
page with the same calls into memory (Tahoma, Arial, Times New Roman and Courier New, both weights, 8 to
60 pixels), and gave its hinted outlines (`GetGlyphOutline`). The difference from the port was the fonts' own
instructions and the fill, nothing simpler:

- The font's `gasp` table says for each size whether its instructions are run and whether it is grey.
  Tahoma is black and white from 9 to 16 pixels, grey from 17 up and at 8 and less.
- `view::hint` runs the instructions (`GETINFO` answers version 40, and grey where it is). What GDI rounds
  its own way: a distance along a vector is two products each rounded half up and added; a point moved along
  a slanted vector has its x cut towards zero after the half is added, its y rounded, unless the freedom
  vector was told to follow the projection vector (`SFVTPV`) or the projection vector is the x axis, when both
  are rounded; font units scale with
  halves going up; `IUP` cuts as the x does.
- `view::scan` fills. The outline is scaled to the samples first, then the joints between curves and each
  curve's turning points go to whole units; a sample is on when its centre is inside or on the outline.
  Grey takes four by four samples a pixel and sixteen shades: one sample alone does not show. Black and
  white fills thin strokes' gaps by the font's `SCANTYPE`, over rows and then columns, the pixel chosen by
  the middle of the two crossings as whole units (a line's nearest, a curve's lower), the lower one half way.
- A shade is mixed by fixed weights out of 255 for the sixteenths covered (77.5, 104.6, 124.4, 140.6 ...:
  `font::SMOOTHING`), channel by channel: those weights where the text is lighter than what is under it, and
  the rest of 255 of the opposite sixteenths where it is darker. The port knows the text's colour alone
  when it makes a glyph, so it takes light text as over dark and dark text as over light **[port]**; a red
  letter over grey is a little off in its other channels.

Against GDI, 7 of 5,232 Tahoma glyphs from 9 to 20 pixels differ, by 55 pixels in all; Arial 5 of 1,308,
Courier New 4 and Times New Roman 22 at 12, 14 and 18. At 8 and 21 to 60 pixels 367 of 10,028 Tahoma glyphs
differ, by two or three pixels of one shade: round letters, whose points are where GDI puts them, so it is
the fill of long curves that rounds otherwise **[gap]**. The check is
`hint::tests::glyphs_are_the_ones_windows_draws`, with `GDI_GLYPHS` naming a folder of GDI's pictures,
which are not committed. A font whose instructions cannot be run, and text of a size that is not whole, is
drawn from its plain outline. On a Mac the letters are those of its own Tahoma, whose instructions are older
than Windows 11's.

**How wide a size the table leaves out is [measured].** Arial and Times New Roman have `hdmx` rows for
24 sizes only (33 and 37, not 34 to 36), and Tahoma from 25 pixels up for some. At the others GDI gives each
glyph the advance its own program leaves when run in black and white, whatever the quality, and the rounded
one from the size its `LTSH` table names. `view::device_advances` works those rows out and
`app::fonts::read` adds them to the font's table as a file is read. Against `GetCharWidth32` for the
characters 32 to 126 in four faces, both weights, 7 to 79 pixels, 14 of 41,180 advances are a pixel off
(`hint::tests::advances_are_the_ones_windows_gives`, with `GDI_WIDTHS` naming the folder). The Play Campaign
title (Times New Roman bold, 36 pixels) had been three pixels wider than in the original's picture.

### 4.4 ClearType, for the WON lobby (2026-12-20, ui1)

The lobby asks for no quality (4.3), so on a machine with Windows' usual setting its text is ClearType.
The port always draws it so (`view::font::draw_thirds`, `won::draw::Painter::text`). Everything here is
**[measured]**: the same program drew every character with quality 5, which gives the same pixels as the
lobby's 0 there, in Cascadia Mono (11 to 32 pixels, both weights) and five other fonts, into memory.

- A pixel has three thirds, red leftmost. The outline is sampled six times across a pixel; a third counts
  the six samples about it, its own two and two on either side, so there are seven levels.
- Where the font's `gasp` table asks for symmetric smoothing (8), five rows of samples go down a pixel too
  and weigh 1, 2, 3, 2 and 1 of nine; the sum is rounded to a sixth. Cascadia Mono asks for it at every size,
  Arial Black above 16 pixels, Consolas above 19. Otherwise there is one row.
- The font's instructions are run (`gasp` 1 or 4) but move nothing across: they set heights only. Nothing
  moves once `IUP` has run both ways, and `SHPIX` and the deltas move only a point already placed by its
  height. A composite's part is not rounded to a whole pixel across. `GETINFO` answers 40, ClearType,
  compatible widths, and symmetric smoothing where it is on.
- Each channel is mixed by light: both colours to the power 1.2 in 255ths, mixed by sixths, rounded, and
  back. Of 77 mixes in eleven pairs of channels, two are a shade off.

Against GDI about 70 in 100 Cascadia Mono glyphs are equal to the last third and the others differ by one
level in two or three thirds: a sample at the outline's very edge. In NeoEE's own picture
(`original-lan-direct-connect.png`) "Add", "Refresh List" and "Logout"
differ by 4 of 255 at most, and a few pixels of "Remove" and "Host Game" by up to 42. Older fonts are
moved across by their instructions, on a grid finer than a pixel whose rule was not found, so Arial Black
(the tabs) and Consolas (the chat) have edges up to about a third of a pixel off **[gap]**. The check is
`hint::tests::thirds_are_the_ones_windows_draws`, with `GDI_THIRDS` naming the folder.

## 5. Buttons and the options form

A control raises an event when pressed if `dbuicontrolevents` names it with trigger 1008; the
event's id is the record's position, and its name says what it does ("SRM Main Game Options",
"SRM Idle Citizen"). The game's handling of each event is in its code and not read; the port
matches by name **[likely]**: event 26 opens the in-game options form (form 28). Event 138 is
made at 0065b051 as Tab's own handler (`EEUIEHKUnitSelection`, `+0x10` set), which reads Shift as
it runs, and event 139 at 0065b19a as the comma's **[sure]**; the data shows no control for 139.

The options form's buttons (`IGO ... Button`, control type 1) raise no events in the data; the
game handles them by control. A control's caption is the string at `string_table_begin`;
`string_table_id` is its tooltip ("Return to Game" against "Continue playing the current
game"). The dialogs name their fills as backgrounds the game draws itself (type 101), and
`EEUIBGenericBackground::DrawBackground` (0063eaa8) draws them **[sure]**: it fills the rectangle
with the record's colour at its opacity (black at 0.5 for chat and diplomacy, 0 for the options
form, 0.35 for the in-game epoch backing, 1 for the minimap's bars), then draws a frame from the
record's atlas (EEGenericBack, EEgenericback_gold) by three flags, the record's `framed`,
`large_corners` and `title_bar` bytes (`0x12e`, `0x12f`, `0x130`), which the factory packs as bits
0 to 2. The frame comes from fixed atlas rectangles the game sets at startup: edges 7 pixels wide
from the 7 × 64 strip at x 57 (the top and bottom ones turned), corners 7 × 7 from x 49 mirrored
per corner, or 28 × 38 from the atlas's origin with `large_corners`, all at the form's designed
resolution, scaled to the screen (the constants 7, 28 and 38 at 00831660, 008278f0, 00833c00).
The options form's body is a "full" background (type 2, `UIBFull`): a 640 × 480 picture split
into `EEBackground_<row>_<column>` tiles, 3 columns by 2 rows of 256 × 256, the last cut at the
picture's edge, clipped to the form (section 2). Opening the form
(`EEUIEMGOEOpenOptionsScreen::ProcessEvent` 005d0bbf) hides Resign (form index 1) when the
local player is out (`+0x467`) or `DAT_00918819` is set. `DAT_00918819` is the game options'
`+0x409`, a scenario's or a campaign's game (`notes/players.md` 9.2) **[sure]**, not the Record
Game option as read here before: so Resign shows in a random map's game and hides in every
campaign's, as the original's single-player screenshot shows. `briefing::options_hidden` hides it
from `Session::person_out` or `Session::scenario_game`; test
`briefing::tests::resign_hides_for_a_player_who_is_out_or_in_a_scenario`. Return to Game opens focused, its caption in its
focused colour (yellow) **[likely: from the screenshot]**. While the game is paused the in-game
form's notice label ("SRMWin/Lose*", 246, flush right at the top right, `text_alignment` 2 as
Windows' `DT_RIGHT`) shows "GAME PAUSED" (`Language.dll` 0x7796, `FUN_0064fd4e`).

**The in-game HUD, compared again (2026-11-28, screens 12)** at 1024 × 768 against
`original-hud-industrial.png` (cropped by region at twice the size): the title bar, the three
top-left and the top-right icons, the minimap frame, the resource bar (icons, field frames,
number size and places), the status panel (portrait, heart, bar, "+ 0" and "now/most", the
statistic icons and their numbers), the command squares and the bottom bar with its
group icon and tab buttons all agree in place, art and text size. What still differs is
game state, not drawing: the original's panel shows the civilization "British" and a unit with
four statistics (the port's Waterloo capture names nothing but the unit, 4 above), and its
world is a different place. The NeoEE 1280 × 720 screenshot is not the reference (above).

**The statistics group [sure].** The main game form keeps six groups (`FUN_0064e5fe`: main,
statistics, chat, diplomacy, options, civilization builder at `+0x4ec..+0x500`) and the current
one at `+0x5cc`. Event 22 ("SRM Main Game Statistics", raised only by control 248, "SRM(not
used)*", which the data hides, so the shipped game never shows it) runs
`EEUIEMGDisplayStatistics::ProcessEvent` (006499e0): the statistics group becomes current and
`FUN_0064e9ad(2)` shows control group 2 in place of group 1 (the action buttons and the train and
research squares), then calls the group's slot 3. That slot (`UpdateStatisticsText_00651561`) sets
label 96 (`dbuicontrols` 298) to `%-18.18s  %4.4d` of string 0x76c9 and the wonders needed
(`DAT_00918e88`, the world's `+0xb88`), and label 97 (299) to `%-18.18s %-18.18s` of 0x76c8 and
the epoch name 0x75c1 + `FUN_0065165a`'s epoch (the tech tree's starting epoch `+0x4e8` plus 2,
capped at the highest `+0x4ec`, raised to 3 when below 4); `Update` (00651497, each 200 ms poll)
sets label 95 (297) to `%-18.18s  %4.4d/%-4.4d` of 0x76ca, the local player's statistic 5
(conversions) and `dbworld` row 21's integer, only when the text changed. A press on the world
with units selected returns to group 1 (`NormalModeMouse_00659656`). The port: `hud::STATISTICS`,
`Session::statistics`, `Hud::draw_statistics` (each label on its record's black backing at 0.45);
the earlier note's "where it shows is not read" is answered: nowhere in the shipped data. Capture,
forced on: `game/compare/port-statistics-after.png`.
The port draws the fills, the frames and the full backgrounds; the title-bar piece
(only the ad banner uses it) and the button art the engine draws behind plain buttons are not
drawn yet, and a dark backdrop stands in only for a form with no background of its own. The diplomacy form's rows (`D Player Name Label N`, `D Current Relationship Label N`, `D Allied
Check Box N`, for N from 2) are filled by the game for the players in the match; the port lists
the other players in slot order from 1, the person's skipped, numbered from 2 (`EEUIEDSOpen`
005c3a3a, `Hud::all_rows`; a player out, defeated or a person who left keeps only its status
bitmap, `notes/players.md`), each
with its disposition in the game's own words (`Language.dll` 0x7349 "Friendly", 0x734a
"Hostile", the strings `EEMSetDiplomaticStance::Execute` announces with), and a check box
ticked while allied. The form's OK handler (part-039, before `FUN_005c5e67`) walks the other
slots and, for each, sends an `EEMPayTribute` (`FUN_005c5e67`: the receiver's slot at
`+0x24`, food `+0x10`, gold `+0x14`, iron `+0x18`, stone `+0x1c`, wood `+0x20`, read from the
row's five amount fields) when any amount is non-zero, and an `EEMSetDiplomaticStance`
(`FUN_005c5ee9`, war when the box is unticked) when the box differs from the current stance,
unless the global byte `DAT_00918e9f` is set **[sure]**. The port holds the person's check box
changes until OK, sends their stance commands then, and drops them when the form closes
otherwise. `EEMPayTribute::Execute` (disassembled from the user's `Empire Earth.exe`, 4ba73a..)
tallies each amount as sent on the sender (`FUN_004c00d8` with 0, the sender in ECX), adds it
to the receiver (`EEPlayer` slot 18, 004a0215: the stockpile word at `+0xaf0 + type × 4`), and
tallies it as received on the receiver; amounts of 0 are skipped. The sender pays as each
amount is set, through `EEMAddRemoveResources`, and is paid back on Cancel and Clear Tributes
(`notes/players.md` 5, ported in `crate::tributes`). Escape closes an open form; a left
click outside it does nothing **[sure]**: the in-game forms are pushed on the interface's stack
(`EEUIEMGDisplayOptions` 00649a6f posts form 28 with message 0x414, which pushes it),
`UIManager::UpdateMouse` (lle:100791a1) gives the mouse to the top form alone, and the game sets
no left-button event on a form (it imports only `UIForm`'s middle button, wheel and move
setters), so a click on none of its controls is lost (the port closed the form until
2026-12-14). Return
to Game closes the form, Pause Game stops game time, Exit quits, Save Game writes the world's
state to `game/saves/quick.eesv` (the port's own save format), Play Saved Game loads it back
into the running world, Restart Game loads a snapshot of the world taken as the game began,
Game Briefing opens the briefing screen (form 19, "Scenario Intro Screen"), whose multi-line
text label (type 16) shows the scenario's briefing, and whose Start Game and Back buttons close
it. A scenario carries seven texts after its chunk list (`FUN_005b56ca`, consecutive fields 0
to 0x78 by 0x14); in the user's campaigns index 5 is the briefing (an introduction and the
objectives) and index 1 the hints, told apart by their content **[likely]**. Each page's
button titles the form with its word (`SI Title` 2987: string 0x1ba3 "Briefing" from
`EEUIESIEBriefing::ProcessEvent` 005d6dd5, 0x1ba4 from `EEUIESIEHistory` 005d704e, 0x1ba5 from
`EEUIESIEHints` 005d6f7e), as the port does (`hud::BRIEFING_PAGE_TITLES`). The seven texts
are, in Waterloo: 0 empty, 1 the hints, 2 the history, 3 the movie ("<NONE>"), 4 the sound
("British11_Introduction"), 5 the briefing and 6 the map ("British_11"); the game copies them
to the intro screen's manager as it starts (`FUN_0054222d`, with the campaign archive's prefix).
**The Map page [sure unless marked]**: the opening (`EEUIESIEOpen` 005d73f9) opens
`Scenarios\` + the map's stem + ".jpg", else ".tga" (`OpenScenarioFile_005d6978`, strings at
008ac70c and 008b08e4), adds it to the form as a full background (`EEUIBMapBackground`, a
`UIBFull`, id −2) and enables the Map button (449, form index 0) only when it opened; the button
(`EEUIESIEMap::ProcessEvent` 005d7129) hides the title (form index 8), empties the text label and
hides background 0x49, which uncovers the picture. The map is there on
every page, not on that one alone: its draw priority is 2, over the form's own picture (1) and under
the half-black 0x49 (3), so the text stands on the darkened map, and the ship picture never shows
when the scenario has a map. The opening also hides background 0x81, the help text's box (a picture
of the original's Sea Lion briefing shows both; the port had drawn the map on the Map page alone). Waterloo's is `een1ve1s_british_11.jpg`, a
1024 × 768 map of the Low Countries. The port: `sim::map_picture`, `Story::map`,
`hud::BRIEFING_MAP`, `main::briefing_title`; the picture laid over the whole form as the campaign
screen's is **[sure]** from the original's picture; a .tga map is read as well (`campaign_screen::Picture::decode_tga`).
**The Movie button [sure unless marked]** ("SI Movie Button", 553, form index 4): the opening
shows it only when `Movies\` + text 3 + ".bik" or `Sounds\` + text 4 + ".mp3" opens
(`OpenMovieFile_005d6a51`, `OpenSoundFile_005d6b70`, strings at 008ac704 and 008aa3d8), and the
Map button (index 0) only when the map did; the controls' slot 0x68 shows or hides. Its press
(`EEUIESIEMovie::ProcessEvent` 005d717b) plays the movie with the form's group disabled, and
once it ends, or at once without a movie, `EEUIESIESoundOver` (005d7226) stops the last briefing
sound (`DAT_00941390`), loads the new one in the urgent category (0x31) as a one-shot and posts
`EEUIESIEBriefing`, the Briefing page. The opening itself posts the Movie event when the SCI
manager's `+0xa1` and `+0xa2` are clear (a scenario's first showing), else the Briefing event;
`+0xa1` also hides Start (index 5). Waterloo has no movie and the sound
"British11_Introduction", the campaign's `een1ve1s_british11_introduction.mp3`. The port
(`sim::briefing_media`, `Story::{movie, sound}`, `main::{briefing_hidden, briefing_voice,
play_briefing}`, `hud::BRIEFING_MOVIE`; a control hidden in code loses its look and clicks too,
`Hud::hidden`): Map and Movie hidden as the opening hides them, and the press plays the movie
over the frame with the form taking no input (`main::play_briefing`, `main::held_back`,
`crate::movies`, `notes/movies.md`), then the sound, and shows the Briefing page.
**The openings [sure unless marked].** The manager (`GetSCIFormManager_005d6904`, 0xa8 bytes)
keeps three flags. `EEUISCIFormManager::Clear` (005d6860) zeroes them as the campaign screen's
Start Game (`EEUIECSSEStartScenario` 005c1f05) opens the form before the scenario loads; the
opening then posts the Movie event (the movie, then the sound and the Briefing page) and shows
Start (index 5) and Back. The options form's Game Briefing is the event of vtable 00830f44
(005d0bbf binds it; its `ProcessEvent` 00649ad5 calls `ShowSCIFormAndPauseGame_00662f64`): only
on the server of a game that is not a multiplayer session, and only when the scenario has
something to brief (`EEUISCIFormManager::HasMedia` 005d6cc1: one of the briefing, history and
hints texts, or the map picture, movie or sound opens), it clears `+0xa2`, sets `+0xa1`, pauses
the server and opens the form. With `+0xa1` set the opening hides Start and posts the Briefing
event, setting `+0xa4`, which makes the Briefing page set its text's slider to the lines less one
(clamped by the slider to its range: the last page) and clear the flag. A scenario with no texts
and no media skips the form (the opening posts the event of vtable 00831168 at once). Back with
`+0xa1` or `+0xa3` set returns to the game (message 0x419). `EEUIEMGOELoadScenario` (005d0937)
sets `+0xa2` instead. The form's close (005d6efe) clears `+0xa1` and `+0xa2`.
**A page a trigger changes [sure].** `EESMEffect::Execute` (005ad29b, media kind 1) adds its text to
the hints, the briefing or the history on a new line, or clears it, plays sound 0x1b7 and calls
`FUN_005d6cfe(1)`: the top bar's briefing button (578) and "SRM Large Scen Briefing Alert" (3067)
blink, the alert showing only while they do, until the form closes (005d6efe). The state is the
main game form's `+0x5e2`, which a saved game keeps (`LoadMainFormFlags_0064f69a`). Either button's
press (events 122 and 212, vtable 008353f8) is the options form's Game Briefing, 00649ad5. The
port: `briefing::Briefing::{changed, blink}`, `triggers::media_shown`.
**The text's scroll [sure unless marked]**: the multi-line label makes a scroll bar only when its
lines overflow (`UITextLabel::CheckScrollBar` 1007bdb8: a `UIScrollBar` whose slider ranges 0 to
the lines less the page, a click on the track a page less one), and the wheel over it turns the
bar (`UITextLabel::MouseWheelTurned` 1007c7a1, `IncrementBy`), as a list's do. The port
(`crate::briefing`, `Hud::{text_area_lines, draw_text_area_from, scroll_text_area}`): the menus'
Start opens the game with `--briefing`, which shows the form before play with Start, plays the
sound and holds game time until Start or Back **[port: the world is built first]**; Game Briefing
opens it over the game with Start hidden and the Briefing page at its end, alone only; the text
scrolls by the wheel and its bar, the bar placed as a list's **[likely]**, and a page button
starts its text at the top **[likely]**. Back before play goes back to the menus as
005d6d55 does: the play campaign form in a campaign, else the scenario screen
(`briefing::back_before_play`, `notes/private/campaigns.md` 6). Tests `briefing::tests`.
and Resign sends the resignation command, Resign, Restart Game and Exit after the message
box's question (5.1); the other buttons (settings) wait for the features behind them.

### 5.1 The message box (`EEUIFError`) **[sure unless marked]**

The game builds one form in code rather than from `dbuiforms`: a text label, three buttons (the
first OK or Yes, the second No, the third Cancel; `EEUIFEBOK`, `EEUIFEBCancel`), a password edit
box and a generic background over `EEGenericBack_Gold` (`EEUIFError::EEUIFError` 0064aab7). Five
calls show it, each setting the dialog mode `+0x1b0`, which `Open` (0064b678) lays out:
`DisplayMessage` (0064b244, mode 0: OK 0x7614 when asked), `DisplayQuestion` (0064b350, mode 1:
Yes 0x7650 and No 0x7651, each with the caller's callback), `DisplayYesNoCancel` (0064b4b5,
mode 2: and Cancel 0x7611), `DisplayPassword` (0064afd6, mode 3: OK over the password box) and
`DisplayCancel` (0064b13b, mode 4: Cancel; only `ShowErrorFormCancel_0065c66d` shows it, for six
waits on Sierra's online service, so the port leaves it out). Every rectangle is a fraction of the screen on all
four edges, as `UILayoutUtility` keeps them (left, right, top, bottom; read in the disassembly,
as Ghidra lost the stores): the background 0.288 to 0.713 across and 0.341 to 0.659 down; the
text 0.317 to 0.683 across and 0.391 to 0.599 down (to 0.547 above the password box, which is
0.560 to 0.599); the buttons on a row 0.605 to 0.639 down, one at 0.440 to 0.560, two at 0.379
to 0.498 and 0.502 to 0.621, three at 0.317 to 0.437, the middle and 0.563 to 0.683. Mode 0
centres a short text: the label holds floor(height / 12) − 2 lines (`gFontTahoma12`), and for
each line the text does not need, half a line comes off its top and its bottom (`FUN_0064bda9`).
The texts are `dbuifonts` 28 (Tahoma) at 16 pixels times the screen's height over 768
(`CreateClosestFont`), black; a button is a white rhombus at 0.4 under its text (0064a8bd); the
background is (0.91, 0.85, 0.73) at full opacity with edges and large corners (flags 3), sized by
the screen's width over 1024. Callers: the options form's Resign (string 0x273c), Restart Game
(0x273d), and Exit (0x273b; in a game the editor started the button is captioned Return to Editor and
is bound to `EEUIEMGOEReturnToEditor::ProcessEvent` 005d0661, which asks 0x273e instead, "Exit Test Mode and
return to Editor?", and whose Yes leaves for the editor with no summary: 005d06b5 posts message 0x402) ask a question whose Yes acts
(`EEUIEMGOEResign::ProcessEvent` 005d0578 and its kin); the lobby, the campaign screens, the
scenario editor and the civilization builder use the rest (88 plain messages through
`FUN_0065c6a9`, 20 questions, 7 cancels, 2 three-button boxes). The port: `crate::message_box`,
`Hud::draw_message_box`, the options form's three questions (`main::ask_first`); every menu form loads its frame and face
(until 2026-12-20 only six did, so the others' boxes had no frame and were in Arial); a line's place
in the label is centred across and stacked from one pixel inside its top (4.2), and the password box
is laid out but not drawn. Capture: `game/compare/port-message-box-{question,message}.bmp`.

**The plain messages' callers [sure].** `ShowLobbyRefusalMessage_0065c6a9` makes a new
`EEUIFError` each time and shows it with `DisplayMessage` and OK, so refusals stack, the last on
top. In the port the menus keep that stack (`Menus::messages`, `refuse`, `answer_message`,
`draw_message`): while a box shows the form beneath takes no click, and a release on OK closes the
top box. Ported callers: the setup screen's Start (`CheckLobbyStartConditions_005c9d54`, section 8:
every box it raises, in its order, from `Setup::refusals`); Join/Host's name checks
(`EEAJoinOrHostAGame::Execute` 00402bb8, section 8.1); and the campaign screen's "the file
couldn't be opened" (0x1bf0, `EEUIECSSEStartScenario` 005c1f05, `FillCampaignScenarioSelectForm`
005c11b7). The rest serve WON (Sierra), the scenario editor, the civilization builder, saving and
loading, and the original's own file transfer and host migration. **The password box** (mode 3)
is shown only through `EEUIManager::DisplayPasswordPrompt`, whose three callers are all WON's (the
CD key, the account's mailed password, a password-protected WON game,
`EEUIEWNAGHostOrJoinGame` 005d97d2); since the port refuses Play on Sierra, nothing asks for a
password and the box is not ported. Capture: `game/compare/port-setup-refusal.bmp`.

## 6. Controls and their states

The factory (`UIControlsTable::CreateControl`, 10068e9b) makes a control by `control_type`
**[sure]**: 0 a bitmap; 1, 27, 28 and 31 a button; 2 a check box; 3 and 4 a combo box; 5 to 8
an edit box; 9 and 10 a list; 11 and 12 a radio button; 13 a status bar; 14 and 19 a scroll
bar; 15, 16, 20, 21, 24 and 25 a text label; 17 and 18 a slider; 22 a file list; 26 a
scrolling label; 29 a movie; 30 a graph; 32 a file combo box; 1000 and up the game's own. In the
user's data there are 88 check boxes, 38 radio buttons, 29 edit boxes and 12 lists (with 7 file
lists), mostly on the menus; in game, the chat form (18) has a text box and four radio buttons,
and diplomacy (27) its per-player check boxes.

**Button states [sure].** A button keeps a state (`UIButton` `+0xc8`): 0 at rest, 1 focused (its
form shows focus and its tab stop is this control), 2 pressed. Pressing the left button on it
(`MouseLButtonDown` 100652f9, `ButtonDown` 10064f39) sets 2, captures the mouse and plays the
button-down sound; while the button is held, moving off it returns the state to 0 or 1 and moving
back sets 2 (`MouseMove` 1006537e); releasing ends the press, and only a release inside fires the
press (trigger 1008, `MouseLButtonUp` 10065322). A button hidden while it is held keeps the
mouse until the release: `UIForm::UpdateMouse` (10072a0c) hands it to the control that captured it
(`+0x10c`) without asking whether that shows, and besides the release only the form's own
`Deactivate` (100703b1) lets it go. Its release then does nothing in the port **[port]**. Hovering without the button down does nothing.
Each state has a bitmap (`GetCurrentBitmap` 1000d10d): normal `+0xbc`, focused `+0xc0` (the normal
one when there is none, `CopyData` 10065057), pressed `+0xb8` (the normal one when the record
names none, the constructor 10064d16); the factory makes them from the record's three textures
and regions. The bevel follows a border type (`+0x74`, copied to `+0x78` for drawing): 1 at rest
and after a release, 0 while pressed. `UIControl::DrawBorder` (100673c9) draws type 1 light at
the top and left and dark at the bottom and right, and type 0 the other way, `border_thickness`
lines deep; the colours are the game's (dark 0.348, 0.395, 0.391 and light 0.691, 0.762, 0.758,
set at startup, part-028). So a button at rest is raised and a pressed one sunken; the port's
earlier bevel had them the wrong way round. A pressed caption moves one pixel right and down,
and in states 1 and 2 it takes the focused text colour (`CopyData`), which `CreateButton`
(10068776) sets from the record's colour at table `+0x88` **[likely: the record's
`focused_line_*` by the table's layout; yellow on the menus' buttons]**. A command button's icon moves too: at rest it shows
all but its picture's first texel each way, pressed all but the last (`CopyData` 00657893, 004cff8b,
004d016b; `hud::IconState`).

**The control atlas [sure].** At startup `UIManager::UIManager` (100769a4) loads
`textures\UIControls` and cuts fixed 20-texel cells from it (the constants 20, 40, 60, 80, 100,
120 at 10096398 and on): on the top row, a ticked check box (0) and pressed (20), a clear one
(40) and pressed (60), a chosen radio button (80) and pressed (100); on the second, a radio button
not chosen (0) and pressed (20), then the scroll bars' arrows. The user's atlas shows exactly
these: green ticks, empty squares, green and grey studs.

**Check boxes [sure].** `UICheckBox` (10065675) is a button whose bitmaps are the atlas's
clear pair; `SetChecked` (10065934) swaps in the ticked or clear pair and fires 1001 when
checked, 1002 when cleared. A release on the box toggles it (`ToggleCheck` 10065b71); a disabled
box (`+0x10b`) ignores the mouse and never changes. The factory (`CreateCheckBox` 10068a09)
checks it when the record's `start_checked` is set. The picture sits inset by the border and
centred down a control taller than 20 pixels, at its 20-pixel size; with the record's
`scale_font` flag it is scaled to the control's height (`DrawPolygons` 10065888, height times
0.05). The caption is a separate text label to the right of the picture.

**Radio buttons [sure].** `UIRadioButton` (1007946c) is a button over the atlas's radio cells,
checked from the record's `start_checked`. A release on it calls `Check` (10079670), which
does nothing for the chosen one; otherwise `RemoveOtherChecks` (10079862) walks the form's
controls back and forward from this one, in form order, while they are radio buttons, and
unchecks the one that is checked: a group is a run of neighbouring radio buttons, not the
record's `group_id`. `Check` fires 1001 and `UnCheck` 1002. A push-like radio button (type 12,
tabs such as "GS Video Tab") stays sunken while chosen and cannot be clicked off.

**Edit boxes.** Types 5 and 6 hold numbers, 7 and 8 text; 5 and 7 are multi-line with a scroll
bar, 6 and 8 single-line (`CreateEditBox` 10069203, the constructor 1006a262) **[sure]**. A
single-line box takes characters at the caret while it has fewer than `max_characters`, digits
only when numeric (`AddChar` 1006a916); Backspace removes the character before the caret, nothing
at the start (`BackSpaceChar` 1006ade0, `DecrementCaretPos` 1006bbc7, `DeleteChar` 1006bc35)
**[sure]**; the other keys go by their handlers' names (`ProcessHomeKey`, `ProcessEndKey`, Left
and Right through `IncrementCaretPos` 1006cc71) **[likely]**. The caret is a line one pixel wide
as tall as the font's line, at the caret's character, in the cursor colour (white by default),
and blinks on a 500 ms poll (`CopyData` 1006b551) **[sure]**. On a single-line box the record's
`start_checked` makes it a password box **[likely: the constructor's last flag; the password
boxes' records set it]**. The text sits inside the border.

**Lists [sure].** A list keeps its lines, the first shown (its scroll bar's value), how many fit
(`+0x11c`) and the selected line (`+0x120`). A press on a line selects it (`MouseLButtonDown`
10014ff6, whose `ButtonDown` 10014f12 selects and fires 1007: the line is the mouse's offset from
the text's top over the line height, plus the first shown), and the release on the selected line
fires 1008 (`MouseLButtonUp` 1001508a); a combo's list (`+0x12c`) selects under a moving mouse
instead (`MouseMove` 10015244). Down and Up move the selection a line and stop at the ends, scrolling so it stays shown
(`ProcessDown` 10015318, `ProcessUp` 10015414); Home and End go to the first and last
(`ProcessHome` 100153d6, `ProcessEnd` 10015381); Return fires 1009 (`UpdateKeyboard` 10014e1b); the
wheel scrolls the bar (`MouseWheelTurned` 10014bdc). The selected line is filled with the record's
`selected_list_box_*` colour, and outlined in its `focused_line_*` colour while the list has the
form's focus (`CopyData` 1001457f, `DrawPolygons` 10014891). The line height is the font's
**[gap: the field `+0x128` is not traced to the font]**.

**Focus and Tab [sure unless marked].** A form tabs when its record's `tabbing` (`dbuiforms`
0x108) is set: the constructor passes it to `UIForm::SetTabbing` (1007228f), which stores it
(`+0x199`) and puts the tab stop (`+0x178`, an index into the form's controls in form order) on
the first control whose `GetTabable` answers true, calling its `TabbedTo` (slot 0x74; the old
stop gets `TabbedFrom`, slot 0x78). In the user's data forms 2 to 6, 8, 9, 12 to 14, 19, 20, 29
to 32 and 34 to 38 tab; the in-game forms do not. `GetTabable` is true for `UIControl` and false
for text labels, scroll bars and their buttons, sliders and status bars; a radio button's answers
whether its `+0x112` is clear **[gap: the flag's meaning]**. `UIForm::UpdateKeyboard` sends the
tab key to `Tab` (1007246c), or with Shift to `ShiftTab` (10072370), before giving the keys to the
stop's control (slot 0x7c). `Tab` walks forward from the stop, wrapping at the end, and stops at
the first control that is shown (display mode 1, its entity group enabled) and tabable; leaving a
radio button skips the rest of its run (type 6), and entering a run moves to its checked button
(`CheckedRadioButton` 10070140). Back at the start, the stop stays. `ShiftTab` is the same
backward, wrapping at the start **[sure; its run skip stops at index 1, a quirk the port does not
copy]**. Hiding the stop's control (`SetDisplayMode` 1006799e) tabs on. A check box or radio
button tabbed to takes state 1 (`TabbedTo` 1000ff0a), which draws as at rest: neither has a
focused bitmap **[likely]**. A press moves the stop **[sure]**: `UIButton::ButtonDown` (10064f39, so check boxes and radio buttons too), `UIListBox::MouseLButtonDown` (10014ff6) and `UIEditBox`'s button down (1006ceb0 region, part-017.c) call `UIForm::SetTabStop` (100722ff) with the control's index when `GetTabable` (slot 0x28) is true and the stop is elsewhere; the old stop gets `TabbedFrom`, the new `TabbedTo`. The port: `widgets::Widgets::click` (test `a_press_puts_the_tab_stop_on_the_button`); a form that does not tab has no stop in the port.

**The port.** `view::controls` draws the states (the atlas cells, the raised and sunken bevel,
the caret, a list's selection) and holds the rules (a check box's toggle, a radio run's
exclusion, a list's selection and scrolling, a text box's editing and limit), tested on small
frames. In the app, plain and textured buttons show pressed (sunken bevel, pressed texture,
moved and recoloured caption) while the left button holds them; `crate::widgets` loads each
form's check boxes and radio buttons, draws them from the atlas with their captions and changes
them on a click; the chat form's radio buttons choose exclusively (whom the line goes to:
section 3) and its text box takes the typing with a blinking caret, up to its record's 255; the
diplomacy form's allied boxes draw from the atlas; the scenario screen's list selects by click,
Up and Down, in the record's colours. Focus: `view::controls::tab` holds `Tab` and `ShiftTab`'s
walk (`Stop`s in form order, radio runs as one stop), and `crate::widgets` keeps a form's tab
stop over its standard controls when the form's record tabs, moved by Tab and Shift+Tab; a
list's focused outline shows only while it has the focus, or on a form that does not tab.
Buttons are stops too (2026-12-12, screens20): `crate::hud` hands `Widgets::set_extras` every
other visible control of the form (buttons, bitmaps, combo boxes; not text labels, scroll bars,
sliders or status bars, `widgets::type_takes_focus`) and the walk runs over all of them in form
order, so a form that tabs opens with its first control that takes the focus focused (the main
menu's Single Player, which replaces the earlier fixed `MAIN_MENU_FOCUS`), Tab and Shift+Tab move
the stop (done in `Hud::track_press`, once a frame), and a press on a button, list or text box
puts it there (`UIButton::ButtonDown` 10064f39, `UIListBox::MouseLButtonDown` 10014ff6).
`UIButton::UpdateKeyboard` (100655d0) presses the stop's button on Return or Space: key down is
`ButtonDown` (the press sound, the pressed look, once while held) and key up fires 0x3f0, the
click (`Hud::clicked`). The port does it for Return, and not on a form with a text box (the box
takes Return itself); Space is not a platform key yet **[gap]**; keys for a focused combo box,
list or edit box stay with those controls' own code **[gap]**. A bitmap (type 0) is a stop, as
`UIControl::GetTabable` is not overridden for it **[likely: its class is not read]**. Not ported: multi-line and numeric boxes in use, password masking, and Home and End
(the platform has no such keys yet).

**Scroll bars [sure unless marked].** A list makes its bar only when its lines outnumber its page
(`UIListBox::CheckScrollBar` 10015499), and drops it again when they no longer do. The bar is
vertical, 20 pixels wide (the float 20.0 at 10096398, read from the user's `Low-Level
Engine.dll`), down the list's right edge from its top to its bottom, and the list's background
narrows by 20 so the lines keep the rest. The bar's slider runs from 0 to the lines less the page
(`UISlider::SetRange` 1007afd8), its value is the first line shown, and its page step (`+0xd4`) is
the page less one line, or one line for a one-line page. `UIScrollBar::UIScrollBar` (1007a04e)
builds three pieces: an arrow 20 pixels square at each end (`UIScrollButton`, 1007a640) and,
between them, the slider, whose thumb is a square as wide as the bar (`UISlider::UISlider`
1007a766 sizes it by the slider's thickness and draws it from `UIManager` `+0xd8`, the control
atlas's 20-texel cell at (80, 40), a round stud). The arrows' bitmaps are the atlas's second row:
the top arrow (40, 20) and (60, 20), the bottom one (100, 20) and (80, 20) **[likely: which of
each pair is the pressed one, by their looks]**.

A press on the bar goes to the piece under it (`UIScrollBar::MouseLButtonDown` 1007a39b) and the
bar captures the mouse. An arrow steps the value a line (the top one back, the bottom one on)
when pressed; it then repeats from two polls in `UIScrollButton::ButtonDown` (1007a6f0), the
first of 500 ms and the second of 100 ms: one more step when the first fires, then one each time
the second does, and only while the mouse is on the arrow (`UIScrollBar::MouseMove` 1007a48c
calls the arrow's `ButtonDown` only then). A press on the thumb takes it at the place pressed
(`+0xf0`) and the thumb follows the mouse along the track (`MouseMove` 1007abfa), the value read
back from its place (`GetRangeFromLoc` 1007aa95: the travel's ends give the range's ends, between
them the place over the travel times the range, rounded down; `GetLocFromRange` 1007aa2d is the
inverse). A press on the track off the thumb waits for the release: if the release is on the
slider, the value moves a page toward it, back when it is above (left of) the thumb
(`UISlider::ButtonUp` 1007a907, `DecrementByPageSize` 1007a9b8, `IncrementByPageSize` 1007ab18).
A release after a drag only ends the drag. Values clamp to the range
(`SetCurrentRangeValue` 1007ad26), which fires 1000 only on a change (`ChangeRange` 1007a975).
The track's colour: the bar is a `UIControl` whose background rhombus is black and clear
(`UIControl::UIControl` 10066f1c), and a list gives it the record's `scroll_bar_background_opacity`
(`+0x260`, `SetScrollBarBgOpacity` 10014d7e from `CreateListBox`): black at that opacity over what
is behind, 0.5 for the shipped lists (the combos' lists set black at 1.0, `SetScrollBarBgColor`
10014da6). The port draws that on the lists the game takes from the records (`view::controls::
fill_blended`). **The other two owners**: a text label's bar
is black at its record's opacity too (`CreateTextLabel` passes the field to
`UITextLabel::SetScrollBarBgOpacity`): the original's briefing shows it at the 0.5 its record
says, where the port had left the track clear [sure, 2026-12-20]; the Civilization Builder's lists (`EECBUIListBox`
constructor 00665930) call `SetScrollBarBgColor` with `DAT_009433b0`, which `FUN_006658a8`
sets to 1, 1, 1 and nothing else writes, then `SetScrollBarBgOpacity` with `_DAT_008b8fec`,
0.2: white at 0.2 (`view::scroll::TRACK_BUILDER`). A `UIListBox` made with no record has
opacity 0 (its constructor 10014102 sets `+0x118` to 0). No bar draws a bevel or border: the
constructors set none (`UIControl` 10066f1c gives the second rhombus nothing), so the port's
dark guess and bevel on the track are gone; a record's slider (the settings screen's) keeps
`TRACK` and its bevel as before **[guess]**. Test `view::scroll::tests::the_track_takes_its_
owners_colour_and_opacity`.

**The wheel [sure].** Each frame the form polls the wheel (`UIForm::UpdateMouse` 10072a0c): when
the control under the mouse (`+0x118`) did not take the mouse, and the wheel moved, it sends that
control `MouseWheelTurned` with `UIManager::GetMouseWheelScrollAmount` (10078226), which is −1 for
any turn away from the person and +1 for any toward, whatever its size. A list passes it to its
bar's `IncrementBy` (`MouseWheelTurned` 10014bdc; 1007a37e), so a frame's turn scrolls one line;
a list without a bar declines it. The in-game form uses the same event for the camera's zoom
(`EEUIEWheelZoom`, `notes/rendering.md` 9.5).

**Sliders [sure].** A horizontal slider (control type 17) is the same `UISlider`: the record's
`start_range`, `end_range`, `current_range` and `page_size` set its range, value and page step;
its thumb is a square as tall as the slider, from the same atlas cell; a press on the thumb drags
it, one on the track pages toward the release. `UISlider::GetTabable` is false.

**The port.** `view::scroll` holds the bar's layout (`Bar::of_list`), the thumb's mapping both
ways, the parts a press lands on, the arrows' repeat (`arrow_steps`), the press, hold and release
of the bar (`Scrolling`), the wheel's line a frame (`wheel_lines`) and the slider (`Slider`), and
draws them from the atlas. In the app the scenario screen's and the campaign screen's lists show
their bar when they overflow and scroll by it and by the wheel over them (`Hud::scroll_list`);
a press on the bar selects no line. The menus' clock for the repeats is the frame count at 60 a
second. The settings screen's sliders drag and page (`crate::widgets`).

## 7. Selection, saved groups and right-click orders

### 7.1 Selecting

The person's selection is lockstep state in the original (`player+0x9bc`, an `EESelectedGroup`;
`notes/network_messages.md` 3.3), and the port tells the simulation of every change. The
selected-units icon bar (`EEUICUnitIconBar::MouseLButtonUp` 006443eb) shows the rules for its
icons **[sure]**: a plain click selects that one unit (`EEMSelectUnit`, 0x48); Control with a
click selects every selected unit of the clicked one's object type (`EEMSelectTheseUnits`, 0x96,
built by `FUN_00644393` over the members whose `+0x4b8` matches); Shift with clicks collects
units into a list and, when Shift is released, selects exactly those (`MouseMove` 006447d9). A
right click on an icon takes the unit out (`EEMRemoveUnitFromSelectedGroup`, 0x4a;
`MouseRButtonUp` 006446e0).

**The icon bar [sure].** "SRMUnit Icon Bar" (`dbuicontrols` 891, type 1014: 0.003 to 0.499 across,
0.95 to 0.996 down) shows the selected group's units, or, when the selection is one unit carrying
others, its passengers (`FUN_00644844`, the flag `+0x140`), at most 35. An icon is the control's
width less 24, times 0.04, wide and the control's height tall (the constructor 006438cf);
each starts the icon's width times a squeeze plus a pixel after the one before, the squeeze being
`((width − icon − 24) / icon − 1) / (count − 1)`, at most 1 (one icon divides by 0, which the
comparison takes as 1), so past the room icons overlap. `DrawPolygons` (00643c7f) draws, per icon:
the class's button picture (`class+100`) from 0.28 of the height down to the bottom; a black band
over the top 0.28; on it, 0.09 to 0.19 down, a bar from 0.1 to 0.9 of the icon's width, green
(0, 1, 0) for the share of hit points (`+0x3c` over the class's `+0x144`) and red (1, 0, 0) after;
the record's texture region (`MGBevels`, 0..40) as a frame over the whole icon; and a red outline
round the icons picked with Shift. `GetIconIndex` (00644332) is the mouse's distance from the
control's left over that step, truncated. Clicks: Control selects the selection's units of the
clicked one's class, Shift (or a pick under way) collects the unit and its index with sound 0x208
(`dbsounds`), a plain click selects it alone with 0x207; on the passengers' icons a click unloads
that passenger (`EEMImmediateCargoUnload`, 0x95: the holder and the passenger) from a transport
(unit classes 16, 17, 18, 29), or from an airport or carrier (objects 0x42, 0x7e, 0x7f)
scrambles it to the holder's tile (`EEMScrambleAircraft`, 0xa0), unless the airport has a
command in the queue of the plane's family (5, 20, 42: queues 1 to 3, `FUN_005e154f`) or the
plane already has a goal in its queue 1; the right button takes a unit out or unloads a
passenger (nothing on an airport's), with 0x207. `Execute` (004b77fa) checks no sender: a living
holder carrying the passenger lets it out (`FUN_005eeeb8`) if its class allows (slot 59: yes for
transports; the Fortress within its owner's population cap, 00601e40) on a free tile round its
own within its unloading reach, and otherwise raises an alert for the holder's owner with slot
58's string (0x7c38; the Fortress's 0x7c39). The alert is a player event of kind 2
(`MinimapFlare_0055eda6` → `RaiseAlert_0055edd2`, which lasts no time, `FUN_0055e9c5`): for the
person it plays sound 0x86 unless the alert's last sound still plays and puts the string on the
chat log (`EEPPlayerEventList::Announce` 0055f14c, `EEPPlayerEvent::ShowText` 0055f2a2), with no
minimap flash; a holder that is not a transport has no string. The icon bar never sends 0x95 for an
airport or carrier (`MouseRButtonUp` 006446e0 checks `IsTransportContainerKind`), so an airport
is an unload holder only for other senders. The port (`crate::icon_bar`, `Hud::draw_icon_bar`,
`main::bar_and_groups`, `World::order_unload_passenger`) does all of it but a non-transport
holder's reach; the alert is the app's (`icon_bar::Unloading`, `main::refusals`): it watches the
unload asked until the world has carried it out (alone, the tick after the command leaves the
queue; over the network 40 ticks on **[port]**) and raises it when the passenger is still aboard a
living holder. It selects the collected units at the next frame after Shift is let go
rather than at the next mouse move. Capture: `game/compare/port-iconbar-after.png` (before: `port-iconbar-before.png`).

**The selection's sweep [sure].** `EESelectedGroup::RemoveInvalidUnits` (005f960d, the group's
slot 13) drops each member that is neither in the world (`+0x2b`) nor on a tile (`+0x14`, the
anchor tile), unless it is an airplane (unit class 3, `class+0x4b4`) held by a container
(`+0x1d8`). A unit that garrisons or boards a transport leaves the selection as it is taken off the
map (`TakeUnitOffMap_005ef8a8`), not by this sweep: it keeps `+0x2b`, so one selected aboard stays.
It reads no hit points or owner (those are the saved groups' rules, 7.2). Then, with members left, `FUN_005f969d` recomputes the selection's derived state.
The port's interface (`select::Selection::sweep`, each frame) does the same, but that the dead
leave **[port]**, and tells the simulation (`Action::Unselect`); the simulation's own sweep is
`World::stays_selected`. A person selects a unit aboard by adding its saved group (Shift and the
digit, 0x82); it has no ring and no bars, being on no tile.

**On the map [sure unless marked].** The main game form's world control is `EEUICSelectUnits`.
Its left button's release (`MouseLButtonUp` 0064366c) without a drag sends
`EEAMouseClick::SelectAtMouse` (00403c1e) the key state (`ISKeyboard+0x28`: bit 0 Shift, bit 1
Control, bit 2 Alt, `ISKeyboard::ComputeModifierState`). It picks the unit under the cursor
(`FUN_0050ec37`) and sends, by the key state: Shift, `EEMAlwaysAddUnitToSelectedGroup` (built as
0x49 and retyped 0x76), which adds and never removes; else Control,
`EEMAddUnitToSelectedGroup` (0x49), whose `Execute` (004b3395) takes a member out and adds any
other; else `EEMSelectUnit` (0x48). On nothing it sends `EEMUnselectAllUnits` (0x4b) only with no
key held. A drag's release sends `QueueSelectUnitsMessage_0040337d` the box and the key state:
Control first, `EEMAddAndRemoveUnitsFromSelectedGroup` (0x50, whose `Execute` 004b2ee6 Ghidra
does not cover; disassembled, it clears the viewed unit and puts each unit found in when it is
not selected, finished and not the path point, and out otherwise, `SelectUnitsByIds_00554640`,
`notes/camera_input.md` 6), then Shift, 0x4f, else 0x4e. The
message's constructor (004bd072) picks the units itself (`EEUnitPicker::PickUnits` 0050f589,
`CollectUnitsInFrustum_0050e5ba`): from the picker's list, walked from its end, each unit of the
person's with a class whose slot 24 agrees **[gap: that slot]**, hit points above 0, a unit class
other than 9, 11, 12 and 20, the object asked for if any, and its model inside the box's frustum
(`PickEntryInsideFrustum_0050e813`, `GetIsModelInView`); a carried unit counts as its outermost
carrier. The units go in two lists by the class's slot 21 (a building) **[likely: Ghidra loses
the slot's return]**: with no object asked for, the box takes the first list, or, when it is
empty, the second list's first unit alone; with one, both. The message then carries at most 63
(`FUN_004bd15a`, `notes/network_messages.md` 3.3.1), grouped by the ids' middle bits, and its
`Execute` takes only finished units. The picker lists no path point (object 223), no ambient
object (unit class 0) and no unit of the classes the constructor flags at `class+0x620` (9, 11,
12, 20) outside the editor (`AddUnitToPickList_0050f6e2`).

A double press (`MouseLButtonDoublePressed` 00643583) on a living unit of the person's sends
the same message for the whole screen's rectangle (`DAT_008d2778`) with the unit's object, 32
and 480 taken together (0050f589's two passes), and both lists; the path point's object would
send `EEMSelectPatrolGroup` (0x74), which the picker's list makes unreachable. On anything else
it is a click. A mouse button's double press is two presses less than 250 ms apart
(`ISMouseButton::CheckForDoublePress` 1004c97f), a key's 450 ms (`ISKey::CheckForDoublePress`
1004aa8f, the delta and 200 more), as `crate::presses` has them.

The port (`crate::lasso`, `Selection::{click, found_in, select_found, all_of_kind, boxed}`): all
of the above. A click casts the cursor's ray against the units' models as the original's picker
does (`FUN_0050ec37`, `crate::picker`); only when it meets none does the port also take the nearest
of the person's units whose feet are within 12 pixels, then another's (inspected), then the unit
whose model's box covers the cursor **[port]**. The box and the screen test each unit's model against
the box's frustum (`crate::frustum`), from the end of the frame's filing order; a unit without a
model, or any in the top-down view, is tested by its feet **[port]**. A drag begun on the world keeps the mouse, so its
release selects wherever it is (13).

### 7.2 Saved groups **[sure]**

Each player has 20 saved groups (`player+0x964 + 4·n`, `n` below 0x14, `FUN_005f93b0`), each an
`EESavedGroup` (005f900f) linked to the selection. Four messages, each carrying the group number
at `+0x10`:

| Message | Execute | Does |
| --- | --- | --- |
| 0x83 Create | 004bc51a | the group becomes the selection's members that are alive and placed (`FUN_005f9097` → `FUN_005f652a`: the selection sorted when dirty, then clear, then add each member with `+0x2b` set and a position other than −10000) |
| 0x84 Select | 004bc636 | the selection becomes the group's members, the same filter (`FUN_005f93b0`); for the local player the panel and mode reset, and when the byte at `+0x11` is set the camera centres on the group's leader (`FUN_0051ec85`) |
| 0x82 AddSelection | 004bc2bd | each member of the group the selection lacks is added |
| 0x93 Clear | 004bc403 | a group with members is emptied (`FUN_00555c79`) |

The selection remembers the group it came from (`+0x3c`: Create and Select set it), and a change
formation (0x78) then gives its new formation to that group too. It forgets the group when a unit
it lacked joins it (`FUN_005f9383`) and at every removal (005f9502), which
`RemoveUnitFromSelection_00559e80` also asks for a unit the selection does not hold: any of the
player's units that boards, rots or changes hands. Emptying the selection (005f94e4) keeps it.

Members that died, fell to no hit points or changed owner drop out
(`EESavedGroup::RemoveInvalidUnits` 005f912f: `+0x2b` clear, `+0x3c` below 1, or `+0x18` not the
group's player). The in-game group buttons (`EEUIBSavedGroup::MouseLButtonUp` 0063f85e) send:
Shift, AddSelection; otherwise Create when the button holds no group (`+0x114` clear), Select
with the camera flag clear when it does; a right click on a set button sends Clear
(`MouseRButtonUp` 0063f945). The button's group number is its control index plus 44. The keys
are bound by the main game form's constructor (section 9) **[sure]**: a digit (scan codes 2 to
11, groups 0 to 9) sends Select with the camera flag clear when pressed and with it set when
double-pressed (`EEUIEHKSelectGroup` with its byte `+0x10`, 005d8b36); Shift with the digit sends
AddSelection (the handler at 005d8a13 builds message 0x82, 005d9389); Control with it sends Create
(005d8a72 builds 0x83, 005d93b6, then refreshes the group's button); Alt with it sends Select with
the camera flag set.

**The group buttons [sure].** "SRMControl Group Button01" to "10" (`dbuicontrols` 881..890, type
1015, form indices 212..221, so groups 0 to 9: the digits' groups) are `UIButton`s with the
record's `MGBevels` regions as their normal and pressed bitmaps. Each frame `FUN_0063f9c6` gives a
button whose group has members its leader's (first member's) class picture (`SetIconUnit`
0063fa2b) and clears it otherwise; `DrawPolygons` (0063f782) draws the picture, then the button's
bitmap over it. A left click plays 0x207, a right click 0x208. The port: `Selection::group_button`,
`clear_group` and `group_leader`, `Hud::draw_group_icons`; its leader is the first member still
alive and the person's **[port: the original shows the first member as stored]**. Capture:
`game/compare/port-groups-after.png` (groups 0 and 4 set to the Duke of Wellington).

The port keeps ten groups on the digits 1 to 9 and 0, in the app rather than in the simulation
(deviation: the selection commands it sends carry the outcome, so peers agree on what is
selected): Control with a digit creates, Shift with a digit adds, a digit alone selects, the
same digit again within 450 ms centres the camera on the group's first unit (`ISKey::CheckForDoublePress`
lle:1004aa8f: less than the engine's delta plus 200 ms, the delta 250 as `ISInitialize` is given it
by 005360ca; `crate::presses`), and Alt with a digit selects and centres.
Corrected 2026-12-22 **[sure]**: a create with nothing selected leaves the group (004bc51a), a
create and a select take only units on the map (`SetFromPlacedUnits_005f652a`, so parked airplanes
stay out, though an add keeps them, 004bc2bd), Alt's camera goes to the group just selected
(004bc636), each digit's key has its own time for a double press, and two modifiers together match
no binding. The left button's double press (`EEUICSelectUnits::MouseLButtonDoublePressed`
00643583) acts as the button goes down a second time within 250 ms, on whichever unit of the
person's with hit points is then under the cursor, and its release does nothing. A click on
nothing with any modifier, Alt too, leaves the selection (00403c1e). The time between presses is
the button's own, so a press on the panel, in a form or in a mode counts toward the double press
(`Selection::count_presses`). A patrol point (object 0xdf) is never under a click: 0050f6e2 keeps
it off the picker's list, in the editor too, so `EEMSelectPatrolGroup` (004034d3) is never sent.

### 7.3 Right-click orders (`EEAMouseClick::virtual_3`, 00403cf1) **[sure, with gaps noted]**

A right click on the ground sends a move (`EEMPathTo`, 0x4d) with the formation flags. The unit
under the cursor is picked (`FUN_0050ec37`, the picker flag the selection's citizen bit); one the
person does not see (`IsUnitVisibleToPlayer_00631b64`) counts as the ground unless a remembered
image of it stands there (`FUN_00631ab5` and the player's doppelgangers on its tile). On a unit,
the order is decided once for the whole selection, first match wins **[sure]**:

0. A selection of buildings alone (every member of unit class 2, `CountMembersOfUnitClass_005f65eb`,
   and its kind mask `+0x38` exactly 0x10) sets the panel unit's (`FUN_006631f5`) rally point
   at the click, naming the unit under it or −1 (`EEMSetRallyGoal`, 0x66, Shift's append byte),
   when its class may rally (`class+0x607`); else nothing. Its picker's flag is up only when
   every member is a Town Center, Capitol or Settlement (objects 0x23, 0x29, 0x2b), so only
   their rally may name a tree or other resource; the click must find ground
   (`FUN_0066322b`, water counted only when the selection holds a Dock, object 0x24,
   `FUN_00404ac4`), and no tree is looked for under a ground click. The port:
   `Selection::rallying` (2026-12-14) **[sure]**.
1. A unit on the map that a scenario holds (`+0x33b`) is walked to (the click's point); a unit
   whose class fails `IsTargetableClass_00631a09` gives no order.
2. When the selection's first citizen (`FindMemberOfKind_005f65b7(1)`) or first fishing boat
   (0x40) may gather the target (`CanGatherTarget_00616255`): on the person's own, a damaged
   building (its hit points `+0x3c` below its stats' `+0x144`) with citizens selected is
   repaired (`EEMRepairUnit`, 0x57); a Farm (42) with one granary beside it
   (`FindAdjacentGranaries_0062fb49`, asked only with two or more selected) sends
   `EEMSmartFarmers` (0x8f) on that granary; another building is gathered (`EEMGatherResource`,
   0x51); one's own anything else gets nothing. Anyone else's is gathered.
3. A target of the person's own, or of a player the person is not at war with
   (`player+0x9e4 + slot·4`): a healing panel unit (`class+0x624`, both on the map, the target
   living, `CanHealUnit_00630e07`) heals it (`EEMHealUnit`, 0x92). Another player's is walked
   to (its position). On the person's own: a damaged building with citizens selected is
   repaired; a drop site (`IsDropSiteClass_00404aee`, and the Dock and Navy Yard, objects 0x24
   and 0x41) receives the selection's loads (`EEMDropoffResource`, 0x61), a granary (0x34,
   0x2ba) sends `EEMSmartFarmers` on itself instead; then the first transport bit of the
   selection's mask (0x80, 0x100, 0x200, 0x4000) goes to `SelectGroupMemberForOrderFlag_00403ade`
   (below); then a transport (unit classes 16, 17, 18, 29) on the map and finished is boarded
   by the selection (`EEMLoadTransport`, 0x67, passenger −1); the path point (223) is walked to
   at the click; an airport or carrier (0x42, 0x7e, 0x7f) sends `EEMReturnToBase` (0x90, with
   Shift); one of the selection's own is walked to at the click, anything else at its position.
4. A player at war: a target without stock (a resource type `+0x38`, the world's slot, `+0x40`
   at least 1) is attacked (`EEMAttackUnit`, 0x4c) while it has hit points and walked to (the
   click) when not. The world's stock is gathered, unless the selection has no citizen and the
   target is no animal (`class+0x5d0` 1000): then the panel unit, an airport (0x42) or a carrier
   (0x7e, 0x7f) for a target not of family 0x12, sets its rally on it (0x66), any other walks to
   the click, and with no panel unit nothing is sent.

**[port]** An Airport's or an airplane's rally clicked on one's own whole building with garrison
room is sent with no unit named, the point alone (`orders::rally_on`, for the Rally button and the
right click): NeoEE's own client names the building, and every NeoEE in the game then closes at
the next launch (`notes/original_bugs.md` 8). The airplane flies to the clicked point, where in
the port it flew to the middle tile of the building named: the same place to within the
building's footprint, not to the bit. The building's owner loses one thing besides: a named rally
also calls citizens in to garrison it (004be00d's first goal), and this one doesn't.

`SelectGroupMemberForOrderFlag_00403ade` takes the selection's first member of the transport's
unit class (17, 16, 18 or 29 for 0x80, 0x100, 0x200, 0x4000; `FindMemberOfUnitClass_005f658e`):
none, nothing; the target being that transport, finished, the rest of a selection of two or more
boards it (0x67, −1); the target of the transport's object, two or more selected, on the map and
finished, the selection boards it; otherwise a finished transport picks the target up (0x67
naming the target as its passenger).

`EEMDropoffResource::Execute` (004b586f) makes an active group of the sender's selection and
dispatches a gather goal with the building as its storage as group action 4011
(`notes/citizens.md` 7.2, `game::behavior::dropoff`).

The port (`crate::orders`: `decide` on `Party` and `Target`, `Selection::order`) decides as
above, the units under the cursor taken by their feet (12 pixels) and an unseen one dropped by
`select::in_sight`, whose remembered buildings stand for the doppelgangers **[likely]**. Then
an order whose message the original runs on the selection's list (attack, gather, repair, drop
off, smart farmers, heal, the selection's load) goes to every selected unit as its member, first
and last marked (`orders::on_list`, 2026-12-14; the last member's run sorts the selection where `Execute` does): the
simulation's `Execute` (`game::selection_orders`, `game::group_load`) splits off the members
that cannot carry it out as the original does, and over the original's protocol the members go
as one packed selection and one order, as the original's client sends them; so does the return
to base (0x90, whose `Execute` 004bc0f7 walks the selection: `game::group_move::RETURN_TO_BASE`
members, each applied as its plain order). Before, the port
gave each unit the order it could carry out and walked the rest itself, which over NeoEE sent a
selection and an order per unit, past the client's rate limit of eleven messages a second;
a pick-up is the target's own `Action::Load`; a rally is `Action::SetRally` at the click's tile.
A citizen selection's click on the ground, when the picker found nothing, takes the first unit
on the clicked tile whose class has `+0x619` (a tree) as its target, if the person has explored
the tile (`FUN_0066322b`'s second half gives the tile record, its list at `+8`;
`TileIsExploredByPlayer` 00404a8a): `orders::tree_under_ground_click`, the list in unit order
**[likely]**. The rally carries the exact point under the click, sent ahead as `Action::ClickPoint` when it
is off its tile's centre, as the panel's aimed rally does (2026-12-14). The rally names the unit under the click (`Action::SetRally`'s `target`,
`notes/actions.md` 5.4). A tree the picker found (class `+0x619`) for a selection with no
citizen (kind mask bit 0 clear) goes through `FUN_005f6454` (00404155): a 17-flag table starts all
set and each member's class slot 10 (`BuildTileAllowanceTable` 0061e60c) is ANDed into it
(`FUN_0044e4ba`); when entry 4 (the forest path kind) is still set, every member may walk
through forest, the tree is dropped and the click counts as the ground (`orders::tree_dropped`,
`routes::allowance`) **[sure]**. The
click's marker effect (`FUN_004fb6d4` with 0xd1 or 0xd3) is `crate::confirmations`.

Shift **[sure]**: bit 0 of the click's key state goes into the move (`+0x1e`), attack, gather,
repair, smart-farmers and return-to-base messages (`+0x14`) and the rally's append byte (`+0x20`);
bit 1 (Control) clear sets the move's no-engage byte, in every `EEMPathTo` the click builds (to
the ground, to a unit, after a drag) and in the minimap's (00403542): a Control right click is
an attack move, its members fighting what they meet (`AttackMoveEnabled`). The port sets
`game::group_move::ENGAGE` from Control in `Selection::walk_group` (2026-12-14); before, every
move it sent was no-engage. The minimap's move also sets "facing required" (`+0x1d` 1) with the
yaw from the selection's bounds' centre to the clicked point itself, not its tile's centre
(`Selection::order_to`, 2026-12-14). Boarding, the drop-off and healing carry no flag. The
port's Shift with a right click sends the attack, gather, repair, return to base and rally as
`Action::Queue` (`orders::shifted`), and a move with its queue bit, so a Shift right click on the
ground queues a waypoint; smart farmers' flag is never read (`EEMSmartFarmers::Execute`
004be8b4). A placed building and a rally point aimed from the panel with Shift append
(`Queued::Build`, `Queued::Rally`).

The move itself **[sure for the fields; likely for the facing]**: a walk to the ground, or to a
unit (its exact position `+0x13c`, `+0x14c`, or its tile's centre without a body), is one
`EEMPathTo` for the selection: the point, the facing yaw the caller passes (`param_6`), no-engage
`+0x1c` from bit 1, facing required `+0x1d` from the caller (`param_5`), the shift `+0x1e`, and
the formation byte `+0x1f` 0 (set only on the caller's formation path, `param_7`). The minimap's
(00403542) yaw is `UMArcTan2(−dx, dy)` from the selection's bounds' centre to the point, its
`+0x1d` 1. The port (`Selection::walk_group`, 2026-11-27) sends the walkers as one move on the
selection, an `Action::GroupMove` per unit, first and last marked: the exact point under the
cursor on the ground (`param_1`, `param_2` of 00403cf1 into the `EEMPathTo`; the pick
`PickMapPointAtScreen_0066326e` falls back to the tile's centre only when its mesh pick finds
nothing; the port meets the terrain mesh as `EEMap::PickTileUnderRay` 005189ac does,
`select::pick_point` and `view::terrain_pick`, see 7.3.1; the
minimap's order sends the tile's centre) or the unit's position, the minimap's yaw from the walkers' box, the formation, Shift's queue bit,
the formation byte 0; the simulation runs it as the original (`game::group_move`), so the
walkers no longer keep a group pace. An inferred order goes to every member and the
simulation's `Execute` splits off the rest (above). The facing byte is sent since 2026-12-02
(7.3.1).

#### 7.3.1 The right button's drag (`EEUICCommandUnits`) **[sure from the code]**

The arrow the drag draws (`DrawPolygons` 00641630) is a single textured quad (`FUN_006413e6`
builds the model, `FUN_006418b1` loads `textures\Unit Facing Arrow`), drawn by `view::facing_arrow`
through the same command list as every other effect, so the software, OpenGL and Metal frames
show it alike. **The placement [sure, read from the assembly]:** a fresh `GETransformation`,
`SetOrientationYPR(+0xc8, 0, 0)` (the facing, copied from `+0xb4` by the control's update at
6413c8, which also copies the dragged flag `+0xb9` to `+0xcc`; the arrow is drawn only while
`+0xcc` is set), its translation the press's ground point (`+0xa8..+0xb0`, not lifted), assigned
to the model's transformation (`+0x48`), the model's scale (`+0x128`) the camera's zoom level
`DAT_00918db0` plus 0.5 (`DAT_00824ad0`), then `PrepareTransforms` and the rasterizer's
`Draw(model, viewport, 1.0, ortho)`. **The state:** the global viewport `008d2768`'s depth range
is set to 0..0, `SetZBuffer(2)` (test, no write), `SetZCompare(1)` (less), ambient white at
intensity 1, lighting off; all come back after (the range 0..1 and the saved viewport, ambient,
z mode, compare and lighting). The arrow therefore lies over everything the scene drew. The
material's blend and culling are not set by the control (**[port]** alpha blending, no culling).

The world's right button is the control `EEUICCommandUnits` (control type 0x3f0; its owner is the
form's `EEAMouseClick`, whose slot 3 is `IssueRightClickOrder` 00403cf1). Its press, move and
release are `crate::command_drag`:

- **Press** (`MouseLButtonDown_00641c7f`, the control's slot 34): the ground under the cursor is
  found (`PickMapPointAtScreen_0066326e`, with its water flag set: 641cc8 pushes 1) and kept at
  `+0xa8`, the cursor's pixels at `+0xa0`. **The pick [sure, read from the code]:**
  `FUN_0051237d` (`EEMap::GetLocationAt`) unprojects the pixel to the viewport's near and far
  depths (`FUN_00512075`, a line from near to far, direction their difference) and calls
  `PickTileUnderRay` 005189ac: with the flag, the line's point at height 0 (`SolveForZ`) when
  its parameter is 0 to 1 and a tile lies under it; then `GETerrainMesh::Intersects` 1003be69
  (below), whose hit replaces the water's when nearer (its parameter smaller) or when the water
  found none; the tile under the final point is the return value, and 0 when the ray hit
  neither. Only a 0 return takes the fallback: the centre of the tile `FUN_00511f4d` finds,
  `+0.5` each way, with `GetMeshZ` for its height. `Intersects` walks the tiles under the ray's
  footprint from the tile holding the ray's origin (after each tile, along x when the ray crosses
  that tile's x edge on the side it travels within the tile's rows, else along y, until the
  steps taken pass the tiles between the origin's and the far point's), and ends at the first
  tile whose two triangles it meets (`DoesLineIntersectTile` 1003c71d): `(x, y)`, `(x, y + 1)`,
  `(x + 1, y)` and `(x, y + 1)`, `(x + 1, y + 1)`, `(x + 1, y)`, so split along the diagonal
  from `(x, y + 1)` to `(x + 1, y)` (the pick's mesh only: `GetMeshZ`, 1003b6ac,
  read in the disassembly 2026-12-03, splits from `(x, y)` to `(x + 1, y + 1)`, testing
  `fy < fx`, so the heights the simulation reads use the other diagonal **[sure]**;
  `Map::height_at` follows it, its steps and stores included, `rts_engine::map`), hitting only
  with parameter at most 1. The port: `view::terrain_pick`.
  `+0xb8` is whether any selected unit's class (`class+0x4b4`) is one of 4 to 8, 10, 13 to 18,
  21 to 23 or 26, the soldiers, ships and aircraft; the walk stops at the first. A press that
  finds no ground tells the order maker (0, 0, no ground, the key state, 0, 0, 0) and keeps
  nothing.
- **Move** (`MouseMove` 0064198c): with such units selected and no drag yet, the press becomes a
  drag when the squared pixel distance to `+0xa0` passes the square of 0.02 of the screen's
  height (`DAT_00833de0`, a single float 0x3ca3d70a). Once a drag, each move sets the facing
  `+0xb4` to `AngleToPoint_0064138b(press ground, the cursor's ground)`, that is `UMArcTan2(
  -(dx), dy)`, the cursor's ground being where its view meets the plane through the press's
  height (`GE3DLine::SolveForZ` at `+0xb0`).
- **Release** (`MouseRButtonUp` 00641b53): the press's ground point is picked again from its
  pixels. A press with such units selected that never dragged takes its facing from the centre of
  the selection's bounds (`EEGroup::GetBounds`) to that point and counts as a drag from here.
  The order maker is called with the point, whether it was found, the key state, **whether it is
  a drag now**, the facing (`+0xb4`, which a click with no such units leaves as it was, 0 at
  the start), and **whether it was a drag before**.
- **The order maker** (`IssueRightClickOrder` 00403cf1): a drag before the release skips
  everything it reads under the cursor and sends one `EEMPathTo` (0x4d) to the point, with the
  facing at `+0x10`, "facing required" (`+0x1d`) 1, the shift flag (`+0x1e`) and "use formation"
  (`+0x1f`) 1 (so the group keeps its formation's speed, `game::group_move::KEEP_FORMATION`).
  Otherwise its walks carry the facing and "facing required" as the control left them (1 with
  such units selected, since the release made it a drag, else 0) and "use formation" 0.

The port: `Selection::right_down`, `right_moved` and `order` keep the control, and `walk_group`
puts its facing in the move (`FACING_REQUIRED`, `KEEP_FORMATION`). Before 2026-12-02 a right click
sent facing not required, and worked the facing out from the walkers' bounds, which is the same
angle for a plain click on the ground with soldiers selected; with citizens it sent that angle
where the original sends the last one the control kept (0 at the start). **[gap]**: the facing
arrow drawn while dragging (`DrawPolygons` 00641630 with the "Unit Facing Arrow" texture,
`FUN_006418b1`, and the "Unit Direction Model", `FUN_006413e6`), and a plain ground click's
exact point (the port sends its tile's centre).

### 7.4 The minimap's mouse (`EEUIMiniMap`) **[sure unless marked]**

A left press on the minimap captures the mouse. While the button is held, every mouse move
(`MouseMove` 0065eabd, unless the flare is being aimed, mode 0x16) and the release
(`MouseLButtonUp` 0065e980) queue the minimap action with flag 0 through
`QueueCameraMoveToMouse_0065eafa`: the mouse's offset from the minimap's origin over the
screen's size times a constant gives a point in the minimap's unit square, and a point that
fails the inside test is held to the bounds `SetupForMap_0065ec44` took from the map's corners.
The action (`EEAMiniMap`, vtable 008358b4; its `Execute` at 0040352c, read from the user's
`Empire Earth.exe`, is a switch on `+0x14`) moves the camera there for flag 0 (0040373e): the
point, or the corner of the map's nearest tile when it falls off the map, plus half a tile along
both axes, moved onto the map's edge planes it lies on or past (left, else right, then front,
else back), then `CenterOn` with the zoom kept (`crates/app/src/scroll.rs` `centred`). A right press (`MouseRButtonDown` 0065e853) queues flag 1 with the key
state; 00403542 turns the point into a tile, snapped to the map (`TileAtPosition_005185ca`) when
it falls off it, and then, when every member of the selection is of unit class 2
(`CountMembersOfUnitClass_005f65eb`) and the selection's kinds (`+0x38`) are 0x10, sets the first
member's rally goal there (`EEMSetRallyGoal`, 0x66, Shift appending); otherwise it sends the
selection a path-to (0x4d) with "facing required" (`+0x1d`) set and the formation byte (`+0x1f`)
clear, the facing from the group's bounds' centre to the point (not the tile's centre it moves to), Shift's append bit and bit 1's no-engage byte, as a right click on the ground does.

The port (`crate::minimap_mouse`, `Hud::route`, `Orientation::clamped_point`,
`Selection::order_to`) drags the camera from a press until the release wherever it falls, holds
the point to the map's square, and on a right press sends a selection of buildings' first one's
`SetRally` (`Action::Queue` with Shift) or the formation's walks. Its buildings test is the unit
class alone **[likely: what kind 0x10 is was not read]**.

**The Cancel button [sure].** "SRM Cancel UI Mode" (3226, form index 244, type 31, hidden in the
data) is shown by the main group's update exactly while the form's interface mode `+0x5c0` is
non-zero and `DAT_00918ea0` is clear (`FUN_00651709`); its press is `EEUIEMGCancelUpdateState`'s
cancel, as Escape. The port (`hud::CANCEL_MODE`, `Hud::moded`, set from `Session::aim` or
`flaring`; its press clears both and the wall's start; test `hud::tests::the_cancel_button_shows_with_a_mode`)
draws and takes clicks on it only then.

The edge scroll stops while the grab scroll holds the view (`SetEdgeScrollDirections` 004051a0
reads the byte `FUN_005c8f00` sets on the middle button's press and clears on its release).

**The flare [sure unless marked].** Alt+F (`EEUIEMGFlareMode::ProcessEvent` 00649b51) sets the
main game form's UI mode 0x12 (`FUN_0064fc01`) and shows "SRM Cancel UI Mode" (`dbuicontrols`
3226, form index 244). The mode's mouse handler (`SendFlareAtPoint_00658ee3`) sets the mouse
mode 0x16 and, on a press of either button over the world, takes the tile under the mouse
(`FUN_0066322b`) and sends `EEMSendFlare` (type 0x9c, `FUN_00659ca2`: the tile's x and y as whole
words; `ExportMessage` 004bd5e3, `ImportMessage` 004bd674), then sets the modes back to 0. In
mode 0x16 the minimap's moves leave the camera (`MouseMove` 0065eabd) and its release, when the
mouse is over the minimap and the point under it is on the map (`MapGetTileAtPoint_0040dd00`),
sends the flare there instead of moving the camera (`MouseLButtonUp` 0065e980). `Execute`
(004bd6db) raises a minimap flare (`MinimapFlare_0055eda6`, kind 3) for the sender and for each
player on its ally list (`player+0x884`), and calls each ally's slot 38: nothing for a human
(00474e82 returns), and for a computer player still in the game its combat manager's
`RespondToAttack` (0047111d, from 0043d724) with the sender, the tile and five flags set.

The port: `game::flares` (`Action::Flare`, wire and save tags of its own, the original's 0x9c
both ways), `Session::flaring` from Alt+F (`crate::hotkeys`), `main::flare_aim` for the world's
press, `minimap_mouse::flare_step` for the minimap's release, and `main::show_flares`, which
shows the person each flare that reaches them as the triggers' flares show
(`Presentation::flare`, an event Space visits). Escape cancels the aim.

**The minimap's flash [sure, read with the disassembly].** An announced attack or flare
(`EEPPlayerEventList::Announce` 0055f14c, the local player's only, after its sound or without
it when the last announcement's still plays) calls `FlashMiniMapAt_0055f255`: the main screen's
flash point (`+0x1216c`, `+0x12170`) becomes the event's tile as floats, the flash goes up
(`+0x12185`), and the list's flash time (`+0x18`) is 10000.0 (`0x827c60`), or 20000.0
(`0x82c40c`) for a flare. One flash at a time: a later announcement moves it. The player's
upkeep (`UpdateAlerts_0055f4f7`) takes the step's milliseconds off the time and at or below 0
lowers the flash (`FUN_0055f495`, the local player's list only). An alert (kind 2) shows its
text and does not flash. `EEUIMiniMap::DrawPolygons` (0065df8a) draws the flare bitmap at the
point while the flash is up, its tint switching between two colours each frame (`+0xe1`). The
port: `game::noises` carries each announcement's tile, `main::world_announcements` flashes
there (`Presentation::flash_at`), and `stage::flares` draws the square in its two tints. The
tints are `GEBitmap::SetColor` colours set once as the program starts and never written again:
`DAT_009432c0` red (1, 0, 0, `FUN_0065de10`), drawn while `+0xe1` is set, and `DAT_009432b0`
white (1, 1, 1, `FUN_0065de40`), the bitmap's own colour. `+0xe1` is set on every frame nothing
flashes, so a flash starts red, and flips after each frame it draws. The bitmap is the flare's
texture at 0.75 of its size, centred on the point (`0065e432`; `crate::minimap_flare`). The
minimap's two other bitmaps (`+0x128`, 128 texels square, and `+0x12c`, 64) are no markers but its
ground and its cell layer, named by the asserts of `RTSMiniMap::RTSMiniMap` 005197dd
(`notes/rendering.md` 10.10). Allies are the players
at peace with the sender both ways **[port]**; a computer ally answers through
`RespondToAttack` (`computer::respond`, at the computer players' next step).

### 7.5 The kind masks and the hover pointer **[sure unless marked]**

**Kind masks.** `EEUnitClass::EEUnitClass` (0061c35b) gives each class a mask at `class+0x4dc`
by its unit class: 0 the path point (object 223) 0x20, else 0; 1 (resources) 8; 2, 19, 21, 24, 25
(buildings) 0x10, but 2 (a fighter) for the guard towers (`class+0x61e`, objects 47 and 461 to
466) and objects 66, 67, 126, 127 and 606; 3, 4, 5, 7, 8, 10, 15, 23 (fighters) 2, or 0x8002 when
the line of sight (`+0x460`) is below the range (`+0x420`); 6 (citizens) 1; 13, 14, 26 (priests)
4, but 2 for object 216; 16 0x100, 17 0x80, 18 0x200 (land, helicopter and naval transports);
22 (fishing boats) 0x40; 29 (the Fortress) 0x4000. On top, what it fits in: 0x400 a helicopter
(`+0x601`), 0x800 a land transport (`+0x602`), 0x1000 a naval one (`+0x603`), 0x2000 the Fortress
(`+0x604`). A group's mask (`+0x38`) is its members' or-ed as each is added
(`EEGroup::AddUnit` 005f62fd). It never goes stale: taking a member out (`RemoveUnitAt`
005f6ec9) counts its class down, and at 0 drops the class from the group's map and calls the
group's slot 8 (`[vtable+0x20]`, 005f6dca in all four group vtables), which zeroes the mask and
ors in every member left; clearing the group (005f6dfc) zeroes it. So the mask is the or of the
members' at all times **[sure: disassembled]**, and the port's `kinds::of_selection` takes that
or when asked. `FUN_0062a7b6` says whether a selection mask boards a target's: a
transport bit with its fits bit.

**The hover pointer.** Each frame with no mode (`+0x5de` clear) the main game form calls
`PickHoverPointer_0065029e`, which sets the pointer number (`DAT_009197a8+0x98`) to 0 unless the
selection's leader (its first member) has hit points, its mask is not 0 and the mouse is over a
listed unit. A unit a scenario holds (`+0x33b`) gives invalid (2). Otherwise, with the target's
mask not 0, it asks in turn, a later non-zero answer replacing an earlier one, with the target
unseen when `IsUnitVisibleToPlayer_00631b64` says so:

| Asked when the selection has | Function | Answers |
| --- | --- | --- |
| 0x10 | `HoverPointerForKind10_0064eb64` | over an enemy at war whose mask is neither 0 nor 8, when a member whose mask is exactly 0x10 has an attack: attack (1) when one of them is finished, else invalid (2) when the target has an attack |
| 4, or a healing leader (`class+0x624`) | `HoverPointerForHealers_0064f232` | targetable (`IsTargetableClass_00631a09`); over one's own or a player at peace: heal (18) when `CanHealUnit_00630e07` agrees, board (11) over one's own finished transport it boards; over an enemy: convert (10) when a priest's slot 55 agrees, protected (16) when it reports protection, else the attack test |
| 0x40 | `HoverPointerForGatherers_0064f1e0` | gather (4) when the first fisher may gather it (`CanGatherTarget_00616255`) |
| 1 | `HoverPointerForCitizens_0064ec5f` | gather (4) for the first citizen; another's: at war and with hit points, attack (1) when the first citizen may attack it; one's own building (or objects 66, 67 or a tower): build (5) when unseen or damaged; one's own finished transport it boards: board (11), or build (5) for a damaged Fortress |
| 2 | `HoverPointerForSoldiers_0064f128` | one's own: board (11) as above, else patrol (20) over the path point; an enemy at war: the attack test, whose attack becomes no sight (7) over an unseen target with a 0x8000 member |

The attack test (`HoverPointerAttackTest_0064ee0f`) answers 0 over a resource (mask 8) or over a
seen unit without hit points; else for each member, or for each plane parked in a member that is
an airport or carrier (objects 66, 126, 127), that may attack the target (`CanAttackTarget_004c02a3`:
an attack in its stats, a target class that may be targeted, and a family table entry above 0),
attack (1) when one stands at or beyond its minimum range (`class+0x41c`, squared, against the
squared distance in three dimensions to the target's tile centre, or its model's centre), too
close (3) when all such are nearer, and 0 when none may.

The port: `crate::kinds` (the masks, `boards`, `targetable`, `pickable`), `crate::hover` (the
frame, the five tests and the attack test), `game::pointing` (`World::{may_attack, may_gather,
may_convert, is_healer, may_heal_now}`). Not ported: the protected conversion (the port's
conversion test gives no protection flag) and the parked planes, which the port does not measure
in their airport's place **[gap]**; the target point is the tile's centre for every unit
**[port]**, and unseen is `select::in_sight` false **[likely]**.

### 7.6 Where the camera and input work stands (2026-11-28)

The milestone is measured by `notes/camera_input.md`'s list. Next, by what the list leaves:
the right click by the kind masks (`IssueRightClickOrder` 00403cf1 with `crate::kinds`, then
drop-off 0x61, smart farmers 0x8f, rally on a unit, `SelectGroupMemberForOrderFlag_00403ade`'s
transports by kind, 0x90); the camera's glides (`SetTargetKey_0051e79c` for `CenterOn` and
`SetZoom`) and the scroll's ground-ray limits (`Scroll` 0051e2e6, `GroundPointAlongRay_0051d5af`);
`EEACenterCamera::Execute` 00401e3f; the box against the models' frustum
(`PickEntryInsideFrustum_0050e813`). The closest aircraft, the click's ray and 0x50's `Execute`
are ported (`notes/camera_input.md` 6).

## 8. The random-map setup screen

The single-player menu's Play Random Map button (`dbuicontrols` 360) runs
`EEUIESPERandomMap::ProcessEvent` (005d817a) **[sure]**: it copies the remembered options
(`DAT_00918eac`) into the lobby's (`DAT_0091881c`, an `EEGameOptions`, `notes/players.md` 6),
fills three player blocks (the person in block 0 as type 1, named from the player-name box or
string 0x5048 when it is empty, colour 0, ready and local; block 1 a computer player, type 0,
colour 1; the other fourteen from a template), opens form 26 ("Multi/Single Setup
Screen(Lobby)") and starts a local `EEServer` that the form's events send option messages to.
Single player is the multiplayer lobby with one human.

**The person's name (8.0) [sure unless marked].** The single-player menu (form 6) has a Player Name box
(3117, white on black in a border two pixels wide). The form's opening (005d80b8) fills it with the
options' Player Name (`0x919308`, the LAN lobby's too). Play Random Map (005d817a) reads it back:
empty, the person plays as "Human" (string 0x5048); otherwise it becomes the options' name and, if
`EEIsValidName` (004031e8) refuses it, string 0x2714 shows and the setup does not open. The slot
then reads that name (`GetLobbyPlayerTypeLabel` 005cc757), and the game's players are called by it
and, the computers, "Computer" (0x7621). `menus::name_box`, `Lobby::name_person` and
`sim::name_players`; the port writes the options file at once, where the original's registry is
written with its other options **[port]**. A box left empty goes with the game's settings
(`Extras::unnamed`), so the person is "Human" in the game too.

Every control is given its record's background and border (`CreateControl` 1006910b), so an edit box
stands on its own fill in a sunken border (`Hud::draw_edit_box`).

**The player blocks [sure for the fields, likely for their names].** Each of the sixteen 0x38-byte
blocks (`FUN_0052478b` makes one, `FUN_005247d4` copies it) holds the type at `+0`, the name at
`+8`, the slot at `+0x20`, the colour at `+0x24`, the team at `+0x28` (0 for none), a citizens
count at `+0x2c` (shown one-based), a local flag at `+0x34` and ready at `+0x35`. The type labels
(`FUN_005cc757`) give 0 a computer player (string 0x7621), 1 and 2 a human's name, 3 an open slot
(0x7620) and anything else a closed one (0x7622). The single-player type combo has two entries
that `EEUIELEChangePlayerType` (005ca51d) maps to types 1 and 2 in its local branch; in the
host's branch `FUN_005c9268` maps an entry by the slot's list (open, computer, closed and so on).
A slot no person holds gets the list Open, Computer, Closed (`LobbyFillPlayerTypes_005cc8a5`
list 1) alone and for a host **[sure]**.
`FUN_005cc14a`, which fills a row's controls, enables them only for slots below 8, so the form
serves eight slots **[sure]**.

**A name's colour [sure unless marked].** `LobbyShowName` (005ccca7) colours the slot's list text
and name label white, both green for an observer's block (type 2); in a saved game's room
(`DAT_00918bf4` 2) an open block (type 3) instead gets its label yellow (1, 1, 0), or red (1, 0, 0)
when its saved type `+4` is 1, a person the file seated there **[likely: the red's `GEColor` store
loses its target in the export; the label's is the one that fits]**. The port:
`Lobby::name_colour`, through `Hud::draw_backed_label_in`, an observer's label green.

**A slot's controls [sure].** The colour button steps the colour up (`EEUIELEIncChangeColor`
005ca237) or down (`EEUIELEDecChangeColor` 005ca33e), wrapping over 0 to 15, and sends player
message 2; the team combo sends message 3 with the entry chosen (`EEUIELEChangeTeam` 005ca44a);
the citizens combo message 4 with the entry plus one (`EEUIELEChangeCitizenBonus` 005c992b); the
ready box message 5. The form has no civilization control: the premade civilizations
(`dbpremadecivs`) are chosen elsewhere, behind the "custom civilizations" box and form 35, not
read **[gap]**.

**The game's options [sure].** Each drop-down sends an option message with its kind and value
and stores the value in the lobby's copy (`DAT_00918bf0` is options `+0x3d4` and so on):

| Control | Handler | Kind | Option | Values |
| --- | --- | --- | --- | --- |
| Game Type | `EEUIELEGameType` 005cf2e5 | 0 | `+0x3d8` | entry 0 random map; entry 1 opens the saved games' list and entry 2 the scenarios' (form 4); the value is 1 for a scenario, 2 for a saved game |
| Map Size | `EEUIELEGameMapSize` 005cf249 | 1 | `+0x3dc` | 0 to 5, named by strings 0x7404 + size |
| Map Type | `EEUIELEGameMapType` 005cfb5b | 2 | `+0x3a8` | the generator's name (`EERandomMap::GetGenerator` 0066d650) |
| Resources | `EEUIELEGameResources` 005cfaad | 3 | `+0x3ec` | a `dbstartingresources` preset, named by its record's string |
| Starting Epoch | `EEUIELEGameEpochStart` 005cf994 | 4 | `+0x3e0` | 0 to 13 and 14 for a random one, named by 0x75c1 + epoch |
| Ending Epoch | `EEUIELEEpochEnd` 005cf8e8 | 5 | `+0x3e4` | the epochs from the starting one |
| Unit Limit | `EEUIELEGameUnitLimit` 005cf7db | 6 | `+0x3f0` | `dbworld` 26's low end plus 50 × entry |
| Wonders | `EEUIELEGameWondersForVictory` 005cf73f | 7 | `+0x3f4` | 0 (string 0x7648) to 6 |
| Variant | `EEUIELEGameVariant` 005cf682 | 8 | `+0x3e8` | the variants whose loaded flag `+0x80` is set (`dbgamevariant` `listed`) |
| Difficulty | `EEUIELEGameDifficulty` 005cf5d6 | 9 | `+0x3f8` | below 3, also kept at `DAT_009193f0` |
| Game Speed | `EEUIELEGameSpeed` 005cf53a | 10 | `+0x3d4` | below 4 |
| Reveal Map, custom civilizations, Lock Teams, Lock Speed, Cheat Codes | 005cee29, 005ceed9, 005cf039, 005cf199, 005cf0e9 (controls 2716 to 2720) | 0xd, 0xc, 0xe, 0xf, 0x10 | `+0x403`, `+0x406`, `+0x401`, `+0x402`, `+0x404` | the check boxes |
| Victory box | `EEUIELEChangeVictory` 005cac08 | 0x11 | `+0x400` | the check box |

A new starting epoch raises the ending epoch to it when it is below, the random epoch counting
as 0, and refills the ending list from the starting epoch (`FUN_005ce2c4`); the ending combo's
entry is the epoch less the starting one unless the start is random. `FUN_005cd0f3` sets every
control from an options value and shows the same strings in the labels the game swaps in when a
player may not change them (the hidden "... Label2" controls, a closed combo's row). The lobby's
fresh defaults are `EEGameOptions::SetLobbyDefaults` (00524ed6): random map, the first
generator, size 1, random starting epoch to the last, the last resources preset, the first
variant, the unit limit from `dbworld` 27, 3 wonders, speed 1, victory off; the bare constructor
(00524987) has victory on **[sure]**. The remembered options (0052a19a) never carry `+0x400`,
and the Victory Allowed box, like Record Games, is hidden for everyone (`FUN_005cd0f3` hides both
with their bitmaps and labels), so a game alone has victory on **[sure]**.

**Start [sure].** `EEUIELEStart` (005c9b91) runs the checks of `FUN_005c9d54` and, when they
pass, closes the lobby to new players, seeds the C runtime's generator from the clock, sends the
start message (0x5d) carrying a random number, and builds the game from the options
(`FUN_0052bc48`). For a random map the checks are, in order: fewer than two blocks of type 0 or
1 refuses (string 0x274f, 0x2719 in multiplayer); none of type 1 refuses (0x274a); two type-1
blocks in one colour refuse (0x2720; the loop looks at type 1 only, so computer players may
share a colour); and when block 0 has a team, every other playing block on it refuses (0x76cb).
A refusal shows a message box (`FUN_0065c6a9`).

**The other game option boxes (forms 6, 2026-12-12) [sure].** Five check boxes of the same
shape as Record Games send game option messages and keep the state, each only when it differs
from the kept byte: Reveal Map (record 2716, caption 30283, `EEUIELEGameRevealMap` 005cee29,
option 0xd, the options' `+0x403`), Allow Custom Civs (2717, caption 7170, `EEUIELEGameTeamIslands`
005ceed9, option 0xc, `+0x406`: the flag `EECivilization::CanAfford` reads, so the handler's
name is a misnomer), Lock Teams (2718, 30282, 005cf039, 0xe, `+0x401`), Lock Speed (2719, 7103,
005cf199, 0xf, `+0x402`) and Cheat Codes (2720, 30284, 005cf0e9, 0x10, `+0x404`). The port
(`lobby_messages::Check`, `Lobby::press_check`) keeps them in `Extras::checks`, which travel in
the setup text, start at the loader's defaults (custom civs and cheats on) and are remembered
with the other options (`game_options.rs`); a generated game takes custom civs, reveal map
(`World::reveal_map`), lock teams and cheat codes (`world_options`) from them (`sim::LobbyFlags`).
Lock Speed takes the keypad's speed away (`Session::speeds`: `EEUIEMGChangeGameSpeed` 0064a2a3
sends nothing while `DAT_00918812` is set).

**The port** (`crate::setup`, `crate::lobby`, `crate::skirmish`). The setup keeps eight slots
and the options above with these rules, the checks in that order, and its settings travel to
the started game as one argument (`--random-map`). The screen draws form 26 from the databases
and, over it, each slot's player, team and colour swatch (`dbcolortable`), the
options' values in the original's strings; the form draws its own check boxes and Start. The
Cancel button returns to the single-player menu. What shows depends on whose screen it is (below). Start builds the map from the user's scripts for the playing slots in
order (world slots 1, 2, ...), paints and places it, gives every player the preset's stockpile
and the starting epoch, and runs it with computer players at the chosen difficulty. Deviations:
the map types are the scripts at the top of the scripts folder; a random starting
epoch is drawn from the setup's seed; players on one team start at peace and everyone else at war
**[guess for all]**. A refusal shows the message box (5.1): the first two checks exclude each
other, the colour check runs whatever they found and raises a box for each human after the first in
a colour taken, and the team check speaks only when nothing else did; with too few players a room
says it in its own string (0x2719). Chat works over the network (8.1).

**Whose setup screen it is (2026-12-12, screens21) [sure].** Three events open form 26: alone
(`EEUIELEActivateSinglePlayer` 005cecd9), for a host (005ce4bd) and for a guest (005ceb65).

| | Alone | Host | Guest |
| --- | --- | --- | --- |
| Picture (`dbuiback`) | 162 | 137 | 137 |
| Ready, PING, the chat and its log | hidden | shown | shown |
| Cheat Codes box | shown | hidden | hidden |
| Start | shown | shown | hidden |
| Game Type | a label | a list | a label |
| The other options | lists | lists until the host is ready, then labels | labels |

`FUN_005cd0f3` swaps each option's list for its "Label2" text and, for a scenario or a saved
game, hides the map size and type with their captions. `FUN_005cc14a` fills a row: the name is a
list for a slot no person holds (and, over the network, for the host and for one's own), else a
label; the team a list for one's own block and the host's computer players; the colour a button
for one's own block, a plain coloured label for another person, and nothing for a computer
player; the citizens a list for whoever may change the options. The ping shows for every person
but the one in block 0. Difficulties read Easy, Medium and Hard (`DAT_008afd3c`: 0x763d, 0x7628,
0x763e); every option's list starts at its first entry (`FUN_005ce77d`).

The lobby a game alone opens has block 0 the person, block 1 a computer player and **every other
block closed**, in the colours at `DAT_008a55f0`, and **every block starts with 5 citizens**:
the host's own connection writes `dbworld` row 48 into each block's `+0x2c`
(`EEHost::HandleClientConnectionRequest` 004c26ff). The port used to leave the count unchosen,
which placed all twenty of the script's citizens. Over the network the other blocks start open.
`crate::lobby::Lobby::dress` and `draw_slot`, `crate::setup::Setup::new`; drawn for each role by
`menus::tests::the_setup_screen_draws_for_comparison` (`port-setup-{single,host,guest}-1024.bmp`).
The civilization's box the port had put in the Ping Status column is gone (2026-12-20): nobody
starts with a civilization, and each person chooses one as the game starts (15.1). Still
different **[port]**: the host cannot boot a person from the list. (A person's own list with Observer is ported, below.)

**Observers (2026-12-14)** **[sure for the lobby, likely for the map]**. The retail game offers
them. `LobbyShowHostRow` (005ccee2) and `GetLobbyPlayerTypeLabel_005cc757` give a random map's
(`DAT_00918bf4` 0) local block (`+0x34`) list kind 3, its name and "Observer" (0x762a,
`LobbyFillPlayerTypes` 005cc8a5), and `LobbyShowName` (005ccca7) shows that list for the local
block of a game over the network (`DAT_00918c24`) while it is not ready; alone the block shows
a label, so a single-player game has no observer. Choosing the entry (`EEUIELEChangePlayerType`
005ca51d, its local branch: entry 0 type 1, entry 1 type 2) changes the own block and sends the
host an `EEMPlayerInformation` (005d024b: field 0, the block, the type; 0xaa,
`lockstep::original_lobby_change`). The WON room has its own observer box (room option 4,
`lockstep::original_room`), which the port's room shows and sends. A block of type 2 becomes a
world player like a person (`CreateGame_0052599b`), out of the game from the start with the whole
map in sight (`game::create_game`, `SPECTATOR`), and the random map is handed only the players
not out (`Seats::viewer_place`): an observer gets no start **[likely: the generator's count is
that vector's]**.

**The port** (2026-12-14): `setup::Kind::Observer` is a person (`Kind::person`) who takes a
world player (`Kind::seated`, `setup::world_player`) but does not play (`Kind::plays`, Start's
count); the skirmish seats it in block order with no start, the generator placing the players
not out and their units going to their world players (`skirmish::world_owners`), its camera the
map's own; `sim::lobby_seats` gives it `SPECTATOR`, so `seat_lobby` puts it out with the whole map
in sight; the WON game's block kind 2 becomes it (`won::game`). The setup screen's own list over
the network went with the port's own room (8.1, 2026-12-14); the WON room offers observing in
its own rows (`won::room`). Still not ported
**[gap]**: the list's own text colour and the in-game interface of a spectator (it plays as a
defeated player with the map in sight). `cargo lan won-join` and `won-serve` build their map the
same way since 2026-12-14 (`game::create_game::Seats::{placed, generator_owners}`; since 2026-12-15 by the app's own
path, `notes/players.md` 9.14).

**Where the boxes start (2026-12-12)** **[sure]**. They are live for the host of a random map
alone (`FUN_005cd0f3`: game type 0). A single-player lobby takes the remembered options, which
with nothing remembered have the cheat codes and the custom civilizations on
(`LoadRegistryGameOptions_0052a19a`); a game over the network starts from the defaults (00524ed6,
the custom civilizations off) with the cheat codes off too (`EEAJoinOrHostAGame::Execute`
00402bb8). A WON room's options reach its random map's game as
`--lobby-checks` (`Sim::set_lobby_checks`). A scenario's or a saved game's are its file's own,
from the header, whatever the room shows (`CreateGame` 0052599b keeps the loader's options for
game types 1 and 2; `world_builder::scenario_game::FileBoxes`, 2026-12-20).

**The Game Type, citizens, Ready and Record Games controls (forms 6, 2026-12-03) [sure for the
rules, likely for the placement].** The form's records: the Game Type combo 2678 (its entries
are the table at `DAT_008afd6c`: strings 0x7a1a Random Map, 0x7a1c Saved Game, 0x7a1b
Scenario; the option `+0x3d8` is 0, 1 for a scenario and 2 for a saved game, so entry 1 shows
type 2: `FUN_005cd0f3`; corrected 2026-12-12 from the strings and the folders entry 1's event,
005c9383, and entry 2's, 005c9685, list), the citizen bonus combos 2629 to 2644 (`FUN_005ce4bd` lists `%d` for
1 to 20 in each; a block's `+0x2c` is the entry plus one, 5 until chosen, `FUN_005cc14a` part
4), the Ready boxes 2513 to 2528 (bitmaps 2890 on; enabled only for the person's own block in a
network game, `FUN_005cc14a` part 5) and the Record Games box 2715 (caption 7101). The port:
`setup::Extras` keeps the four (`game_type`, `record_games`, each block's `citizens` and
`ready`) in `Settings`, so the host's setup text carries them to every guest (`lobby=` in
`Settings::encode`); `Lobby::choose_citizens` applies `lobby_messages`' rule. The form's control
at `+0x2c` stops answering while the person's own Ready box is checked (`SetEnabled(box != 1)`,
`005ca8bd`): the Ready boxes begin at `+0x30` (2513), so `+0x2c` is the one before them, 2512,
Cancel (forms 7) **[sure]**. The port shows the setup screen for a game alone only, since the
port's own room went (8.1, 2026-12-14): the Game Type shows its label and the Ready boxes do not
show, as the original's single-player screen has them; the host's side (`choose_game_type`,
`press_ready`, `host_ready`, a guest's requests) went with it. A citizen
bonus is the cap on the starting citizens: `CreateGame` (0052599b) copies each block's `+0x2c`
to its player's `+0xa6c` (0052660e), and the random map's starting units count the script's land
citizens against it (0066b921, `notes/random_maps.md` 5.13; forms 7: `skirmish::citizen_caps`).
Every block starts at 5. Ready's colour check (`LobbyIsColorUnique` 005cabb0) counts the people's
blocks (type 1) of the colour, in a random map only (`DAT_00918bf4` 0): a computer player may
share a person's colour, and a file's colours are never refused **[sure]**.

**A scenario or saved game (forms 7) [sure].** With `DAT_00918bf4` not 0 (2 is a saved game, its folder
`Saved Games\`, else `Scenarios\`) `FUN_005c9d54` runs none of the random map's checks: it
finds the file (`FUN_005408fc`, failing with 0x2723 "File Name Not Found"), checks it can be
read (`FUN_0053f60a`, failing with 0x2734 "There was an error reading the file."), then compares the
file's players with the lobby's (`FUN_00541004`) and, on a difference, builds a message listing
the players and refuses; only then do the room's checks below run. The port: not shown, since
alone the Game Type is a label (the port's own room, which chose files, went on 2026-12-14).

**The people a file takes (forms 16, 2026-12-12) [sure].** `EECheckSavedGameOptions` (00541004)
compares the file's sixteen blocks with the lobby's. `LobbyFindFile` (005cb5df) asks it as the host
picks the file, where anything against it shows one box, a line each, and leaves the list up;
Start asks it again, before Ready is looked at. A scenario must be one person (types 1 and 2)
against fifteen computer players (type 0), else 0x2738, and takes that person and one more for each
computer player among its players (the block below the header's `+0x4e8` less one) whose free flag
`+0x36` is clear, else 0x2737 with the number. A saved game refuses more people than it had
(0x2732), names each person it did not have (0x2735), and at Start alone says how many are missing
(0x2736). The port: the WON room checks in its own way (`original_room::saved`); the port's own
room's check (`room::file_people`) went with it on 2026-12-14. A campaign's scenario has every block closed, so it is refused with
0x2738.

**What the room takes from the file [sure].** A file that passes gives the lobby its options
(`LobbyApplySavedGameOptions` 005cc073: all but the game type `+0x3d8` and `+0x3fc`) and its
blocks (`FUN_005cb9af`), read in the file's order. In a saved game a person
takes the block of the same name, a person's block nobody here has stands open, a computer's
stays, any other closes. In a scenario the host takes block 0; each further block below the
header's `+0x4e8` less one is a computer's when marked free (`+0x36`), else the next person's, else
open; the rest close. Each takes the file's `+4`, colour, team, citizens and `+0x36`, and is
written back at the lobby block's own number (`+0x20`): a person keeps their seat, and the
other seats, from the lowest, take the remaining blocks in order. So the start's walk of the
seats (`CreateGame`, `notes/parity.md` 7.8) can give a saved game's people each other's
players when they sit in another order; nothing there asks their names. A saved game's open
block shows the absent person's name (`LobbyShowHostRow` 005ccee2). The port: none since the
port's own room went (2026-12-14, it was `room::file_seats`).

**The transfer labels (forms 16) [sure].** While a guest's copy of the file arrives, the label left
of its name ("M-SS Xfer Status N", 2988 on from slot 2) shows the percent; 0 and 100 hide it
(`LobbyShowTransferProgress` 005ce384), and so does a Start refused with a file chosen. The port
showed them in its own room, gone since 2026-12-14; the WON room shows its own download column
(`won::room`).

**The main menu's labels (forms 16) [sure].** Opening the main menu (005d16d3) shows the copyright
notice along the bottom (3356, string 0x1c29) and writes the build at the top left (356): the
string `DAT_00913260`, "2002.09.12.v2.00" in the user's base 1.13 executable. A screenshot of
another build shows "v2.00.3466" there.

**Boot this Player (forms 16) [sure].** The host's list for a guest's seat is the guest's name, Open,
Computer and Closed (`LobbyFillPlayerTypes` 005cc8a5, kind 2); any but the name asks 0x2716, and Yes
(`LobbyOnPlayerTypeYes` 005ca733) gives the seat the new type and drops the guest. The original
counts the entry down before `MapLobbyPlayerTypeEntry_005c9268`, which counts it down again
(005ca5c1), so its Open leaves a person with no name, its Computer opens the seat and its Closed
seats a computer player. The port: none since its own room went (2026-12-14); alone no person's
seat lists.

**Start in a room (forms 7) [sure].** After the random-map checks pass, a game over the network
(`DAT_00918c24` 1) walks the sixteen blocks: the first person (type 1 or 2) whose ready flag
`+0x35` is clear refuses with 0x2739 ("Can't start a game until all players are ready.") and ends
the checks; else a person in blocks 1 to 15 whose `+0x30` is set refuses with 0x2744 ("You can't
start the game until all save files have been transferred."): `+0x30` is the saved game or
scenario file still arriving for that guest. Either refusal re-disables the slot controls
(`LAB_005ca1c1`). The port: none since its own room went (2026-12-14); the WON room starts by
its own rules (`won::lan`).

**The ping indicator and Revolve's key (forms 7).**

**The ping indicator [sure].** `EEUICPing` (00641dfe) is the control the lobby shows beside each
person. Its constructor builds the control 59 by 9 units wide and five bars (polygons at offsets
0, 12, 24, 36, 48, each 10 units square), every one the colour (0, 1, 0) whichever branch (`index <
0x19`) builds it, and clears the level `+0x118`. `SetPing` (00641f37) takes a float, multiplies it by
`DAT_00825acc` (5.0) and truncates it with `FUN_0053ba92`, and when the level differs stores it
and asks for a redraw (slot 0x64). `DrawPolygons` (00641ef6) draws bar `i` while `i <= level`, so
a fresh control shows one bar and a grade of 0.8 or 1.0 shows all five. What it is given is the
block's `+0x1c` (`FUN_005cc14a` part 1: `FUN_00641f37(param_1[7])`), the ping grade the host
broadcasts in the ping statistic 0x7a (`EEMUpdatePingStat::Execute` 004bfa9b copies the message's
grade into the block and refreshes the row): half the round trip of the host's connection check
graded 1.0 under 51 ms, 0.8 under 151, 0.6 under 251, 0.4 under 501, 0.2 under 751, else 0
(`lockstep::original_migration::ping_quality`, 004c3839). The port: none; the setup screen
drew it (`crate::ping`) only in the port's own room, and both went on 2026-12-14.

**Revolve has no key [sure].** `EEUIFScenarioEditor`'s constructor (0058d3e1) builds the events
`EEUIERevolveCamera` (vtable 0082f73c, at `+0x294`), `EEUIERotateCamera` (0082f728, `+0x298`) and
two more (0082f764 at `+0x29c`, 0082f750 at `+0x2a0`); it then asks the key map (`[0x823af8]`)
for action 0x29 and gives that hotkey the pressed event `+0x298` (Rotate), the just-pressed `+0x29c`
and the just-unpressed `+0x2a0` (`UIHotKey::SetPressedEvent`, `SetJustPressedEvent`,
`SetJustUnpressedEvent`, `UIForm::AddHotKey`), and action 0xc7 gets the return to the home
rotation. `+0x294` is stored and released in the destructor (0058dfef) and never handed to a
hotkey, so the base game's Revolve is never called; the port's `editor_camera::revolve` stays
unbound for the same reason.

**The abnormal end (forms 6).** `EEClient::HandleConnectionLost` (004b0b74) with no game under way
(`+0xbc` 0: no game tick has granted a physics tick yet, whether the 0x2d came or not, 004b065b)
and the session not yet ended (`+0xe0`): a client that joined (`+0xf9`, copied at join from the
game info's `+0x160`) sets `+0xfa` (the abnormal end) and `+0xe0` and leaves (`FUN_00661be9`); one
that did not, on the lobby form, closes the session and shows 0x271b. `CancelGame` (0065fb7c) reads
`+0xfa` from the server object before tearing it down, and shows 0x271b over the menus. When the
program began from the WON lobby (`FUN_0067e7c6`) the game says nothing (message 0) and marks the
lobby (0067e7d2, `DAT_00943848`), which says it itself as it shows again (0067e6dd): its
`RoutingLogic` strings `GameDissolvedTitle` and `GameDissolvedDetails`, "The captain has dissolved
the game." **[sure]**. The port (`won::playing::lost_while_loading`): a joiner whose host is lost
before it granted a physics tick (`Guest::granted`) is told in the lobby's words when it came from
the lobby (`won::peer::Note::Dissolved`, in the game's own message box, without the title
**[port]**), else with 0x271b (`Note::Dismissed`). A 0x23 that dismisses a joiner shows 0x2717 or
0x271b, or nothing, in either case (`EEABootClientFromCanceledGame::Execute` 00401743), before
loading too (`won::lan`).

**Saved games.** The single-player menu's Load Saved Game button (361, "SP Load Saved Game
Button") opens the saved game screen (form 13, §18; an earlier reading had the scenario screen in
a saved-game mode, which is what the in-game Play Saved Game opens, `EEUIEMGOELoadScenario::
ProcessEvent` 005d0937, `+0xa1` 0 and `+0xa2` 1). The port lists
every `.ees` file under the user's `game/` folder **[port: the original's saved-game folder is
not read]**, and Load starts the game with `--saved-game`, which resumes the original's save
(`game::original::load`). Capture: `game/compare/skirmish/port-saved-game-3vJoe.png`. The
in-game Play Saved Game opens the load screen (form 4, §12), which lists the games of
`game/data/Saved Games`, and starts the one chosen (`crate::saves`).

### 8.1 The multiplayer menus, in the port

**Form 30 is unused by the original's main menu [sure, 2026-11-28].** The main menu's
Multiplayer button's event (`EEUIEMSEMultiPlayer::ProcessEvent` 005d1653) calls
`FUN_0067f2a5(0)`, which returns 1 for an argument of 0 whatever the state (it reads
`DAT_00918c24` only for another argument, and every other caller passes 1). With 1 it takes the
`else` branch, `FUN_0067dcef`, which queues the WON lobby (`QueueLobbyAction_0067dcfb`, entry
0067dd3f, run modally; `notes/parity.md` 7, `notes/network_transport.md` 6). Only the branch
that test never takes builds the `0x1e` (30) form event and pushes the form. The lobby's first
screen is the one `LanScreen.cfg` builds (NeoEE's theme where its scripts are installed, the base
1.13 scripts otherwise), whose Logout (`BackButton`, `ID_Logout`) returns to the main menu. The
port does the same: Multiplayer opens `won::lan::LanSession` as the options' Player Name
(`menus::Menus::open_multiplayer`), and Logout from the list closes it
(`LanSession::take_closed`); inside a room Logout asks the Leave or Dissolve question first.

**Without the lobby's scripts [port].** An install with no `Data\WONLobby Resources` has no
network play in the port: Multiplayer leaves the main menu showing, with a message box saying the
LAN lobby could not open and why. The original has no form to fall back on either.

**The port's own room, removed (2026-12-14, port/noroom).** Until then the port drew form 30
itself when the lobby's scripts were missing, and its Join/Host opened a room of the port's own
(`crate::room` over `lockstep::lobby`, with its own wire messages and TCP port 33337), which
shared the setup screen (form 26) between a host and its guests and started each peer as a new
process (`--host`, `--join`, `crate::netgame` over `lockstep::session`). None of it was the
original's, and it went at the user's decision: LAN play is the WON lobby's, in the original's
format, which plays with NeoEE. Form 30's own events (`EEUIEMS*`: the tabs 0041021a, 00410377,
00410477 and 004105a0, Show my IP address 00410952, Main Menu 00410a74, the open event 00410c0f)
are `not-needed` in the ledger, since the original never opens the form; the setup screen's
network side (Ready, Boot this Player, the transfer labels, the ping, a chosen file's checks) is
`not-needed` too, by the user's decision of 2026-12-20: the original reaches it only through
`EEAJoinOrHostAGame` (00402bb8) from `-hostgame` and `-joinbyip`, and the WON lobby's room has its
own Ready, kick and file transfer. The form's
controls, for the record: a player name box (2928), four tabs as radio buttons (2929 Join
Network Game, 2930 Join By IP, 2931 Host Network Game, 2932 Play on Sierra) that show the form's
control groups 0, 2, 1 and 3, the LAN's available games list (2935), the host's game name box
(2939), the address box (2944), and the Join/Host (2936) and Main Menu (2937) buttons; its events
are built in code by the open event (00410c0f), and each tab's event enables and disables control
groups, sets the text of Join/Host (0x7613 on the two joining tabs, 0x7612 on Host) and starts or
stops the client's LAN search.

### 8.2 The lag notice **[sure unless marked]**

The host reports who lags: the engine's `TuneServer` (100556b5) calls `EEServer::ReportLaggers`
(004c470e) each period while its laggers list holds anyone, and once more after it empties,
with a flag the engine sets when it resent the last tick that period (`TuneForSlowNetwork`,
`NESynchronousServer+0x207`). The report is `EEMLagStatus` (0xa8, 8 bytes): a `u16` with bit
n − 1 for each lagging player numbered n, and the flag, sent to everyone from the server (0xfe),
unless the mask is the one last sent (`+0x332`) and the flag is clear. `Execute` (004b805e) keeps
the mask and posts it to the interface: `ShowLagStatus` (0066218b) on the game form adds string
0x778e as a game message only when the flag is set, and nothing while another form or a box is the
current one (`Session::game_form_current`); on form 0x1a it shows or hides a blinking
button by the mask. The port: in a LAN
game `lockstep::original_server` sends it, `original_guest` reads it and `won::peer::Note::Lag`
carries it to the chat line and the lag icons; the port's own sessions have `wire::KIND_LAG` (the
slots, a bit each, and the flag) and `HostSession::report_lag`, from the slots that had not answered the last turn when the period
began: the same slots as the original's list, which `TuneServer` (100556b5) and
`TuneForSlowNetwork` (100551b1) fill with the clients whose answer to the awaited tick (`+0x1a0`,
100502e9 over 1004f46a's map, answered byte `+0xd` not 1) is missing **[sure]**, though the
original collects them only when a period raised the send interval or in state 3 **[port: every
period]**,
`Got::Lag`, the chat line in `triggers::advance_networked`; the original's form is
`lockstep::original_game::{encode,decode}_lag_status`. The button is "M-SS Lag Indicator"
(`dbuicontrols` 3296, form index 273, type 27, `textures\Network` 0..44 by 25..69, a 500 ms
period); `UIBlinkingButton::CopyData` (10064b26) fades it out and in by turns, its opacity
sin(f·π/2) where f runs over each period (`_DAT_10094818` is π/2, read from the user's DLL). The
port's room runs no communications ticks, so no lag report reaches the setup screen and the button
is not drawn **[n/a: the WON room never shows form 26 and runs no ticks; `notes/neoee_host.md` 9, "Lobby 6"]**.

## 9. The main game form's hot keys

`dbuihotkey` holds only the letters A to Z, which the command panel's buttons use (section 6 of
`notes/command_panel.md`). The game's other keys are bound in code: the main game form's
constructor (`EEUIFMainGame::EEUIFMainGame` 0064c8b0) calls `UIForm::AddHotKey` (1007001c) for
each, with a DirectInput scan code, up to three modifiers (the game's codes 0xe0 Control, 0xe1
Shift, 0xe2 Alt; 0x7fff for none) and up to four events: just pressed, held, just released and
double-pressed **[sure for the call; the event slots by `AddHotKey`'s setter names]**. Several
handlers are not decompiled by Ghidra; their vtables' second slots were read from the user's
`Empire Earth.exe` and disassembled.

| Key | With | Event | Does |
| --- | --- | --- | --- |
| 1 to 0 | none, Shift, Control, Alt | `EEUIEHKSelectGroup` and 005d8a13, 005d8a72 | saved groups (section 7.2) |
| Tab | none, Shift | `EEUIEHKUnitSelection` 005d8bf0, flag `+0x10` | idle citizens |
| , | none, Shift | the same, flag `+0x11` | idle military units |
| H | none | the same, object 35 | Town Center and Capitol |
| A B C D F G I N Q R S V X Y | Control | the same, object 54, 34, 63, 36, 68, 52, 67, 43, 66, 69, 64, 65, 586, 39 | archery range, barracks, siege factory, dock, tank factory, granary, missile base, settlement, airport, cyber factory, stable, navy yard, cyber laboratory, temple |
| keypad +, − | none | `EEUIEMGChangeGameSpeed` 0064a2a3 | the game's speed |
| Return, keypad Enter | none | 00649a13 | opens the chat form (18) |
| F9 | any of Shift 1, Control 2, Alt 4, freshly pressed | `UpdateKeyboard` 0065c99d, `EEPostF9Key` 006632e9 | a picture of the game (`notes/rendering.md` 10.11; `crates/app/src/screenshots.rs`) |
| F10 | none, as it comes up | `EEUIEMGDisplayOptions` 00649a6f | the in-game options |
| S, D, G, A | Alt | 0064a394 | the selection's stance 0, 1, 2, 5 (message 0x9e) |
| arrows | none, held | `EEUIEKeyboardScroll` 005c9070 | scroll (`notes/rendering.md` 9.5) |
| [ and ] | none, held | `EEUIEHotKeyZoom` 005c913c | zoom |
| Delete | none, Shift | 0064a084 (vtable 008348c0, `+0xc` 0 or 1) | `EEMKillUnit` 0x5c with the mode: 0 deletes the group's leader alone (`GetGroupLeader_004039d7`), 1 every member (`Execute` 004b7ed0); `main::delete_pressed`, `lockstep::original_orders` |
| Escape | none | `EEUIEMGCancelUpdateState` 00649fee | cancels the mode (`notes/platform.md` 6: the chat form adds its own Escape, which closes it) |
| ` | none | `EEUIERotateCamera` (held, 0082f728), `EEUIEDisableMouseMove` (pressed, 0082f764), `EEUIEEnableMouseMove` (released, 0082f750) | turns the camera, which acts only in the editor's isometric mode (`notes/camera_input.md`), so nothing in play |
| A, B, D, F | none, Shift | `EEUIESelectClosestAircraft` 005d9090, 0 to 3 | the airport's planes |
| F1, F2, F4, F5 | none (F4 also Shift, Control) | the scenario editor, the perspective view, load and save (`EEUIEMGInGameLoadAndSave` 00649d51, vtable 008347e4, `+0xc` 0, 1, 2 by the modifier), the see-through modes (`EEUIEMGToggleShowHiddenUnits` 0064a102, vtable 0082f6d8; `notes/camera_input.md` 5) | |
| Z | Control+Alt, Control+Shift | `EEUIEMGAttackPlayer` 0064a0b9 (vtable 00834834, `+0x10` 0 or 1) | `EEMAttackPlayers` 0x70 unless a replay plays or more than one person does (the communications object's `+0x2e`); `hotkeys::Hotkey::AttackPlayers` |
| Shift | alone | 008348d4 / 008348e8 (handlers 00649adf, 00649b18) | enters and leaves shift mode (`EEMEnterShiftMode`, `EEMExitShiftMode`; `crate::shift_mode`) |
| F | Alt | `EEUIEMGFlareMode` 00649b51 | the flare |

**Hot key groups [sure]** (corrected 2026-11-28, camera 7, from the pushes before each call):
the main game form adds its keys through `UIForm::AddHotKey` (1007001c), whose ninth argument
is a group and tenth a flag kept at the hot key's `+0x35`. Every key of the main game form's
constructor is group 0; the flag is 1 for Page Up, the arrows, Shift alone, the brackets and
the backquote, and 0 for the rest. The command panel's squares are group 2
(`EEUIFMGMainGroup_cpp_00651a19`, their `dbuihotkey` keys). `FUN_0064fbb3` sets the form's
`+0x5d4` and enables (`UIForm::SetHotKeyGroupEnabled` 10071db3, the keys' `+0x34`, which
`UIHotKey::FireEvents` 10075547 tests first) group 2 always, group 0 for values 0 and 2 and
group 1 for 1 and 2; its one call (0064db93, in the constructor) passes 0, so groups 0 and 2
are on and group 1, which holds none of the form's keys, off: no key the port binds is ever
disabled. `UIForm::UpdateKeyboard` walks each group's keys from the last added down; once a key
without the flag fires, the frame's other keys without it are passed over, while those with it
fire anyway (the arrows and Shift beside another key) **[port: the port fires every key of the
frame's events]**. So a
bare A may be bound twice, to the closest aircraft and to a square. `UIForm::UpdateKeyboard`
(lle 1007280c) runs the groups from the last down and skips the lower ones once a higher fired,
and a key fires only with exactly its modifiers (`UIHotKey::FireEvents` lle 10075547), so a bare
letter the panel shows is the square's and Shift with it the aircraft's; what sets `+0x5d4` is
not traced. The port's closest aircraft (`crate::aircraft_keys`; `EEUIESelectClosestAircraft`
005d9090: the nearest of the person's planes of the kind to the ground under the mouse, a plane
in a holder measured at its holder, Shift adding it, sound 0x3c2 when none) follows that.

Every row was checked again on 2026-12-20 against the calls themselves, disassembled from the
user's `Empire Earth.exe` with their ten arguments: all of 0064c8b0's bindings (the digits' forty
and the sixty-one after them) are in `crate::hotkeys`, `crate::select`, `crate::shift_mode` or the
camera's, with the same modifiers and the same event; F10's alone is the just-released one. The
port adds the main row's = and − beside the keypad's. The other forms' calls: the chat form
(`EEUIECEOpenChat::ProcessEvent` 005c2496) binds Return, Escape (005c2867) and Tab and Shift+Tab,
which walk its four recipient buttons, form indices 2 to 5, round the ends (005c23eb;
`session::chat_tab`); the scenario editor binds the brackets, the
backquote and Home (`crate::editor_camera`), Control+S and Control+L (`editor::toolbar::hotkey`)
and Tab, which steps the see-through modes there as F5 does in play (`editor::see_through`); and
Control+D, with or without Shift, on the editor and its open screen writes "Media Dump.txt"
(006498fc), the developers' own, not ported.

The table is **[sure]** for the keys and the handlers bound. The handlers without names were
disassembled from the user's `Empire Earth.exe`: Space and the period (section 9.1), and Page Up,
F3 and F11 (section 9.2).

### 9.1 Space and the period **[sure]**

Space, bare (scan code 0x39, its handler's vtable 00834820), runs 005d8af8: it queues an
`EEAPlayerEvent` (vtable 008311e0), whose `Execute` (00404ce0) takes
`EEPPlayerEventList::GetNextEvent` (0055eff2) and, when the event has a map point, centres the
camera on that tile's centre (plus 0.5 each way, at the terrain's height). The list keeps events
newest first (an event is added at the front, and the oldest whose timer has run out are popped
once there are more than fifteen, `TrimExpired_0055ef00`); adding one makes it the current event
(`+0x1c`) and clears the cursor (`+0x38`). `GetNextEvent` wraps the cursor at fifteen or the
count, takes the current event if there is one (and clears it) or else the one at the cursor,
and steps the cursor on: so Space visits the newest event, then the list from its front.

The period, bare (0x34, vtable 0083485c), runs 0064a1b3: the unit is the selected group's first
member, or `player+0x9dc` when set (`FUN_006332f2`), and the camera follows it
(`EECameraControl::FollowUnit` 0051f23f with the handler's byte `+0xc`, clear for this binding,
then `FUN_0051ee1d`). `UpdateFrame_0051ee75` keeps building the camera's key round that unit
each frame and lets it go when its hit points fall below 1, it leaves the map, or it is another
player's the person no longer sees; `CenterOn` (any other camera move) lets it go too.

The port (`crate::camera_keys`): Space walks the same list, which the port fills with the
triggers' minimap flares (the only events it raises so far; attack alerts are not ported), and
keeps the newest fifteen **[port: the original pops only expired events]**; the period follows
`Selection::selected`'s first unit or the inspected one, gliding the camera to the unit's focus
point (`crate::focus_points`) at 15 or the unit's speed times the game's, whichever is more
(`SetTargetKey_0051e79c`), a zoom meanwhile cutting, until the camera is moved some other way or the unit is lost as above.

### 9.2 Page Up, F2, F3 and F11 **[sure]**

Page Up (scan code 0xc9, its handler's vtable 00834910, `ProcessEvent` 0064a58d) posts
`UIManager::GetFormByID(0x1d)` to the interface thread (`PostThreadMessage414_00661dcd`): it opens
form 29, the chat log form.

F2 (0x3c, vtable 008347f8, `EEUIEMGTogglePerspective::ProcessEvent` 0064a20d) steps the camera's
zoom mode (`notes/rendering.md` 9.5): normal (0) to epic (1), epic to isometric (2), anything else
to normal, through `SetZoomMode` (0051ee01: the mode at `camera+0xf4`, then `FUN_0051f2f3` with
the zoom level kept at `+0xe0`, so the new law applies at once), keeps the choice in
`DAT_009193c4` (which the scenario editor's close restores; the port's `crate::kept_options`), and puts the new mode's name
(`Language.dll` 0x21a8, 0x21a9, 0x21a7) on the chat log (`AddChatLogEntry_00661f79`).

F3 (0x3d, handler 00649f9a) does nothing unless the communications object (`DAT_0091984c`) has
players (`+0x10`) and its slot 4 says the game runs; then it queues the action of vtable 00830e94
(12 bytes), whose `Execute` (004064f1) checks the same and toggles the person's pause
(`DAT_00918ea2`): set, it resumes (import 0x8232e8 on the client, then message 0x427 with 0 to
the interface thread) and clears the flag; clear, it pauses (0x8232e4, message 0x427 with 1) and
sets it. Closing the in-game options resumes a game the options paused only when the flag is
clear (0064fd4e's tail).

F11 (0x57, handler 0064a050) steps the main game form's `+0x5d8` (0 in the constructor): 1 to 2,
2 to 0, anything else to 1. Near the end of the form's update (0064fd4e) the game clock label
("SRM Game Clock", `dbuicontrols` 797, form index 108) shows, unless `DAT_00918ea0` is set: in
mode 1 `FormatGameClockText_005462e4`'s text, `"%03.2f %02d:%02d:%02d"` (three hour digits from
100 hours) of the game's speed and the hours, minutes and seconds of game time (the float at
`DAT_00919774 + 0x94`; hours the product with 1/3600000 rounded and taken down when that rounded
up, 0 under an hour; minutes and seconds from the time truncated, `_ftol` 0053ba92, less the
whole hours and minutes); in mode 2 `"%s: %d"` of `Language.dll` 0x7674 and the rasterizer's
frames a second (`GERasterizer::GetFramesPerSecond`) rounded up; in mode 0 it hides.

The port (`crate::hotkeys`, `crate::clock`, `main::hot_keys`, `Hud::draw_clock`,
`view::scene::ZoomMode`) does each: Page Up opens the chat log, F2 the zoom modes with their
lines, F3 the person's pause (as Pause Game; over the network, 9.3), F11 the clock's modes. Its frame rate is counted over each second of real time **[port:
how the rasterizer counts is not read]**; its game time is the ticks' 50 ms each.

On a Mac F11 does not reach the game while the system's "Show Desktop" shortcut has it, which is
the default (Mission Control's symbolic hot key 36: key code 103, F11, with the Fn flag), and
without Fn a laptop's F11 is the volume key. So Command-T steps the clock too **[port's
addition]**. Turning the shortcut off (System Settings, Keyboard, Keyboard Shortcuts, Mission
Control) gives F11, or Fn-F11, back to the game.

**[port]** On a Mac the key marked "delete" (Backspace) is Delete too: a laptop's forward Delete
needs Fn (`crate::hotkeys`).

### 9.3 The pause over the network **[sure unless marked]**

Only the peer running the server can stop a game. Every pause goes through the communications
object `DAT_0091984c`: its slot 4 (`+0x10`) is true only on the server, its `+0x10` field counts
the players, and its `+0x2d` (`NESynchronousCommunications::SetIsGamePaused`) says the game
stands paused. `NESynchronousServer::PauseGame` (lle:1005449f) and `UnpauseGame` send the 0x33
or 0x35 to everyone and wait for the answers (`notes/neoee_host.md` 5); a joiner sets `+0x2d` as
it answers (`notes/neoee_join.md` 7). Each pause or unpause also posts thread message 0x427
(`PostThreadMessage427_00661c5e`), which only pauses or resumes the main game form's scrolling
text (`PauseTextScrolling_0064f67d`, `ResumeTextScrolling_0064f70d`). No chat line is logged.

- **The person's pause.** F3 and Pause Game run the action at 004064f1 (read from the
  disassembly: the export lacks it): with players and on the server, the person's flag
  `DAT_00918ea2` set means unpause and clear it, clear means pause and set it. On a joiner the
  slot-4 test fails and nothing happens. The options form shows Pause Game on every peer,
  captioned "Unpause Game" (0x77ca) while the person's flag is set (005d0bf3..005d0c2d).
- **The options form's opening** (`EEUIEMGOEOpenOptionsScreen::ProcessEvent` 005d0bbf, its
  controls by form index, `+0xf8` + 4 × index): Save Game (index 7, `+0x1c`) shows only when the
  slot-4 test says this peer runs the server; in a multiplayer session (the communications
  object's `+0x2e`, `GetIsMultiplayerSession`) Restart Game, Play Saved Game and Play Scenario
  (indexes 3, 5 and 6) are hidden and their events not bound; Exit (index 10) is captioned
  "Return to Editor" (0x7a19, bound to `EEUIEMGOEReturnToEditor` 005d0661, whose question is 0x273e;
  0x273e is also the control's tooltip slot `+0x8c`, `briefing::exit_tip`)
  when the session's `+0x13c` is set, else its
  help is 0x2165. The flag is `EEUIManager`'s (`DAT_009197a0`): `EEUIManager::StartScenarioEditor`
  (0065c7a6) sets it and the main menu's events clear it (`EEUIEMSEGameSettings` 005d15eb,
  `EEUIEMSEMultiPlayer` 005d1661, the constructor 00659e77); `EEWorld::SetUpGame` and
  `EEGameOptions::CanBuyCivilization` also read it, so it marks a game started while the editor
  is open: the original's editor is itself a running game (`StartScenarioEditor` starts a
  default game and sets the flag) and its options form's Play Scenario starts another from the
  editor's game, so the flag stays set; the Exit caption is read as set for it
  (`briefing::exit_caption`). **[port: the editor is its own window, so its `p` key writes the
  scenario as it stands beside the original (`<name>.test.scn`) and plays it in a new run of
  the program with `--from-editor` (`editor::test_play`), waiting for it; the game's Exit says
  Return to Editor, and leaving it returns to the editor.]**; Resign (index 1) hides when the
  person is out or `DAT_00918819` is set (a scenario's game). An earlier reading here took index 7 for Pause Game.
- **The in-game screens.** The options form, the save screen and the load screen (and the Load
  Scenario button, 005d0937), the Civilization Builder (00668d2d) and the predefined
  civilizations (005d54e7) call `PauseNetworkGameForDialog_0052f7f6` as they open: on the
  server, with players, while only one person plays (`+0x2e` clear, 0052f815) and not already
  paused (`+0x2d`), it pauses. So the screens stop a game played alone, never one with other
  people. `+0x2e` counts people above one (`EEMStartLoading::Execute` 004bee57; the server's start
  004c3f1a and `RestartGame` 004c45bd: `+0x2c` not 1), so a game one person hosts over the network
  stops too. The chat log does the same (`EEUIECLEOpenChatLog` 005c2e1a), and the briefing opened
  over the game pauses on its own terms (00662f64). **The save screen is the exception**: it
  pauses the server itself without reading `+0x2e` (005d66d8), so a host's save screen stops
  everybody's game until it closes; the load screen does not open at all with several people
  (005d6427). The chat line and the diplomacy form pause nothing. When the main game form is
  active again (`EEUIFMainGame::Activate` 0064dcbf) and the person's flag is clear while `+0x2d`
  is set, the server unpauses: any return to the main form ends a pause the person did not make,
  a joiner's request's too. F3 under an open screen unpauses the server, and the game goes on
  under it: nothing pauses it again until another screen opens.
- **A joiner's request.** A 0x39 (`NEMClientRequestPause`, a bare header addressed to 0xff from
  the joiner's slot, lle:10008d7d) reaches the server's `FilterPlayerInput` (004c3b92), which
  posts it to the interface as the action of vtable 008297d0, whose `Execute` (slot 1, read from
  the binary: the export lacks it) is 00649f9a, the F3 handler above: with players and on the
  server it queues the action of vtable 00830e94, so a joiner's request toggles the pause as the
  server's own F3 does, setting or clearing the server person's flag `DAT_00918ea2` (2026-12-21). The client sends one from Pause Game
  (`EEUIEMGOEPauseGame::ProcessEvent` 005d0890, which the export lacks, read from the binary):
  on a client whose game has begun (`EEClient+0x10` above 0) it builds a `NEMClientRequestPause`
  (its only caller, `call [0x8242d8]` at 005d08e6) and sends it to 0xff through the client's
  virtual `+0x18`; on the server it posts the local pause message (vtable 00830e94) instead
  **[sure]**. NeoEE's executable holds the same code at the same address.
- **The end.** `EEPhysics::EndGame_00545d2a` pauses the server once the game is decided.
- **The notice.** The main game form's update (0064fd4e, around 006500d2) shows "GAME PAUSED"
  (`Language.dll` 0x7796) in label 246 while `+0x2d` is set (and the player list is not empty);
  else the local result, else nothing.

**The port** (`crate::network_pause`, `won::peer::Peer::{hosts_pause, paused, set_paused,
request_pause}`, `won::playing::Playing`, `lockstep::original_guest::Guest::request_pause`):
F3 and Pause Game toggle the person's pause and, on the host of a game over the original's
protocol, pause or unpause the server; a joiner sends the 0x39 instead, as the original's
Pause Game does (the port's F3 too); each screen above pauses a running game one person plays,
alone or hosting, as it opens, and the save screen a host's whoever plays
(`network_pause::{PAUSING_FORMS, pauses_everyone}`); the return to the game unpauses it unless the
person paused; the
world's decision pauses it once; "GAME PAUSED" shows on every peer while the game stands paused
over the network (the host once everyone answered), and while the person paused a game the port
plays alone. The port's words "The game is paused." and "The game goes on." are gone. The
options form's opening hides Save Game on a joiner and Restart Game, Play Saved Game and Play
Scenario with several people, and captions Pause Game "Unpause Game" while the person paused
(`crate::briefing::{options_hidden, pause_caption}`, `won::peer::Peer::runs_server`). A hosted game one person restarts, or loads a game into, goes on
alone, with its clock, time line and result begun again (`Session::take_up`) **[port: the
original restarts its server]**. Tests `network_pause::tests`,
`civ_in_game::network_tests` (two people under the options form and the save screen; one person
hosting under the options form and the chat log), `original_guest::tests::a_pause_request_is_a_bare_header_from_the_slot`,
and the loopback game `won::lan::tests::the_apps_host_and_joiner_play_over_the_originals_protocol`
(the joiner asks, both stand still, the host goes on).

**Unit selection [sure].** `EEUIEHKUnitSelection::ProcessEvent` walks the person's units and
collects those that match: with the citizens flag, units of unit class 6 or 22 whose action is
5000 or 4026; with the military flag, any other unit class whose action is 5000 and whose speed
(`+0xac` of the object at `+0x34`) is above a small constant; with neither, units whose object
type (`class+0x4b8`) is the event's, and for object 35 also object 41. Among the matches it notes
which are selected. It picks the unselected match with the lowest id above every selected
match's id; failing that the unselected match with the lowest id; failing that the selected one
with the lowest. Without Shift (`gISKeyboard` 0xe1) it selects that unit alone
(`EEMSelectUnit`) and centres the camera on it; with Shift it adds it (`EEMAddUnitToSelectedGroup`)
and the camera stays.

**The game's speed [sure].** `EEUIEMGChangeGameSpeed` steps the speed (`DAT_009183c0`) by
`dbworld` row 44's value (0.5 in the user's data) up while the result stays at most row 43's
second value (2.5), down while it stays at least row 43's first (0.5), and sends it as
`EEMGameSpeed` (0x5f), unless the lobby locked the speed (`DAT_00918812`). The lobby's speed
setting's value is a **[gap]**.

**The port** (`crate::hotkeys`, `platform::scan_code`). The platform maps its keys to their scan
codes on a US keyboard and now reports Alt (Option). The port binds the keys whose actions it
has: the idle citizens and military units, H and the Control letters (`Selection::cycle`, the rule
above), the keypad's + and −, Return, F10, the Alt letters (each selected unit's
`Action::SetBehavior`) and Alt with a digit; a binding asks for exactly its own modifier
**[likely]**. The speed keys send `Action::GameSpeed` to every peer (`game::speed::SpeedTable::keypad_speed`,
`notes/world.md` 6.5). The handler (005d8bf0) ends a look at another's unit, then takes units with hit points on a
tile (`+0x14`; not one inside a building): a citizen (unit class 6 or 22) whose action is 5000 or
4026, or another unit of a speed above 0 whose action is 5000 **[sure]**
(`Selection::{idle_citizen, idle_military}`). Deviation: the zoom stays on `=` and `-`. Where both the panel's letter and H take a key, the panel's square alone acts **[sure]**: the
squares' keys are the form's hot key group 2 (`RebuildCommandButtons_00651a19` clears and refills
it), H and the form's other keys group 0 (`0064c8b0`), and `UIForm::UpdateKeyboard` (lle:1007280c)
walks the groups from the last, skipping every group under one whose key fired that frame; within
a group, after one key fires only those marked to pass on (`+0x35`) still do. The port drops the
form's own keys in a frame whose letter fires a square (`main::form_keys`).

### 9.4 F1, F4, Delete and the rest of the form's keys (2026-11-28, input) **[sure unless marked]**

Read from the constructor's whole list (0064c8b0) against the port's `crate::hotkeys`: every
binding it makes is now in the port or does nothing in play, except Shift alone, the shift mode,
which the camera milestone carries (`notes/camera_input.md` 5).

- **F4** (`EEUIEMGInGameLoadAndSave::ProcessEvent` 00649d51): when the communicator is the
  server's, the single player's or a network game's host's (its slot 4, `+0x10`, and a game at
  `+0x10` of the object), bare (`+0xc` 0)
  it names a save `%s %4d.%02d.%02d - %02dh.%02dm.%02ds%s` (read from the binary at 008ab7fc)
  with `QuickSave`, the date and time and the extension, and sends `EEMLoadOrSaveGame` (0x64,
  built by 00547e87) to save it; with Shift (1) or Control (2) it loads the options' Last Quick
  Save (`+0x438`, `DAT_009192e0`) or Last Auto Save (`+0x44c`, `DAT_009192f4`) from
  `Saved Games\` (`FUN_005408fc`, then `FUN_00661cb8` starts it), a failure showing the message
  box 0x2723; a replay playing (`+0x2e`) refuses the loads with chat line 0x77c8. On a
  client (slot 3, `+0xc`) every variant puts chat line 0x77c9 on the log, "only available on the
  host". The port refuses a network host the two loads as well. The port
  (`crate::quick_save`, `main::quick_save_keys`) writes its own save format in its own folder,
  names the save by the local clock (`GetLocalTime`), and keeps the name as the options file's
  `reg.Last Quick Save`; it makes no automatic saves, so Control+F4 loads one only when the
  options name it.
- **F1** (`EEUIEMGEnterScenarioEditor::ProcessEvent` 00649c49): only for the single player, no
  replay playing, and the interface's `+0x13c` (a scenario the editor tests) or the form's
  `+0x5d4`; it runs the owed ticks, leaves the game and posts thread message 0x402 back to the
  editor (`EnterScenarioEditor_0065fd21`). The port's editor tests a scenario in a program of
  its own (`editor::test_play`, `--from-editor`), so F1 (`hotkeys::Hotkey::Editor`, bound
  between Space and F2 at 0064c8b0) leaves that game when `session.from_editor`, with no
  network and no replay, and the editor goes on where it was **[port]**.
- **Delete** (0064a084, vtable 008348c0): message 0x5c's byte is the mode; `EEMKillUnit::Execute`
  (004b7ed0) with 0 takes the sender's group's leader (`GetGroupLeader_004039d7`, its first
  member) and with any other every member, each only when it is the path point or alive, through
  class slot 24 (`+0x60`, `(1, 0, 0)`), an unfinished building that is not a granary (the
  `FUN_004b7e84` test) first playing its class's sound. The port's bare Delete sends
  `Action::DeleteLeader`, which deletes the first of the selection the simulation keeps
  (`game::selection_order`, sorted by the orders that sort it, as the original's vector is), and
  Shift with Delete deletes every one; a NeoEE peer's 0x5c in mode 0 decodes to
  `DeleteLeader` and in any other mode to every member (`lockstep::original_orders`), and
  `DeleteLeader` encodes as 0x5c mode 0 on the selection as it stands, and a unit's own
  `Delete` as that unit selected alone and mode 1. Before, both deleted
  every selected unit.
- **The attack on the person** (Z with Control and Alt, or Control and Shift): `EEMAttackPlayers`
  as in `notes/camera_input.md` 6, sent by the port's key since this note.
- **The grave key** binds the camera's rotation, which turns only in the editor's isometric
  zoom mode, and its mouse-move switches; nothing in play.
- **The right click's conversion and heal under Shift**: a priest's conversion is the attack
  message (0x4c), whose byte 9 Shift sets, so it queues as an attack; the port sends a priest
  the attack when it may convert the target (`World::may_convert`), not only when its stats have
  an attack. The heal (0x92, 20 bytes) has no byte for it, and heal mode ends on its click
  (`HealModeMouse_00659391`), so Shift changes neither.

## 10. The game settings screen

The main menu's Game Settings button (`dbuicontrols` 353) opens form 5. Its three tabs are radio
buttons of type 12 (146 video, 147 audio, 148 interface; video starts checked), and each shows its
own control group (1, 2, 3) and hides the others (`EEUIEGSEInterfaceTab` 005c6813 and its
siblings disable two entity groups and enable one) **[sure]**. OK (163) out of a game runs
`EEUIEGSEOutOfGameOk` (005c6919): `FUN_005c76a2` reads every control by its place in the form
(`+0xf8` of the form, four bytes a control, which is the record's `form_index`), sets the options
and saves them to the registry (`SaveOptionsToRegistry_0052aa81`), then the form is popped.
Cancel (164, `EEUIEGSECancel` 005c64d1) puts back the volumes saved before. Restore Defaults (229)
asks first (string 0x2156) **[sure]**.

### 10.1 Every setting, where the port keeps it and when it applies (2026-11-28)

Every control of form 5 that is an option, read from `dbuicontrols` (form 5, by form index), the
fillers (`FUN_005c7eed` audio, `FUN_005c8026` interface, `FUN_005c7e4a` video, each over a copy
of the options made by `ConstructGameSettingsRecord_005c6a79`), OK (`ApplyGameOptionsForm_005c76a2`)
and the readers of each global **[sure unless marked]**. The global `DAT_X` is the options
object's (`0x918ea8`) field `X - 0x918ea8`, the registry offset of `notes/options.md`. There are
no key settings: the hot keys are `dbuihotkey`'s, fixed (section 9); nor tooltips or health
bar options (the "IGO Tool Tips" control on form 28 is the rollover text). "Kept" is the port's
`game/options.txt` key (`reg.` lines are `notes/options.md`'s); "saved" says the port's OK
writes it; "applies" says when the game uses it.

| Tab: control (index) | Original | Kept | Saved | Applies |
| --- | --- | --- | --- | --- |
| video: card combo (6, control 151) | `FUN_005c8216` lists the rasterizer's devices (`DAT_00919884 + 0x18 + screen * 0x28`) and selects `Screen ID` (`00919428`); OK reads the selection (-1 as 0) and, if it changed, reloads the rasterizer on it (`FUN_00661e76`) | `monitor` and `reg.Screen ID`, kept together | yes | the combo lists the machine's screens ("Display N (W x H)": the original's names are DirectDraw drivers', which a Mac has none of **[port]**) and OK moves the window there as the screen shortcut does (`crate::video_card`, `display::choose_screen`); hidden over a game |
| video: rendering system list (8) | the rasterizer (`00661e76` reloads it on change) | `renderer` | yes (`crate::video_tab`) | the next game (each game is a process of its own); hidden over a game, as the original's |
| video: resolution list (10) | `Game Window Width`/`Height` | `resolution` | yes | at once in the menus (`display::choose`); hidden over a game, as the original's (`005c66f6`) |
| video: Allow Zoom (12) | hidden in the data, never read | none | | |
| video: Show Blood (13) | `0091945e`, read by `EEE2DImpactBlood::Draw` (`FUN_004dab41`): the blood sprite (effect type 7) draws nothing without it | `reg.Show Blood` | yes | at once: `effects::Library::set_options` makes the blood record a none |
| video: quality presets (67 to 72) | set the eight boxes and two details (`crate::graphics_quality`) | as below | yes | |
| video: model detail (75 to 77) | `00919418`, LOD scale (`FUN_0050b4ac`, `FUN_0050c1a2`): the graphic's `+0x2fc` at 0, half of it at 1, 1.0 at 2 | `model_detail` | yes | at once, in the three backends: `view::model::level_of_detail` picks the root's level from its pixel size (`Projector::pixel_size`), `scene::shown_units` gives it to the software draw and to the retained meshes (`MeshKey` has the level) |
| video: effect detail (79 to 81) | `0091941c`: `004fae07`, `004fb4df`, `004fb6d4`, `004fb842`, `004fbb11`, `004fbb82`, `004fbc68` and `004fbd2a` make an effect only when its record's `+0xe4` (`detail_level_minimum`) is at most it; `004fbec4` sweeps the running ones when it falls | `effect_detail` | yes | at once: records above the detail are none (`effects::Gate`); running particles end by their own lifetimes **[port]** |
| video: Hi-Res Filter (82) | `Trilinear Filter` (`DAT_00919459`): the texture's mip filter 2 (linear) when set, else 1 (nearest); also `PTR_00824284(2 or 1)` as OK reads it (`FUN_005c76a2`) | `hires_filter` | yes | at once, in the three backends: `render::command::List::blend_levels` blends each mipmapped draw's two nearest levels (`notes/rendering.md` 5) |
| video: Hi-Res Lighting (83) | `Unit Lighting` (`00504a81` to `00504d17`): off, no sun and the ambient `0091257c` (`PrepareRenderFrame_0050130d`: the units' ambient plus the sun's colour times its intensity times a third times the cosine with three fixed directions) | `hires_lighting` | yes | at once: `Models::lighting` takes `view::model::Sun::unlit_at` for the units' state (the sun's own direction is still the port's guess; the objects' list `00504a81` is not told from the units') |
| video: Hi-Res Textures (84) | both MIP options 0, else 1 (`DAT_00919414`, `DAT_00919430`) | `hires_textures`, `reg.MIP Levels to Drop` and the terrain's | yes | at a game's start: `Units::drop_mip_levels` and `Textures::drop_mip_levels` make each picture its next smaller level, but for the graphics whose record allows none (`mip_limits`) |
| video: Vsync (85) | `Wait for VSync` | `vsync` | yes | the next game, as the GPU starts |
| video: Shadows (86) | `00919454`, read as shadows draw (`00506ad8`) | `shadows` | yes | the game's start and at once on OK over it (`main::in_force`) |
| video: Clouds (87) | `00919453`, the cloud layer (`0050750a`, `00508390`) | `clouds` | yes | likewise (before 2026-11-28 the clouds always drew) |
| video: Weather (88) | `00919465`, read as a game loads (`FUN_0052e7c8`); the loader resets it, never kept | `weather` | yes **[port: kept, since the game is another process]** | the next game |
| video: antialiasing (105) | `00919468`: OK clears it (`FUN_005c76a2`, the store at 005c77dc) and that is the only write in the executable (a disassembly search for the address), so it is 0 for the whole run; its readers are the rasterizer setup (`0053529d`), `FUN_00537467`, the surface test `004fed2d` and the settings form's own opening and Cancel (`005c658c`, `005c65d0`, `005c66af`) | none | no, always cleared | **matched, no gap**: the port never antialiases, as the original never does; the box shows as the options held it (unchecked) and OK ignores it (`graphics_quality::read`) |
| audio: music volume (25) | `009193b4`, the conductor's volume, live as it moves | `music` | yes | as the slider moves (the menus' music, the game's), and at a game's start |
| audio: music High, Low (27, 28) | `Reverb Enabled` (`0091945b`), passed to the conductor (part-028, Cancel) | `reg.Reverb Enabled` | yes | the songs' reverb at a game's start and on OK over it **[likely: the import is not named]** |
| audio: music Off (29) | `Music Enabled` (`0091945f`) | `music_on` | yes | the menus' music at once; a game's at its start and on OK over it |
| audio: sound volume (35) | `009193b0`, the master volume, live as it moves | `sound` | yes | as the slider moves over a game, and at its start (the menus play no sounds) |
| audio: Max # Sounds (39, 0 to 200) | `009193b8`; channels `max(8, round(hardware × it))` | `reg.Max Number Of Sounds (percent)` | yes | at a game's start and on OK over it when it changes (the mixer holds at most its voices, 100%) |
| audio: Test (65) | one of four `dbsounds` records at full volume (`005c6f4b`) | | | the menus' speaker plays it (`settings_screen::TEST_SOUND`, `Menus::settings_frame`) |
| audio: Ambient Sounds (66) | `0091945d`, `EEAmbientSoundManager::SetEnabled` | `reg.Ambient Sounds` | yes | at a game's start and on OK over it |
| interface: side scroll (49) | `009193a8` | `side_scroll` | yes | at a game's start and on OK over it |
| interface: right, left hand (53, 54) | `00919460`, `SetMouseLeftHanded` | `right_hand_mouse` | yes | at once (`crate::mouse_options` re-reads on each save) |
| interface: mouse sensitivity (56) | `009193a4`, the pointer's `+0x88` | `mouse_sensitivity` | yes | at once, likewise |
| interface: grab scroll (62) | `009193ac` | `grab_scroll` | yes | at a game's start and on OK over it |
| interface: autosave minutes (91, 0 to 20) | `0091943c` = minutes × 60,000 | `reg.AutoSave In Milliseconds` | yes | at once: the game reads the file as the timer runs (`main::autosave_frame`) |
| interface: autosaves to keep (94, 1 to 100) | `00919438` | `reg.Number Of AutoSaves` | yes | at the next automatic save's trim |
| interface: network adapter (109, control 3372) | `00919420`: the combo's first line (string 0x802d), then each adapter `NPIMEnumerateNetworkAdapters` lists (`GetAdaptersInfo`, ten at most, by description) | `reg.Network Adapter` | yes | the combo lists them (`platform::network_adapters`, `crate::network_adapters`; on macOS the up IPv4 interfaces by name) and keeps the choice, put back to the first line past the list. It picks only the address Show my IP address gives (`NPIMGetLocalAddress` 10001d52, `crate::network_adapters::address`): every socket of `TCP Protocol.dll` binds the wildcard address whatever the adapter (`FUN_10002269`, `NPIMConnect` 1000169a, `NPIMPublish` 10001f9a, read in the decompilation), as the port's do |

The number labels beside the autosave sliders (92, 95) show the values (`FUN_005c8026` sets them;
the port redraws them as the sliders move **[likely]**).

**The game's options** (`notes/players.md` 6): the lobby's `Game Options` registry subkey
(`LoadRegistryGameOptions_0052a19a`, saved by `FUN_0052b80c`: map size and type, resources,
epochs, unit limit, wonders, variant, difficulty, speed, record game, reveal map, custom civs,
lock teams and speed, cheat codes, victory allowed) is not ported: the port's setup screen
opens from the file `game/game_options.txt` (`crate::game_options`: the subkey's fifteen numbers under
the original's names, `Map Type` by its name, the loader's defaults for what is absent) and Start
saves it (`Lobby::remember`); the setup screen takes the values it has, each held within what the
data offers, and keeps the others (record game, reveal map, custom civs, lock teams, lock speed,
cheat codes) as they were read. Game options that reach the simulation go through the setup's
settings, as a scenario's do.

**Over a game.** The options menu's Game Settings button (2980) opens the same form
(`EEUIEGSEInGameOpen` 005c66f6, `crate::settings_screen::open_in_game`): the network game pauses
as for the options menu, the video card, rendering system and resolution controls hide and the
warning (3355, string 32809) shows in their place. OK (`EEUIEGSEInGameOk` 005c658c) saves and
puts the options in force at once (`settings_screen::apply`); Cancel (`EEUIEGSECancel` 005c64d1)
puts back the volumes the sliders changed; both return to the game.

**The port** (`crate::preferences`, `crate::settings_screen`, `crate::menus`). The screen draws
form 5 with its tabs, sliders, radio buttons and check boxes; OK keeps every option above in
`game/options.txt` (the port's own file in place of the registry), Cancel drops the changes,
Restore Defaults asks first (`EEUIEGSERestoreDefault` 005c6ecb: string 0x2156 through `FUN_0065c6e5`, a
Yes and No box), and its Yes shows the options' constructor's values
(`ApplyDefaultGameSettingsToForm_005c7bca` fills from the defaults at `DAT_009133e8`: music 65,
the grab scroll 20), in the menus and over a game. A game reads the file as it starts. The video tab's rendering system and resolution
lists and its vertical sync box are `crate::video_tab`, its graphics options and quality presets
`crate::graphics_quality` (`notes/platform.md` 6).

## 11. The campaign screens

The single-player menu's Play Campaign button (358) opens the play campaign form (8): a button for
each shipped campaign (398 to 401, named "(Greek) Campaign I" to "(Future) Campaign IV"), Custom
Campaign, Play Saved Game and Back to Single Player (404). The campaigns' archive names are static
strings in the same order (`EETheGreeks`, `EETheBritish`, `EETheGermans`, `EETheFuture`, then
`EELearningCampaign`); the four buttons' handler is not read, so which button plays which is
**[likely]** by their names.

The campaign screen is form 33 ("Campaign Scenario Select Form"). Opening it
(`EEUIECSSEFormOpen` 005c100c, then `FUN_005c11b7`) **[sure]**: fills the difficulty combo with
three strings (from 008308a0); opens `Campaigns\` + the campaign's name + `.ssa` and reads its tags
(`FUN_00672f9f`, refusing with a message box when they do not read); mounts the archive and shows
its background picture full-screen behind the form; and fills the scenario list (2953) from the
player's progress: each scenario completed with a suffix (string 0x7c3f), then the next one; with
a flag set on the campaign's progress (`+0x10c`) every scenario is listed; the progress label
shows "completed of all" (0x7c3d) or all done (0x7c3e). Selecting a scenario
(`EEUIECSSESelectScenario` 005c1c78) loads its header from `Scenarios\` + name and shows its
introduction in the multi-line label (2955), or string 0x1bd4 when it has none. Start Game
(`EEUIECSSEStartScenario` 005c1f05) loads the selected scenario's header from the mounted archive
and opens the briefing screen (form 19), from which the game starts; a scenario that does not load
shows string 0x1bf0. Back (2959) returns to the play campaign form. The progress is an archive per
player and campaign (`notes/scenario-campaigns-format.md` 4).

**The list from the progress [sure].** With the campaign's flag clear (the four shipped campaigns:
`StartCampaign` 005d1aab is passed 0 by their buttons, 1 by the learning campaign's), the filler
walks positions 0 to the completed count: at each position below it, when the completed name
there is one of the campaign's, it lists the campaign's scenario *at that position* with a space
and string 0x7c3f after it (`GetCompletedText` 005c1a28); at the position equal to the count it
lists that scenario plainly, the next to play, if the campaign has it. With the flag set, every
scenario is listed, marked when completed. `SelectNextScenario` (005c1a82) then selects the last
line, or with the flag the first unmarked one. The progress label counts the completed list
against the campaign's.

**The screen's own controls [sure unless marked].** The form's data hides the difficulty label
(2956, index 5), its combo box (2957, index 6, type 4) and the progress label (3118, index 10);
`EEUIECSSEFormOpen` enables indexes 5 and 6, and the filler clears the combo, adds the three
strings at 008308a0 (0x763d "Easy", 0x7628 "Medium", 0x763e "Hard"; the words read from
`Empire Earth.exe`) and selects `DAT_009193f0`, the difficulty the setup screen keeps too
(`FUN_005c1bcd`). The progress label shows only once a scenario is completed: hidden while the
completed list is empty, 0x7c3e when it is as long as the campaign's list, else 0x7c3d
("Campaign in progress; %d of %d completed.") with the completed count, then the total. The
background is the `BackgroundImage` tag's JPEG under `Scenarios\` with the archive's prefix
(`scenarios\een1ve1s_background_greek.jpg` and its kin, 1024 × 768; the British one is
progressive), made a `UIBFull` of the form (`UIBFull::UIBFull` through the import at 00824254);
the engine decodes JPEGs with the IJG library at its defaults (`GESurface::LoadJPG` 10036e18; the
library's messages are in the DLL), which `texture::jpeg` reproduces exactly.

**A closed combo box [sure].** `UIControlsTable::CreateComboBox` (10068b00) gives the combo a
row from the control's top 20 pixels high (the float at 10096398), or with `scale_font` twice
the border and the font's line height; the rest of the record's height, rounded down, is the
open list's. `UIComboBox::UIComboBox` (10065bda) puts a square button the row's height at its
right, drawn from the control atlas's cell (80, 20) at rest and (100, 20) pressed (`UIManager`
`+0xbc`, `+0xb8`, cut in `UIManager::UIManager` 100769a4), and for type 4 a text label filling
the rest less a pixel at the bottom (type 3 an edit box). The port draws that row on the
record's background with its border (`Hud::draw_combo`). **The open list** (from the user's
capture of the original, `original-campaign-greeks-difficulty-open.png`) drops straight below
the closed row, the same width, a row of the font's line height a choice on the record's
background (solid black on the campaign screen), the selected choice on the record's selected
colour (`selected_list_box_*`, blue), the closed row still drawn above it; the list is no taller
than its choices **[likely: the record's height less the row bounds it]**. A left click on the
row opens or closes it, a left click on a choice chooses it and closes it, any other click
closes it (`Hud::combo_events`). The setup screen's options and each seat's team are combo boxes
too (`lobby::dropdowns`): a choice sets the option as that many steps of its drop-down, the
list in the order the steps take from the first value; the seats' kind combos keep stepping, and
a guest asks the host by steps **[port]**. The lists lie on the record's backing, half-black on
that form, so what is under them shows through **[likely: the engine's list inside a combo is not
read]**. Capture: `game/compare/ui-screens/port-setup-size-open-1024.bmp`.

**Control backings.** A list's and a multi-line label's own record background (colour, opacity,
border) lies under their text: on the campaign screen both are half-black with a 2-pixel border
over the picture, as the capture shows (`hud::Backing`) **[likely: the border's colour]**.

**The port** (`crate::campaigns`, `crate::campaign_screen`, `crate::menus`). The four buttons
open the campaign screen on their campaign from the user's install: its picture over the whole
screen after the form's own backgrounds and before its controls (`Hud::draw_over`) **[likely:
where the engine puts a `UIBFull` added in code among the form's backgrounds is not read; the
pictures are the screen's 4:3]**, its scenarios in play order in the list (with the scroll bar
when they overflow), the first selected, the selected one's introduction (the header's sixth
text) in the label once a line is clicked, the difficulty label and combo at the kept
difficulty (shared with the setup screen). As it opens, the text area shows the campaign's
`CampaignDescription` tag: the filler selects the line without the selection's event
(`SelectNextScenario` 005c1a82), and the list's lines are the names less their last four
characters (`OpenCampaignArchive_00672f9f` cuts the `.scn`), both as the user's capture of the
original shows (`game/compare/ui-screens/original-campaign-greeks.png`; the port's at
`port-campaign-greeks-1024x576.bmp` and `port-campaign-greeks-difficulty-open-1024x576.bmp`). Start Game writes the selected scenario under `game/campaign/` and starts the game on
it, as the scenario screen's Load does. The progress is read from and written to the user's install
(`game/installed/Empire Earth/Users/default/`, `crate::campaign_progress`), so the original's own
progress files read: the list, its marks, the selection and the progress label (shown in code,
`hud::SHOWN_IN_CODE`, its text set as the captions draw, `Menus::caption_title`) follow it; a win
in a campaign scenario (a scenario under `game/campaign/<campaign>/`) adds it with the person's
civilization file and points as the game-over screen shows (`main::keep_campaign_win`).
Custom Campaign, Play Saved Game and the learning campaign are ported since (§16, §18); Start Game
opens the game on its briefing (`--briefing`), and the summary's Exit in a campaign game comes back
to this screen with the next scenario selected (`notes/private/campaigns.md` 6, `crate::game_flow`). Capture:
`game/compare/ui-screens/port-campaign-greeks-1024.bmp`
(`menus::tests::the_campaign_screen_draws_its_picture_and_difficulty`).

### 11.1 The Choose Custom Campaign form **[sure unless marked]**

The play campaign form's Custom Campaign button (402, event "PC Custom Campaign" 92) opens form 34
("Choose Custom Campaign": a title, a description text box 3121 of type 16, the campaign list
3122, Cancel 3123, OK 3124 and two labels). Opening it (`EEUIECCCEFormOpen::ProcessEvent`
005c335a) puts the list's selection event (`EEUIECCCESelectCampaign`, vtable 008309e0, on
trigger 1003) and the two buttons' (`EEUIECCCEOk` 008309cc and the cancel event 008309b8 shared
with the save screen's, on 1008) on the form, empties the list and lists `data\Campaigns\*.ssa`:
each file name longer than four characters whose last four, lower-cased, are `.ssa` loses them,
and a name for which `FUN_00675bfd` gives an expected checksum (a shipped campaign,
`notes/scenario-campaigns-format.md` 4) is left out. With no line it shows string 0x1c07 in a
message box whose OK posts 0x419 with 0 (`PostThreadMessage419Zero_004cb7f7`: back to the form
before); otherwise it selects the first line with its event. The selection
(`EEUIECCCESelectCampaign::ProcessEvent` 005c36b4) opens the campaign's tags
(`OpenCampaignArchive_00672f9f`) and keeps its file name, its `CampaignDescription` (archive
object `+0x4c`, `FUN_00672f86`) and `+0x9c` (`FUN_00672f98`) in the campaign form manager
(`+0xc8`, `+0xb4`, `+0xf0`), or empty strings when it does not open; the text box is emptied
(`UITextLabel::DeleteArray`) and given the description, or the loader's error text (0x1bf0 when
the archive does not open, 0x1bfc when a required tag is missing). OK
(`EEUIECCCEOk::ProcessEvent` 005c388e) clears the campaign's all-scenarios flag (`+0x10c`), puts
the campaign screen's opening event on its form (vtable 00830a08: `EEUIECSSEFormOpen` 005c100c)
and swaps to it (form 0x21), with string 0x7c62 in a box over it when the language has that
string. Cancel goes back.

The port (`crate::custom_campaign`, `Menus::open_custom`, `custom_chosen`, `custom_frame`) does
the same: the user's install holds only the shipped campaigns and the learning campaign, all
left out, so it shows 0x1c07 over the empty form and goes back on OK. The list is sorted by name
**[likely: the engine's file list is a sorted map]**, and a damaged campaign's text is the port's
own error **[port]**. Test `custom_campaign::tests::the_form_lists_the_campaigns_the_game_does_not_ship`.

## 12. The in-game save and load screens

The options form's Save Game (2978) runs `EEUIEMGOESaveGame::ProcessEvent` (005d07b3), which
builds `EEUIESLSaveScreen` over `data\Saved Games\` (or `data\Scenarios\` in the editor); its
`ProcessEvent` (005d663f) swaps the options form for form 3 ("In Game Scenario & Save Game
Screen") or pushes it, pauses the game, fills the file list box (133, type 22, form index 4) with
the folder's files and selects the current game's name **[sure]**. A click on a listed file puts
its name in the edit box (134, type 8; `EEUIESLDisplayNewFile` 005d6810). Save (137,
`EEUIESLESaveFile::ProcessEvent` 005d60cd): an empty name shows string 0x271f; a file of that name
asks 0x2743, whose Yes writes; otherwise it writes (`EEASaveGame`) **[sure]**. Play Saved Game
(2976, `EEUIEMGOELoadSavedGame` 005d0715) opens form 4 the same way (`EEUIESLLoadScreen`
005d6427), and Load (143, `EEUIESLELoadFile` 005d5f89) opens the selected file
(`EEOpenSaveGameFile`) **[sure]**. Cancel (138, 144) closes the screen.

**Delete and the pause [sure unless marked].** Delete (136 on the save screen, 142 on the load
screen; events "Save Delete" 12 and "Load Delete" 11) is built by the file events' factory
(`CreateFileUIEventForId_0065a46d`, ids 0xb and 0xc) as `EEUIESLEDeleteFile` (vtable 0083509c)
holding the form's file list box. Its `ProcessEvent` (005d5f39, read from the disassembly: Ghidra
left it undecompiled) asks string 0x271d in a Yes/No question whatever is selected
(`ShowErrorFormQuestion_0065c6e5`), and the Yes (005d5f2c) calls
`UIFileListBox::DeleteSelectedFile` (Low-Level Engine 1006ee99): nothing selected does nothing;
otherwise the selected name with each of the box's extensions appended in turn (cumulatively:
the engine's `+=` never resets the name, harmless with the one extension these boxes take) is
looked for on the box's search path, and the first file found and deleted (`FSFileSpec` slot
0x10) has its line taken out (`UIListBox<UWideString>::DeleteLine` 10014803: a selection below the
line moves up with it; the deleted selected line passes the selection to the line taking its
place, or the line before when it was the last; then `CheckScrollBar`). Both screens pause the game as
they open, the save screen whoever plays and the load screen only opening for one person (9.3), when it is not paused already (`NESynchronousServer::PauseGame` and message
0x427 with 1, 005d66d8 and its twin in 005d6427), and the game resumes when the main game form
is active again (`EEUIFMainGame::Activate` 0064dcbf: `UnpauseGame` and 0x427 with 0, unless the
person paused it, `DAT_00918ea2`). Cancel's event (`EEUIESLECancelSave`, 005c225c) posts
message 0x419 with 0 to the interface thread **[likely: back to the form before]**.

**The port** (`crate::saves`, `main::save_named`, `main::load_selected`, `crate::original_saves`):
both forms drawn from the data with their list and edit box, listing the games in
`game/data/Saved Games/` (the original's `data\Saved Games\` under the user's `game/`). A game
started from a file (a scenario or a saved game, `Session::source`) is saved as the original's
saved game, `NAME.ees`, written over that file (`game::original::save_players`, `save_settings`,
`save_clock`; `notes/saved-games-format.md` 6), and Load starts a selected `.ees` as the original
does, in place of the running game: a new run with `--saved-game`, this one ending
(`PostThreadMessage408_00661cb8`). A random map, which has no file behind it, saves in the port's
own format beside them (`NAME.eesv`), which Load reads back into the running world **[port]**; a
name saved both ways lists once and loads the `.ees`. A name with a separator, a control
character or a leading dot counts as no name **[port]**; Return in the name box does nothing (Save
writes); the screens close back to the game. Delete (136, 142) is ported (§18). Over the
original's protocol the host's Save asks every peer to save (`lockstep::original_save`,
`notes/neoee_host.md` 12) and a joiner's does nothing.

With the editor behind it (`EEUIManager+0x13c`) the save screen is the scenarios': the folder
`data\Scenarios\`, the extension `scn` (`DAT_00919718`) and the scenario's name (`DAT_00919384`)
in place of the saved game's (005d07b3, 005d663f), and Save writes at once, through no message
(005d60cd) **[sure]**. The port does so in a test play (`saves::place`) and for the editor's own
Save (`EESEASaveScenario::Execute` 0059a706: `crate::editor_save`), which opens form 3 over the
editor, names the edited scenario, asks before writing over one and takes the editor's input
while it is open. Tests `editor_save::tests`, `saves::tests::the_editors_screen_is_over_the_scenarios`.
Tests `saves::tests::save_names_pick_files_and_ask_before_overwriting`,
`original_saves::tests::a_game_writes_over_its_file_and_resumes`.

**Diplomacy and Save beside NeoEE (2026-12-21).** At 1920 × 1080 both screens' controls are
where the port put them. Diplomacy lacked two things, now drawn: the name, civilization,
stance and stock labels have their records' black backing at 0.3, and a status bitmap's yellow
or grey is a backing at 0.75 behind a white cell (it was multiplied into the cell). NeoEE also
shows no chat box in a computer player's row, so the port draws and clicks none there
**[likely: from the picture; no code found that hides it]**. NeoEE's screen had only OK: no
Clear Tributes and no Cancel. The records mark both visible and no code found hides them, so
the port keeps them; a LAN game between two people is on the pictures wanted
(`notes/private/playtest.md`). Save matches.

## 13. The post-game summary

Form 25 ("Post Game Summary Screen") opens at the end (`EEUIEPGSEOpen::ProcessEvent` 005d342a).
Seven radio tabs (950 to 956: Summary, Time Line, Military, Economy, Epoch, Society, Misc) each
set `DAT_00919440` to 1..7, title the form with strings 0x7a00, 0x7a31 and the tab's own, and show
control group 1..7 alone (`HideTabs` 005d2a97); the Time Line tab also fades the sixteen player
tabs **[sure]**. Each value row is sixteen type-13 status bars, one a listed player (players from
world slot 1, names at 918 + 2n): range 0 to the most any player reached, the value as its text,
the player's colour, and `textures\gold star` beside the bar of the player at the most when it
is above 0 **[sure for the rule, from the bar function before `UIStatusBar`'s destructor]**. The
line graph (916, `EEUIPGSLineGraph`) holds a series a statistics row (`SetSeriesEnabled`
005d336c walks 30 rows); Next Graph (958) steps it. Exit (917, `EEUIEPGSEExit` 005d3143) leaves
for the menus, or in a campaign game for the campaign screen, the next scenario selected
(`notes/private/campaigns.md` 6).

**What each tab reads [sure unless marked].** The form's data comes from the end of the game's
record (`FUN_0052f853`, ported as `game::score`, `notes/players.md`): as the form opens,
`FUN_005d3d70` turns each record from the second on (the first is the world's, scored
`i32::MAX`) into one series a statistics row in the line graph's graphs (a row's (value, time)
pairs) and eight one-point graphs: the total collected (rows 7 to 11's highest and row 18's), the
total spent (that, less the stockpile left, plus the starting resources, at least 0: the
starting preset `GetStartingResources_00526bc1` of the game's setting `DAT_009187fc`, options
`+0x3ec`, the same for every record), the speed rating, and the score's four parts and total.
**The speed rating** (005d4269..005d429b): the record's time (`+0x32c`, when the player went out
or the end: the player's out time `+0x7a8`, which `MarkPlayerOut_0052e2b7` stamps from the game clock, else the world's `+0x104`; the builder 0052f853 copies it, the port's `Record::milliseconds`) as `u64 × 0.001f` stored to a float `t`; then `(row20 as u64 × 3.0 + row21 as int)
× 1000.0 / t + 0.5` on the x87 stack, truncated by `_ftol` (0053ba92). **The gold star**
(005d2723): `textures\gold star` in a `UIBitmap`, its rectangle a square the bar's height at
the bar's left **[likely: the bitmap is given two rectangles, the template control 0x2f6's and
that square; which places it is not settled]**. A bar's value is its series' highest point (`UGraphSeries + 0x28`), so a row
whose reports replace its pair shows its latest value and rows 12 to 16 their highest; its range
runs to the column's highest point (`UGraph + 0x58`), and the gold star goes to the bar at it when
not 0, or in the two lost columns (form indexes 0x42 and 0x62) to the bar at the column's lowest
point (`UGraph + 0x54`), 0 included (`AddPostGameSummaryBar_005d23e7`). The fillers, by group:
Summary (`005d4c76`) military, economy, epochs and holdings; Military (`005d459c`) rows 3, 4, 2,
1, 5, 13; Economy (`005d46d2`) rows 7 to 11, collected, spent; Society (`005d22ac`) rows 16, 15
(its text the count of its rises), 14, 17, 18, 19; Misc (`005d4b02`) row 24 (its text the share of
the map's tiles, `DAT_00918408`), rows 20, 21, the speed rating; Epoch (`005d47bb`) a column an
epoch from the lowest start any record shows to the highest reached, laid evenly across, each
record's time reaching it as `%d:%.2d:%.2d` or string 0x7a30. Only each column's first bar is in
the data; the filler makes the others, the template moved down a row a record. The names
(`ShowName_005d4d29`) and the epochs' titles start hidden (`FUN_005d3c95`). A name is white on
a band of its player's colour, whose opacity is 0.38 on the Time Line tab, where it is the key to
the graph, and 0 on the others (`SetTabOpacity` 005d2bf2, `HideTabs` 005d2a97) **[sure; that slot
0x5c sets the band's colour and not the text's is likely]**. Behind the form stands one full
picture, background 0x87 (victory) when the person's outcome is 1 and 0x8e (defeat) for any other
(005d342a); with the option "Take End Game Screenshots" (`DAT_00919469`) and an outcome of 1
or 2 it would lay the last `EEPostGame-<month>-<day>-<hour>-???.jpg` of the game's folder over both. Nothing in
the build writes such a file (`SaveScreenshot` 004ff00f names one only when its request says so,
and both callers of 00661b04 pass 0), so the picture never shows and the port has none.

**The port** (`crate::summary`, `main::draw_summary`): the options form's Exit, answered Yes,
opens the form (13.1) and makes the record (`World::summarize`; the original makes it as the game is left, and
nothing plays between) with the game's starting preset (`Sim::starting_resources`, kept in the
session, as the original reads it from the setting rather than the world); the speed rating
over the game's end (the time each player went out is not kept **[gap]**); the star's picture; the
records in score order with their names; the tabs as above, the bars below the first a name's
row down **[likely]**, the epoch columns between the first title's left and the last's right
**[likely]**, the epoch times from the compacted history (`compact_epochs`) **[likely: the graph's
pruning is not read]**; the time line as 13.2 below;
the form's title, the strings 0x7a00 and 0x7a31 and the tab's (0x7a05 to 0x7a0a, 0x7a0c)
joined as `%s %s %s` into the main title (959 **[likely]**), and the tab last shown opened again
(`DAT_00919440`, `summary::Screen::open`);
After a network game Exit goes back to the LAN screen, the form the game was started over, in a
new process once the game's sockets are closed (`game_flow::Source::Lan`), so its players can host
or join the next game. Exit goes back to the menus, to the campaign screen in a campaign game (`game_flow::after_summary`,
`notes/private/campaigns.md` 6). The time line's sixteen player check boxes (919 to 949, every other position, each
starting checked) show or hide the line of the record of their number: their check and uncheck
events (152 to 183, handlers 005d3350 and 005d340e) call `SetSeriesEnabled` (005d336c) with
the box's number, which sets that series in the shown graph and in each row's graph 1 to 30
(`summary::series_shown`); a hidden series still counts in the graph's ranges (`UGraph::AddSeries`
widens them as each series is added, and nothing narrows them). As the form opens,
`HideAllPageControls` (005d3c95) hides the sixteen names (form indexes 1 to 16), check boxes (0x11 to
0x20) and team numbers (0x5ec to 0x5fb) with every value bar and epoch title, and `ShowName`
(005d4d29) shows a listed record's name and box, and its team number (type 20, 3271 to 3286) when
the record's `+0x328` is not 0; the tabs then only enable and disable the groups
(`UIEntityGroup::Enable`, `Disable`), so a box past the players never shows. The boxes' caption is the
names' placeholder string 7085, "Unknown", set by the data and never replaced. On a wide screen
a sliver of its U shows after each box, in NeoEE too (pictures of its Timeline at 1920x1080, taken
2026-12-21). **A deliberate difference [port]:** the port leaves the caption out, so no sliver
shows; the user decided this on 2026-12-21, seeing that NeoEE shows it. Don't put it back for
parity. **The team numbers** (2026-12-21): the record's `+0x328` is the team of the player's lobby
block (the builder 0052f853 reads it from the game's copy of the blocks, 0x38 bytes each), and a
player with one has it between check box and name, white on a black box with a grey edge (NeoEE's
pictures of 2026-12-21, a three-player game on teams 1, 2 and 1). The port takes it from the
set-up of a generated game and from a file's header options (`sim::Sim::player_teams`; that
seated blocks take the slots in order is **[likely]**), in the boxes the form gives (type 20, form
indexes 0x5ec to 0x5fb). Not ported: the fade, the online report. Tests `summary::tests`,
`tests::the_time_line_draws_growing_populations`.

**Beside NeoEE (2026-12-21).** Pictures of every tab at 1920 × 1080 put the form's controls
where the port's were to the pixel, and showed what the port's look lacked; all are now so:

- Each tab is a box of its record's background (0, 0, 20 at 0.6) in its raised border, and the
  tab shown is the radio button checked, on opening too.
- The bars have their record's border, sunken (dark top and left), and their values are font 36
  (Tahoma bold) scaled by the bar's height less its border (`scale_font`, `font_size::closest`).
- The names and team numbers are font 27, 14 pixels on every screen (`scale_font` 0). The port
  drew them three quarters of their row's height, which on a tall wide window made them large
  beside the title and column titles, fixed fonts that do not grow **[likely the "janky" wide
  layout; no picture of the original at such a size]**.
- Left: NeoEE also shows a pair of thin lines right of the frame in every row after the first
  (the top and bottom edge of something off the last column, on every tab). At 1920x1080 they
  run from x 1774 to 1855, one pixel each at rows 243 and 272, the second player's row. Those
  are the ends and the row of the Economy tab's "Total Spent" bar for player 2 (form position
  1166, 0.872 to 0.967 of the width), and 1774 is the right edge of the line graph (0.9237537),
  so they look like what is left of that bar **[guess]**; `HideAllPageControls` (005d3c95)
  covers its form index, so why it would stay is not read, and the port does not draw them.
  A picture of the first summary before the Economy tab is wanted (`notes/private/playtest.md`).

### 13.1 The game's end **[sure unless marked]**

The original has no game-over screen. When the game ends for everyone
(`EEPhysics::EndGame_00545d2a`), each player still in takes the result, a won campaign
scenario is saved to the campaign's progress, the Civilization Builder button stops blinking
(`FUN_00667a8a(0)`), and when the local player's result is set (`+0xa30`) the main game form's
control `+0xc` (form index 3, "SRMIngame Options*", 250, a `UIBlinkingButton`) is set blinking
(`UIBlinkingButton::SetIsBlinking(1)`, read from the disassembly at 00545e60..00545e76); a
network game's server pauses (`NESynchronousServer::PauseGame`) and the physics' stop flag
`+0xe6` is set. The form stays as it was. Each update of its main group (the function at
0064fd4e's caller, around 006500d2) shows its control `+0x34` (form index 13, "SRMWin/Lose*",
246, the label "GAME PAUSED" uses: type 15, font 35, (255, 255, 235), flush right and fitted,
`scale_font`) with "You are Victorious!" or "You have been Defeated!" (`SetPauseText` 0064eb02,
`Language.dll` 0x76c1 and 0x76c2) while the local result is set, unless the network's paused
notice takes the label first. The person leaves by the options form's Exit: its question
(0x273b) answered Yes runs `OnExitGame` (005d0b4f), `EEExitGame` (00663432) and
`EEUserInterface::CancelGame` (0065fb7c), whose `LeaveMap` (0065fa2f) shuts the world down and
swaps in the post-game summary (form 25), or, with a single statistics record, only pops back.

**Exit refused while the host changes [sure, read from the disassembly].** `OnExitGame` first
asks the communications object (`DAT_0091984c`): on the server (slot 4 true) its slot 11
(004c3727, `mov al, [ecx+0x34b]`), on a client its slot 10 (004b056c, `mov al, [ecx+0xf5]`). When
set, the game does not exit and says string 0x8027, "You cannot exit the game while the server is
migrating." (`ShowLobbyRefusalMessage_0065c6a9`). The client's `+0xf5` is set as the election
starts, the server's `+0x34b` as the election builds the migrated server
(`EEAServerMigration::Execute` 0040529a). Both are cleared as the new host's restart (0x91) runs
in its communications tick: `EEMGameRestarting::Execute` (004b6af8, slot 10 of the vtable at
00828dd0; Ghidra made no function there) clears `+0xf5` when the object's slot 3 says it is a
client, else `+0x34b` (`and byte [eax+0xf5], 0` at 004b6b10, `and byte [eax+0x34b], 0` at
004b6b18). The Art of Conquest's executable has the same pair at 004beef5 and 004beefd. So the
refusal lasts while the others reconnect, not for the rest of the game, as this note said until
2026-12-22. The port: `Feed::migrating`, asked through `Peer::exit_refused`
(`crate::won::peer`) by `main::answer_message` on Exit's Yes. A game that ended for the person
before the restart came lets them out **[port]**.

The blink (`UIBlinkingButton`, 10064a2c..10064cb6): a record's period of 0 gives 250 ms (else
the record's, 50 to 5000); a poll toggles a phase every period, starting at 1; the opacity is
cos(π/2 − share × π/2) of the share of the period gone (phase 1) or left (phase 0), so the
button fades in over 250 ms and out over the next, on the real clock.

**The port** (`presentation::Presentation::end`, `main::overlay`, `hud::blink_opacity`,
`presentation::leave_for_summary`): the game's end keeps the interface, the person's input and
the camera; the win/lose label shows the result; the options button fades in and out, on every
renderer (with a GPU its sprites are recorded faded, `Primitive::Faded`, which the interface
quads draw by their colour's alpha); game time stops (`Session::tick`), and over the network the host's
server pauses (9.3);
Exit opens the summary when more than one player is in the game, else leaves **[likely: the
records are the players']**. It replaced a dark box across a dimmed scene that a click left.
Tests `hud::tests::the_in_game_labels_take_the_engines_sizes`,
`hud::tests::a_blinking_button_fades_in_and_out`, `presentation::tests::the_end_keeps_the_interface`,
`triggers::tests::a_victory_ends_the_game`.

### 13.2 The time line's graph **[sure unless marked]**

**Which graphs.** The line graph (`EEUIPGSLineGraph`, 0x230 + 31 graphs of 0x5c bytes; its slots
0xc0, 0xc4 and 0xc8 get, select and set graph `n`, read from the disassembly at 0065eff0..0065f044)
gets from `FUN_005d3d70` one graph a statistics row, 1 to 30, each a series a record from the row's
pairs. Only three are ever shown: the form opens on graph 23 ("Total Population", 0x79f7), and
Next Graph's event (005d4ec1, disassembled; Ghidra made no function of it) shows graph 13 (Army
Size), 14 (Citizen Count) or 23 by its counter `DAT_00941388` (0, 1, 2), which it steps on modulo
3 and the opening clears. Graph 23 is `UGraph::CombineGraph` (lle:100623ae) of graphs 13 and 14:
for each pair of series, the `x`s of the first then those of the second it lacks, each with the sum
of what both hold there, where a series holds at `x` the `y` of the point **after** the last one at
or before `x` (the last point's past its end, nothing before its first: lle:100625e6, the
disassembly at 10062610..10062673 confirms Ghidra's fall-through); `FUN_005d3d70` then gives each
combined series its record's colour. Rows 13 and 14 are among the rows whose reports append
(`ReportStatistic_0055dc0d`), so these graphs have lines; the other 28 graphs, never shown, would
mostly hold one point a series. A series' points come from `AddGraphSeries` (0065eee5): `x` the
pair's time, `y` its value, each through `AddDataPoint` (lle:1006210e), which replaces the last
point when the new one has its `x` and sorts; `PruneGraph` (lle:10062690) then keeps one point an
`x`, its highest. Titles: `"%s %s"` of the row's name (0x79e0 + row) and "Over Time" (0x7a01); the
x axis "Game Time (minutes:seconds)" (0x7a02), the y axis the row's name.

**Where a line ends.** Every line runs to the game's end, flat from its row's last change: as it
orders the records, their builder (0052f853) reports rows 14 and 13 of each listed player again
with the row's last value (0055dcd3, then 0055dc0d) at the world's clock then, before it copies the
player's statistics into the record, and a report on these rows appends. A player beaten or gone
earlier is closed at the same time as the rest, not at its own out time.

**How it is drawn.** `UIGraph`'s defaults hold (the game sets none): every text and the grid on,
15 columns and 10 rows, zoom 1, grid lines at 0.25 in the text colour (record 916: font 25,
white). `CopyData` (lle:10074120) places, 5 pixels in from the control's edges, the title at the
top centre, the x axis's name at the bottom centre and the y axis's at the left middle; the plot
lies two margins inside those, with room below for one line of grid labels and at the left for
two margins and the width of `FormatXValues` of the graph's highest `y` (the code asks the x
format there); the ranges are the graph's bounds over every series; the plot becomes the control's background
rectangle (`UIControl::SetBgRectangle`), which `UIControl::DrawPolygons` fills with record 916's
(100, 100, 20) at 0.5. `DrawPolygons`
(lle:100749fa) draws the 16 column and 11 row lines; `UILineGraph::DrawSeries` (lle:100765c9,
reached through `EEUIPGSLineGraph`'s slot 0xb8) a one-pixel line in the series' colour between
each two points of each shown series of two points or more, unless both share an `x` that is the
series' least; `DrawGridText` (lle:1007464a) labels the 16 column lines under the plot from
their left with `FormatXValues` (0065efa2, `m:ss`) of the least `x` stepped by a fifteenth of the
span, and the top 10 row lines flush right against the plot with slot 39 (0065ef7d, `"%d"` of the
value plus 0.5 through `_ftol`) of the greatest `y` stepped down by a tenth; then the title and
the axes' names. The engine's `UIGraph::ZoomIn`
(lle:10074ed4) and `ZoomOut` (lle:10074fd5) are never called: they stand only in the vtables (slots
0xb0 and 0xb4 of 008358c4), and the graph's mouse and key handlers return at once (lle:10046b2c,
lle:10075c2d), so nothing zooms it **[sure]**.

**The port** (`crate::line_graph`, `summary::{GRAPHS, History, time_line}`, `main::draw_graph`):
as above, from rows 13 and 14 taken after each frame's ticks, a point when a row changed
**[port: the world keeps no pairs; a report that leaves a value as it was, a value between two
in one frame, and a game's history before a load are missing]**. It replaced the port's own
30-second samples of every row, which Next Graph stepped through. Tests `line_graph::tests`,
`summary::tests::tabs_and_the_graph_follow_clicks`.

## 14. Every form, and how far the port draws it

`dbuiforms` holds 40 records, 38 of them forms (ids 2 to 39; the first two are empty, id -1).
The `EEUIF*` classes in `names/empire-earth/names.tsv` (61) are the in-game form's groups
(`EEUIFMG*`: status bar and box, chat, diplomacy, options, statistics, Civilization Builder) and
the scenario editor's (`EEUIFSE*`), which live on the forms below rather than adding to them.
Each form is scored for the "Interface parity" milestone: **1** compared with the original's
own screen and its differences fixed; **0.4** drawn with its controls and behaviour read from
the code, not yet compared; **0.2** drawn with known controls or behaviour missing; **0** not
drawn. Out of scope, not counted: the test form (2), the sound debugging screen (22), the
demo's outro (39), the multiplayer menu form (30), which the original's main menu never opens
(8.1), and the five Sierra online forms (31, 32, 36, 37, 38), whose service is gone
(LAN play goes through the multiplayer menu and NeoEE's own lobby).

| Id | Form | Port | Score |
| --- | --- | --- | --- |
| 3 | In Game Scenario & Save Game Screen | `crate::saves`, Delete (§18); the dialog pause is a network game's only (§12) | 0.4 |
| 4 | In Game Scenario & Load Game Screen | `crate::saves`, Delete (§18) | 0.4 |
| 5 | Game Settings Screen | `crate::{preferences, video_tab}` | 0.4 |
| 6 | Single Player Menu | `crate::menus`, its Player Name box `menus::name_box` (§8.0) | 0.4 |
| 7 | CivBuilder Main Form | `crate::civ_builder`, `menus::civ` (§15), over a game `crate::civ_in_game` (§15.1); compared (a picture of the base game's, 2026-12-20) | 1 |
| 8 | Play Campaign Form | `crate::menus`, pointing at a campaign describes it in the text box (`EEUIEPCEMouseOver` 005d1c1c, `Menus::campaign_hover`), Custom Campaign opens form 34, Play Saved Game opens form 13, the learning campaign is the single-player menu's button 362 (§18); compared (2026-12-20) | 1 |
| 9 | Game Tools Menu | `crate::menus`; Scenario Editor (opens `--edit` on a blank map, `crate::new_map`), Civilization Builder (§15) and Campaign Editor | 0.4 |
| 10 | Choose Campaign Screen | drawn only: nothing opens or binds it (§17) | 0.4 |
| 11 | Scott Main Game Form (the game) | `crate::hud` and its panels; the status box, resource bar and title compared (4), the game's end (13.1) | 0.4 |
| 12 | Main Menu Screen | compared (`original-main-menu.jpg`) | 1 |
| 13 | Single Player Load Game Screen | `menus` (`SAVED_FORM`), opened by Load Saved Game (§18) | 0.4 |
| 14 | Campaign Screen | drawn only: nothing opens or binds it (§17) | 0.4 |
| 15 | CivBuilder New Civilization Form | `menus::civ` (§15) | 0.4 |
| 16 | CivBuilder Save Civilization Form | `menus::civ` (§15) | 0.4 |
| 17 | CivBuilder Load Civilization Form | `menus::civ` (§15) | 0.4 |
| 18 | Chat In Game pop-up dialog | `crate::hud` chat line | 0.4 |
| 19 | Scenario Intro Screen (Briefing) | `crate::hud`, `crate::briefing`: the story's pages and their titles, the Map page (.jpg or .tga), Map, Movie and Start shown as the opening shows them, the first showing's sound, the scroll to the end, the text's scroll bar; compared (the Sea Lion briefing, 2026-12-20); no Bink movie | 1 |
| 20 | Scenario Load Screen | `crate::menus` | 0.4 |
| 21 | WON.net Stat Screen | drawn; its open and selection events read, the service is gone (§18) | 0.4 |
| 23 | Splash Screen (the loading screen) | `crate::loading`, shown in the window while a game builds (§18) | 0.4 |
| 24 | Campaign Editor Form | `crate::campaign_editor_screen`; no password | 0.4 |
| 25 | Post Game Summary Screen | `crate::summary`, with the series check boxes | 0.4 |
| 26 | Multi/Single Setup Screen (Lobby) | `crate::lobby`: what shows alone, for a host and for a guest (§8) | 0.4 |
| 27 | Diplomacy Screen | `crate::hud` `draw_diplomacy`, `draw_diplomacy_status`, `draw_tributes`, `crate::tributes` (paid as set, refunded, Clear Tributes); the status bitmaps, the person's row and stock labels, the rows' colours and stances from the opening (`notes/players.md` 5) | 0.4 |
| 28 | In-game Options form | compared (`original-pause-menu.png`) | 1 |
| 29 | Chat Log Form | `crate::chat_log` | 0.4 |
| 30 | Multiplayer Menu Form | unused by the original (§8.1); not drawn by the port, not counted | n/a |
| 33 | Campaign Scenario Select Form | compared (`ui-screens/original-campaign-*.png`), progress kept | 1 |
| 34 | Choose Custom Campaign Form | `crate::custom_campaign`, `menus::chooser` (§16) | 0.4 |
| 35 | Predefined Civ Form | `crate::predefined_civ`, `menus::chooser` (§15), opened by `crate::civ_in_game` (§15.1); compared (a picture of the expansion's, whose form and code are the same, 2026-12-20) | 1 |

Twenty-nine forms count; the sum is 15.8, so the forms stand at 54% (13.4 and 46% before the
Civilization Builder, Play Campaign, the briefing and the premade civilizations were laid beside
pictures of the original, 2026-12-20; 13.8 and 46% with the unused form 30 counted; 13.2 and 44% before the loading
screen was shown, the multiplayer menu's tabs and the stat screen's events were read, 11.8 and 39% before the saved game
screen, the loading form and the stat screen, 2026-11-28; 10.8 and 36% before the Game
Tools menu's Scenario Editor button and the two old campaign forms, 8.4 and 28% before the
Civilization Builder's forms and the two choosers, 2026-11-28). The milestone also asks for the
in-game panels' parity (the HUD is one form, 11, with some 300 controls), so its figure is the
forms' share less what form 11's panels still lack, judged in `progress.toml`. Every form is
now drawn. Objectives have no form of their own: the briefing (19) shows them as its
pages. To raise forms from 0.4 to 1, each needs the original's screen to compare with: the user
can show them on NeoEE.

## 15. The Game Tools menu and the Civilization Builder (forms 9, 7, 15, 16, 17, 35)

Port: `crate::civ_builder` (the civilization), `crate::menus::civ` (the forms' behaviour),
`crate::predefined_civ` (form 35). Strings below are from the language DLL.

**The Game Tools menu** (form 9, the main menu's Game Tools button 352) holds the Scenario
Editor (232), Civilization Builder (2982), Campaign Editor (233) and Return to Main Menu (388)
buttons. Scenario Editor (event 187) has no handler read: the campaign editor's own Scenario
Editor button (event 199, `EEUIECEScenarioEditorOpen` 005c0103) asks about unsaved changes and
ends in `OpenScenarioEditor_005c016b`, which makes the editor's form (`EnsureScenarioEditorForm`
0065b9f5) and starts a new default game for it (`EEUIManager::StartScenarioEditor` 0065c75d: the
default name `EEName`, no scenario file), and the Game Tools button is taken to do the same
**[likely]**. The port's editor edits a scenario file (`--edit`), so both buttons write a flat
64 by 64 blank map (`crate::new_map`, the Map tab's defaults) and start the editor on it in a new
run of the program, the menus closing behind it, as a game starts **[port]**.

**The builder** (form 7) opened from the Game Tools menu is `CivBuilderOpen` (00668967) with no
player and no game: it makes an `EECBCivilizationCreator` (00665067, flag set), whose points
count up from 0 as bonuses are bought (`GetCost` adds, `RemoveUpgrade` 00665102 subtracts the
refund), and an `EEUIECBShowOrHideButtons` event (00668c29, flags 0, 1, 1, 1, hide-points 1)
that shows Exit, Load and Save and hides Accept Changes, and the points left and its number
(`HidePoints` 00667082, controls 0xd1, 0xd2, 0x1c0). The builder over a game is section 15.1. The civilization starts as "Default Civilization" (string 0x7454, `ResetToStart`
006652de); the label 196 shows its name, label 206 the points spent (`EEShowCivBuilderPoints`
00667243: `max - left` into 0xce and the left, clamped at 0, into 0xd2).

**The lists** are `EECBUIListBox` (control type 1011, 203 available, 204 bought;
`FillAttributeLines` 00665c85, `FormatCivAttributeLine` 0066640d): for each `dbcivilization`
category with a bonus whose value is not 0, a heading line (its string, `+0x6c`, 31500 up) and a
line for each such bonus, with its description (string 0x7414 plus the slot: "Attack", "Hit
Points", ...), its percentage (`%6.2g%%` of the value times 100) and its price. A line is a
string of tokens joined by `/` (`DAT_00943418`; `GetToken` 00666886): the heading's text, the
description, a number, the upgrade's code, the picks in its category, the price, and the
percentage text, formatted by `"%s%s%s%s%d%s%d%s%d%s%d%s%s"` at 008b902c with the stack the
price call left behind **[sure]**. A bonus costs
`base + increase × picks already in its category` (`GetCost` 00665265, the same `point_cost`
the game buys with, `game::civilization_record`); in the bought list a line shows the refund
(`GetRefund` 0066529f, the price at one pick fewer) less the increase for each line above it in
its category (`ReformatUpgrades` 00666288), so a category's lines add up to what it cost
**[sure]**. A selection is moved off a heading to the nearest bonus in the direction of travel
(`ChangeSelectionIndex` 00665ba2 **[sure]**). Moving a bonus is `CivBuilderBuyUpgrade` 00668ddc
and `ReturnUpgrade` 00668e9e **[sure]**.

*What draws a line* **[sure]** (`EECBUIListBox` slot 0x1c, 00666186, per line:
`IsUpgradeLine` 00666761 picks `DrawAttributeLine` 00665fc7 for a bonus and
`DrawTwoTokenListLine` 00665f0a for anything else): a heading is its text flush left at the
line's left; a bonus line is seven blanks (`DAT_009433e8`), the percentage (`%6.2g%%`, which
the width 6 aligns in a column when the blanks are equal) and the description, in one run flush
left in black (`DAT_009433c0`: 0, 0, 0), and the price with two blanks after it (`DAT_009433d0`)
right aligned at the line's right in dark blue (`DAT_009433a0`: 0, 0, 0.39, the list's
`+0x155` flag, which `CopyData` 00665e57 copies from `+0x156`, set by the constructor). A
heading's colour is the list's `+0x148`, `CopyData`'s copy of `+0x13c`, which the constructor
(00665930) sets to `DAT_009433c0`, black as well. The lists are `UIListBox<UWideString>`s: a
press selects the line under the mouse (`MouseLButtonDown` 10014ff6) and every release on the
list fires trigger 1008 (`MouseLButtonUp` 1001508a calls `ButtonUp` 10014fc7, `FireTriggerEvent`
0x3f0), which `dbuicontrolevents` binds on list 203 to "CB Upgrade purchased" (event 57) and on
204 to "CB Upgrade returned" (58); a selection change fires 1003 (`ChangeSelectionIndex` 10014483; events 55 and 56, "CB
Potential/Purchased upgrade selected", name trigger 1010, which the library's list never fires
and the port does not read), a double press 1004 (`MouseLButtonDoublePressed` 10015181; no
handler on these lists), Return 1009 (none). So **one click moves the selected bonus** (a click
on a heading is moved to the bonus beside it first, and buys that), and a release on the
scroll bar fires the same event with whatever is selected **[sure from the code; not ported:
the port moves a bonus on a click on a line only]**.

**Naming, saving, loading.** Save (211) on a civilization still unnamed asks its name first
(form 15, edit box 410, filled with the current name; `ShowNameDialog` 0066749a, OK
`AcceptChangeName` 00665518 sets the name when it is not empty and goes on to save). Form 16
(`ShowSaveDialog` 006675be) lists the player's civilization files, `Users\<player>\
Civilizations\*.civ`, with the last file name or the civilization's name in its box 562; Save
(`AcceptSaveCivilization` 00665626) names a civilization still unnamed after the file, then
`SaveCivilization` (00667ef7) refuses a file name a premade civilization has (`dbpremadecivs`
`+8`, without case, string 0x7c65 formatted with it), asks "A civilization with that name exists,
overwrite?" (0x7455) when the file exists, and writes the name and the picked codes in pick
order (`db::civilization` is the format, `campaign_progress::civilization_file` the writer).
Form 17 (`ShowLoad` 00668cb2, Load 00665587, `LoadCivilization` 0066838a) lists the same
folder and buys each code of the chosen file in order from nothing, taking its name. Delete on
either asks "Are you sure you want to delete this civilization?" (0x7456) and deletes the
selected file (`CivBuilderAskDelete` 00668f57, `DeleteSelected` 00668faa). A click on a listed
file in the saving form copies its name to the box (event 52, control 420, trigger 1003: the
list's selection change); Return in the naming or saving form's box takes its OK (events 119
and 54, controls 410 and 562, trigger 1009); a double press on the loading form's list loads the
file (event 120, control 425, trigger 1004) **[sure]**.

**The predefined civilization chooser** (form 35, "Predefined Civ Form") is pushed by
`OpenCivBuilderForm_006677da` for a game whose options allow buying a civilization
(`CanBuyCivilization` 00524ebb). Its open event (`EEUIEPDCSFormOpen` 005d54e7) fills list 3230
with `FillCivAttributeUpgradeList` (00669654): the four era headings (strings 31816 to 31819,
`dbpremadecivs` `+0x74`) and under each the premade civilizations of that era (display string
`+0x70`: Babylon, Assyrian Empire, ...), dark blue (0, 0, 0.39) headings flush left and the names
where a bonus would stand; filling it selects the first civilization, so the form opens with
Ancient Greece chosen and its bonuses in list 3231, which has slate headings (0.18, 0.18, 0.28),
no prices (`+0x156` cleared) and does not select. Both lists lie on their record's green-grey
(opacity 0.4) with a sunken border. Compared with the original's own picture of the form at
1024 × 768 (2026-12-20): rows, columns, colours and backing agree to a pixel. Selecting a
civilization (`SelectCiv` 005d571f) clears the bonus list, shows "Please wait..." (0x7c62) and
queues `LoadCiv` (005d59dc), which reads `Civilizations\<record name>.civ`
(`GetSelectedCivilizationFile` 005d57ee) and fills the bonus list with its bonuses, or says
"The file couldn't be opened." (0x1bf0). OK (`EEUIEPDCSOk` 005d5b00) with none chosen says
"Please select a civilization from the list on the left before pressing 'Ok'." (0x7c66),
otherwise reads the file again and sends it as the player's civilization (message 0x7e, handled
by `SendCivUpgradesPurchased` 00668783, which refuses with 0x7c63 when the premade table's
checksum or the points do not allow). The stats list (3231) is an `EECBUIListBox` like the builder's: `LoadCiv` loads the file into the
current civilization (`FUN_006685be`) and calls the list's `RefreshAttributeLines` (slot 0xc8,
006669f8), so it draws the bought list's lines, without prices **[sure]**. Cancel
(3227) is hidden in the record (`visible` 0). The chooser is opened only by the game's Civ
Builder button (control 252, event 24, `OpenCivBuilderForm_006677da`: the chooser when
`DAT_00918816` is 0 and the player has not bought, else the builder), and OK ends in message
0x7e to the game, which checks the premade table's checksum and the points
(`SendCivUpgradesPurchased` 00668783, `game::civilization_request`).

### 15.1 The builder over a game (`crate::civ_in_game`, 2026-12-12) **[sure unless marked]**

**The button.** "SRMCiv Selector/Builder" (control 252, event 24) and the large alert (3066,
event 211, hidden unless it blinks) are one switch, `SetCivBuilderButtonBlinking_00667a8a`, with
a 500 ms half period. They blink from the first physics tick while the options allow a purchase
(0054778a), from the start of a scenario's or campaign's game, or a loaded one, with points to
spend, and when a trigger adds points to any player, with sound 0x1b7. Opening the form and the
game's end stop them.

**Opening** (`OpenCivBuilderForm_006677da`; the button, and on every peer the purchase's time
running out, whose message's event 004b50b0 opens it for the choice not made). Without the custom
civilizations option: the predefined civilizations, once (`player+0xb46`). With it:
`CivBuilderBeginCreateCivilization` (00668d2d) edits the person's own civilization
(`EECBEditableCivilization` 00665189, whose points are the record's `+0x34` and `+0x38`) and opens
the builder (`CivBuilderOpen` 00668967) with these buttons:

| Opened | Accept Changes | Exit | Load | Save |
| --- | --- | --- | --- | --- |
| before the purchase (the options allow one) | yes | - | yes | - |
| after it | - | yes | - | - |
| in a scenario's or campaign's game | yes | yes | - | - |

The lists take no selection once the builder was open before (`+0xb45`, `DAT_0094351e`). The
civilization changes only while it is the default one when several people play (0066535e,
record `+0x3d`), and alone until the game is decided. A bonus past the points left is refused,
compared unsigned (00665446); Load buys the file's bonuses in order with the points there are,
leaving out what they do not reach (0066838a).

**Accept Changes** (event 60, 006656f1) asks string 0x7463 when several people play and points
are left (`AskAccept` 0066903a), else applies at once. `CivBuilderAcceptChanges` (0066908d) names
the civilization by the campaign (`GetCampaignMapName` 00524e74), else "Custom Civilization"
(0x771c) unless a file was loaded, and `Apply` (006651d9) sends the 0x7e to the host, or runs it
at once when one person plays. With nothing chosen it only closes (`HasChoices` 006653fc).

**Port.** A light `Menus` with forms 7, 17 and 35 over the game (`Menus::for_game`). Over the
original's protocol the request is the message (`Playing::request_civilization`); else it is the
`CivilizationRequest` command and, a tick later, the purchase (`answer`) **[port: the original
runs both at once alone]**. The flags `+0xb45` and `+0xb46` are not saved: a loaded game takes
both from whether the civilization was bought **[port]**. Over the
original's protocol the host says the refusal (0x7c63) on every chat log (a 0xa1 of 0 and a 0x7d,
`Playing::send_civilization_answers`); in the port's own lockstep it shows to the person
alone **[port]**.

## 16. The custom campaign chooser (form 34)

Port: `crate::custom_campaign`, `crate::menus::chooser`. The play campaign form's Custom Campaign
button (402) opens it. `EEUIECCCEFormOpen` (005c335a) reads every file of `data\Campaigns`
whose last four characters lower-case to `.ssa` and lists those whose name is not one of the
six static campaign names (`FUN_00675bfd` compares with `EETheGreeks`, `EETheBritish`,
`EETheGermans`, `EETheFuture`, `EEDemo` and `EELearningCampaign`, set up at 00533fd2 to 005340cc
from 008aa15c on) **[sure]**; with none it shows "No custom campaigns could
be found..." (0x1c07) and the form closes behind the notice, else it selects the first.
Selecting (`SelectCampaign` 005c36b4) opens the archive (`OpenCampaignArchive` 00672f9f) and fills
the description box (3121) from its tags. OK (`EEUIECCCEOk` 005c388e) clears the campaign
manager's list-all flag (`+0x10c`) and opens the campaign screen (form 33) on the campaign;
the campaign screen's Back returns to the chooser, Cancel (3123) to the play campaign form.
The list's order is `FSPath::ListFiles`'s: a `std::set<UString>` ordered by `strcmp` of the whole
file name (`operator<` 1007fb5b), so capitals sort before lower case and the extension takes
part, and the list box adds them in that order **[sure]**; the port sorts the file names bytewise.

## 17. The old campaign forms (forms 10 and 14)

Port: `menus::tests::the_old_campaign_forms_draw` (`menus::{CHOOSE_CAMPAIGN_FORM,
OLD_CAMPAIGN_FORM}`), captures `game/compare/ui-screens/port-form-10-1024.bmp` and
`port-form-14-1024.bmp`.

Form 10, "Choose Campaign Screen", holds the title "Campaigns" (control 234, string 7042), the
label "Choose Campaign" (235, 7043), a file list box (236, type 22, no strings), Begin Campaign
(237, 7044) and Cancel (238, 7004). Form 14, "Campaign Screen", holds the name label (405,
7042), Start New Game (406, 7033), Load Saved Game (407, 7000) and Back to Play Campaign (408,
7057). They are leftovers of an earlier design that the shipped game does not use **[sure]**:
neither `dbuiformevents` nor `dbuicontrolevents` names the form or any of its nine controls, and
no code asks the interface manager for either form by number (`UIManager::GetFormByID` is
called with the constants 3, 4, 5, 7, 8, 0xb to 0x13, 0x16 and above, never 10 or 14; two calls
take a variable id; the campaign screen the buttons open is form 33, the chooser form 34).
The port therefore only draws them, for the comparison; they are not among the forms
the menus show, and there is nothing to bind. The list of form 10 stays empty (`FSFileListBox`
fills from a folder the code sets, and none does).

## 18. The saved game screen, the loading screen and the stat screen (forms 13, 23 and 21)

**Form 13, "Single Player Load Game Screen"** **[sure]**. The single-player menu's Load Saved
Game button (361, event 38) is built by the factory at 0065bcbd (ids 0x23 to 0x28; the table is
read from the binary: 0x26 gives vtable 00835560) whose `ProcessEvent` 005d8156 asks
`UIManager::GetFormByID(0xd)` and swaps to it, so the earlier reading, form 20 in a saved-game
mode, was wrong: form 20 in that mode is what the in-game Play Saved Game opens. The form holds
the title (391, string 7059), the list label (389, 7005), a file list box (394, form index 4), and
Delete (392, 7003), Load (393, 7000) and Cancel (390, 7004). Its form-open event 11
(`EEUIESPLEOpen` 005d88d5, from the form-event table at 0065a41d) sets the folder `data\Saved
Games\` and posts `EEUIESPLLoadScreen` (005d849c), which fills the list and selects the
remembered name. Load (event 41) and a double press on a line (42, trigger 1004) run the same
handler, `EEUIESPLELoadFile::ProcessEvent` (005d862d): the selected name plus the extension is
opened as a saved game (`EEOpenSaveGameFile`), validated (`ValidateSavedGameFile_0054139e`;
refused through `ShowLobbyRefusalMessage_0065c6a9`), and the game is built as a local server on
the saved options and started. Cancel (43) is 005d88c0, which pops the form. Delete (44) is
`FUN_005d5f39`: the question 0x271d, whose Yes (`FUN_005d5f2c`) calls the list box's import at
0x824374, `UIFileListBox::DeleteSelectedFile` **[likely: the import is read through its name; the
civilization form's delete calls that method and reports failure with 0x2740]**. The in-game
screens' Delete (136, 142: events 12 and 11) share the handler (vtable 0083509c, the list in form
index 4).

**The port**: `menus::SAVED_FORM` and `Menus::delete_saved_game`, `Menus::take_double_click` (the
scenario screen's double press, event 102, works too), `saves::Screen::delete_selected`, `main::
ask_delete`. Tests `menus::tests::the_saved_game_screen_deletes_and_loads`,
`saves::tests::delete_removes_the_selected_game`; capture `port-form-13-1024.bmp`.

**How both file screens fill and load** **[sure for the order, likely for the remembered
names]** (`crate::load_screens`). The open event (scenario screen `EEUIESCLEOpen` 005d7f7a, saved
game screen `EEUIESPLEOpen` 005d88d5) only builds the load-screen event with the extension
(`DAT_00919718` `.scn`, `DAT_00919728` `.ees`) and the folder (`data\` and `Scenarios\` or
`Saved Games\`) and posts it (message 0x40e). The load-screen event (`EEUIESCLLoadScreen`
005d7bce on form 20's index 3, `EEUIESPLLoadScreen` 005d849c on form 13's index 4) sets the list's
search path to the startup volume and directory joined with the folder, fills it (`CreateEntries`,
`FSPath::ListFiles`' set in `strcmp` order of the whole file name), and selects the remembered
name with `FindString` and the list's slot 0x90, moving the slider to that line
(`SetCurrentRangeValue`, clamped) when the list has one. The scenario screen remembers
`DAT_00919388`, the saved game screen `DAT_00919374`'s string (`DAT_00919384`'s, which is
`DAT_00919388`, in the scenario editor); both lie in the options record, which the port keeps as
the registry's `Last Scenario File` and `Last Game File` **[likely: the offsets are not matched to
the names]**. Load (`EEUIESCLELoadFile` 005d7d4a, `EEUIESPLELoadFile` 005d862d) opens the name
and extension in the folder (`EEOpenSaveGameFile` 005408fc). The scenario screen reads the
header (`EEPSaveGameHeader::LoadFromFile` 0053f60a), shows 0x1bf1 when either fails, and
otherwise gives the header to the briefing's manager (`GetSCIFormManager_005d6904`,
`ReplaceOwnedObjectAt98_005c22a0`, its `+0xa3` cleared), keeps the name without its extension and
opens the briefing (form 19, message 0x40d). The saved game screen does nothing when the file is
not found or does not open, refuses through `ShowLobbyRefusalMessage_0065c6a9` when
`ValidateSavedGameFile_0054139e` fails (always with 0x1bf1, the check's own reason going to
`DAT_00919ae8`; `notes/saved-games-format.md` 9), and otherwise sets the lobby defaults
(`SetLobbyDefaults_00524ed6`), the game kind 2 (`DAT_00918bf4`), keeps the name, makes a local
`EEServer` (`+0x335` and `+0x202` clear, `+0x336` set, `DAT_00917968` 2) and posts it
`EEMStartLoading`. The port: the startup directory is `game/`, searched in `data/` and then the
install's `installed/Empire Earth/Data/`, and, when neither holds a file of the extension, every
such file under `game/` as before **[port]**; the game starts as a new run of the program
(`--scenario` with `--briefing`, or `--saved-game`), which builds the server and loads. Tests
`load_screens::tests`, `menus::tests::the_file_screens_remember_and_refuse`.

**The pause while the in-game screens are open.** `EEUIEMGOEOpenOptionsScreen::ProcessEvent`
(005d0bbf) and the save and load screens call `PauseNetworkGameForDialog_0052f7f6`, which pauses
only a running game with one person in it (the communications object's slot 4, `+0x2d` and
`+0x2e`) and returns 2 when that is not allowed. Ported with the rest of the pause (9.3,
`crate::network_pause`): the game the port runs alone stands still under them, with "GAME
PAUSED" shown.

**Form 23, "Splash Screen"**, the loading screen **[sure for the controls]**. `ShowLoadingScreen_006601d9`
(thread message 0x413) resizes the screen to 800 by 600 and pushes form 0x17; messages 0x40a
(`AdvanceLoadingProgress_006620a1`) and 0x443 (`EEMLoadPercent`, other players' progress) set the
status bar (802, range 0 to 100, border 3, background opacity 0.45, colour 150, 0, 0) and the
players' bars (849 on), and 0x40b (`EEUserInterface::ShowLoadingText` 006629cb) sets the label
(803) from a string, each only while the form is current. `EEUIESSEOpen::ProcessEvent` (005d12ac)
fills the rows of the players of type 1 or 2 (name, bar in the player's colour, white for a
computer, at 0) when the game has two or more players, and shows the background 0x84 then; the
"Registered To" and copyright labels (800, 801) are hidden and take decrypted strings. The port
draws the status bar filled to its percent, the label and the rows (`crate::loading`, test
`loading::tests::the_loading_form_draws_its_bars`, capture `port-form-23-800.bmp`); it does not
show them, because it builds the game before its window exists **[gap]**, and it draws the
background 0x84 with the others in a one-player game **[gap]**.

*Forms 4:* both gaps are closed. `main::play` opens the window first and `main::Loading` draws
the form (`loading::Display`, at 800 by 600 in the middle of the window) between the
build's stages (`loading::Stage`), with the original's percents and labels: 0 "Loading Global
Media..." (0x7653), 10 "Loading Game..." (0x7654) for a scenario or a saved game or "Creating
World..." (0x7655) for a random map (`CreateGame_0052599b`), 60 "Populating World..." (0x7656),
70 as the players are made, and 100 "Loading Complete." (0x7658), or "Waiting for players..."
(0x778e) where more than one person plays (`SetUpGameFromFile_004ceb70`). Between them the
original also steps through `SetUpGame_0052e7c8` (50 to 97 by thirtieths), the map's generator
(0066b434, 10 to 46 by fours) and a file's loading (0053db9c, 10 to 50) **[port: not told
apart]**; it shows
for a scenario or random-map game, not for the menus, an image or a headless run. The rows'
backing is the background 0x84: `EEUIESSEOpen` calls `GetBackground(0x84)` and then
`SetVisible(players >= 2)` on it (`*(byte *)(DAT_0091984c + 0x2c) < 2` selects hiding), so the
port draws it only with two or more players, from half the record's height to 3 pixels past the last
row's name (005d12ac). The
"Registered To" strings (encrypted, 800 and 801) are not shown: the port has no registration **[gap]**. In a LAN game the rows are the lobby
blocks of kind 1 or 2, a person or one who watches (not a computer, as was said above: a
computer's kind is 0), and each person's percentage goes to everyone as a 0x94 with the row's
number and the percent at every fifth of the way (`AdvanceLoadingProgress_006620a1`, only with two
or more people); the host's server queues a client's for everyone (`FilterPlayerInput` 004c3b92
keeps it), and `EEMLoadPercent::Execute` (004b8cef) holds it to 100 and posts 0x443. The port does
the same (`won::progress`, `lockstep::original_lobby::Percents`), but looks at the network only
between its build's stages **[port: one thread]**. The window is not polled while the game builds, so a long build can show the
system's busy pointer **[port]**. Untested on a real window (no windows on the user's screen):
the frame goes through `Window::present` before a GPU backend attaches **[likely fine]**.

**Form 21, "WON.net Stat Screen"**: Cancel (564), an ad banner (565, user type 1012), a stat box
(607) and "my stats" line (824, user type 1013), and a column of sort buttons (805 to 819, 825)
with scroll and page buttons (820 to 823). Its open event 8 is 005db309; the service it showed
is gone (`EEUIEWNSSOpenScreen`), so the port draws the form only (test
`menus::tests::the_stat_screen_draws`, capture `port-form-21-1024.bmp`).

*Forms 4:* `EEUIEWNSSOpenScreen::ProcessEvent` (005daf9d) is the form-open event. It sets the
form-index-1 control's events 0x3ec and 0x3f1 and the controls at indexes 2 and 3 event 0x3f0
(the sort buttons and the list's selection, through `FUN_00410fe0`), reads the online client's
(`DAT_00919850`) player list at `+0x2c`, and fills the stat box (index 1, a list control)
one line per player with each player's name (the wide string at `+0x1c`, or `+0x2c` when `+0x34`
is set), then selects the line when there is exactly one. `EEUIEWNSSOk::ProcessEvent`
(005daef1) is the selection handler: it sorts that list through `FUN_005db21d`, and when the
control's byte at `+0x133` is set it finds the selected line in the list and asks the online
client for that player's statistics (`FUN_004c60b0`). Both work on an online client the LAN
game never makes, so with no service the port's empty form is what the original shows
**[likely: a null `DAT_00919850` is not tested in these functions, so the original would crash
rather than show an empty form, which is why the form was only reachable from the online lobby]**.

**The learning campaign and Play Saved Game on form 8.** Control 362 of the single-player menu
is "SP Learning Scenarios Button" (string 7062). Its event 37 ("Single Player Game Settings",
a stale name) is a handler that returns 0 (00628e89), and its event 93, `EEUIEPCELearningCampaign`
(005d1ec2), describes the learning campaign (`GetCampaignDescription_005d1e10`) and starts it
with `StartCampaign`'s last argument 1, the list-all flag **[sure]**. The play campaign form's
Play Saved Game (403, event 90) is built by the factory at 0065b684 (ids 0x55 to 0x5d, jump table
65b7b6) with the same vtable (00835560, `ProcessEvent` 005d8156) as the single-player menu's Load
Saved Game, so it swaps to form 13 too, and Cancel pops back to the form it came from
**[sure]**. Port: `menus::{LEARNING_CAMPAIGN, PLAY_SAVED_GAME}`, `Menus::open_campaign`'s `all`;
test `menus::tests::the_learning_campaign_and_the_play_campaign_saved_games_open`.

## 19. Screens checked control by control (2026-12-12, screens20)

The checklist behind the "Interface parity" figure: each in-scope form (section 14) and what a
pass over its records and the form code has settled. "Records" means every control's place, size,
text, font, colour, textures and sound come from `dbuicontrols` through `crate::hud` or
`crate::widgets` and not from the port's own numbers; the other columns are the behaviours the
records do not carry. A tick is read from the code, a dash is not applicable, and a form is
**compared** only where an original screenshot exists (12, 28, 33 and the LAN room, `notes/neoee_host.md`).

Facts settled in this pass:

- **Tool tips are not the in-game form's alone** (corrected by screens22, section 19.2): the menus
  and dialogs whose records have a help label show them too.
- **Hot keys are the in-game form's alone** (`dbuihotkey` holds only A to Z, section 9); the menus
  bind none. The Return and Tab keys on a tabbing form are the engine's (section 6, Focus and Tab).
- **Control types in the in-scope forms** all have a drawer in the port: buttons (1, 27, 28, 31),
  bitmaps (0), labels (15, 16, 20, 24, 25, 26), check boxes (2), radio buttons (11, 12), edit
  boxes (5 to 8), lists (9, 10, 22), combo boxes (3, 4, 32), status bars (13, loading and summary),
  and the game's own types 1000 and up. Sliders 17 (settings, form 5) draw; 18 is the sound
  debugging form's (22, out of scope); 29 (movie) and 30 (graph) are in no in-scope form's data.
- **Button focus and keys.** A form that tabs shows its tab stop's button focused and takes Tab,
  Shift+Tab and Return (section 6); before this pass only the main menu's Single Player and the
  options form's Return to Game were drawn focused, by fixed lists.
- **The audio tab's Test button** plays one of four `dbsounds` records (`settings_screen::
  TEST_SOUND`); the table in section 10.1 said the menus had no sound bank.

| Form | Records | Focus and keys | Compared |
| --- | --- | --- | --- |
| 3, 4 save and load | yes | tabs (`tabbing` 1), list keys | no |
| 5 settings | yes | tabs; sliders, radios, check boxes drive | no |
| 6 single-player menu | yes | tabs, text box keeps Return | no |
| 8 play campaign | yes | tabs, Return | no |
| 9 game tools | yes | tabs, Return | no |
| 12 main menu | yes | tabs, Single Player opens focused (now by the stop), Return | yes |
| 13, 14, 20 | yes | tabs, Return | no |
| 19 briefing | yes | tabs | no |
| 26 lobby | yes | does not tab (data) | LAN room yes |
| 28 in-game options | yes | does not tab; opens on Return to Game | yes |
| 29 chat log, 34 custom campaign | yes | tabs | no |
| 33 campaign select | yes | does not tab | yes |
| 7, 15, 16, 17, 24, 25, 27, 35 | yes | do not tab | no |
| 11 in-game | yes | does not tab (hot keys, section 9) | panels |

### 19.1 Every screen, dialog and HUD element (2026-12-12, screens21)

One row for each, and how it was checked. **Picture**: compared with one of the original's own
pictures. **Code**: its constructor, records and handlers read and the port made to agree, with
no picture seen. **Partly**: some handlers read, the rest not. **Not yet**: drawn from its
records alone. The pictures are in `game/compare/` and `game/compare/ui-screens/`.

| Screen or element | Checked | What differs, or is not known |
| --- | --- | --- |
| Main menu (12) | picture, `original-main-menu.jpg` | the version label at the top left (an Art of Conquest build's) |
| Single-player menu (6) | code | |
| Play Campaign (8) | picture, 1024 × 768 | |
| Campaign scenario list (33) | picture, `original-campaign-greeks.png`, `-difficulty-open.png` | |
| Custom campaign list (34) | code | |
| Old campaign forms (10, 14) | code | nothing opens them in the original either |
| Setup screen alone (26) | code, again in this pass | |
| Setup screen, host and guest (26) | code, again in this pass | no boot from the list |
| Setup refusals (message box) | code | |
| Multiplayer form, tabs, LAN list | picture, NeoEE's `original-lan-*.png` | NeoEE's screens are not the base game's |
| Colour picker, Dissolve confirmation, Help | picture, NeoEE's | the Help page is an empty frame |
| Scenario load (20), saved game (13) | code | |
| Loading screen (23) | code | the registration's number |
| Briefing (19) | picture, 1024 × 768 | |
| Game settings (5), five tabs | code | |
| Game Tools (9) | code | |
| Civilization Builder (7) | picture, 1024 × 768 | |
| Its dialogs (15 to 17) | code, over a game too (section 15) | |
| Predefined civilizations (35) | picture of the expansion's, 1024 × 768; opened as a game starts (section 15.1) | opening by itself at 5:00 is a network game's (`notes/network_messages.md` 8.1), seen from end to end 2026-12-20: two port clients meet in a room and play over loopback through the app's own frame, and the form opens on both within a second of 5:00 on the game's clock (tick 4011 at that room's 75 ms a tick), is clicked and buys (`won::lan::party_tests::chooser`). That test found that a press and its release in one frame were lost to a form open over the world (`main::drag_release`; fixed 2026-12-20) |
| Campaign editor (24) | code | no password |
| WON stat screen (21) | code | the service is gone |
| Options in a game (28) | picture, `original-pause-menu.png` | |
| Save and load in a game (3, 4) | code; the first seen in a running game | no picture |
| Diplomacy (27) | code, again 2026-12-20 with the hinted text; seen in a running game | Lock Teams disables the allied boxes (fixed) |
| Chat line (18), chat log (29) | code; seen in a running game | the Return that sent a line opened the chat again (fixed 2026-12-20) |
| Post-game summary (25), seven tabs | code; the bars again by screens22 (19.2) | each player's time of leaving |
| Message box (`EEUIFError`) | code | |
| Cinematic message box with a portrait | code and picture, `original-cinematic-1.png` (a 1024 × 768 game by its 17-pixel lines **[likely]**; base game or NeoEE not known) | agrees: where the port's arithmetic puts the portrait, the box, its 3-pixel sunken border and the text is within 1.5 of the picture's pixels, and the border's colours match; no port capture was laid beside it |
| Title bar and its ornaments | picture, `original-hud-industrial.png` | |
| The three buttons at the top left | picture, the same | |
| Idle, chat and message buttons at the right | pictures, the same and two of the learning campaign's | the envelope shows while the history has a line (0064fd4e). The history now takes the scenario messages as they show (thread message 0x422) and a trigger's text (kind 1), and no longer the game's plain lines (kind 2, which 0x418 keeps out); a trigger's text shows for its own seconds, in a message box with none (005ad29b); the person's own victory has no chat line (0055bcea) (fixed 2026-12-20). A click on the envelope (event 249) did nothing and now opens the log |
| Game clock box (beside the title) | code and picture, NeoEE's `original-waterloo-overview.png` | its black box was missing (fixed, section 4.2); the font's size is from the code alone, NeoEE's text being smaller |
| Scoreboard | code: the base game has none | no control of form 11 and no string of `Language.dll` is a scoreboard; the ranked list in `original-waterloo-overview.png` is NeoEE's **[likely]** |
| Resource row and population | picture, `original-hud-industrial.png` | |
| Status box: name, portrait, hit points, stats | picture, the same, one infantry unit | |
| Status box for a hero and a ship | pictures, 800 × 600 and 1024 × 768 (section 4) | |
| Status box for a building, a plane, a resource, a loaded citizen | code (`ShowUnit` 006549c1, 00655e96, the icon table 0065329b) | the load, a transport's room and the area damage icon were missing, and a fishing boat showed an attack (fixed, section 19.2) |
| Several units selected: the small portraits | code (section 7.1); seen in NeoEE's `original-waterloo-overview.png`, not measured | the letters on them are not the base game's: neither its button textures nor `DrawButtonIconPressed_004cff8b` has any |
| A citizen's buildings | partly, the same picture | the letters as above |
| Training and research queue | code, again 2026-12-20; seen in a running game | no picture |
| A square the player cannot use | picture, the learning campaign's (1920 × 1080) | `textures\Dither` lies over the icon, where the port darkened every other pixel (fixed 2026-12-20); a power asks the whole selection, and a refused battle cry says so (fixed 2026-12-20) |
| The skins of the epochs | pictures, 1024 × 768: Middle Ages, WW1, Digital and Nano Age, laid beside the port's strip by strip; Copper Age at 800 × 600; Prehistoric and Stone Age at 1920 × 1080 | agree: bars, columns, ornaments, title and buttons. The others (the Renaissance's and the Imperial Age's among them) are drawn and looked at, with no picture to lay beside |
| A building being placed, and the rally flag | code, again 2026-12-20; seen in a running game | no picture of either; the flag is red whoever sets it, as in the original: the flags' models have no `player color` material and the icon's draw (004e8c55) sets only its graphic's texture **[sure]** |
| "You are Victorious!", "You have been Defeated!" | code (13.1); the second seen in a running game | no picture |
| The hot keys | the calls that bind them, disassembled (section 9) | the chat form's Tab and the editor's were missing (both fixed 2026-12-20) |
| Stance and formation buttons | pictures, the same two | they had the command buttons' ring over them (fixed 2026-12-20) |
| Stance, formation, behaviour panels open | code; seen in a running game, again 2026-12-20 | no picture. The stance panel's first two buttons were under the Set Unit Behavior and Set Formation squares: the form draws its controls in order (`UIForm::DrawPolygons` 10070eeb) and holds the sub-panels after the squares (fixed, `Hud::draw_sub_panel`) |
| Saved group buttons | picture, `original-hud-industrial.png` | |
| Idle citizen, hidden units and flare buttons at the bottom right | picture, the same | a click on the last two (events 185 and 204) did nothing: each now does what its key, F5 or Alt+F, does (fixed 2026-12-20, `hud::button_key`) |
| Minimap and its frame | picture for the frame; the rest code, again 2026-12-20 | the view's outline was clipped at the area's edges and a pixel up and left (fixed, `notes/rendering.md` 10.10) |
| Tool tips, in the game and on the menus | code, again 2026-12-20 with the hinted text; seen in a running game | section 19.2; no picture. A class a file or trigger names shows that name (fixed) |
| "GAME PAUSED", lag notice, vote to drop | picture for the first, 800 × 600, place, size and backing; code | no picture of the other two |
| The lasso | picture, the learning campaign's | a white line one pixel wide, as the original's |
| How every picture of the interface is sampled | code and picture (the battleship's formation button) | bilinear (`UIManager::LoadTexture` 100785c3, `CreateBitmap` 10068679 and `LoadBackground` set the linear filters), where the port took the nearest texel (fixed 2026-12-20, `view::interface::sampled`) |
| Statistics panel | code (section 5) | the shipped game never opens it |
| Player chat lines in the world | code | no picture |
| Trigger text and countdown clocks | code | no picture |

**Pictures only the original can give, most useful first.** At 1024 × 768, one sitting:

1. The random-map setup screen alone, as it opens.
2. A game in play with nothing selected, then a town centre with two units queued, then a
   citizen, then twelve mixed units, then a hero, a ship and an aircraft.
3. The diplomacy screen with three other players and a tribute set.
4. The summary after a short game, its first tab and its graph.
5. The setup screen as a host with one guest, and as that guest.
6. The save screen and the load screen in a game.
7. The stance, formation and behaviour panels open.
8. Game Settings, its five tabs.
9. A briefing with its map page, and the loading screen.
10. The single-player, Play Campaign and Game Tools menus.
11. The Civilization Builder, and the civilization choice as a game starts.
12. The chat box open, the scoreboard, and any message box.

**Text is hinted** as Windows hints it since 2026-12-20 (section 4.3).

### 19.2 Tool tips, and the status box's last buttons (2026-12-12, screens22)

**Tool tips [sure unless marked].** `UIForm::Open` (10071481) takes the form's visible label of type
24 or 25 for its help label (`+0x11c`) and hides it, so a form shows tips when its record has
`use_tool_tips` and such a label: the in-game form (11), settings (5), single player (6), Civilization
Builder (7), Game Tools (9), main menu (12), briefing (19), campaign editor (24), summary (25),
diplomacy (27), options (28) and multiplayer (30). Play Campaign (8) has the label without the flag,
which its own code fills in place. The mouse coming onto a control with a help string
(`SetMouseOverControl` 10071fce) starts a timer of the form's `dbuiforms` `+0xf0` milliseconds (0 counts
as 1): 2000 on the main menu, 1600 on single player and multiplayer, 1000 on settings and
options, 800 or 999 on the rest, none in the game, where the port had waited half a second by guess. When it runs
out (`UpdateHelpText` 1007278f) the label shows by the mouse (`SetHelpTextPopupLocation` 1007262f):
its left edge at the mouse, or as far left as ends it a pixel inside the form; its top 32 pixels under
the mouse, or its foot at the mouse when the form has no room below. It stays there until another
control is under the mouse, and goes when the mouse comes onto it (`UpdateMouseLocation` 10072caf).
It is drawn as any label that fits its text, in its record's font and colours: white on black in the
game, black on tan elsewhere; type 24 is one line, type 25 wraps in the record's width. Every control
with a string has one, not buttons alone. The port: `crate::tool_tips`, `Hud::draw_help_text`,
`Menus::draw_tip`; tests `tool_tips::tests`, `menus::tests::the_menus_show_tool_tips` (capture
`game/compare/ui-screens/port-tip-main-menu.bmp`).

**The status box's last buttons [sure].** After a unit's stats the box shows two more things the port
left out. A class with a transport's room (`class+0x54c`: transports, carriers, siege towers, the
airport, the fortress) gets a button of stat 15 with the garrison's picture and "taken/room", hidden from
a player its owner is at war with. And any unit whose resource (`u+0x38`) is 2 to 6 with an amount
(`u+0x40`) above 0 gets the resource's picture from `textures\unit upgrades_03`: "7/15", the load and
the carrying capacity, for a citizen or a fishing boat (unit classes 6 and 22), the amount alone for
anything else, so a tree or a mine shows what is left in it. That button keeps stat 15, so its tip names
the transport's room, as the original's does. A fishing boat's attack is not shown, and area damage has
the burst, which the port had given to the missile armour. The port: `panel::box_buttons`,
`panel::carried`; test `panel::tests::the_box_shows_loads_and_room` (capture
`game/compare/port-carried-load.bmp`).

**Game Type over the network [sure].** The stored value is 1 for a scenario and 2 for a saved game
(`DAT_00918bf4`); `EELobbyFillGameOptions_0067d925` makes it from the room's option, which counts the
other way (1 saved game, 2 scenario); `lockstep::original_lobby` keeps the stored values. The remembered options (`crate::game_options`) hold no game type, so nothing saved
before the swap was corrected reads wrongly.

**The summary's bars [sure unless marked].** `AddPostGameSummaryBar_005d23e7` gives a bar's black
background and its filled part the same opacity, 0.38 (00831030), so the result picture shows
through both and the track runs the whole width behind the value. The filled part is the value's
share of the control's width (`UIStatusBar::SetCurrentRangeValue` 1007b48e), drawn in by the record's
one pixel of border (`CopyData` 1007b24f). The Epoch tab's bars keep their record's opacity, 0.19, for
both **[likely for the second player on: those bars are made in code, and the opacity they start from
was not followed]**. The port drew a solid bar with no track. Its epoch columns span the first title's
left to the last's right, 250 to 944 of 1024, where `ShowEpochTimes_005d47bb` has 250 to 945. The port:
`summary::bar_filled`, `main::draw_summary_bar`; test `summary::tests::a_bar_fills_inside_its_border`.

**The summary without an Economy tab [sure, disassembled].** `DAT_0091840e` is the world's `+0x10e`,
which the end's record (0052f853) sets for a scenario's game (`+0x519`) or a campaign's (0052f8f1 to
0052f910) and clears at its end when it listed more than one person (`[ebp − 0x6c]`, counted at
00530453 from the second record on; 005305b9). The score reads it before that, for its floor. While
it is 1, `HideTabs_005d2a97` hides the Economy tab (form index 37) and gives the Summary, Military and
Society tabs (34, 36, 39) the left and right edges of the Time Line, Epoch and Misc tabs (35, 38, 40),
keeping their own top and bottom: two rows of three tabs, one over the other. The form opens on the
Summary tab when the last tab shown was Economy (`EEUIEPGSEOpen::ProcessEvent`, 005d3b23). Port:
`summary::Screen::alone`, set in `presentation::leave_for_summary`; the moved tabs are a second copy of
the form made as a scenario's game loads (`hud::Dressing::with_alone_summary`, `Hud::take_column`).

## 20. What a storm of input found (2026-12-22)

`crates/app/src/storm/` plays whole games, the menus and LAN parties with no window, through the
program's own frame, by seeded random clicks, drags, keys and typing, and looks for panics. Each
of these was an assumption of the port's that is not true of the game:

- **The camera's point may be below sea level.** `EECameraControl::Scroll` (0051e2e6) drops it to
  0.4 over the bed when the camera is near, raises it over the water only where the ray under the
  view's bottom edge meets the map, and asks at the next scroll whether it is below 0.
- **The briefing's Back quits too** (`EEUIESIEBack::ProcessEvent` 005d6d55), not only the options
  form; and its Map page opens a background group of its own form.
- **Some classes have an empty name**: a hurricane (`dbobjects` 182) can be selected, and its
  status box shows an empty title.
- **Below 800 x 600**, the first of the original's resolutions, a control's far edges can come
  before its near ones. The original draws no such frame, so what it would do is not known; the
  port draws such a control as empty.
- **One draw may write a pixel many times** (a model's triangles over each other), and the skirt
  past the map's edge may run a tile past the rear plane, by rounding: both the port's own code.
- **Exit's statistics come after the person has left the game over the network.** They draw from
  the synchronized generator and credit the computer players, so a peer that made them while still
  connected answered the next checksum with a world nobody else had, and was voted out of sync.
  `CancelGame` (0065fb7c) destroys the communications object before `LeaveMap` (0065fa2f);
  `presentation::leave_for_summary` does the same, and no tick runs behind the statistics.

A LAN storm (`storm/alike.rs`) compares the checksums of its people's worlds every fourth tick,
and checks that a person's input changes nothing but through an order. At a difference it stops
and writes the fields that differ. Each person's game is also recorded, with every tick's
checksum, beside the storm's traces.

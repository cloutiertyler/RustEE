//! The game's executable: the menus, single-player play of a scenario, a saved game or a random
//! map (`--scenario`, `--saved-game`, `--random-map`), LAN games through the WON lobby
//! (`--lan`), the scenario and campaign editors (`--edit`, `--campaign-editor`), and replays
//! (`--record`, `--replay`). With no arguments it opens the menus; the
//! usage string in `main.rs` names every flag.
//!
//! `empire-earth --scenario PATH` plays a scenario live: the arrow keys scroll and `=` and `-`
//! zoom, through normal play's perspective camera, which tilts as it zooms.
//! `empire-earth [IMAGE.bmp] [--frames N]` shows a 24-bit BMP (such as `cargo minimap` or
//! `cargo randommap` write under `game/`), or an animated test pattern, with a crosshair that
//! follows the mouse. Command-Q or closing the window quits (Escape never does); `--frames N`
//! quits after N frames.
//! `--capture OUT.bmp` runs with no window (offscreen) and writes the last of `--frames N`
//! frames, each playing a 60th of a second; `--input FILE` gives it the mouse and keys of each
//! frame and more frames to write (`input_script`).
//!
//! # Modules
//!
//! This file parses the command line and runs the event loop: input, a frame drawn, present.
//!
//! - `bands`: how a software frame is cut into a band a thread, moved toward equal times.
//! - `breath`: the horses' breath in the cold.
//! - `briefing`: the briefing screen's openings (its first showing before play, the options
//!   form's Game Briefing), its text's scroll, and the options form's buttons by who runs the
//!   server.
//! - `calamity_timing`: the calamities' graphics due at a time: the warp's going, the Ion Pulse
//!   Cannon's wave.
//! - `calamity_view`: what a calamity shows and sounds as it starts and as it infects.
//! - `camera_start`: where a game's camera opens: the file's point, or the person's start.
//! - `camera_keys`: Space visits the person's events in turn; the period follows a unit.
//! - `campaign_progress`: a player's progress through a campaign, kept as the original keeps it.
//! - `campaign_screen`: the campaign screen's picture, difficulty combo and progress label.
//! - `campaign_editor`: the campaign editor's campaign: its tags and scenarios edited as the
//!   behaviour does, and the archive it saves.
//! - `campaign_editor_screen`: the campaign editor's screen (form 24) and the game tools menu
//!   (form 9) that leads to it.
//! - `campaigns`: the campaigns the campaign screens offer, from the user's archives.
//! - `civ_builder`: the Civilization Builder's civilization (form 7): its bonus lists, points, and `.civ` files.
//! - `civ_in_game`: the Civilization Builder over a game: its blinking button, the predefined
//!   civilizations or the builder, and the person's request (0x7e).
//! - `editor_camera`: the scenario editor's camera turns: Rotate, Revolve and the return to the home
//!   rotation (`005d5e71`, `005d5dd9`, `0058ca2a`).
//! - `lobby_messages`: what the lobby's citizen bonus and game option check boxes send.
//! - `chat_history`: the chat log form's newest 40 lines, listed with their prefixes and scrolled
//!   to the last (`005c2b74`, `005c2e1a`).
//! - `chat_log`: the main game form's six chat lines: entries, their times and their slots.
//! - `clock`: the game clock label F11 shows: the speed and game time, or the frame rate.
//! - `command_drag`: the world's right button (`EEUICCommandUnits`): the drag that sets the
//!   way a move faces, and what the click tells the order maker.
//! - `command_line`: the original's own command line: `-loadgame` starts a saved game,
//!   `-hostgame` and `-joinbyip` open the LAN screen hosting or joining.
//! - `command_squares`: the command panel's squares kept between rebuilds: rebuilt when the panel
//!   unit changes or the panel is marked changed, else only re-dithered.
//! - `confirmations`: the rings a right click leaves where it ordered the selection.
//! - `control_groups`: the person's selection and saved groups in the original's saved games.
//! - `custom_campaign`: the Choose Custom Campaign form: the campaigns the game does not ship.
//! - `predefined_civ`: the predefined civilization chooser (form 35): the premade civilizations and their bonuses.
//! - `display`: the frame size (following the window or fixed), cursor capture and placement.
//! - `dropped`: what a removal from a game over the network tells the person, in the
//!   original's words.
//! - `editor`: the scenario editor in the window (`--edit`).
//! - `editor::boxes`: the combo boxes of the editor's panel pages, one open at a time.
//! - `editor::map_page`: the map tab at its constructor's rectangles: Blank, Random and Seed.
//! - `editor::toolbar`: the editor's file buttons, its Exit question and its hotkeys.
//! - `editor::status_box`: the units tab's status box: the unit chosen, its bars and its stats.
//! - `editor::units_page`: the units tab at its constructor's rectangles, a column over the map.
//! - `editor::ai_ranges`: the Set AI Attribute effect's slider groups and their labels
//!   (`ShowAttributeRanges` 0057d409)
//! - `editor::cargo`: the units tab's cargo list, the chosen carriers' occupants by class
//!   name, and its Remove button.
//! - `editor::civ_tool`: the editor's Civilization Builder button, the builder over the editor, and
//!   a saved civilization given again to the players who use it.
//! - `editor::civilizations`: the players tab's civilization combo box, and a civilization
//!   chosen there loaded into the player with its powers.
//! - `editor::combos`: the trigger forms' combo lists (attributes, operations, orders, stances and
//!   the sorted tech lists) as the original fills them.
//! - `editor::computer_seats`: the computer players of a map the editor makes or fills, with the
//!   managers and attributes the original saves for them.
//! - `editor::diplomacy_page`: the players tab's diplomacy page: the triangle of stances and the
//!   Game Options.
//! - `editor::exchange`: the editor's Export and Import: the scenario's texts written to a
//!   text file for translation and read back.
//! - `editor::height_file`: a blank map's heights from a height file of `Elevation Maps`.
//! - `editor::history`: the states undo keeps, sharing the blocks of bytes that are the same.
//! - `editor::ground`: the ground under the editor's brushes, the map restored as the game
//!   keeps it: the terrain brush with its tile classes and colour pass, and the cliff painting
//!   after terrain brushes and elevation dabs.
//! - `editor::live`: the game's world under the editor, built from its chunks: the terrain
//!   brush's object scatter and the units it makes written as fresh entries.
//! - `editor::map_view`: the map's view under the editor's panel, through which every click on
//!   the map is read.
//! - `editor::marks`: the rings, status bars and drag box over the units chosen on the map.
//! - `editor::moving`: the move of a unit and its chain: picked up, its ghost, put down.
//! - `editor::notice`: the story tab's messages and questions over the editor.
//! - `editor::object_name`: the trigger editor's object page's default name, in brackets.
//! - `editor::placing`: the units tab's unit list and the units waiting to be placed.
//! - `editor::random`: the map tab's random map, generated and its units made through the world.
//! - `editor::{panel, tools}`: the editor's panel with its seven tabs, and its tools on the
//!   scenario (brushes, undo, new maps, rotation, players).
//! - `editor::story_page`: the Story/Instructions tab: the texts' boxes, the file lists, and
//!   Export and Import with their questions.
//! - `editor::terrain_list`: the terrain tab's list of terrains, sorted, each with its texture.
//! - `editor::trigger_file`: the triggers saved and loaded alone with their report, and the
//!   quick save and load.
//! - `editor::{triggers, trigger_form}`: the triggers tab: the scenario chunk's pools edited
//!   and written back in the original's format, and the tab's pages, list and forms.
//! - `editor::right_button`: the right button on the editor's map: a unit deleted or the chosen
//!   ones turned, and the ground pulled up and down.
//! - `editor::see_through`: Tab's see-through modes over the editor's units.
//! - `editor::trigger_remap`: the references to a pool's records renumbered as one is moved or
//!   deleted or the pool is sorted by name.
//! - `editor::trigger_form::record_list`: the triggers tab's list of records and its buttons.
//! - `editor::trigger_form::effect_page`: each effect kind's fields, and the military group's
//!   objects.
//! - `editor::trigger_form::area_page`: the area page's kind combo box and camera label at the
//!   constructor's rectangles.
//! - `editor::trigger_form::trigger_page`: the trigger page at its constructor's rectangles: two
//!   conditions and two effects at a time with scroll arrows, the flags and the description.
//! - `editor::trigger_form::type_page`: the condition and effect pages' name, type combo box and
//!   (for the Set AI Variable and the start cinematic) sliders at their rectangles.
//! - `editor::trigger_form::sub_screens`: the conditions', the Player and the Trigger effects'
//!   controls at their `ShowControls` rectangles.
//! - `editor::trigger_form::effect_forms`: the other effects' controls at theirs.
//! - `editor::trigger_form::default_names`: the condition and effect pages' default names
//!   (`UpdateDefaultName`), rebuilt after each change of a field.
//! - `editor::trigger_form::object_page`: the object page at its constructor's rectangles: the
//!   radio buttons, counts, filters and the tests as tri-state check boxes with their combos.
//! - `editor::player_pages`: the players tab's pages, a computer player's boxes and Set All
//!   Players.
//! - `editor::techs_page`: the players tab's tech tree page: a player's techs disabled and enabled.
//! - `editor::{selection, units}`: the units chosen on the map, changed by clicks and lassos
//!   as the editor's selection messages do, and the units tab's edits on them (deleting,
//!   turning, the Bulldozer).
//! - `editor::walls`: walls drawn from click to click and gates built over them, on the world
//!   under the editor, written back into the players chunk.
//! - `editor_save`: the save screen over the scenario editor, listing and writing scenarios.
//! - `endurance`: a long game with no window, its frames, ticks and stalls (`cargo endurance`).
//! - `effect_sounds`: the effects' own sounds: the fires, the exploding aircraft, the vermin.
//! - `effects`: the live view's particle effects, fed each frame from the world.
//! - `fingerprint`: the number of the source the program was built from, and how both numbers count.
//! - `failure`: a panic's words kept in a file and told, and the program started again.
//! - `fingerprint_shown`: the build's and the rule files' numbers the LAN screen shows.
//! - `focus_points`: the point of a unit's model the camera follows and the cinematic camera takes.
//! - `font_size`: a control's text size on the screen it is drawn on, as `scale_font` asks.
//! - `fonts`: the font files, each with the advances of the sizes its own table leaves out.
//! - `form_update`: the in-game form's update: the controls it hides and the population text.
//! - `gallery`: one of every unit class of a kind drawn to BMPs (`--gallery`, `cargo gallery`).
//! - `game_flow`: the way between the menus and a game: the screen a game the person leaves goes
//!   back to (the campaign screen after a campaign game's summary), and the runs that get there.
//! - `given_names`: the names a file holds for players' classes, read as a game starts and
//!   written with a save.
//! - `game_folder`: where the folder `game` is, however the program was started, and what is
//!   missing from it, in plain words.
//! - `game_music`: the in-game songs (DirectMusic segments) played as the music manager names them.
//! - `game_sounds`: unit, ambient and music sounds derived each frame from the world and view.
//! - `ghosts`: the ghosts of a wall being drawn and a gate being placed, stood as their built
//!   pieces are.
//! - `goal_marks`: the selection's goal marks kept from frame to frame: rally flags, waypoints
//!   and marching lines, as `EEGraphicalGoalManager` keeps its effects; and the indicator on a
//!   unit a priest is converting.
//! - `graphics_quality`: the settings screen's graphics options and quality presets: the
//!   original's five presets, the one the options match, and the options kept.
//! - `hand`: the mouse wheel and middle button over a frame, for steering the camera.
//! - `help_text`: the command panel's help strings: its squares' and its upgrade buttons'.
//! - `host_lines`: what the chat log says when a network game loses its host, and of a shared
//!   save, in the original's words.
//! - `hotkeys`: the in-game form's own hot keys.
//! - `hover`: the pointer over the world with no interface mode, from the selection's kinds.
//! - `hud`: the in-game form's backgrounds and panels, drawn over the live view.
//! - `icon_bar`: the selected-units icon bar's layout, what it shows and what a click on it asks.
//! - `key_repeat`: key repeat as the original has it: game keys once, text editing keys by the
//!   engine's edit box (500 ms, then every 50 ms).
//! - `kept_options`: the options the game itself changes (F2's zoom mode, the summary's tab), and
//!   the zoom mode one run hands the next.
//! - `kinds`: the classes' kind masks and the selection's, which the mouse steers by.
//! - `frustum`: the selection box's frustum: the planes through the eye and the box's sides,
//!   and a unit's model tested against them.
//! - `known_files`: whether the user's game files are copies RustEE knows, for the LAN screen.
//! - `lan_saves`: a LAN game on a random map saved with what it was started from, to be resumed.
//! - `lasso`: the original's mouse selection rules: a click's modifiers, the box's and the
//!   double click's picks, and the 63 the selection message carries.
//! - `line_graph`: the engine's graphs, series and line graph control, as the post-game time
//!   line draws them.
//! - `load_screens`: the single-player scenario and saved game screens' lists and Load, as the
//!   original fills and checks them.
//! - `late_models`: the models of classes no load foresaw, read when a unit of one appears.
//! - `loading`: the loading screen (form 23): its status bar, label and the players' rows.
//! - `lobby`: the random-map setup screen, drawn and driven.
//! - `lobby::dropdowns`: the setup screen's options and teams as combo boxes with open lists.
//! - `menus`: the menus before a game, each a form from the interface databases.
//! - `menus::name_box`: the single-player menu's Player Name box.
//! - `menus::{chooser, civ}`: the Game Tools menu and Civilization Builder (forms 9, 7, 15, 16, 17),
//!   and the custom campaign and predefined civilization choosers (forms 34, 35).
//! - `message_box`: the message box the game builds in code: its five modes, layout and answers.
//! - `minimap_flare`: the bitmap that flashes on the minimap at an attack or a flare.
//! - `minimap_layer`: the minimap's ground texture and its 64 × 64 layer of fog and unit markers.
//! - `minimap_mouse`: the minimap's mouse: a press drags the camera, a right press orders.
//! - `new_map`: the blank map the game tools menu's Scenario Editor opens the editor on.
//! - `model_effects`: the effects drawn as models: their models, and the splashes, beams and teleports.
//! - `mouse_options`: the mouse sensitivity and left-handed options applied to the window.
//! - `menu_music`: the menus' music, each form's MP3 decoded and looped while menus name it.
//! - `moving_parts`: the moving parts of the units drawn, stepped from tick to tick.
//! - `movies`: the Bink movies: the logos and intro at start, a briefing's movie (`bink`).
//! - `mp3_voice`: MP3 files (music, voices) decoded to the speaker's rate by `sound::mp3`.
//! - `device`: the GPU executor of `render::command` lists, over a backend (OpenGL or Metal).
//! - `network_pause`: stopping a game over the network: the host's pause, the in-game screens'
//!   pause and the main form's unpause, the end's pause, and when "GAME PAUSED" shows.
//! - `input_script`: a headless run's mouse and keys, and the frames it writes (`--input`).
//! - `interface_sounds`: the interface's sounds: a button's press sound as the left button goes
//!   down, the chat's arrival, the volume test, the lobby's click (`notes/sound.md` 8).
//! - `interface_statistics`: the person's clicks and selections, and their 0xa6 report.
//! - `metal`: the Metal backend (macOS), through `platform::Metal`.
//! - `opengl`: the OpenGL backend, through `platform::Gl`.
//! - `orders`: what a right click asks of the selection.
//! - `original_map`: the explored and remembered map written into that file's map chunk.
//! - `original_effects`: its effects chunk, the Farms' from the world.
//! - `original_saves`: a running game written as the original's saved game over its file.
//! - `original_triggers`: its triggers' progress in that file's scenario chunk.
//! - `panel`: the command panel's train and research grid.
//! - `placement`: placing a building: the ghost under the cursor and its footprint's test.
//! - `picker`: the unit under the cursor as the original's picker finds it: the models' boxes,
//!   then their triangles, then the choice by depth and priority.
//! - `pointer`: which mouse pointer shows, and drawing it.
//! - `quads`: the interface recorded as textured quads for the GPU, with its atlases.
//! - `quick_save`: F4 in play: the quick save named by the date, and the last quick and automatic
//!   saves loaded with Shift and Control.
//! - `farms`: farms drawn as the original's farm effect, not as their class's model.
//! - `quake_view`: the earthquake's cracks and its caster's strip drawn, and its camera shake.
//! - `priest_sounds`: the priests' and fliers' sound parameters: the fliers' Doppler pitch, and
//!   silence for a priest the person does not see.
//! - `projectiles`: the projectiles as drawn, in flight and lying where they fell, and what one
//!   makes as it lands.
//! - `warp_blink`: Time Warp's blink: its unit tinted purple and black from its first graphic's
//!   end.
//! - `warp_view`: where Time Warp's graphics stand: above its unit by the unit's height.
//! - `volcano_view`: the volcano's mountain in the running game: built, risen and sunk.
//! - `presentation`: what the triggers show beyond the chat line (cinematics, fades, the end).
//! - `preferences`: the options the port keeps (volumes, scroll speeds, renderer, resolution).
//! - `registry_options`: every option the original keeps in the registry, as the loader and saver
//!   read, default, clamp and write them, kept in the options file.
//! - `presses`: the engine's mouse and key timing: double presses (250 ms, keys 450), the
//!   lasso's 10-pixel drag, and the edge scroll's 25 ms poll.
//! - `recordings`: the recording every LAN game keeps of itself, and the file it started from.
//! - `renderer`: choosing the 3D backend, with software as the fallback, and its benchmark.
//! - `screenshots`: F9's pictures of the frame and of the whole map, saved beside the game.
//! - `save_options`: the game options and machine words a saved game's header holds, a random
//!   map's built from its set-up.
//! - `saves`: the in-game Save Game and Load Game screens: the saved games listed, the name.
//! - `save_writer`: saved games packed and written on a thread beside the game.
//! - `saved_players`: a saved game's players chunk from the world, the set-up's names and the
//!   computer players.
//! - `saved_labels`: the players' and civilizations' names a saved game keeps, in a wrapper
//!   around the simulation's save.
//! - `storm_sounds`: the rain's sounds: its loop and its thunder.
//! - `strike_effects`: what a weapon makes as it fires: the muzzle flash, smoke, tracers and beams.
//! - `summary`: the post-game summary: its tabs, the players' bars and the time line.
//! - `scene`: the live 3D view: loads textures and models, records the frame, runs a backend.
//! - `scroll`: the scroll's move of the point looked at, held inside the map's edge planes.
//! - `see_through`: F5's see-through modes, which fade the trees.
//! - `select`: selecting units and ordering them with the mouse.
//! - `session`: what the person is doing outside the simulation: open forms, pause, quit.
//! - `settings_screen`: the Game Settings screen's audio, interface and Show Blood options,
//!   and the screen over a running game, whose OK puts every option in force at once.
//! - `game_options`: the lobby's remembered game options (the registry's `Game Options`
//!   subkey), kept in `game/game_options.txt` and restored as the lobby opens.
//! - `network_adapters`: the settings screen's Network Adapter combo and the machine's
//!   adapters it lists.
//! - `setup`: the random-map game's slots and options, as the lobby keeps them.
//! - `shadows`: ground shadows of the drawn units, and the plain objects' scatter.
//! - `shift_mode`: Shift's press and release, which enter and leave the shift mode.
//! - `shots`: the cinematic camera in a running game: camera effects' keys from the world.
//! - `sim`: a running game: the world built from the user's data, stepped at 50 ms ticks.
//! - `won`: the WON lobby's screens for LAN play, built from its resource scripts.
//! - `won::{build, props, script}`: the scripts read and run into components: defines,
//!   groups, resources, expressions, each type's properties.
//! - `won::{controls, draw, skin, tree}`: the components, their layouts, the skin's images
//!   and buttons, and drawing them as the lobby draws.
//! - `won::dialogs`: the lobby's dialogs (confirmation, message, connecting, file) sized and
//!   filled from their scripts; `won::lan::modals` puts them to use on the LAN screen.
//! - `won::lan::files`: the room's game file in play: the host serves it, a joiner fetches it.
//! - `won::lan::modals`: the LAN screen's dialogs in play: the questions Dissolve Game and Leave
//!   Game ask, why a game ended or refused a join, connecting after Start, the file dialog.
//! - `won::options`: what the WON lobby remembers (`LobbyPersistentData`): the Options page's
//!   checks, ping limit, default tab and names, kept in `game/lobby_options.txt`.
//! - `won::game_rows`: the LAN list's rows as painted: the icons, and an opened game's options
//!   and people under it.
//! - `won::lan::chat`: the room's chat: to everyone, to the team, and whispers.
//! - `won::lan::direct`: the LAN screen's Direct Connect tab: its saved games, asked and joined.
//! - `won::lan::games`: the LAN list in play: opening a row, asking its host, joining by it.
//! - `won::lan::header`: the LAN list's header: sorting by a column and filtering by its box.
//! - `won::lan::options_page`: the LAN screen's Options tab in play, bound to them.
//! - `won::input`: the mouse and keys on the lobby's screens: hover, clicks, combo lists, the
//!   colour chooser and typing.
//! - `won::{game, playing}`: the LAN game after Start over the original's protocol: the
//!   connecting phase and the game the room agreed, then the game in play (ticks, checksums,
//!   orders and chat, pauses, leaving, host migration).
//! - `won::playing::owed`: the ticks the host granted, run at their rate.
//! - `won::peer`: the LAN game in play as the session holds it: the world stepped by the host's
//!   ticks, the chat audiences, and the notes the person is told.
//! - `won::progress`: the people's progress while a LAN game is built, for the loading screen.
//! - `won::{lan, lan_folders}`: the LAN screen in play (browsing, hosting and joining over the
//!   original's lobby, the room's real state), from NeoEE's folders with its theme over them.
//! - `won::room`: Empire Earth's options panel and player rows on the room tab, bound to the
//!   original's room.
//! - `won::scroll`: the lobby's lists and chat scrolled: their bar, its parts and the wheel.
//! - `skin`: the in-game form's art by epoch: which texture pair each background takes.
//! - `skirmish`: a random-map game generated from the setup's settings.
//! - `speaker`: mixing the interface's sounds and feeding the platform's output.
//! - `stage`: drawing the presentation: fades, the letterbox, subtitles, flares.
//! - `tape`: recording and replaying the game played (`--record`, `--replay`).
//! - `text_scratch`: the room text is drawn in, kept between texts with the font last hinted.
//! - `timing`: where a frame's time goes, per stage.
//! - `tool_tips`: when and where a form's tool tip shows.
//! - `trigger_effects`: the rain, snow and other graphics a scenario's triggers show.
//! - `triggers`: the scenario's triggers in the running game, and what they show the person.
//! - `tributes`: the diplomacy form's tributes, paid as each amount is set and given back.
//! - `unit_effects`: the 3D effects on units: the plague's and the famine's vermin and flies, the
//!   Nano Virus, the Shield Battery's shield and the storms' funnels.
//! - `unit_names`: the owner's name over the hovered unit of another player.
//! - `unit_sounds`: animation sounds, played when a unit's animation reaches its sound frame.
//! - `video_card`: the settings screen's video card combo: the machine's screens, the one
//!   drawn on selected, and a choice moving the window there.
//! - `video_modes`: the settings screen's resolution list as the original builds it: the modes
//!   offered, their order, their lines, the one selected and the refresh rate switched to.
//! - `video_tab`: the settings screen's video tab: the renderer and resolution lists and
//!   vertical sync.
//! - `voices`: the voices a scenario's triggers speak, found, decoded and banked.
//! - `wall_preview`: the wall the person is drawing: a ghost piece on each tile of its line, kept
//!   while the pointer rests on either end.
//! - `widgets`: a form's standard controls from `dbuicontrols`, drawn and driven.
//! - `zoom_glide`: a change of zoom glides the camera to its new pitch and offset in 0.3 s.
//! - `aim_mouse`: the mouse while the command panel aims: each mode's buttons, clicks and
//!   refusals.
//! - `aircraft_keys`: B, A, F and D: the person's nearest airplane of a kind.
//! - `area_lines`: the area effect's outline for the person's selection, from the world.
//! - `autosave`: the automatic save on the game's server, and the trim of the automatic saves.

mod aim_mouse;
mod aircraft_keys;
mod area_lines;
mod autosave;
mod bands;
mod breath;
mod briefing;
mod calamity_timing;
mod calamity_view;
mod camera_keys;
mod camera_start;
mod campaign_editor;
mod campaign_editor_screen;
mod campaign_progress;
mod campaign_screen;
mod campaigns;
mod chat_history;
mod chat_log;
mod civ_builder;
mod civ_in_game;
mod clock;
mod command_drag;
mod command_line;
mod command_squares;
mod confirmations;
mod control_groups;
mod custom_campaign;
#[cfg(test)]
mod data_fixtures;
mod device;
mod display;
mod dropped;
#[cfg(test)]
mod edge_orders;
mod editor;
mod editor_camera;
mod editor_save;
mod effect_sounds;
mod effects;
mod endurance;
mod failure;
mod farms;
mod fingerprint;
mod fingerprint_shown;
mod focus_points;
mod font_size;
mod fonts;
mod form_update;
mod frustum;
mod gallery;
mod game_flow;
mod game_folder;
mod game_music;
mod game_options;
mod game_sounds;
mod ghosts;
mod given_names;
mod goal_marks;
#[cfg(test)]
mod gpu_compare;
#[cfg(test)]
mod gpu_compare_blasts;
#[cfg(test)]
mod gpu_compare_edges;
#[cfg(test)]
mod gpu_compare_falls;
#[cfg(test)]
mod gpu_compare_farms;
#[cfg(test)]
mod gpu_compare_goals;
#[cfg(test)]
mod gpu_compare_unit_effects;
mod graphics_quality;
mod hand;
mod help_text;
mod host_lines;
mod hotkeys;
mod hover;
mod hud;
mod icon_bar;
mod input_script;
mod interface_sounds;
mod interface_statistics;
mod kept_options;
mod key_repeat;
mod kinds;
mod known_files;
mod lan_saves;
mod lasso;
mod late_models;
mod line_graph;
mod load_screens;
mod loading;
mod lobby;
mod lobby_messages;
mod menu_music;
mod menus;
mod message_box;
#[cfg(target_os = "macos")]
mod metal;
mod minimap_flare;
mod minimap_layer;
mod minimap_mouse;
mod model_effects;
mod mouse_options;
mod movies;
mod moving_parts;
mod mp3_voice;
mod network_adapters;
mod network_pause;
mod new_map;
mod opengl;
mod orders;
mod original_effects;
mod original_map;
mod original_saves;
mod original_triggers;
mod panel;
mod picker;
mod placement;
#[cfg(test)]
mod players_written;
mod pointer;
mod predefined_civ;
mod preferences;
mod presentation;
mod presses;
mod priest_sounds;
mod projectiles;
mod quads;
mod quake_view;
mod quick_save;
mod recordings;
mod registry_options;
mod renderer;
mod save_options;
mod save_writer;
mod saved_labels;
mod saved_players;
mod saves;
mod scene;
mod screenshots;
mod scroll;
mod see_through;
mod select;
mod session;
mod settings_screen;
mod setup;
mod shadows;
mod shift_mode;
mod shots;
mod sim;
mod skin;
mod skirmish;
mod speaker;
mod stage;
#[cfg(test)]
mod storm;
mod storm_sounds;
mod strike_effects;
mod summary;
mod tape;
mod text_scratch;
mod timing;
mod tool_tips;
mod tributes;
mod trigger_effects;
mod triggers;
mod unit_effects;
mod unit_names;
mod unit_sounds;
#[cfg(test)]
mod users_save_chunks;
#[cfg(test)]
mod users_saves;
mod video_card;
mod video_modes;
mod video_tab;
mod voices;
mod volcano_view;
mod wall_preview;
mod warp_blink;
mod warp_view;
mod widgets;
mod won;
mod zoom_glide;

use platform::{Event, KEY_ESCAPE, Window};
use std::time::{Duration, Instant};
use timing::{Stage, Timings};
use view::interface::Canvas;

/// Frames are paced this far apart, by the platform's high-resolution clock: 60 a second.
const FRAME_NANOSECONDS: u64 = 16_666_667;
const _: () = assert!(FRAME_NANOSECONDS > 0 && FRAME_NANOSECONDS < 1_000_000_000, "a frame rate");

fn main() {
    let here = std::env::current_dir().unwrap_or_default();
    let found = game_folder::enter();
    // Not `args`, which panics on a word that is no Unicode.
    let given: Vec<String> =
        std::env::args_os().skip(1).map(|w| w.to_string_lossy().into_owned()).collect();
    let moved = std::env::current_dir().is_ok_and(|now| now != here);
    let given = if moved { failure::from_elsewhere(&given, &here) } else { given };
    let arguments = command_line::translated(&given, std::path::Path::new(saves::FOLDER));
    failure::keep_panics();
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&arguments, &found)));
    save_writer::finish();
    let (error, code) = match ran {
        Ok(Ok(report)) => {
            println!("{report}");
            return;
        }
        Ok(Err(error)) => {
            eprintln!("{error}");
            (error, 1)
        }
        // It has printed itself; the code is the one the standard library ends with.
        Err(_) => (failure::crash(), 101),
    };
    game_folder::tell(&error, &arguments);
    std::process::exit(code);
}

/// A BMP file decoded, for the viewer's backdrop.
fn load_image(path: &str) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    assert!(!path.is_empty(), "a path was given");
    let image = bmp(&bytes)?;
    assert!(image.width > 0 && image.height > 0, "an image with pixels");
    Ok(image)
}

fn run(arguments: &[String], found: &game_folder::Found) -> Result<String, String> {
    if arguments.first().is_some_and(|a| a == "--gallery") {
        return gallery::run(arguments);
    }
    if arguments.first().is_some_and(|a| a == "--campaign-editor") {
        return campaign_editor::run(arguments);
    }
    // A replay that says what game it is of starts that game.
    let arguments = &tape::arguments_with_start(arguments)?;
    let options = parse(arguments)?;
    assert!(options.player > 0, "the person plays a slot");
    // The resolution: `--resolution`, else the options'; following the window, the window
    // opens at its remembered size; a benchmark or a capture draws at the default unless told,
    // so that its timings and pictures compare from run to run.
    let kept = preferences::Preferences::load(std::path::Path::new("."));
    let unless_told =
        if options.headless() { display::Resolution::Window } else { kept.resolution };
    let resolution = options.resolution.unwrap_or(unless_told);
    display::set_frame(display::starting_size(resolution, kept.window, options.headless()));
    if options.smoke {
        return display::smoke();
    }
    if options.image.is_none() && options.edit.is_none() {
        let menus = options.scenario.is_none() && options.random.is_none();
        game_folder::check(std::path::Path::new("."), found, menus && !options.headless())?;
    }
    if !options.headless() {
        fingerprint_shown::start(std::path::Path::new("."));
    }
    if let Some(size) = options.size {
        let (Some(count), Some(scenario)) = (options.bench, options.scenario.as_deref()) else {
            return Err("--size times a scenario's scene: give --scenario and --bench".to_owned());
        };
        let here = std::path::Path::new(".");
        let renderer = renderer::chosen(here, options.renderer);
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        return renderer::bench_scene(here, scenario, size, (count, renderer, options.perspective));
    }
    if let Some(path) = &options.edit {
        return editor::run(&options, path);
    }
    match play(&options, None)? {
        Played::Report(report) => Ok(report),
        Played::Lan(started) => play_lan(arguments, *started),
    }
}

/// What a run of the game ended with: its report, or a LAN game its room started, to build and
/// play next (`crate::won::game`).
enum Played {
    Report(String),
    Lan(Box<won::game::Started>),
}

/// The LAN game the room started: the same command line without `--lan` (nor `--lan-host` or
/// `--lan-join`), with the game to build and the person's world player, played with the
/// connection the room made. The world is built in this process, so the lobby and the game's
/// sockets stay open.
fn play_lan(arguments: &[String], started: won::game::Started) -> Result<String, String> {
    let mut kept = Vec::new();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        if ["--lan", "--lan-host", "--lan-join"].contains(&word.as_str()) {
            words.next();
            continue;
        }
        kept.push(word.clone());
    }
    kept.extend(started.arguments());
    let mut options = parse(&kept)?;
    options.won = Some(started.scenario_start()?.0);
    options.people = Some(started.people);
    options.table.clone_from(&started.table);
    options.sitting.clone_from(&started.sitting);
    // A recording asked for by name is never written over: the next game has a name of its own.
    let taken = |tape: &(bool, String)| tape.0 && std::path::Path::new(&tape.1).exists();
    if options.tape.as_ref().is_none_or(taken) {
        let from = options.scenario.as_ref().or(options.resume.as_ref()).map(std::path::Path::new);
        let path = recordings::begin(&game_folder(), quick_save::now(), from);
        options.tape = path.map(|path| (true, path));
    }
    assert!(options.lan.is_none(), "the LAN screen is done");
    assert!(options.lan_command.is_none(), "its command done");
    assert_eq!(options.player, started.own, "the person's world player");
    match play(&options, Some(started))? {
        Played::Report(report) => Ok(report),
        Played::Lan(_) => Err("a LAN game started inside a LAN game".to_owned()),
    }
}

/// What the session keeps beside the world, for a save.
fn kept_of(session: &session::Session) -> Kept<'_> {
    let own = (&session.labels, &session.control_groups);
    let kept = (session.remembered.all(), own, session.table.as_ref());
    assert!(kept.2.is_none() || session.source.is_none(), "a table is a random map's");
    assert!(kept.2.is_none_or(|t| !t.script.is_empty()), "with its map's script");
    kept
}

/// The state of the save a resumed LAN game goes on from, loaded into its `world` as built from
/// the settings in front of it (`crate::lan_saves`); none for any other game.
fn resume_table(
    options: &Options,
    world: Option<&mut game::world::World<'_>>,
) -> Result<Option<lan_saves::Resumed>, String> {
    let (Some(path), Some(world)) = (options.resume.as_deref(), world) else { return Ok(None) };
    let file = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    // A benchmark also goes on from a save of the game played alone.
    let alone = options.headless() && !file.starts_with(&lan_saves::MAGIC);
    let load = if alone { lan_saves::load_alone } else { lan_saves::load };
    let resumed = load(&file, world, humans_of(options));
    assert!(options.random.is_some(), "a map to load it into");
    assert!(options.scenario.is_none(), "not a file's game");
    resumed.map(Some).map_err(|e| format!("{path}: {e}"))
}

/// The game, or the viewer of an image, as the options ask. In the running game every player
/// slot but the person's is a computer player; in a LAN game, every slot but the people's.
/// The simulation's world, built in a frame of its own, on the heap, so the caller's frame holds
/// a pointer rather than the world's fixed-capacity arrays.
#[inline(never)]
fn boxed_world<'a>(sim: &'a mut sim::Sim) -> Result<Box<game::world::World<'a>>, String> {
    let world = sim.world()?;
    assert!(world.player_count() >= 1, "a world with players");
    Ok(world)
}

fn play(options: &Options, lan: Option<won::game::Started>) -> Result<Played, String> {
    assert!(options.edit.is_none(), "the editor runs on its own");
    let backdrop = options.image.as_deref().map(load_image).transpose()?;
    let mut menu = opening_menu(options, backdrop.as_ref());
    let here = std::path::Path::new(".");
    // The window opens first, so the loading screen shows while the game builds (form 23).
    let (mut window, plays) = (open_window(options)?, menu.is_none() && backdrop.is_none());
    // A thread of its own answers the others from here on, however long a stage takes.
    let lan = lan.map(won::progress::Serving::start).transpose()?;
    let mut loading = Loading::start(here, window.as_mut(), (plays, options), lan.as_ref());
    let (mut world, mut units, (mut simulation, computer_data, labels)) = sources(here, options)?;
    loading.advance(window.as_mut(), loading::Stage::Populating, lan.as_ref());
    let (colours, mut loaded) = (world_colours(world.as_ref()), textures_of(here, world.as_ref()));
    drop_mip_levels(here, options, (units.as_mut(), loaded.as_mut()));
    let levels = loaded.as_ref().map_or_else(Vec::new, scene::Textures::level_textures);
    let textures = loaded.as_ref().map_or_else(Vec::new, |l| l.textures(&levels));
    let sets = loaded.as_ref().map_or_else(Vec::new, |l| l.sets(&textures));
    let models = units.as_ref().map_or_else(Vec::new, scene::models_of);
    let image_levels = units.as_ref().map_or_else(Vec::new, scene::image_level_textures);
    let images = units.as_ref().map_or_else(Vec::new, |u| scene::textures_of(u, &image_levels));
    let mut scene_models = scene::Models::of(&models, &images, units.as_ref());
    scene_models.shadows = shadows_shown(here, options);
    let (mut script, voice_bank) = scenario_script(here, options, simulation.is_some())?;
    loading.advance(window.as_mut(), loading::Stage::Players, lan.as_ref());
    let setup = simulation.as_ref().map(computer_setup);
    let file_locks_speed = simulation.as_ref().and_then(sim::Sim::file_locks_speed);
    let falls = (!options.networked(), weather(here, options));
    simulation.iter_mut().for_each(|s| s.set_weather(falls.0, falls.1));
    let campaign = campaign_game(here, simulation.as_mut(), options);
    let (saved, opens) = opening_state(here, options, simulation.as_ref());
    let fresh = simulation.as_ref().and_then(|s| fresh_save(s, world.as_ref(), options));
    // The world lives on the heap: held by value it took megabytes of this frame, and with
    // `Sim::world` and `World::new` beneath it overflowed the main thread's 8 MB.
    let mut running = simulation.as_mut().map(boxed_world).transpose()?;
    let resumed = resume_table(options, running.as_deref_mut())?;
    let made = (running.as_deref_mut(), computer_data.as_ref(), setup);
    let (mut computers, mut scripted) = scenario_players(made, script.as_mut(), options)?;
    let (started, mut live, mut fogged) = (session::clock(), Vec::new(), (Vec::new(), None));
    let ((shading, water), wide) = (shading_and_water(world.as_ref()), wide_view(here, options));
    let reach = reach(here, options);
    let map = world.as_mut().map(scene::World::map).transpose()?;
    let tints = map.as_ref().map_or_else(Vec::new, |m| scene::tints(m, &shading));
    assert!(tints.is_empty() || map.is_some(), "tints belong to a map");
    let (side, drawn) = (side_of(map.as_ref()), map.is_some() || menu.is_some());
    let mut camera = start_camera(opens, (map.as_ref(), side), options);
    let mut frame = scene::Frame::with_water(display::frame().0, display::frame().1, water);
    let drawn_with = attach_renderer(&mut frame, drawn, (here, options), window.as_ref());
    let mut selection = new_selection(options.player, units.as_ref(), &models);
    let shown = (running.as_deref(), units.as_ref());
    let dressing = game_dressing(here, shown, &colours, scene_models.colours)?
        .voiced([voice_bank, briefing_voice(here, options, &labels.1)].concat());
    let waiting = options.networked() && !options.watches(); // For the others.
    let ready = loading::Stage::Complete { waiting };
    loading.advance(window.as_mut(), ready, lan.as_ref());
    let (mut session, mut speaker) =
        begin(here, (labels, campaign), (options, file_locks_speed), &dressing);
    session.fresh = fresh.filter(|_| session.map_seed.is_some()).map(Box::new);
    let thinking = (computer_data.as_ref(), setup);
    session.players = Box::new(players_saved(running.as_deref(), thinking, &session, options));
    session.presentation.focus_points = focus_points::FocusPoints::load(units.as_ref(), &models);
    resume((&mut session, &mut selection), saved, (&dressing, &tints));
    running.as_deref().into_iter().for_each(|world| selection.take_formation(world));
    // Over the network the peers' ticks come when the host grants them, whatever was played.
    let alone = running.as_deref().filter(|_| !options.networked() || options.watches());
    alone.into_iter().for_each(|world| session.start_at(world));
    resumed.into_iter().for_each(|r| r.take_up(&mut session));
    attach_network((options, running.as_deref(), &computers), lan, (&mut session, &mut selection))?;
    let (mut zoom_glide, mut glided) = (zoom_glide::ZoomGlide::default(), Duration::ZERO);
    // The point looked at as the last frame left it, and F9's presses.
    let (mut settled, mut pictures) = (camera.target, screenshots::Keys::default());
    // The units to draw, which grow if one of a class no load foresaw appears.
    let (mut watch, mut drawn_units) = (late_models::Watch::new(units.as_ref()), units.as_ref());
    let mut draw_frame =
        |input: Input<'_>, frames: u64, pixels: &mut [u32], t: &mut Timings| match &map {
            Some(map) => {
                // In a cinematic's keyboard mode F9 asks for the frame as it shows whatever is
                // held (`FUN_00659a3b`: `FUN_00661b04(-1, 1, 0)`).
                let shot = pictures.asked(input.events, !session.presentation.cinematic());
                let input = held_back(input, &mut session);
                frame.resize(display::frame()); // a resolution chosen since the last frame
                let settings = in_force(&session, (options, drawn_units), &mut scene_models);
                if options.endurance || (options.headless() && options.resume.is_some()) {
                    let person = options.player;
                    endurance::look(running.as_deref(), person, frames, &mut camera.target);
                }
                let (shown, held) = (camera, (&mut camera, &mut settled, &mut session.follow));
                settle_and_steer(held, input, (map, side), settings);
                let clock = water_clock(options.headless(), frames, &started);
                let glide = camera_keys::frame(&mut session.follow, (&mut glided, clock));
                if session.presentation.directed() {
                    zoom_glide = zoom_glide::ZoomGlide::default(); // The effect's camera moves itself.
                } else {
                    zoom_glide.follow(&mut camera, &shown, glide);
                }
                frame.set_clock(clock);
                #[cfg(test)]
                if let Some(storm) = &options.storm {
                    storm.befall(running.as_deref_mut(), &mut camera);
                }
                if let (Some(game_world), Some(found)) = (running.as_deref_mut(), drawn_units) {
                    let mut playing =
                        Playing::of(&mut camera, &mut selection, &mut session, &mut speaker);
                    let step =
                        (game_world, (computers.as_mut(), scripted.as_mut()), found, &mut live);
                    step_game(input.events, &dressing, step, (&mut playing, t));
                }
                let measures = (&mut selection, &mut session.presentation.focus_points);
                let now = (here, running.as_deref());
                watch.follow(now, &mut drawn_units, &mut scene_models, measures);
                session.effects.iter_mut().for_each(|e| e.give_terrain(&colours, &tints));
                let shown = if running.is_some() { live.as_slice() } else { scene_models.placed };
                let (gpu, rings) = (frame.uses_gpu(), selection.rings(running.as_deref(), &camera));
                let now = scene_models.showing((shown, &rings), &session);
                let fog = (&mut fogged.0, &mut frame.fog, &mut fogged.1);
                let lit = fogged_tints(running.as_deref(), selection.player, &tints, fog, gpu);
                t.lap(Stage::Fog);
                let (looks, size) = ((&sets[..], Some(&now)), display::frame());
                camera.wide = wide; // every frame: a cinematic makes its own camera
                camera.fog_depth = fog_deep(options, &session.options);
                camera.band = view::scene::WHOLE;
                if !session.presentation.directed() {
                    camera.set_reach(reach);
                    camera.band = view::scene::PLAY_BAND;
                }
                follow_world(&mut frame, &mut camera, (running.as_deref(), free_eye(&session)));
                if !options.stormed() || frames % 8 == 0 {
                    frame.draw(map, (&colours, lit), looks, &camera, size, pixels);
                }
                t.drawn(frame.parts);
                let fogged = (running.as_deref(), selection.player, tints.as_slice());
                let looks = (colours.as_slice(), looks, (water, clock));
                screenshots::save_map(here, shot, (map, side), looks, fogged);
                let playing = (&selection, running.as_deref());
                let dressed = (&dressing, &camera, !drawn_with.is_gpu());
                let asked = (options, frames, (here, shot));
                finale(&mut frame, (&mut session, t), (playing, dressed, input), (asked, pixels));
                kept_options::write_noted(here, options.headless(), &mut session);
                speaker.pump();
                #[cfg(test)]
                if let Some(storm) = &options.storm {
                    storm.look(storm::Shown {
                        world: running.as_deref(),
                        camera: &camera,
                        selection: &selection,
                        session: &session,
                        dressing: &dressing,
                    });
                }
                (!session.quit).then(|| situation(running.is_some(), &mut session))
            }
            None => {
                #[cfg(test)]
                if let (Some(storm), Some(menus)) = (&options.storm, menu.as_mut()) {
                    storm.look_at_menus(menus);
                }
                let shown = (input, frames, read_back(options, frames));
                let menus = (menu.as_mut(), backdrop.as_ref());
                idle_picture(menus, shown, (&mut frame, t), (&mut pictures, here, pixels))
            }
        };
    let report = event_loop(options, window, &mut draw_frame, (own_cursor(&dressing), drawn_with))?;
    let report = watch.judged(report, options.endurance)?;
    let leaving = session.leave_to.take();
    let played_as = session.labels.get(&options.player).map(|label| label.0.clone());
    // A network game's sockets close first: the LAN screen opens on the same ports.
    drop(session);
    leaving.iter().for_each(|menu| go_back(menu, (None, played_as.as_deref())));
    // The LAN screen's room started a game: it is built and played next, in this process.
    Ok(menu
        .and_then(|mut m| m.lan_started.take())
        .map_or(Played::Report(report), |l| Played::Lan(Box::new(l))))
}

/// What the menus started the game from (`crate::game_flow`), which decides the screen it goes
/// back to: none for a game they do not go back to, the editor's test play, a replay watched,
/// or a headless run, which end as before.
fn flow_source(options: &Options, campaign: bool) -> Option<game_flow::Source> {
    use game_flow::Source;
    if options.from_editor || (options.headless() && !options.stormed()) || options.watches() {
        return None;
    }
    if options.networked() {
        return Some(Source::Lan);
    }
    let source = match (&options.scenario, &options.random) {
        (Some(_), _) if options.saved_game => Source::SavedGame,
        (Some(_), _) if campaign => Source::Campaign,
        (Some(_), _) => Source::Scenario,
        (None, Some(_)) => Source::RandomMap,
        (None, None) => return None,
    };
    assert!(!campaign || source == Source::Campaign || options.saved_game, "a campaign's");
    assert!(!options.networked(), "a game of the person's own");
    Some(source)
}

/// Goes back to the menus on `screen` once the game has ended: a new run of this program with
/// `--menus` (`game_flow::menus_arguments`), as the menus start a game, this one ending. With
/// a `refusal`, that string's message box shows over them (`--refusal`). The LAN screen is told
/// the name the person `played_as` (`--played-as`): the original's lobby outlives its games, so
/// a person who has given no name stays the same "Unknown1500" all evening, and a saved game
/// still knows them.
fn go_back(screen: &game_flow::Menu, (refusal, played_as): (Option<u32>, Option<&str>)) {
    let mut arguments = game_flow::menus_arguments(screen);
    if let Some(id) = refusal {
        arguments.extend(["--refusal".to_owned(), id.to_string()]);
    }
    if let Some(name) = played_as.filter(|n| *screen == game_flow::Menu::Lan && !n.is_empty()) {
        arguments.extend(["--played-as".to_owned(), name.to_owned()]);
    }
    assert!(arguments.iter().any(|a| a == "--menus"), "the menus");
    let started = failure::start_again(arguments.iter().map(std::ffi::OsString::from).collect());
    if let Err(e) = started {
        eprintln!("back to the menus: {e}");
    }
}

/// Whether the original's pointers loaded, so the system's cursor hides.
fn own_cursor(dressing: &hud::Dressing<'_>) -> bool {
    let pointed = dressing.pointers.as_ref().is_some_and(|p| p.has(pointer::NORMAL));
    assert!(!pointed || dressing.pointers.is_some(), "a pointer from the loaded set");
    pointed
}

/// What a loaded game carries over: the starting stockpiles, and the saved events and
/// remembered doppelgangers with the person's groups.
type Saved = (Lobby, (Vec<(i32, i32)>, Memory));
/// What the lobby's set-up leaves for the summary: the starting stockpile and the teams.
type Lobby = ([i32; 5], sim::Teams);
/// The remembered doppelgangers, the person's selection and saved groups, and the flags of their
/// civilization's purchase.
type Memory = (Vec<scenario::map_fields::Doppelganger>, control_groups::Groups, [u8; 2]);

/// Puts what a loaded game carries over in the session: the starting stockpiles, the saved
/// events and the remembered doppelgangers; and gives the panels' minimaps the map's `tints`.
fn resume(
    (session, selection): (&mut session::Session, &mut select::Selection),
    ((starting, teams), (events, (memory, groups, purchase))): Saved,
    (dressing, tints): (&hud::Dressing<'_>, &[[u8; 3]]),
) {
    dressing.panels.iter().for_each(|p| p.set_minimap_tints(tints));
    session.starting = starting;
    session.teams = teams;
    session.presentation.events.restore(&events);
    session.remembered.restore(memory.clone());
    selection.take_groups(&groups);
    session.control_groups = groups.clone();
    session.begun_with = (memory, groups);
    session.civ_begun = purchase;
    session.civ.restore(purchase);
    assert_eq!(session.starting, starting, "kept");
}

/// What the game takes up once it is built: a saved game's state and where the camera opens.
fn opening_state(
    here: &std::path::Path,
    options: &Options,
    simulation: Option<&sim::Sim>,
) -> (Saved, Option<camera_start::Start>) {
    (saved_state(here, options, simulation), opening_point(options, simulation))
}

fn saved_state(here: &std::path::Path, options: &Options, simulation: Option<&sim::Sim>) -> Saved {
    let starting = simulation.map_or([0; 5], |s| s.starting_resources(here));
    let events = simulation.map_or_else(Vec::new, |s| s.saved_events(options.player));
    let memory = simulation.map_or_else(Vec::new, sim::Sim::saved_doppelgangers);
    let groups = simulation.and_then(|s| s.saved_groups(options.player)).unwrap_or_default();
    let teams = simulation.map_or_else(Default::default, sim::Sim::player_teams);
    let purchase = simulation.map_or([0; 2], |s| s.saved_purchase(options.player));
    ((starting, teams), (events, (memory, groups, purchase)))
}

/// The loading screen (form 23) while a game builds: shown in the window between the build's
/// stages. Nothing shows for a menu, an image or a headless run.
struct Loading(Option<loading::Display>);

impl Loading {
    fn start(
        here: &std::path::Path,
        mut window: Option<&mut Window>,
        (plays, options): (bool, &Options),
        lan: Option<&won::progress::Serving>,
    ) -> Loading {
        let mut loading = Loading(None);
        if plays && window.is_some() {
            let rows = lan.map_or(&[][..], |serving| &serving.rows);
            loading.0 = loading::Display::load(here, rows);
            loading.advance(window.as_deref_mut(), loading::Stage::Media, lan);
            let creating = loading::Stage::Creating { random_map: options.random.is_some() };
            loading.advance(window, creating, lan);
        }
        loading
    }

    /// Messages 0x40a and 0x40b: the bar and the label to `stage`, drawn at once
    /// (`AdvanceLoadingProgress_006620a1`, `ShowLoadingText` 006629cb); in a LAN game the
    /// others are told, and their bars show how far they are (`won::progress`).
    fn advance(
        &mut self,
        window: Option<&mut Window>,
        stage: loading::Stage,
        lan: Option<&won::progress::Serving>,
    ) {
        let percent = stage.percent().unsigned_abs();
        let others = lan.map(|serving| serving.advance(percent.min(100)));
        let (Some(shown), Some(window)) = (self.0.as_mut(), window) else { return };
        shown.reach(stage);
        for (row, percent) in others.unwrap_or_default().into_iter().enumerate() {
            shown.screen.advance_player(row, percent);
        }
        let pixels = shown.render(display::frame());
        // A failed present only loses a frame of the loading screen.
        let _ = window.present(&pixels);
    }
}

/// The Weather Effects option (`DAT_00919465`), from the options file. A benchmark or a
/// capture always runs without it, so that its runs compare whatever the options say
/// **[port]**.
fn weather(here: &std::path::Path, options: &Options) -> bool {
    let kept = preferences::Preferences::load(here).graphics.checks[graphics_quality::WEATHER];
    let on = kept && !options.headless();
    assert!(!on || !options.headless(), "headless runs compare");
    on
}

/// What a game's frame shows, for the cursor's confinement (`display::Confinement`): a match
/// when the world `runs`, and a dialog when a form is open over it. The setting is the event
/// loop's to fill in.
fn situation(runs: bool, session: &mut session::Session) -> display::Situation {
    let (dialog, centre) = (session.open.is_some(), session.presentation.take_recentre());
    let shown = display::Situation { setting: false, playing: runs, dialog, awake: runs, centre };
    assert!(!shown.setting, "the setting is not the frame's");
    assert!(shown.playing || session.open.is_none() || !runs, "a dialog over a match");
    assert_eq!(shown.dialog, session.open.is_some(), "a dialog when a form is open");
    shown
}

/// The game's window, or none for a benchmark or a capture, which draw with no window. It
/// opens before the renderer is chosen, so that a GPU (OpenGL or Metal) can draw on it.
fn open_window(options: &Options) -> Result<Option<Window>, String> {
    if options.headless() {
        return Ok(None);
    }
    let window = Window::open("Empire Earth", display::frame().0, display::frame().1)
        .map_err(|e| format!("window: {e:?}"))?;
    assert_eq!(window.size(), display::frame(), "the window shows our frame size");
    assert!(!options.headless(), "a window to play in");
    Ok(Some(window))
}

/// Whether the ground shadows are drawn: the options' Display Shadows (on by default, as the
/// original's options start); a capture or a benchmark draws them, so that runs compare.
fn shadows_shown(here: &std::path::Path, options: &Options) -> bool {
    let kept = !options.headless()
        && preferences::Preferences::load(here).graphics.checks[graphics_quality::SHADOWS];
    let shown = options.headless() || kept;
    assert!(shown || !options.headless(), "captures draw them");
    assert!(shown == kept || options.headless(), "else as the options say");
    shown
}

/// The shadows and the clouds as the options in force say (`DAT_00919454`, read as the units'
/// shadows are drawn, `FUN_00506ad8`; `DAT_00919453`, read as the clouds' layer is built and
/// drawn, `FUN_0050750a`, `EEROTerrain::Render` 00508390), each frame, so that the settings
/// screen's OK over a game shows at once; a capture or a benchmark draws both, so that runs
/// compare. `clouds` is the clouds' texture.
fn graphics_shown(
    options: &Options,
    kept: &preferences::Preferences,
    clouds: Option<usize>,
) -> (bool, Option<usize>) {
    let checks = &kept.graphics.checks;
    let shadows = options.headless() || checks[graphics_quality::SHADOWS];
    let shown = clouds.filter(|_| options.headless() || checks[graphics_quality::CLOUDS]);
    assert!(shown.is_none() || clouds.is_some(), "the clouds' own texture");
    assert!(!options.headless() || shadows, "captures draw shadows");
    (shadows, shown)
}

/// The options in force a frame takes (the session's, which the settings screen over the game
/// changes): the shadows and clouds drawn ([`graphics_shown`], the clouds' texture from
/// `units`) and the side and grab scroll speeds, returned.
fn in_force(
    session: &session::Session,
    (options, units): (&Options, Option<&scene::Units>),
    models: &mut scene::Models<'_>,
) -> (f32, f32) {
    let kept = &session.options;
    let clouds = units.and_then(|u| u.cloud_picture);
    (models.shadows, models.cloud_picture) = graphics_shown(options, kept, clouds);
    // The models' detail (`DAT_00919418`, read by every unit draw); a capture draws the highest.
    models.detail = if options.headless() { 2 } else { kept.graphics.model_detail };
    models.lighting = options.headless() || kept.graphics.checks[graphics_quality::LIGHTING];
    models.trilinear = options.headless() || kept.graphics.checks[graphics_quality::FILTER];
    models.smooth = options.headless() || kept.extra.flag("Animation Smoothing");
    let settings = (kept.side_setting(), kept.grab_setting());
    assert!(settings.0 >= 1.5 && settings.1 > 0.0, "the sliders' ranges");
    assert!(models.cloud_picture.is_none() || clouds.is_some(), "its own texture");
    settings
}

/// Whether the perspective camera widens past 4:3 (`view::scene::Camera::wide`, the port's
/// addition): `--wide-view`, else the options' `wide_view`; a capture or a benchmark keeps the
/// original's view unless told, so that runs compare.
fn wide_view(here: &std::path::Path, options: &Options) -> bool {
    let kept = !options.headless() && preferences::Preferences::load(here).wide_view;
    let wide = options.wide_view.unwrap_or(kept);
    assert!(options.wide_view.is_some() || !options.headless() || !wide, "off unless told");
    assert!(options.wide_view.is_none_or(|w| w == wide), "the flag wins");
    wide
}

/// How far the camera goes and sees (`--far-zoom`, else the options' `far_zoom`, on unless
/// turned off); a capture or a benchmark keeps the original's unless told.
fn reach(here: &std::path::Path, options: &Options) -> view::scene::Reach {
    let kept = !options.headless() && preferences::Preferences::load(here).far_zoom;
    let far = options.far_zoom.unwrap_or(kept);
    assert!(options.far_zoom.is_some() || !options.headless() || !far, "off unless told");
    assert!(options.far_zoom.is_none_or(|f| f == far), "the flag wins");
    if far { view::scene::Reach::FARTHER } else { view::scene::Reach::ORIGINAL }
}

/// How deep the distant fog is: as the option Zoom Lock of `kept` has it; a capture or a benchmark
/// draws the original's default, so that runs compare.
fn fog_deep(options: &Options, kept: &preferences::Preferences) -> f32 {
    let deep = view::scene::fog_depth(kept.extra.real("Zoom Lock"));
    let shown = if options.headless() { view::scene::FOG_DEPTH } else { deep };
    assert!(shown >= view::scene::FOG_DEPTH_MIN && shown.is_finite(), "some fog");
    assert!(!options.headless() || shown == view::scene::FOG_DEPTH, "captures alike");
    shown
}

/// What lies over a running game's scene: the selection and the world, the interface with the
/// camera and whether the frame is drawn in software, and the frame's input.
type Over<'a> = (
    (&'a select::Selection, Option<&'a game::world::World<'a>>),
    (&'a hud::Dressing<'a>, &'a view::scene::Camera, bool),
    Input<'a>,
);
/// What a frame may be read back for: the options, the frame's number, and F9's picture with
/// the folder the game runs in.
type Asked<'a> = (&'a Options, u64, (&'a std::path::Path, Option<screenshots::Shot>));

/// Draws what lies over the scene of a running game ([`top`]; nothing for F9's picture without
/// the interface), shows the frame, and saves it when F9 asked for it (`shot`).
fn finale(
    frame: &mut scene::Frame,
    (session, timings): (&mut session::Session, &mut Timings),
    (playing, (dressing, camera, software), input): Over<'_>,
    ((options, frames, (here, shot)), pixels): (Asked<'_>, &mut [u32]),
) {
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    let mut canvas = Canvas { quads: frame.quads(), pixels: &mut *pixels };
    let pointed = if shot == Some(screenshots::Shot::Bare) {
        None
    } else {
        let drawn = ((dressing, camera), software);
        top((session, &mut *timings), playing, drawn, input, &mut canvas)
    };
    let wanted = shot.is_some_and(|s| !matches!(s, screenshots::Shot::Map(_)));
    let read_back = read_back(options, frames) || wanted;
    show(frame, (dressing, pointed), (options, read_back, timings), pixels);
    if wanted {
        screenshots::save_frame(here, pixels);
    }
    assert!(!wanted || read_back, "a picture of what was drawn");
}

/// Shows a frame drawn with a GPU from the GPU (`scene::Frame::present`): the scene, the
/// interface's layer in `pixels` and the `pointed` pointer's texture. Nothing is read back but
/// when `read_back` (a capture, a benchmark's last frame, or F9's picture). The time it takes is
/// the frame's present stage. False, doing nothing, for a frame drawn in software.
fn show(
    frame: &mut scene::Frame,
    (dressing, pointed): (&hud::Dressing<'_>, Pointed),
    (options, read_back, timings): (&Options, bool, &mut Timings),
    pixels: &mut [u32],
) -> bool {
    let pointer = pointed.and_then(|(chosen, at)| {
        dressing.pointers.as_ref()?.texture(chosen).map(|texture| (texture, at))
    });
    assert!(pointed.is_none_or(|(p, _)| usize::from(p) < pointer::FILES.len()), "a pointer");
    let shown =
        frame.present(pixels, pointer.as_ref().map(|(texture, at)| (texture, *at)), read_back);
    assert_eq!(shown, frame.uses_gpu(), "a GPU shows its frames");
    assert!(pointed.is_none() || shown, "a pointer is returned only for the GPU to draw");
    if shown {
        timings.lap(Stage::Present);
        // A benchmark's present has waited for the GPU: its own clock for the frame is ready.
        if options.bench.is_some()
            && let Some(nanoseconds) = frame.gpu_nanoseconds()
        {
            timings.add_gpu(nanoseconds);
        }
    }
    shown
}

/// Whether frame `frames` (counting from 0) drawn with a GPU is read back into the pixels: for
/// a capture, and for a benchmark's last frame.
fn read_back(options: &Options, frames: u64) -> bool {
    let last = options.bench.is_some_and(|n| frames + 1 == BENCH_WARM_UP_FRAMES + n);
    assert!(!last || options.bench.is_some(), "a last frame of a benchmark");
    options.capture.is_some() || last
}

/// A pointer to draw, by number, and its pixel.
type Pointed = Option<(u8, (i32, i32))>;

/// Draws the game's 3D view, or the main menu's forms, with the renderer chosen
/// (`crate::renderer`), when there is a map or a menu to draw; the viewer of an image has none. A GPU draws on `window` when there is one, waiting for the
/// display's refresh unless `--vsync off` or the options say not to.
fn attach_renderer(
    frame: &mut scene::Frame,
    drawn: bool,
    (here, options): (&std::path::Path, &Options),
    window: Option<&Window>,
) -> preferences::Renderer {
    assert!(frame.gpu().is_none(), "a frame's backend is chosen once");
    if !drawn {
        return preferences::Renderer::Software;
    }
    let chosen = renderer::chosen(here, options.renderer);
    let vsync = options.vsync.unwrap_or_else(|| preferences::Preferences::load(here).vsync);
    let attached = renderer::attach(frame, chosen, display::frame(), (window, vsync));
    // Not the one chosen: Metal falls back to OpenGL, which an options file brought from a Mac
    // to a PC asks for.
    assert!(attached == chosen || attached != preferences::Renderer::Metal, "or fell back");
    attached
}

/// The time the water animates by: the clock's since the game began, or in a benchmark the
/// frames' own 60ths of a second, so that every run draws the same frames.
fn water_clock(bench: bool, frames: u64, started: &platform::Clock) -> Duration {
    let clock = if bench {
        Duration::from_nanos(frames.saturating_mul(FRAME_NANOSECONDS))
    } else {
        started.elapsed()
    };
    assert!(bench || clock <= started.elapsed(), "the clock's time so far");
    assert!(!bench || clock.as_nanos() % u128::from(FRAME_NANOSECONDS) == 0, "whole frames");
    clock
}

/// The session over a scenario's `labels` and campaign game (with the lag notice's line)
/// and the speaker over the dressing's sound bank, with the options the settings screen keeps
/// in force (`crate::preferences`, `crate::settings_screen::apply`): the sound and music
/// volumes, the music's reverb, the number of sounds, music on or off, and the rest the
/// session reads each frame (the scroll speeds, shadows, clouds, ambient sounds). A file's game
/// locks its speed as its header says (`file_locks_speed`), any other as the lobby does.
fn begin<'b>(
    here: &std::path::Path,
    (labels, campaign): (sim::Intro, Option<campaign_progress::Game>),
    (options, file_locks_speed): (&Options, Option<bool>),
    dressing: &'b hud::Dressing<'_>,
) -> (session::Session, speaker::Speaker<'b>) {
    let mut session = session::Session::with_tape(labels, options.tape.clone());
    session.campaign = name_civilization(&mut session.labels, campaign, options);
    session.flow_source = flow_source(options, session.campaign.is_some());
    session.tape_settings = options.start_described();
    session.tape_arguments = options.start_arguments();
    // The file the game started from, which a save writes over in the original's format.
    session.source = options.scenario.as_ref().map(std::path::PathBuf::from);
    if let Some(path) = session.source.as_ref() {
        session.presentation.name_by_file(given_names::of_file(path));
    }
    session.table.clone_from(&options.table);
    let described = options.random.as_deref().map(setup::Settings::parse);
    session.map_seed = described.and_then(Result::ok).map(|settings| settings.seed);
    session.from_editor = options.from_editor;
    if let (true, Some(path)) = (options.saved_game, session.source.as_ref()) {
        original_saves::restore_said(path, &mut session.said);
        session.briefing.blinking = original_saves::briefing_blinks(path).then_some(0);
    }
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    session.dropped = dropped::Lines::read(strings);
    name_players(&mut session.labels, options, strings);
    session.presentation.levels_dropped = mip_levels_dropped(here, options).0;
    for (kept, id) in session.chat_prefixes.iter_mut().zip([0x1c06, 0x1c03, 0x1c04, 0x1c05, 0x1c22])
    {
        let read = message_box::string(strings, id);
        if !read.is_empty() {
            *kept = read;
        }
    }
    let mut speaker = speaker::Speaker::new(&dressing.bank, options.muted());
    let kept = preferences::Preferences::load(here);
    speaker.music = Some(game_music::Music::new(here, std::process::id() | 1));
    // The sound system's start (part-028) sets the channels from the option at once.
    let starting = preferences::Preferences::original();
    speaker.set_channels_percent(settings_screen::sounds_percent(&starting));
    settings_screen::apply(&kept, &starting, (&mut session, &mut speaker));
    session.select_asked = options.select.clone();
    // The keypad's speeds; without the table, the user's data's.
    let world_table = std::fs::read(here.join("game/data/db/dbworld.dat")).unwrap_or_default();
    let locked = file_locks_speed.unwrap_or_else(|| {
        options.lobby_checks().is_some_and(|c| c[lobby_messages::Check::LockSpeed.index()])
    });
    let speeds = game::speed::SpeedTable::read(&world_table);
    session.speeds = (!locked).then(|| speeds.unwrap_or(game::speed::SpeedTable::DEFAULT));
    // How long chat lines show: the user's `dbworld` row 25, else its 6500.
    let chat = hud::world_integer(here, chat_log::CHAT_ROW).filter(|ms| *ms > 0);
    session.chat_milliseconds = chat.map_or(chat_log::CHAT_MILLISECONDS, u64::from);
    // A benchmark plays a 60th of a second a frame, so each run steps the same ticks; so does a
    // capture, so `--frames N --capture` shows the game at N / 60 seconds whatever the machine.
    session.fixed_frame = options.headless().then_some(FRAME_NANOSECONDS);
    if options.stormed() {
        session.fixed_frame = Some(endurance::FRAME_NANOSECONDS);
    }
    if options.endurance {
        session.fixed_frame = Some(endurance::FRAME_NANOSECONDS); // A tick a frame.
        session.saves_to = Some(endurance::saves_folder());
    }
    assert_eq!(session.options, kept, "in force");
    assert_eq!(session.music_on, kept.music_on, "applied");
    (session, speaker)
}

/// A scenario the menus started (`--briefing`) shows its briefing first, as the campaign
/// screen's Start Game opens it before the scenario loads (`crate::briefing`): not a saved
/// game, nor a game over the network, which start without it.
fn brief_before_play(options: &Options, runs: bool, session: &mut session::Session) {
    if options.briefing && runs && !options.saved_game && session.network.is_none() {
        briefing::open_before_play(session);
    }
    assert!(!session.briefing.before_play || options.briefing, "only when asked");
    assert!(!session.briefing.before_play || session.network.is_none(), "alone");
}

/// The person's selection, its health bars standing at the loaded models' heights.
fn new_selection(
    player: u8,
    units: Option<&scene::Units>,
    models: &[model::Model<'_>],
) -> select::Selection {
    let mut selection = select::Selection::new(player);
    if let Some(found) = units {
        selection.bar_heights = scene::bar_heights(found, models);
        selection.ring_sizes = found.selection_sizes.clone();
        selection.pick_boxes = scene::pick_boxes(found, models);
    }
    assert!(units.is_some() || selection.bar_heights.is_empty(), "heights from models");
    assert_eq!(selection.player, player, "the person's");
    selection
}

/// What draws over the scene: the outlines and panels (`overlay`), the help string the mouse
/// rests on, then the pointer, which is drawn into `pixels` when `software` and otherwise
/// returned (its number and pixel) for the GPU to draw.
fn top(
    (session, timings): (&mut session::Session, &mut Timings),
    (selection, running): (&select::Selection, Option<&game::world::World<'_>>),
    ((dressing, camera), software): ((&hud::Dressing<'_>, &view::scene::Camera), bool),
    input: Input<'_>,
    pixels: &mut Canvas<'_>,
) -> Pointed {
    stage::shade(&session.presentation, display::frame(), pixels); // Fades, the letterbox.
    if let Some(movie) = session.movie.as_mut() {
        movie.draw(pixels, display::frame()); // The briefing's movie, over everything.
        return None;
    }
    let interface = session.presentation.interface_shown(); // Hidden in a cinematic.
    if interface {
        overlay((selection, session), running, dressing, (camera, input.mouse), pixels);
        draw_message(dressing, session, pixels);
    }
    let side = running.map(|w| w.map().side());
    stage::draw(&session.presentation, dressing, side, display::frame(), pixels);
    if let (Some(screen), Some(world), Some(record)) = (session.summary, running, &session.record) {
        if let Some(form) = dressing.forms.get(&screen.form()) {
            form.won.set(session.presentation.over == Some(true));
        }
        draw_summary(
            (screen, &session.history, (&session.labels, &session.teams), session.starting),
            (world, record),
            dressing,
            display::frame(),
            pixels,
        );
    }
    timings.lap(Stage::Overlay);
    assert_eq!(
        pixels.len(),
        (display::frame().0 * display::frame().1) as usize,
        "the overlay keeps the frame"
    );
    if interface {
        let playing = running.map(|w| (w, selection));
        help(session, (dressing, playing), input.mouse, pixels);
    }
    let Some(pointers) = dressing.pointers.as_ref() else {
        timings.lap(Stage::Pointer);
        return None;
    };
    let playing = (running, selection, &*session);
    let pointed = choose_pointer(playing, dressing, (camera, input.mouse));
    assert!(pointed.is_none_or(|(_, at)| at == input.mouse), "the pointer at the mouse");
    if let (Some((chosen, at)), true) = (pointed, software) {
        let written = pointers.draw(chosen, at, display::frame(), pixels);
        assert!(written <= pointer::SIDE * pointer::SIDE, "one pointer's texels");
    }
    timings.lap(Stage::Pointer);
    assert!(session.open.is_none_or(|f| f != hud::IN_GAME_FORM), "a form over the game");
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    pointed.filter(|_| !software)
}

/// The game's pointer at the mouse (`crate::pointer`), and where: over the world, the aim's or
/// the right click's; over the panels or an open form, the normal one; none off the frame, nor
/// in a cinematic until its band is open again: `EEScenarioManager::StartCinematic` puts up the
/// blank pointer (6) and `FinishCinematic_005a1c33` the normal one.
fn choose_pointer(
    (running, selection, session): (
        Option<&game::world::World<'_>>,
        &select::Selection,
        &session::Session,
    ),
    dressing: &hud::Dressing<'_>,
    (camera, mouse): (&view::scene::Camera, (i32, i32)),
) -> Pointed {
    let inside = (0..display::frame().0 as i32).contains(&mouse.0)
        && (0..display::frame().1 as i32).contains(&mouse.1);
    let formed = session.open.is_some() || session.summary.is_some();
    if !inside || (!formed && !session.presentation.interface_shown()) {
        return None;
    }
    let over_panels = dressing.panels.as_ref().is_some_and(|p| p.covers(display::frame(), mouse))
        || session.open.is_some();
    let chosen = match running {
        Some(world) if !over_panels => {
            pointer::choose(world, (selection, camera, display::frame()), session.aim, mouse)
        }
        _ => pointer::NORMAL,
    };
    assert!(!over_panels || chosen == pointer::NORMAL, "the normal pointer over the panels");
    assert!(usize::from(chosen) < pointer::FILES.len(), "a pointer the game has");
    Some((chosen, mouse))
}

/// What a game is built from: the scene's world and units, and the simulation with the computer
/// players' data and the players' labels.
type Sources = (
    Option<scene::World>,
    Option<scene::Units>,
    (Option<sim::Sim>, Option<sim::ComputerData>, sim::Intro),
);

/// [`load_sources`]; a scenario or saved game the person started from the menus and that does
/// not load takes them back there under its refusal, as `SetUpGameFromFile_004ceb70` leaves the
/// game (`EEExitGame` 00663432) and shows the text `CreateGame_0052599b` left
/// (`ShowLobbyRefusalMessage_0065c6a9`): 0x1bf0 for a file that does not open, 0x1bf1 for one
/// that does not load.
fn sources(here: &std::path::Path, options: &Options) -> Result<Sources, String> {
    let loaded = load_sources(here, options);
    if let (Err(_), Some(path)) = (&loaded, options.scenario.as_deref()) {
        let none = std::collections::BTreeMap::new();
        let campaign = campaign_progress::Game::for_scenario(here, Some(path), none).is_some();
        let refusal = load_screens::not_loaded(std::path::Path::new(path));
        let back = flow_source(options, campaign).map(game_flow::popped);
        back.iter().for_each(|menu| go_back(menu, (Some(refusal), None)));
    }
    loaded
}

/// The game the options ask for: the random map `--random-map` describes (`crate::skirmish`),
/// the scenario `--scenario` names, or none.
fn load_sources(here: &std::path::Path, options: &Options) -> Result<Sources, String> {
    assert!(options.random.is_none() || options.scenario.is_none(), "one game at a time");
    // The editor's test play records little until it starts (`EEUIManager+0x13c`).
    let editor_test = options.from_editor;
    let checks = options.lobby_checks();
    if let Some(described) = &options.random {
        let settings = setup::Settings::parse(described)?;
        let generated = skirmish::build(here, &settings, &skirmish::choices(here)?)?;
        let world = scene::World::generated(here, &generated)?;
        let units = scene::Units::generated(here, &generated)?;
        let mut simulation = sim::Sim::for_random(here, generated)?;
        if let Some(sim) = simulation.0.as_mut() {
            sim::name_players(&mut simulation.2.0, (here, sim), options.table.as_ref());
            sim.set_editor_test_play(editor_test);
            sim.set_lobby_checks(checks.unwrap_or(settings.extras.checks));
        }
        assert!(simulation.0.is_some(), "a running game");
        assert_eq!(simulation.1.is_some(), simulation.0.is_some(), "computer players' data");
        assert!(world.colours.len() <= 256, "terrains indexed by a byte");
        return Ok((Some(world), Some(units), simulation));
    }
    let world = options.scenario.as_deref().map(|s| scene::World::load(here, s)).transpose()?;
    let units =
        options.scenario.as_deref().map(|p| scene::Units::from_path(here, p)).transpose()?;
    let mut simulation = sim::Sim::for_scenario(here, options.scenario.as_deref())?;
    // A LAN game's people play under their own names, not the file's (`CreateGame` 0052604f).
    for person in &options.sitting {
        simulation.2.0.entry(person.player).or_default().0.clone_from(&person.name);
    }
    if let (true, Some(sim), Some(path)) =
        (options.saved_game, simulation.0.as_mut(), options.scenario.as_deref())
    {
        sim.resume_saved_game(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?)?;
    }
    if let Some(sim) = simulation.0.as_mut() {
        sim.set_editor_test_play(editor_test);
        if let Some(checks) = checks {
            sim.set_lobby_checks(checks);
        }
        sim.seat_people(humans_of(options));
        if let Some(chosen) = options.difficulty.filter(|_| !options.saved_game) {
            let none = std::collections::BTreeMap::new();
            let path = options.scenario.as_deref();
            let campaign = campaign_progress::Game::for_scenario(here, path, none).is_some();
            sim.set_difficulty(chosen, campaign);
        }
        // A LAN game's scenario starts its generator as the original's peers do.
        if let Some(seed) = options.won {
            sim.set_scenario_seed(seed);
        }
    }
    assert!(!options.saved_game || options.scenario.is_some(), "a saved game names its file");
    assert!(!options.saved_game || simulation.0.is_some(), "a saved game runs");
    assert_eq!(world.is_some(), units.is_some(), "a scene's world comes with its units");
    assert_eq!(world.is_some(), simulation.0.is_some(), "a drawn scenario runs");
    Ok((world, units, simulation))
}

/// Recentres the point looked at over the ground when anything but the scroll moved it since
/// `settled`, the point the last frame left (the minimap, a follow, the keys that centre: as
/// `CenterOn` does), then steers it by the frame's input, the scroll setting its own height
/// (`crate::scroll`); `settled` becomes where it ends.
fn settle_and_steer(
    (camera, settled, follow): (
        &mut view::scene::Camera,
        &mut (f32, f32, f32),
        &mut Option<camera_keys::Follow>,
    ),
    input: Input<'_>,
    (map, side): (&rts_engine::map::Map<'_>, f32),
    settings: (f32, f32),
) {
    // A followed unit's focus point keeps its own height.
    if camera.target != *settled && follow.is_none() {
        let (x, y, _) = camera.target;
        camera.look_at((x, y), ground_at(Some(map), (x, y)));
    }
    if steer(camera, input, &scroll::Limits { side, map: Some(map) }, settings) {
        *follow = None; // `Scroll` lets go of the followed unit (`FUN_0051ee2e`, `FUN_0051ee45`)
    }
    *settled = camera.target;
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "a point on numbers");
}

/// Steers the camera by a frame's input (`scene::steer`): the held keys, the mouse at the
/// edges, the wheel and the middle-button grab, held by `limits`.
fn steer(
    camera: &mut view::scene::Camera,
    input: Input<'_>,
    limits: &scroll::Limits<'_, '_>,
    settings: (f32, f32),
) -> bool {
    assert!(limits.side > 0.0, "a map with a side");
    let scrolled = scene::steer(
        camera,
        (input.held, input.mouse, display::frame()),
        input.turns,
        (limits, settings),
    );
    assert!(camera.half_width > 0.0, "a view of some width");
    scrolled
}

/// The campaign game a campaign scenario is played in, with the civilization carried into it
/// ([`carry_civilization`]) and the scenario's civilization files kept for the next.
fn campaign_game(
    here: &std::path::Path,
    mut simulation: Option<&mut sim::Sim>,
    options: &Options,
) -> Option<campaign_progress::Game> {
    let mut campaign = campaign_progress::Game::for_scenario(
        here,
        options.scenario.as_deref(),
        std::collections::BTreeMap::new(),
    );
    carry_civilization(campaign.as_ref(), simulation.as_deref_mut(), options);
    let files = simulation.as_deref().map(sim::Sim::civilization_files).unwrap_or_default();
    if let Some(game) = campaign.as_mut() {
        game.civilizations = files;
    }
    assert!(campaign.is_none() || options.scenario.is_some(), "a campaign plays a scenario");
    campaign
}

/// A campaign scenario starts with the civilization the person finished the scenario before it
/// with, and its points (`LoadCampaignCivilization_00675f8a`, called from `EEWorld::SetUpGame`
/// for a campaign game): not for a saved game, which keeps its own.
fn carry_civilization(
    campaign: Option<&campaign_progress::Game>,
    simulation: Option<&mut sim::Sim>,
    options: &Options,
) {
    let (Some(game), Some(simulation)) = (campaign, simulation) else { return };
    if options.saved_game || options.player == 0 {
        return;
    }
    let Some(carried) = game.carried() else { return };
    if let Err(error) =
        simulation.carry_civilization(options.player, &carried.civilization, carried.points)
    {
        eprintln!("campaign: {error}");
    }
    assert!(!carried.scenario.is_empty(), "a completed scenario's");
    assert!(!options.saved_game, "a fresh campaign scenario");
}

/// A random map's players take their names, which the map has none of: the people of a network
/// game the room's (`lan_saves::Table`), another person and the computers the lobby's words for
/// them (strings 0x5048 and 0x7621, `FUN_005cc757`). A name there already stays.
fn name_players(labels: &mut sim::Labels, options: &Options, strings: Option<&[u8]>) {
    let table = options.table.as_ref();
    let described = options.random.as_deref().and_then(|r| setup::Settings::parse(r).ok());
    let Some(settings) = table.map(|t| t.settings.clone()).or(described) else { return };
    let named: std::collections::BTreeMap<u8, String> =
        table.map(lan_saves::Table::world_names).unwrap_or_default().into_iter().collect();
    for (at, slot) in (0u8..).zip(&settings.slots) {
        let Some(player) = setup::world_player(&settings, at) else { continue };
        let stock = if slot.kind.person() { lobby::HUMAN } else { lobby::COMPUTER };
        let label = &mut labels.entry(player).or_default().0;
        if label.is_empty() {
            let own = named.get(&player).filter(|n| !n.is_empty());
            *label = own.cloned().unwrap_or_else(|| message_box::string(strings, stock));
        }
    }
    assert!(labels.len() <= game::world::PLAYER_COUNT_MAX, "a label per slot at most");
    assert!(named.keys().all(|player| labels.contains_key(player)), "every person is labelled");
}

/// The person's civilization in a campaign game takes the campaign's name for it
/// ([`campaign_progress::Game::civilization_name`]), which the unit panel's "Civ Name" shows:
/// Waterloo's scenario leaves the Duke of Wellington's civilization unnamed, and the British
/// campaign names it "British".
fn name_civilization(
    labels: &mut sim::Labels,
    campaign: Option<campaign_progress::Game>,
    options: &Options,
) -> Option<campaign_progress::Game> {
    // A saved game is not a campaign game here: it keeps what it saved.
    let campaign = campaign.filter(|_| !options.saved_game);
    let player = options.player;
    let name = campaign.as_ref().and_then(campaign_progress::Game::civilization_name);
    if let Some(name) = name.filter(|_| player > 0) {
        labels.entry(player).or_default().1 = name.to_string();
        assert_eq!(labels.get(&player).map(|l| l.1.as_str()), Some(name), "named");
    }
    assert!(campaign.is_none() || !options.saved_game, "a fresh campaign game");
    campaign
}

/// A won campaign scenario goes into the player's progress as the game ends
/// (`EEPhysics::EndGame_00545d2a`: when the local player's result is a victory), with the
/// civilization points the player has left.
fn keep_campaign_win(world: &game::world::World<'_>, person: u8, session: &mut session::Session) {
    let won = session.presentation.over == Some(true);
    let Some(game) = session.campaign.as_mut().filter(|g| won && !g.saved) else { return };
    let points = world.civilization_points(person);
    if let Err(error) = game.won(person, points) {
        eprintln!("campaign progress: {error}");
    }
    assert!(game.saved, "kept once");
    assert!(won, "only a win is kept");
}

/// Sets up the recording or the playback asked for, now that the start is known.
fn start_tape(session: &mut session::Session, watching: &mut bool, players: u8) {
    let Some((record, path)) = session.tape_asked.take() else { return };
    assert!(!session.start.is_empty(), "the start is taken first");
    assert!(players >= 1, "a world with players");
    session.tape = if record {
        let settings = (session.tape_settings.as_str(), &session.tape_arguments[..]);
        tape::Tape::Record(tape::Recorder::new(path, &session.start, players, settings))
    } else {
        match tape::Playback::load(&path, &session.start) {
            Ok(mut playback) => {
                *watching = true;
                playback.set_premades(premades());
                tape::Tape::Play(Box::new(playback))
            }
            Err(error) => {
                eprintln!("replay: {error}");
                let said = format!("This recording does not play: {error}");
                session.message = Some(message_box::MessageBox::message(None, said, true));
                tape::Tape::Off
            }
        }
    };
    assert!(session.tape_asked.is_none(), "asked once");
    assert!(!*watching || matches!(session.tape, tape::Tape::Play(_)), "watching a replay");
}

/// The premade civilizations a host checks a civilization request against; none without the
/// user's table.
fn premades() -> game::civilization_request::PremadeTable {
    let read = std::fs::read(game_folder().join("game/data/db/dbpremadecivs.dat")).ok();
    let table = read.and_then(|b| game::civilization_request::PremadeTable::load(&b).ok());
    let found = table.is_some();
    let table = table.unwrap_or_default();
    assert!(found || table.is_empty(), "none without the file");
    assert!(table.len() < 1 << 16, "a bounded table");
    table
}

/// Once, when the replay watched has ended or stopped: what happened, on the chat log and the
/// terminal, and where it stopped short in a message box too.
fn tell_replay(session: &mut session::Session, strings: Option<&[u8]>) {
    let tape::Tape::Play(playback) = &mut session.tape else { return };
    let failed = playback.failed.is_some();
    let Some(outcome) = playback.report() else { return };
    eprintln!("{outcome}");
    if failed {
        session.message = Some(message_box::MessageBox::message(strings, outcome.clone(), true));
    }
    session.announce(outcome);
    assert!(!session.tape.plays_on(), "nothing left to show");
    assert!(!failed || session.message.is_some(), "told where");
}

/// The frame's ticks (`triggers::advance`, or over the network `triggers::advance_networked`),
/// the world told to time each section of them when `sections` (`--sections`).
fn advance_ticks(
    world: &mut game::world::World<'_>,
    scenario: (Option<&mut game::computer::Computers<'_>>, Option<&mut triggers::Running<'_>>),
    played: Duration,
    (playing, sections): (&mut Playing<'_, '_>, bool),
) {
    let person = playing.selection.player;
    let before = world.tick();
    if sections {
        world.set_probe(Some(timing::section_probe));
        timing::ticks_running(true);
    }
    if playing.session.network.is_some() {
        let actions = playing.selection.outbox.as_mut().map(std::mem::take).unwrap_or_default();
        if let Err(error) =
            triggers::advance_networked(world, scenario, (person, playing.session), &actions)
        {
            eprintln!("network: {error}");
        }
    } else if let Err(error) = triggers::advance(world, scenario, played, (person, playing.session))
    {
        eprintln!("recording: {error}");
        playing.session.tape = tape::Tape::Off;
    }
    if sections {
        timing::ticks_running(false);
    }
    assert!(world.tick() >= before, "game time never runs backward");
    assert_eq!(playing.selection.player, person, "the person's seat is kept");
}

/// One frame of the running game: the person's input, the simulation's ticks due, the units to
/// draw, and the sounds of the units near the camera.
fn step_game(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    (world, (computers, mut scripted), units, live): GameStep<'_, '_, '_, '_>,
    (playing, timings): (&mut Playing<'_, '_>, &mut Timings),
) {
    playing.selection.give_groups(&mut playing.session.control_groups); // As a save this frame writes them.
    if playing.session.start.is_empty() {
        playing.session.start = snapshot(world, scripted.as_deref().map(|s| &s.triggers));
        start_tape(playing.session, &mut playing.selection.watching, world.player_count());
    }
    assert!(
        playing.session.start.is_empty()
            || playing.session.start.starts_with(&game::save::GAME_MAGIC)
    );
    #[cfg(test)]
    let linked = playing.session.network.is_some() && !events.is_empty();
    #[cfg(test)]
    linked.then(|| storm::alike::left(world));
    interact(events, dressing, (world, scripted.as_deref_mut().map(|s| &mut s.triggers)), playing);
    #[cfg(test)]
    (linked && playing.session.network.is_some()).then(|| storm::alike::unchanged(world, events));
    timings.lap(Stage::Input);
    // The frame's ticks count from where its input left the world: Restart Game, a load from the
    // options form or a replay sought back puts it at another tick.
    let before = world.tick();
    assert!(!playing.session.start.is_empty(), "the start is taken before input acts");
    network_pause::frame(playing.session, world.over());
    let played = playing.session.tick();
    let person = playing.selection.player;
    advance_ticks(world, (computers, scripted), played, (playing, timings.sections()));
    // What the ticks sent as the person's input (a granary's replant) goes out as theirs. The
    // ticks ended with the one that sent it, so it runs before the next (`sim::advance_within`).
    playing.selection.send_local_inputs(world);
    playing.session.presentation.direct(playing.camera, Some(&*world)); // The triggers' camera moves.
    if playing.session.presentation.directed() {
        playing.session.follow = None; // The effect's key stands on its own place (`+0xd0`).
    }
    keep_campaign_win(world, person, playing.session);
    select_asked(&playing.session.select_asked, playing.session, playing.selection, world);
    let selected = (person, playing.selection.selected.as_slice());
    playing.session.area_outline = area_lines::of(world, selected, &units.area_templates);
    units.follow_loads(world.loaded_variants()); // The shared models' recorded variants.
    // The interface update after the frame's input and ticks: a panel unit selected away, or
    // dead, closes the sub-panels before they are drawn.
    squares_frame(dressing, world, playing.selection, playing.session);
    if let Some(p) = dressing.panels.as_ref() {
        p.follow_panel_unit(playing.selection.panel_unit(world));
    }
    refusals(dressing, world, (playing.session, playing.speaker));
    world_alerts(dressing, world, person, (playing.session, playing.speaker));
    world_announcements(dressing, world, person, (playing.session, playing.speaker));
    diplomacy_lines(dressing, world, person, playing.session);
    wonder_lines(dressing, world, person, (playing.session, playing.speaker));
    civilization_timer_lines(dressing, world, person, (playing.session, playing.speaker));
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let points = civ_in_game::frame(world, strings, (playing.selection, playing.session));
    alert_sounds(dressing, points, (playing.session, playing.speaker));
    tech_sounds(dressing, world, playing.speaker);
    computer_lines(dressing, world, person, playing.session);
    if playing.session.presentation.take_one_shots_stop() {
        playing.speaker.stop_one_shots();
    }
    playing.session.keep_messages();
    for name in playing.session.presentation.take_sounds() {
        // The messages' voices, as each shows (`crate::voices`), and the played sounds: both in
        // the urgent category, as `EELoadSound` loads them.
        playing.speaker.play_urgent(&name);
    }
    for record in std::mem::take(&mut playing.session.records) {
        if let Some(entry) = dressing.sounds.entry(record) {
            playing.speaker.play(&entry.name);
        }
    }
    for file in std::mem::take(&mut playing.session.files) {
        playing.speaker.play(&file);
    }
    play_briefing(playing.session, playing.speaker);
    tell_replay(playing.session, strings);
    timings.lap(Stage::Simulation);
    timings.add_ticks(world.tick().saturating_sub(before));
    playing.session.remembered.update(world);
    // A click views no unit the person holds only a fog image of (`EEPlayer::SelectUnit`).
    playing.selection.remember_changed(&playing.session.remembered);
    let cinematic = playing.session.presentation.cinematic();
    let through = see_through::drawn(playing.session.see_through, cinematic);
    let shown = (playing.selection.player, &playing.session.remembered, through);
    scene::live_kept(&mut playing.session.live_kept, units, world, shown, live);
    projectiles::place(units, world, playing.selection.player, live);
    place_ghost(world, units, (playing.camera, playing.selection, playing.session), live);
    place_gate_ghost(world, units, (playing.camera, playing.selection, playing.session), live);
    timings.lap(Stage::Units);
    effects_and_sounds(dressing, (&*world, units, live, played), (playing, timings));
    assert!(playing.session.effects.is_some(), "the effects run with the game");
    assert!(playing.session.sounds.is_some(), "the sounds run with the game");
    assert!(world.tick() >= before, "game time never runs backward");
}

/// The frame's effects (fire, smoke, explosions) and sounds, fed from the world after its ticks
/// and never fed back into it (`step_game`).
fn effects_and_sounds(
    dressing: &hud::Dressing<'_>,
    (world, units, live, played): (
        &game::world::World<'_>,
        &scene::Units,
        &mut Vec<scene::Placed>,
        Duration,
    ),
    (playing, timings): (&mut Playing<'_, '_>, &mut Timings),
) {
    // Fire, smoke and explosions: presentation fed from the world, never fed back into it.
    let (here, dropped) = (std::path::Path::new("."), playing.session.presentation.levels_dropped);
    let effects = playing.session.effects.get_or_insert_with(|| effects::Live::load(here, dropped));
    let kept = &playing.session.options;
    effects
        .apply_options(kept.graphics.effect_detail, kept.extra.flag(settings_screen::SHOW_BLOOD));
    let viewed = (playing.selection.player, played, playing.session.remembered.all());
    effects.feed(units, world, viewed, &mut playing.selection.clicks);
    effects.shake(world, playing.camera);
    effects.show_arrow(playing.selection.facing_arrow());
    effects.tint_warped(world, live);
    timings.lap(Stage::Effects);
    // Sounds: presentation fed from the world, never fed back into it.
    let ear = game_sounds::Ear::new(playing.selection.player, playing.camera, display::frame());
    let heard = dressing.unit_sounds.update(world, &ear, playing.speaker);
    assert!(heard as usize <= world.units().len(), "a sound per unit at most");
    dressing.effect_sounds.update(&effects.sounding(), (world, &ear), playing.speaker);
    let sounds = playing
        .session
        .sounds
        .get_or_insert_with(|| game_sounds::Live::new(&dressing.sounds, std::process::id() | 1));
    let now = u32::try_from(played.as_millis()).unwrap_or(u32::MAX);
    sounds.ambient_on = playing.session.options.extra.flag(settings_screen::AMBIENT);
    sounds.music_on = playing.session.music_on;
    sounds.follow((&dressing.sounds, world), (&ear, effects), playing.speaker);
    sounds.update((&dressing.sounds, world), (&ear, playing.selection), playing.speaker, now);
    // Music off (the settings screen's option): no song is chosen.
    if !playing.session.music_on {
        sounds.song = None;
    }
    if let Some(music) = playing.speaker.music.as_mut() {
        music.follow(sounds.song.as_deref(), sounds.intensity());
    }
    timings.lap(Stage::Sounds);
    assert!(playing.session.effects.is_some(), "the effects run with the game");
    assert!(playing.session.sounds.is_some(), "the sounds run with the game");
}

/// The wall the person is drawing (`crate::wall_preview`): a ghost of the wall tech's object on
/// each tile from the start (or the pointer's tile alone before the first click) to the tile
/// under the pointer, kept while the pointer rests on either end, drawn with the units as the
/// building ghost is.
fn wall_ghosts(
    world: &game::world::World<'_>,
    units: &scene::Units,
    (camera, selection, session): (&view::scene::Camera, &select::Selection, &mut session::Session),
    (tech, live): (i32, &mut Vec<scene::Placed>),
) {
    let made = game::techs::find(world.techs(), tech).and_then(|t| u16::try_from(t.object).ok());
    let Some(class) = made.filter(|_| session.open.is_none()) else { return };
    let pointer =
        select::ground_under(world.map(), camera, (display::frame(), selection.pointer()), true);
    let tiles = session.wall.follow(pointer);
    let count = live.len();
    // Each ghost stands as the piece its tile's shape makes.
    let added = ghosts::wall(world, units, (selection.player, class), tiles, live);
    assert_eq!(live.len(), count + added, "the ghosts after the units");
    assert!(tiles.len() <= wall_preview::TILES_MAX, "a line on a map");
}

/// While a building is being placed or a Volcano aimed, its ghost under the cursor
/// (`crate::placement`): kept in the session for the footprint drawn over the scene, and its model added to the units drawn,
/// facing as the building will, at the centre of the footprint the click would build.
fn place_ghost(
    world: &game::world::World<'_>,
    units: &scene::Units,
    (camera, selection, session): (&view::scene::Camera, &select::Selection, &mut session::Session),
    live: &mut Vec<scene::Placed>,
) {
    if let Some(panel::Aim::Wall { tech, .. }) = session.aim {
        wall_ghosts(world, units, (camera, selection, session), (tech, live));
        return;
    }
    session.wall = wall_preview::Builder::default();
    let class = session.aim.and_then(|aim| placement::ghost_class(world, aim));
    let covered = session.open.is_some();
    let tile = class.filter(|_| !covered).and_then(|_| {
        select::ground_under(world.map(), camera, (display::frame(), selection.pointer()), true)
    });
    session.ghost = class
        .zip(tile)
        .and_then(|(c, t)| placement::ghost(world, selection.player, c, t, session.ghost));
    let Some(ghost) = session.ghost else { return };
    let count = live.len();
    let own = (ghost.class, ghost.centre(), ghost.yaw, ghost.clear);
    push_ghost(world, units, selection.player, own, live);
    // An Airport's runway pieces and a granary's farms (`game::placed_with`).
    for (class, centre, clear) in placement::besides(world, selection.player, &ghost) {
        push_ghost(world, units, selection.player, (class, centre, 0.0, clear), live);
    }
    assert!(live.len() <= count + 1 + game::placed_with::GHOSTS_MAX, "ghosts with the units");
    assert!(class == Some(ghost.class), "the ghost of what is being placed");
}

/// Puts a placement ghost of `class` for `player` among the units to draw: its current model
/// standing at `centre` turned to `yaw`, under a red fog unless it may stand there (`clear`).
/// Returns whether the class has a model.
fn push_ghost(
    world: &game::world::World<'_>,
    units: &scene::Units,
    player: u8,
    (class, (x, y), yaw, clear): (u16, (f32, f32), f32, bool),
    live: &mut Vec<scene::Placed>,
) -> bool {
    let Some((model, scale)) = units.by_class.get(&class).copied() else { return false };
    let model = scene::current_model(units, world, (player, class)).unwrap_or(model);
    let lift = world
        .class(class)
        .map_or(0.0, |c| game::units::ground_lift(class, c.unit_class, c.tile_size));
    let count = live.len();
    live.push(scene::Placed {
        model,
        x,
        y,
        scale,
        owner: player,
        rotation: view::model::yaw_rotation(yaw),
        frame: 0,
        lift,
        faces_camera: units.facing_camera.contains(&class),
        modelless: scene::hides_model(units, world, (player, class)),
        shadow: None,
        opacity: 1.0,
        gauge: None,
        sway: None,
        height: 1.0,
        tween: None,
        unit: 0,
        tint: (!clear).then_some(placement::BLOCKED_TINT),
        parts: 0,
        dim: false,
        building: false,
    });
    assert_eq!(live.len(), count + 1, "the ghost drawn with the units");
    assert!(x.is_finite() && y.is_finite(), "a place");
    true
}

/// The wall pieces a gate placement marks at its start (`FUN_0060331e` from the placer's
/// slot 2, `World::mark_gate_pieces`): `player`'s pieces of the gate tech's wall object
/// (`World::gate_wall`); `None` for any other aim.
fn mark_gate_pieces(
    world: &game::world::World<'_>,
    player: u8,
    aim: panel::Aim,
) -> Option<Vec<game::chains::GateMark>> {
    let panel::Aim::Gate { tech, .. } = aim else { return None };
    let Some(wall) = world.gate_wall(tech) else { return Some(Vec::new()) };
    let mut marks = vec![game::chains::GateMark::default(); world.units().len()];
    let count = world.mark_gate_pieces(player, wall, &mut marks);
    marks.truncate(count);
    assert!(marks.len() <= world.units().len(), "a mark per unit at most");
    assert!(marks.iter().all(|m| world.unit(m.id).is_some()), "marks name units");
    Some(marks)
}

/// The tile a gate placement reads under the cursor (`EEUIBuildGate::Update` 0063fbf4): the
/// tile of the wall piece under it, when that is marked, else the ground's.
fn gate_tile(
    world: &game::world::World<'_>,
    (tile, under): (Option<(u16, u16)>, Option<u32>),
    marks: &[game::chains::GateMark],
) -> Option<(u16, u16)> {
    let piece = under.and_then(|u| world.unit(u)).map(|u| u.tile());
    let piece = piece.and_then(|(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?)));
    let at =
        [piece, tile].into_iter().flatten().find(|at| world.gate_mark_at(*at, marks).is_some());
    assert!(at.is_none() || !marks.is_empty(), "only a mark finds a tile");
    at
}

/// Tints the placed units that are marked wall pieces in the gate placer's green
/// (`view::model::GATE_TINT`). Returns how many.
fn tint_marked(live: &mut [scene::Placed], marks: &[game::chains::GateMark]) -> usize {
    let mut tinted = 0;
    for placed in live.iter_mut().filter(|p| p.unit != 0) {
        if marks.iter().any(|m| m.id == placed.unit) {
            placed.tint = Some(view::model::GATE_TINT);
            tinted += 1;
        }
    }
    assert!(tinted <= live.len(), "each placed unit once");
    assert!(!marks.is_empty() || tinted == 0, "only marks tint");
    tinted
}

/// While a gate is being placed, its ghost on the marked piece under the cursor: three ghosts
/// of the gate's class on parts 0, 2 and 4 (`CreateGatePlacementGhosts_005f47f4`,
/// `game::chains::gate_ghost`), none off a marked piece; and the marks end with the placement
/// (`FUN_00603135`).
fn place_gate_ghost(
    world: &game::world::World<'_>,
    units: &scene::Units,
    (camera, selection, session): (&view::scene::Camera, &select::Selection, &mut session::Session),
    live: &mut Vec<scene::Placed>,
) {
    let Some(panel::Aim::Gate { tech, .. }) = session.aim else {
        session.gate_marks = None;
        return;
    };
    let marks = session.gate_marks.as_deref().unwrap_or(&[]);
    // The marked pieces are drawn tinted green for as long as the marks hold (`FUN_0060331e`
    // gives each `+0x33d` and the colour `009416e0`).
    let tinted = tint_marked(live, marks);
    assert!(tinted <= live.len(), "each placed unit once");
    if session.open.is_some() || marks.is_empty() {
        return;
    }
    let pointer = selection.pointer();
    let (tile, under) = selection.under(world, camera, display::frame(), pointer);
    let Some(at) = gate_tile(world, (tile, under), marks) else { return };
    let Some(orientation) = world.gate_mark_at(at, marks) else { return };
    let class =
        world.techs().iter().find(|t| t.id == tech).and_then(|t| u16::try_from(t.object).ok());
    let Some(class) = class else { return };
    let count = live.len();
    let added = ghosts::gate(world, units, (selection.player, class), (at, orientation), live);
    assert!(added == 0 || live.len() == count + 3, "three ghosts");
    assert!((1..=4).contains(&orientation), "an orientation of the four");
}

/// What a frame of the running game steps: the world, its computer players and triggers, the
/// scenario's units, and the list of units to draw.
type GameStep<'a, 'w, 'c, 't> = (
    &'a mut game::world::World<'w>,
    (Option<&'a mut game::computer::Computers<'c>>, Option<&'a mut triggers::Running<'t>>),
    &'a scene::Units,
    &'a mut Vec<scene::Placed>,
);

/// The running game the options act on: the world and its scenario's triggers.
type Game<'a, 'w, 't> =
    (&'a mut game::world::World<'w>, Option<&'a mut game::triggers::Triggers<'t>>);

/// The terrain colours of the scene's `world`, none without one.
fn world_colours(world: Option<&scene::World>) -> Vec<[u8; 3]> {
    let colours = world.map_or_else(Vec::new, |w| w.colours.clone());
    assert!(world.is_some() || colours.is_empty(), "colours come with a world");
    colours
}

/// How many of the largest mip levels the model and terrain textures lose as a game loads
/// (`MIP Levels to Drop`, `DAT_00919414`, and `Terrain MIP Levels to Drop`, `DAT_00919430`: 0
/// with Hi-Res Textures checked, else 1); none for a capture or a benchmark, so that runs compare.
fn drop_mip_levels(
    here: &std::path::Path,
    options: &Options,
    (units, terrain): (Option<&mut scene::Units>, Option<&mut scene::Textures>),
) {
    let (models_dropped, terrain_dropped) = mip_levels_dropped(here, options);
    if let Some(units) = units {
        units.drop_mip_levels(models_dropped);
    }
    if let Some(terrain) = terrain {
        terrain.drop_mip_levels(terrain_dropped);
    }
}

/// The counts [`drop_mip_levels`] drops.
fn mip_levels_dropped(here: &std::path::Path, options: &Options) -> (u32, u32) {
    if options.headless() {
        return (0, 0);
    }
    let extra = preferences::Preferences::load(here).extra;
    let dropped = (extra.number("MIP Levels to Drop"), extra.number("Terrain MIP Levels to Drop"));
    assert!(dropped.0 < 1 << 16 && dropped.1 < 1 << 16, "a few levels");
    dropped
}

/// The terrain textures of the scene's `world`, from the user's files under `here`.
fn textures_of(here: &std::path::Path, world: Option<&scene::World>) -> Option<scene::Textures> {
    assert!(here.as_os_str().len() < 4096, "a path");
    let loaded = world.map(|w| scene::Textures::load(here, w));
    assert_eq!(loaded.is_some(), world.is_some(), "textures for a world");
    loaded
}

/// The scenario's triggers (`crate::triggers`), for a scenario's running game; none for a
/// random map or with no game; with the voices it speaks (`script_voices`).
fn scenario_script(
    here: &std::path::Path,
    options: &Options,
    runs: bool,
) -> Result<(Option<triggers::Script>, speaker::Bank), String> {
    let path = options.scenario.as_deref().filter(|_| runs && options.random.is_none());
    let mut script = path.map(triggers::Script::from_path).transpose()?.flatten();
    assert!(script.is_none() || options.scenario.is_some(), "triggers come from a scenario");
    assert!(script.is_none() || runs, "triggers run in a running game");
    assert!(script.is_none() || options.random.is_none(), "a random map has no triggers");
    let voices = script_voices(here, options, script.as_mut());
    assert!(script.is_some() || voices.is_empty(), "voices come with a script");
    assert!(voices.iter().all(|(n, _)| !n.is_empty()), "named voices");
    Ok((script, voices))
}

/// The voices the scenario's `script` speaks, decoded for the speaker's bank, their lengths
/// given to the script (`crate::voices`); none without a script.
fn script_voices(
    here: &std::path::Path,
    options: &Options,
    script: Option<&mut triggers::Script>,
) -> speaker::Bank {
    let (Some(script), Some(path)) = (script, options.scenario.as_deref()) else {
        return Vec::new();
    };
    let names = script.sound_names();
    let (bank, lengths) = voices::load(here, std::path::Path::new(path), &names);
    script.voice_ms = lengths;
    assert!(bank.len() <= names.len(), "a voice a name at most");
    assert_eq!(script.voice_ms.len(), bank.len(), "a length a voice");
    bank
}

/// The panels and forms of a session ([`hud::Dressing::load`]), with the summary one person
/// sees after a scenario's game.
fn game_dressing<'a>(
    here: &std::path::Path,
    (running, units): (Option<&game::world::World<'_>>, Option<&scene::Units>),
    terrain: &'a [[u8; 3]],
    players: &[[f32; 3]],
) -> Result<hud::Dressing<'a>, String> {
    let dressing = hud::Dressing::load(here, (running.is_some(), units), terrain, players)?;
    let scenario = running.is_some_and(|world| world.scenario_game());
    let dressing = dressing.with_alone_summary(here, scenario)?;
    assert!(!scenario || running.is_some(), "a game from a scenario's file runs");
    assert_eq!(dressing.panels.is_some(), running.is_some(), "the panels come with a game");
    Ok(dressing)
}

/// The briefing's sound (`sim::Story::sound`), decoded for the speaker's bank as the triggers'
/// voices are (`crate::voices`); none when the scenario names none or it is not found.
fn briefing_voice(here: &std::path::Path, options: &Options, story: &sim::Story) -> speaker::Bank {
    let (Some(name), Some(path)) = (story.sound.as_ref(), options.scenario.as_deref()) else {
        return Vec::new();
    };
    let names = std::collections::BTreeSet::from([name.clone()]);
    let (bank, _) = voices::load(here, std::path::Path::new(path), &names);
    assert!(bank.len() <= 1, "the one sound at most");
    bank
}

/// The briefing's Movie button, pressed (`Session::briefing_asked`): the movie plays first
/// (`EEUserInterface::PostPlayMovie`, `crate::movies`), the form taking no input meanwhile;
/// with no movie, the sound at once ([`briefing_sound`]).
fn play_briefing(session: &mut session::Session, speaker: &mut speaker::Speaker<'_>) {
    if std::mem::take(&mut session.movie_over) {
        speaker.restore_after_movie();
        briefing_sound(session, speaker);
    }
    if !std::mem::take(&mut session.briefing_asked) {
        return;
    }
    if let Some(voice) = session.briefing_voice.take() {
        speaker.stop(voice);
    }
    let path = session.story.movie_path.clone();
    let opened = path.and_then(|p| {
        movies::Playing::open(&p, speaker.heard()).map_err(|e| eprintln!("a movie: {e}")).ok()
    });
    session.movie = opened;
    if session.movie.is_none() {
        briefing_sound(session, speaker);
    } else {
        // The graphics thread keeps the volumes and sets both to nothing while it plays.
        speaker.quiet_for_movie();
    }
    assert!(!session.briefing_asked, "taken");
}

/// The briefing's sound as `EEUIESIESoundOver` (005d7226) plays it once the movie is over: the
/// last one stopped, the new one loaded in the urgent category (49) and played once.
fn briefing_sound(session: &mut session::Session, speaker: &mut speaker::Speaker<'_>) {
    assert!(session.movie.is_none(), "after the movie");
    if let Some(voice) = session.briefing_voice.take() {
        speaker.stop(voice);
    }
    let Some(name) = session.story.sound.as_deref() else { return };
    session.briefing_voice = speaker.start(name, sound::Cue::urgent(sound::FULL));
    assert!(session.briefing_voice.is_none() || session.story.sound.is_some());
}

/// A frame's input while the briefing's movie plays (`top` draws it over the frame): the form's
/// group takes none, as the original disables it, and Escape, Space or a click ends the movie;
/// so does its last frame. The sound follows ([`play_briefing`]).
fn held_back<'a>(input: Input<'a>, session: &mut session::Session) -> Input<'a> {
    let Some(movie) = session.movie.as_mut() else { return input };
    if movies::skip_pressed(input.events)
        || movies::stop_key_pressed(input.events)
        || !movie.advance()
    {
        session.movie = None;
        session.movie_over = true;
    }
    assert!(session.movie.is_none() || !session.movie_over, "over once it ends");
    Input { events: &[], ..input }
}

/// The computer players' difficulty, map characteristics and the game's starting-resources
/// preset, if it has one.
type ComputerSetup = (game::computer::Difficulty, u32, Option<u32>);

/// A game's [`ComputerSetup`].
fn computer_setup(sim: &sim::Sim) -> ComputerSetup {
    let setup = (sim.difficulty(), sim.map_characteristics(), sim.resources_preset());
    assert!(setup.1 < 1 << 16, "the script's small flags");
    setup
}

/// The players beside the person in a running game: computer players in every other slot, and
/// the scenario's triggers when it has a `script`, which compare [`trigger_level`]. The computer
/// players take the map's `characteristics` (`sim::Sim::map_characteristics`), which space
/// their towers on island maps, as `cargo randommap` gives them. A saved game's recorded effects
/// change the world as its triggers start.
fn scenario_players<'a, 's>(
    (mut running, data, setup): (
        Option<&mut game::world::World<'_>>,
        Option<&'a sim::ComputerData>,
        Option<ComputerSetup>,
    ),
    script: Option<&'s mut triggers::Script>,
    options: &Options,
) -> Result<(Option<game::computer::Computers<'a>>, Option<triggers::Running<'s>>), String> {
    let (person, humans) = (options.player, humans_of(options));
    assert_ne!(humans & (1 << person), 0, "the person is among the people");
    let played = if options.endurance { 0 } else { humans };
    let computers =
        running.as_deref().zip(data).zip(setup).map(|(pair, (difficulty, map, resources))| {
            let mut ai = sim::computers_for(pair, played, difficulty);
            ai.set_map_characteristics(map);
            ai.set_resources(resources);
            ai
        });
    let had_script = script.is_some();
    let scripted =
        script.filter(|_| running.is_some()).map(|s| s.start(humans, trigger_level(options)));
    let mut scripted = scripted.transpose()?;
    // A saved game's recorded effects run again before its first tick.
    if let Some((world, scripted)) = running.as_deref_mut().zip(scripted.as_mut()) {
        scripted.reapply(world)?;
    }
    assert!(scripted.is_none() || had_script, "triggers come from the scenario's script");
    assert!(computers.is_none() || running.is_some(), "computers play a running world");
    assert!(scripted.is_none() || running.is_some(), "triggers run in a running game");
    Ok((computers, scripted))
}

/// What a save of this game's players takes beside the world (`crate::saved_players`): a random
/// map's names and colours, and the computer players' data and `setup`.
fn players_saved(
    running: Option<&game::world::World<'_>>,
    (data, setup): (Option<&sim::ComputerData>, Option<ComputerSetup>),
    session: &session::Session,
    options: &Options,
) -> saved_players::Players {
    let people = if options.endurance { 0 } else { humans_of(options) };
    let set_up = running.zip(session.fresh.as_deref());
    let named = set_up.map(|(world, fresh)| {
        saved_players::of_set_up(world, &session.labels, &fresh.colours, people)
    });
    let thinkers = data.zip(setup).map(|(data, (difficulty, _, _))| saved_players::Thinkers {
        data: data.clone(),
        people,
        difficulty,
    });
    assert!(named.as_ref().is_none_or(|n| n.len() >= 2), "a player at least");
    assert!(thinkers.is_none() || running.is_some(), "of a running game");
    let sitting = options.sitting.clone();
    let local = options.player;
    saved_players::Players { local, named, thinkers, sitting, ..Default::default() }
}

/// The difficulty a scenario's triggers compare (`EESMCondition::Evaluate` 005aac26): this
/// machine's own `DAT_009193f0`, which no saved game holds and nothing sends. It is the option
/// Computer Player Difficulty Level: the loader sets it as the program starts, from the registry
/// or to 1, medium (00529e40, 00529e56, through its `this`), and two controls change it, the
/// single-player setup screen's Difficulty list (005cf60a) and the campaign screen's Start
/// (005c1ecc). A WON room's options go to `DAT_00918c14` alone (0067da8a). So in a LAN scenario each
/// original compares the level its own person last chose in the menus. The port compares
/// medium there **[port]**, as a machine does where nobody chose, so that its peers always agree;
/// a game started from the command line does too.
fn trigger_level(options: &Options) -> u32 {
    let level = u32::from(options.difficulty.unwrap_or(preferences::DIFFICULTY_DEFAULT));
    assert!(level < u32::from(setup::DIFFICULTIES), "easy, medium or hard");
    assert!(options.difficulty.is_some() || level == 1, "nothing chosen, the default");
    level
}

/// The world players the people play, one bit each: in a LAN game its blocks' people
/// (`won::game::Started::people`), else the person's alone.
fn humans_of(options: &Options) -> u32 {
    let alone = 1u32 << options.player;
    let people = options.people.unwrap_or(alone);
    assert_ne!(people & alone, 0, "the person among the people");
    assert_eq!(people & 1, 0, "the world is nobody's");
    people
}

/// A LAN game, when the room started one: the peer into the session, and the person's commands
/// held for the host.
fn attach_network(
    (options, running, computers): (
        &Options,
        Option<&game::world::World<'_>>,
        &Option<game::computer::Computers<'_>>,
    ),
    lan: Option<won::progress::Serving>,
    (session, selection): (&mut session::Session, &mut select::Selection),
) -> Result<(), String> {
    assert!(computers.is_none() || running.is_some(), "computers play a running world");
    let started = lan.map(won::progress::Serving::finish).transpose()?;
    session.network = started.map(|s| lan_peer(s, running)).transpose()?;
    if let Some(peer) = &session.network {
        selection.outbox = Some(Vec::new());
        session.chat_custom = peer.own_recipients();
    }
    // A game alone may show its briefing before play.
    brief_before_play(options, running.is_some(), session);
    assert!(session.network.is_none() || running.is_some(), "a running world to share");
    assert_eq!(session.network.is_some(), selection.outbox.is_some(), "commands to the host");
    Ok(())
}

/// The folder the user's game files are under, as `game/`: where the game runs, and for a test,
/// which runs in its crate's folder, the repository.
fn game_folder() -> std::path::PathBuf {
    let here = std::path::Path::new(if cfg!(test) { env!("CARGO_MANIFEST_DIR") } else { "." });
    let folder = if cfg!(test) { here.join("../..") } else { here.to_path_buf() };
    assert!(folder.components().next().is_some(), "a folder");
    assert!(cfg!(test) || folder.is_relative(), "the folder the game was started in");
    folder
}

/// The LAN game the room started, its world built (`runs`): the scenario's load counted as
/// the original counts it (`won::game::Started::scenario_start`).
fn lan_peer(
    started: won::game::Started,
    running: Option<&game::world::World<'_>>,
) -> Result<won::peer::Peer, String> {
    let world = running.ok_or("the LAN game's world did not build")?;
    let loaded = lockstep::original_feed::ticks_loaded(started.scenario_start()?.1, world);
    let own = started.own;
    let run = started.ticks_run()?.wrapping_sub(world.tick());
    let mut playing = won::playing::Playing::new(started, (loaded, run));
    playing.resume(world);
    playing.set_premades(premades());
    let strings = hud::language_dll(&game_folder());
    let refusal = game::civilization_request::REFUSED_STRING;
    playing.set_refusal(message_box::string(strings.as_deref(), refusal));
    let peer = won::peer::Peer::original(playing);
    assert_eq!(peer.player, own, "the person's world player");
    assert!(!peer.over, "a game starting");
    Ok(peer)
}

/// What the person's input acts on beside the world: the camera, the selection, the session and
/// the speaker.
struct Playing<'a, 'b> {
    camera: &'a mut view::scene::Camera,
    selection: &'a mut select::Selection,
    session: &'a mut session::Session,
    speaker: &'a mut speaker::Speaker<'b>,
}

impl<'a, 'b> Playing<'a, 'b> {
    fn of(
        camera: &'a mut view::scene::Camera,
        selection: &'a mut select::Selection,
        session: &'a mut session::Session,
        speaker: &'a mut speaker::Speaker<'b>,
    ) -> Playing<'a, 'b> {
        assert!(selection.player > 0, "a person's seat");
        assert!(camera.target.0.is_finite(), "a camera on the map");
        Playing { camera, selection, session, speaker }
    }
}

/// The options buttons that act on the world: the save screen's Save writes the world's state
/// under the name typed (`crate::saves`), asking first over a game of that name; the load
/// screen's Load reads the selected game back into the running world (built from the same
/// scenario, as a save requires); Restart Game goes back to the start; and Resign sends the
/// person's resignation. A save or load that fails says why in the message box and leaves the
/// game as it was.
fn options_action(
    (control, strings): (u32, Option<&[u8]>),
    (world, mut triggers): Game<'_, '_, '_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let tick = world.tick();
    // With several people a load or a restart would part this peer's world from the others'; with
    // one, the game goes on alone ([`play_alone`]).
    let shared = session.network.is_some();
    let several = briefing::multiplayer(session);
    match control {
        hud::PLAY_SAVED_GAME | hud::RESTART_GAME if several => {
            let refused = "Not in a game over the network.".to_owned();
            session.message = Some(message_box::MessageBox::message(strings, refused, true));
        }
        // Over the original's protocol the host asks every peer to save (each writes its copy
        // as the request's tick runs), and a joiner's Save does nothing, as the original's.
        saves::SAVE_BUTTON | saves::OVERWRITE_CONFIRMED if shared => {
            let typed: String = session.typing.text().iter().collect();
            let name = format!("{}.{}", typed.trim(), saves::ORIGINAL_EXTENSION);
            // Every machine writes its copy under this name, a Windows one too.
            if !typed.trim().is_empty() && !saves::portable(typed.trim()) {
                let text = message_box::string(strings, saves::NO_NAME);
                session.message = Some(message_box::MessageBox::message(strings, text, true));
                return;
            }
            let asked = !typed.trim().is_empty()
                && session
                    .network
                    .as_mut()
                    .is_some_and(|peer| peer.request_save(&name, won::peer::Asked::Screen));
            // The form stays until the host's own copy is written ([`saved_shared`]).
            if asked {
                session.save_name = Some(typed.trim().to_owned());
            }
        }
        saves::SAVE_BUTTON | saves::OVERWRITE_CONFIRMED => {
            save_named((control, strings), (&mut *world, triggers.as_deref()), session);
        }
        // As F4 refuses it (0x77c8): the recording goes on from its own world alone.
        saves::LOAD_BUTTON if session.tape.plays() => {
            announce_line(session, strings, quick_save::NOT_IN_A_REPLAY);
        }
        saves::LOAD_BUTTON => {
            if load_selected(strings, (world, triggers.as_deref_mut()), session) {
                recording_ended(session);
                play_alone(world, (selection, session));
            }
        }
        saves::DELETE_CONFIRMED => {
            let saving = session.open == Some(saves::SAVE_FORM);
            let place = saves::place(saving && session.from_editor);
            let folder = std::path::Path::new(place.folder);
            let removed = session.saves.as_mut().is_some_and(|s| s.delete_selected(folder));
            assert!(!removed || session.saves.as_ref().is_some_and(|s| s.selected().is_none()));
        }
        hud::RESIGN => selection.command(world, game::command::Action::Concede),
        hud::RESTART_GAME if !session.start.is_empty() => {
            match game::save::load_game(world, triggers, &session.start) {
                Ok(()) => {
                    session.tape.restarted();
                    // What the game began with: a saved game's file, which the original's
                    // restart loads again, or nothing.
                    let (memory, groups) = session.begun_with.clone();
                    session.remembered.restore(memory);
                    session.control_groups = groups;
                    selection.take_formation(world);
                    play_alone(world, (selection, session));
                    session.civ.restore(session.civ_begun);
                }
                Err(e) => eprintln!("restart: {e:?}"),
            }
            assert!(world.tick() <= tick, "a restart goes back");
        }
        _ => {}
    }
    let loads = control == saves::LOAD_BUTTON || control == hud::RESTART_GAME;
    assert!(loads || world.tick() == tick, "only a load moves time");
    assert!(!several || world.tick() == tick, "nothing loads over the network");
    assert!(usize::from(selection.player) < game::world::PLAYER_COUNT_MAX, "the person's slot");
    assert!(control != hud::RESIGN || world.player(selection.player).is_some(), "a player");
}

/// A saved game was loaded over the game being recorded, if one was: its recording ends there,
/// and the person is told.
fn recording_ended(session: &mut session::Session) {
    if session.tape.loaded_over() {
        session.announce("The recording ended where this game was loaded.".to_owned());
    }
    assert!(matches!(session.tape, tape::Tape::Off), "nothing recorded from here on");
    assert!(session.tape_asked.is_none(), "nor asked for");
}

/// The world was replaced by its start or a saved game: the session takes it up
/// (`Session::take_up`) and so does the selection, with the session's groups
/// (`Selection::take_up`), and a game one person hosted over the network goes on alone, as the
/// original's restart and load delete the server for a new one nobody joins
/// (`EEUserInterface::RestartGame` 006619c9, `LoadSavedGame` 0065ff88: no new players, one
/// person, `+0x2e` clear).
fn play_alone(
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    if session.network.take().is_some() {
        selection.outbox = None;
        world.set_hosting(false);
    }
    session.take_up(world);
    selection.take_up(world, &session.control_groups);
    assert!(session.network.is_none() && selection.outbox.is_none(), "no host to send to");
    assert!(session.summary.is_none(), "a game under way");
}

/// The save or load screen's list of saved games, and on the save screen the name typed.
fn draw_saves(form: &hud::Hud, session: &session::Session, pixels: &mut Canvas<'_>) {
    let Some(screen) = session.saves.as_ref() else { return };
    let lines = form.draw_list((&screen.names, &screen.list), display::frame(), pixels);
    if session.open == Some(saves::SAVE_FORM) {
        let typed = (&session.typing, session.caret_on());
        form.draw_text_box(typed, display::frame(), pixels);
    }
    assert!(lines as usize <= screen.names.len(), "a line a save at most");
    assert!(session.open.is_some(), "a screen open");
}

/// A frame's clicks on the post-game summary (`crate::summary`): its tabs, Next Graph, and
/// Exit, which leaves the game.
fn summary_clicks(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let open = session.summary.map_or(summary::SUMMARY_FORM, |screen| screen.form());
    assert!(matches!(open, summary::SUMMARY_FORM | summary::ALONE_FORM), "the summary's form");
    let Some(form) = dressing.forms.get(&open) else {
        session.quit = true;
        return;
    };
    let size = display::frame();
    form.track_press(events, size);
    // The seven tabs are radio buttons (type 12): a click checks one, and its check event
    // (event `0x21 +` the tab, handlers 005d2c27 and kin) shows its group. They are the form's
    // widgets, not its plain buttons, so they come back as changes and never as a click.
    let changes = form.widget_clicks(events, size);
    let tab = changes.iter().rev().find(|(p, trigger)| {
        summary::TABS.contains(p) && *trigger == view::controls::Trigger::Checked
    });
    let clicked = form.clicked(events, size);
    if let (Some(&(tab, _)), Some(screen)) = (tab, session.summary.as_mut()) {
        let left = screen.click(tab);
        assert!(!left, "a tab does not leave the summary");
        let shown = screen.tab();
        kept_options::note(session, kept_options::SUMMARY_TAB, shown);
    }
    let Some(screen) = session.summary.as_mut() else { return };
    if let Some(control) = clicked {
        if screen.click(control) {
            session.quit = true;
            // `EEUIEPGSEExit::ProcessEvent` 005d3143: the campaign screen in a campaign game,
            // else back where the game came from.
            let campaign = session.campaign.as_ref().map(|g| g.campaign.as_str());
            session.leave_to =
                session.flow_source.map(|source| game_flow::after_summary(campaign, source));
        }
    }
    for name in form.take_press_sounds() {
        speaker.play(&name);
    }
    assert!(session.summary.is_some(), "the summary stays until the game ends");
    assert!(!session.quit || clicked.is_some() || dressing.forms.is_empty(), "Exit leaves");
}

/// The gold star's picture, when the user's textures have it.
fn star_picture<'d>(dressing: &'d hud::Dressing<'_>) -> Option<view::interface::Picture<'d>> {
    let (width, height, texels) = dressing.summary.star.as_ref()?;
    assert_eq!(texels.len(), (width * height) as usize, "every texel");
    Some(view::interface::Picture { width: *width, height: *height, texels })
}

/// Draws the gold star's picture stretched into `place`, blended by its alpha.
fn draw_star(
    picture: view::interface::Picture<'_>,
    place: view::layout::Rectangle,
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    #[allow(clippy::cast_precision_loss, reason = "a texture's size")]
    let source = view::layout::Rectangle {
        left: 0.0,
        top: 0.0,
        right: picture.width as f32,
        bottom: picture.height as f32,
    };
    #[allow(clippy::cast_precision_loss, reason = "a screen's size")]
    let clip = view::layout::Rectangle {
        left: 0.0,
        top: 0.0,
        right: size.0 as f32,
        bottom: size.1 as f32,
    };
    let mut frame = pixels.frame(size.0, size.1);
    let written = view::interface::blit(&mut frame, (place, clip), picture, source, true);
    assert!(written <= size.0 * size.1, "each pixel once at most");
    assert!(picture.width > 0 && picture.height > 0, "a picture");
}

/// A player's palette colour as a pixel.
fn colour_of(rgb: [u8; 3]) -> u32 {
    let colour = u32::from(rgb[0]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[2]);
    assert!(colour >> 24 == 0, "no alpha");
    assert!(colour <= 0x00ff_ffff, "a colour");
    colour
}

/// A player's name on the summary, white. On the Time Line tab it lies on its player's colour
/// `key`, the key to the graph's lines (`SetTabOpacity` 005d2bf2 sets the sixteen labels' 0.38,
/// and `HideTabs` 0 for the other tabs).
fn draw_summary_name(
    form: &hud::Hud,
    (name, key): (&str, Option<u32>),
    at: view::layout::Rectangle,
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    assert!(at.bottom > at.top, "a label with a height");
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    if let Some(colour) = key {
        hud::solid(&mut pixels.frame(size.0, size.1), at, (colour, summary::NAME_OPACITY));
    }
    // The label's text starts a pixel in from its left; `draw_text_in`'s starts four in.
    let place = view::layout::Rectangle { left: at.left - 3.0, ..at };
    form.draw_text_in(name, (place, false), (summary::NAME_PIXELS, 0x00ff_ffff), size, pixels);
}

/// The team number beside a listed player's name (`ShowName_005d4d29`): white in a black
/// sunken box, as NeoEE shows it (pictures of 2026-12-21).
fn draw_summary_team(
    form: &hud::Hud,
    (team, at): (u8, view::layout::Rectangle),
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    assert!(team != 0, "no number for no team");
    assert!(at.bottom > at.top && at.right > at.left, "a box");
    hud::solid(&mut pixels.frame(size.0, size.1), at, (0, 1.0));
    hud::bevel(&mut pixels.frame(size.0, size.1), at, 1, false);
    let look = (summary::NAME_PIXELS, 0x00ff_ffff);
    form.draw_text_in(&team.to_string(), (at, true), look, size, pixels);
}

/// One of the summary's bars (`AddPostGameSummaryBar_005d23e7`): a black track the whole width,
/// the player's colour over its share of it, both as see-through as `opacity`, and the value
/// over them.
fn draw_summary_bar(
    form: &hud::Hud,
    (at, text): (view::layout::Rectangle, &str),
    (share, opacity, colour): (f32, f32, u32),
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    assert!(at.bottom > at.top, "a bar with a height");
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    hud::solid(&mut pixels.frame(size.0, size.1), at, (0, opacity));
    if let Some(filled) = summary::bar_filled(at, share) {
        hud::solid(&mut pixels.frame(size.0, size.1), filled, (colour, opacity));
    }
    hud::bevel(&mut pixels.frame(size.0, size.1), at, 1, false);
    // Font 36, scaled by the bar's height less its border on each side.
    let height = font_size::closest(at.bottom - at.top - 2.0);
    form.draw_text_bold_in(text, (at, true), (height, 0x00ff_ffff), size, pixels);
}

/// Draws the post-game summary (`crate::summary`): the form with its tab's group, each record's
/// name in its player's colour, best score first (`ShowName_005d4d29`), the tab's bars from the
/// end of the game's record (`game::score`), the Epoch tab's times, and on the Time Line tab
/// the graph of the chosen statistic, a line a player.
fn draw_summary(
    (screen, history, (labels, teams), starting): (
        summary::Screen,
        &summary::History,
        (&sim::Labels, &sim::Teams),
        [i32; 5],
    ),
    (world, record): (&game::world::World<'_>, &game::score::Summary),
    dressing: &hud::Dressing<'_>,
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    let Some(form) = dressing.forms.get(&screen.form()) else { return };
    form.show_tab(Some(screen.group));
    // The tab shown is the radio button checked, on opening too.
    let tab = usize::try_from(screen.group - 1).ok().and_then(|at| summary::TABS.get(at));
    if let Some(&tab) = tab {
        form.widgets.set_checked(tab, true);
    }
    if !form.has_backgrounds() {
        form.draw_backdrop(size, pixels);
    }
    // The first record is the world's, which scores highest; the form lists the rest
    // (`EEUIEPGSEOpen::ProcessEvent` counts from 1).
    let records: Vec<&game::score::Record> =
        record.records().filter(|r| r.player != 0).take(summary::PLAYERS_MAX).collect();
    // The names and the epochs' titles start hidden (`FUN_005d3c95`); the names are drawn for
    // the records, the titles over the epochs shown.
    let names = (0..summary::PLAYERS_MAX_U8).map(|n| summary::NAMES + 2 * u32::from(n));
    let economy = screen.alone.then_some(summary::ECONOMY_TAB);
    let titles = summary::EPOCH_TITLES..summary::EPOCH_TITLES + 14;
    let hidden: Vec<u32> = names.chain(titles).chain(economy).collect();
    assert_eq!(hidden.len(), summary::PLAYERS_MAX + 14 + usize::from(screen.alone), "one each");
    form.hide_captions(&hidden);
    summary::show_boxes(&form.widgets, records.len());
    form.draw(size.0, size.1, false, pixels);
    let title = summary::title(screen.group, |id| message_box::string(form.strings(), id));
    let titled = (!title.trim().is_empty()).then_some((summary::TITLE, title.as_str()));
    form.draw_captions_titled(size, pixels, titled);
    let place =
        |position: u32| dressing.summary.by_position.get(&position).map(|l| form.place_of(l, size));
    // Only each column's first bar is in the data; the filler makes the others, the template
    // moved down a row a record (`AddPostGameSummaryBar_005d23e7`), which the port takes from
    // the names' rows beside them **[likely: the gap's pixels are not read]**.
    let bar_at = |first: u32, index: usize| {
        let template = place(first)?;
        let name = place(summary::NAMES + 2 * u32::try_from(index).ok()?)?;
        let first_name = place(summary::NAMES)?;
        let down = name.top - first_name.top;
        Some(view::layout::Rectangle {
            top: template.top + down,
            bottom: template.bottom + down,
            ..template
        })
    };
    let colour = |r: &game::score::Record| colour_of(dressing.players[usize::from(r.player)]);
    let name =
        |player: u8| labels.get(&player).map_or_else(|| player.to_string(), |(n, _)| n.clone());
    let stock = message_box::string(form.strings(), lobby::COMPUTER);
    let shown = summary::names(&records, &stock, &name);
    for (index, (entry, name)) in records.iter().zip(&shown).enumerate() {
        let Some(at) = place(summary::NAMES + 2 * u32::try_from(index).expect("few")) else {
            continue;
        };
        let key = (screen.group == summary::TIME_LINE).then(|| colour(entry));
        draw_summary_name(form, (name, key), at, size, pixels);
        let team = teams.get(&entry.player).copied();
        let place = u32::try_from(index).ok().and_then(|n| dressing.summary.teams.get(&n));
        if let (Some(team), Some(layout)) = (team, place) {
            draw_summary_team(form, (team, form.place_of(layout, size)), size, pixels);
        }
    }
    let side = world.map().side();
    let basis = summary::Basis { starting, tiles: side.saturating_mul(side) };
    let star = star_picture(dressing);
    for column in summary::columns_of(screen.group) {
        let values: Vec<(i32, Option<String>)> =
            records.iter().map(|r| summary::value(r, column.source, basis)).collect();
        let counted: Vec<i32> = values.iter().map(|v| v.0).collect();
        let bars = summary::bars(&counted, column.fewest);
        for (index, (made, (value, text))) in bars.iter().zip(&values).enumerate() {
            let Some(at) = bar_at(column.first, index) else { continue };
            #[allow(clippy::cast_precision_loss, reason = "a share")]
            let share =
                if made.most > 0 { made.value.max(0) as f32 / made.most as f32 } else { 0.0 };
            let shown = text.clone().unwrap_or_else(|| value.to_string());
            let look = (share.min(1.0), summary::BAR_OPACITY, colour(records[index]));
            draw_summary_bar(form, (at, &shown), look, size, pixels);
            if let (true, Some(picture)) = (made.star, star) {
                draw_star(picture, summary::star_place(at), size, pixels);
            }
        }
    }
    if screen.group == summary::EPOCH_GROUP {
        let (first, last) = summary::epoch_span(&records);
        let never = message_box::string(form.strings(), summary::NOT_REACHED);
        let span = (place(summary::EPOCH_TITLES), place(summary::EPOCH_TITLES + 13));
        let (Some(left), Some(right)) = span else { return };
        #[allow(clippy::cast_precision_loss, reason = "a few epochs")]
        let width =
            (right.right - left.left) / (last.min(13) + 1).saturating_sub(first).max(1) as f32;
        for epoch in first..=last.min(13) {
            for (index, entry) in records.iter().enumerate() {
                let Some(at) = bar_at(summary::EPOCH_VALUES + 16 * epoch, index) else { continue };
                #[allow(clippy::cast_precision_loss, reason = "a few epochs")]
                let x = left.left + (epoch - first) as f32 * width;
                let at = view::layout::Rectangle { left: x, right: x + width, ..at };
                let text = summary::epoch_time(entry, epoch).unwrap_or_else(|| never.clone());
                let look = (1.0, summary::EPOCH_BAR_OPACITY, colour(entry));
                draw_summary_bar(form, (at, &text), look, size, pixels);
            }
            let title = summary::EPOCH_TITLES + epoch;
            if let (Some(at), Some(text)) = (place(title), form.caption_text(title)) {
                #[allow(clippy::cast_precision_loss, reason = "a few epochs")]
                let x = left.left + (epoch - first) as f32 * width;
                let at = view::layout::Rectangle { left: x, right: x + width, ..at };
                let look = ((at.bottom - at.top) * 0.75, 0x00ff_ffff);
                form.draw_text_in(text, (at, true), look, size, pixels);
            }
        }
    }
    if let (summary::TIME_LINE, Some(at)) = (screen.group, place(summary::GRAPH)) {
        draw_graph(
            (history, screen.graph, record.end_milliseconds),
            (form, &records, dressing),
            at,
            size,
            pixels,
        );
    }
}

/// The time line's graph in `at` (control 916, `UILineGraph`, `crate::line_graph`): the graph
/// `FUN_005d3d70` made for the graph shown ([`summary::time_line`]), laid out as `CopyData` lays
/// it, its grid, the shown series' lines in their records' colours, and its texts.
fn draw_graph(
    (history, graph, end): (&summary::History, u8, u32),
    (form, records, dressing): (&hud::Hud, &[&game::score::Record], &hud::Dressing<'_>),
    at: view::layout::Rectangle,
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) {
    let last = |r: &game::score::Record| [0, 1].map(|at| r.statistics.last(summary::GRAPHS[at]));
    let listed: Vec<summary::Line> = records
        .iter()
        .map(|r| summary::Line {
            player: r.player,
            colour: colour_of(dressing.players[usize::from(r.player)]),
            last: last(r),
        })
        .collect();
    let shown = summary::series_shown(|position| form.widgets.checked(position));
    let string = |id: u32| message_box::string(form.strings(), id);
    let made = summary::time_line((history, graph, end), &listed, shown, &string);
    let extent = |text: &str| form.graph_extent(text).unwrap_or((0.0, 0.0));
    let laid = line_graph::layout(&made, at, &extent);
    let colour = form.graph_colour().unwrap_or(0x00ff_ffff);
    {
        let mut frame = pixels.frame(size.0, size.1);
        if let Some(backing) = form.graph_backing() {
            backing.draw(&mut frame, laid.plot);
        }
        for line in line_graph::grid_lines(laid.plot) {
            line_graph::draw_line(&mut frame, line, (colour, line_graph::GRID_OPACITY));
        }
        for series in made.series.iter().filter(|s| s.shown && s.points.len() > 1) {
            for line in line_graph::series_lines(series, &laid) {
                line_graph::draw_line(&mut frame, line, (series.colour, 1.0));
            }
        }
    }
    // `UIGraph::DrawTextA`: the title, the axes' names, the grid's labels.
    let named = [
        (made.title.as_str(), laid.title),
        (made.x_name.as_str(), laid.x_name),
        (made.y_name.as_str(), laid.y_name),
    ];
    for (text, place) in named {
        form.draw_graph_text(text, ((place.left, place.top), place.right + 1.0), size, pixels);
    }
    for (text, corner) in line_graph::grid_labels(&laid, &extent) {
        form.draw_graph_text(&text, (corner, f32::INFINITY), size, pixels);
    }
    assert_eq!(made.series.len(), records.len(), "a line a record");
    assert!(laid.plot.left.is_finite(), "a place");
}

/// The save and load screens' list (`crate::saves`): filled from the saved games as a screen
/// opens, the last game saved or loaded selected and, on the save screen, its name in the box;
/// then a click on a line selects it, and on the save screen puts its name in the box
/// (`EEUIESLDisplayNewFile::ProcessEvent` 005d6810). Gone when neither screen is open.
fn saves_screen(events: &[Event], dressing: &hud::Dressing<'_>, session: &mut session::Session) {
    let open = session.open.filter(|f| *f == saves::SAVE_FORM || *f == saves::LOAD_FORM);
    let Some((id, form)) = open.and_then(|f| dressing.forms.get(&f).map(|h| (f, h))) else {
        session.saves = None;
        return;
    };
    let size = display::frame();
    let naming = id == saves::SAVE_FORM;
    let chosen = match session.saves.as_mut() {
        Some(screen) => {
            let line = form.list_line_at(events, &screen.list, size);
            line.filter(|l| screen.list.select(*l))
                .and_then(|_| screen.selected().map(str::to_owned))
        }
        None => {
            // The load screen is over the saved games whatever started the game (005d0715).
            let place = saves::place(naming && session.from_editor);
            let files = (std::path::Path::new(place.folder), place.extensions);
            let current = session.save_name.clone();
            session.saves =
                Some(saves::Screen::over(files, form.list_page(size), current.as_deref()));
            let limit = form.text_box_limit().unwrap_or(saves::NAME_CHARACTERS_MAX);
            session.typing.set_limit(limit.min(saves::NAME_CHARACTERS_MAX));
            session.typing.clear();
            current
        }
    };
    if let (true, Some(name)) = (naming, chosen) {
        session.typing.clear();
        for c in name.chars() {
            session.typing.insert(c);
        }
    }
    assert!(session.saves.is_some(), "an open screen lists the saves");
    assert!(session.typing.text().len() <= saves::NAME_CHARACTERS_MAX as usize, "a short name");
}

/// The file a save in the original's format is written over: the file the game started from,
/// or, for a random map (alone or on a LAN), a new one made from the world with its map seed
/// (`original_saves::fresh_source`). None for a game with neither, which keeps the port's own
/// format.
fn original_source(
    session: &session::Session,
    world: &game::world::World<'_>,
) -> Result<Option<Vec<u8>>, String> {
    if let Some(path) = session.source.as_ref() {
        return Ok(std::fs::read(path).ok());
    }
    let fresh = session.map_seed.map(|seed| original_saves::fresh_source(world, seed));
    let fresh = fresh.transpose()?;
    assert!(fresh.is_none() || session.map_seed.is_some(), "a random map's");
    Ok(fresh)
}

/// The save screen's Save (`EEUIESLESaveFile::ProcessEvent` 005d60cd): no name refuses in the
/// message box, a name already saved asks first (its Yes comes back as
/// [`saves::OVERWRITE_CONFIRMED`]), and otherwise the game is written and the screen closes: as
/// the original's saved game over the file the game started from, or for a random map over a new
/// one ([`original_source`]), or in the port's own format with neither. A game the scenario editor
/// plays is written as a scenario among the scenarios (`+0x13c`: `EEASaveGame`). The original's save in a
/// game under way goes through every peer as `EEMLoadOrSaveGame` (`lockstep::original_save`),
/// saved between ticks; alone, the port saves between frames, which are between ticks.
fn save_named(
    (control, strings): (u32, Option<&[u8]>),
    (world, triggers): (&mut game::world::World<'_>, Option<&game::triggers::Triggers<'_>>),
    session: &mut session::Session,
) {
    let place = saves::place(session.from_editor);
    let folder = std::path::Path::new(place.folder);
    let typed: String = session.typing.text().iter().collect();
    let source = match original_source(session, world) {
        Ok(source) => source,
        Err(e) => {
            session.message = Some(message_box::MessageBox::message(strings, e, true));
            return;
        }
    };
    let extension = if source.is_some() { place.extensions[0] } else { saves::EXTENSION };
    let file = match saves::press_save(folder, &typed, extension) {
        saves::Press::NoName => {
            let text = message_box::string(strings, saves::NO_NAME);
            session.message = Some(message_box::MessageBox::message(strings, text, true));
            return;
        }
        saves::Press::Exists(_) if control == saves::SAVE_BUTTON => {
            let yes = message_box::Then::Control(saves::OVERWRITE_CONFIRMED);
            session.message =
                Some(message_box::MessageBox::question(strings, saves::OVERWRITE, yes));
            return;
        }
        saves::Press::Exists(file) | saves::Press::Write(file) => file,
    };
    session.tape.game_saved(world);
    let written = match &source {
        Some(bytes) => {
            let save = save_of((world, triggers), session, bytes);
            save_original(&save, &file, machine_clock())
        }
        None => save_world(world, triggers, &file, kept_of(session)),
    };
    match written {
        Ok(_) => {
            session.save_name = Some(typed.trim().to_owned());
            session.saves = None;
            session.open = None;
        }
        Err(e) => {
            let said = format!("{}: {e}", file.display());
            session.message = Some(message_box::MessageBox::message(strings, said, true));
        }
    }
    assert!(session.open.is_none() || session.message.is_some(), "saved, or told why not");
    assert!(control == saves::SAVE_BUTTON || control == saves::OVERWRITE_CONFIRMED);
}

/// A save every peer of a game over the network makes, as the host's request names it
/// (`lockstep::original_save`, `SaveGameFromMessage_004b890f`): written without asking, over a
/// game of that name too, in the folder and format a save from the screen takes. A name
/// carrying the original's extension, as the original's requests do, keeps it once. `clock` is
/// the request's (`+0x18`), the host's: the header keeps it, so that every peer's copy is the
/// same file to a room that resumes it.
fn save_shared(
    (world, triggers): (&game::world::World<'_>, Option<&game::triggers::Triggers<'_>>),
    session: &session::Session,
    (name, clock): (&str, u32),
) -> Result<(), String> {
    // Units a message made in a communications tick that granted no physics tick are on no list
    // yet, and a save does not carry them (`game::communications`).
    if world.units_waiting() {
        return Err("units just ordered are still being placed".to_string());
    }
    let folder = saves_folder(session);
    let suffix = format!(".{}", saves::ORIGINAL_EXTENSION);
    let bare = name.strip_suffix(suffix.as_str()).unwrap_or(name);
    let source = original_source(session, world)?;
    // A LAN game on a random map also keeps the port's own save, which its room resumes from
    // (`crate::lan_saves`), beside the original's.
    if session.table.is_some() {
        let own = saves::path_with(folder, bare, saves::EXTENSION).ok_or("not a file's name")?;
        save_world(world, triggers, &own, kept_of(session))?;
    }
    let extension = if source.is_some() { saves::ORIGINAL_EXTENSION } else { saves::EXTENSION };
    let file = saves::path_with(folder, bare, extension).ok_or("not a file's name")?;
    match &source {
        Some(bytes) => {
            let save = save_of((world, triggers), session, bytes);
            save_original(&save, &file, clock).map(|_| ())?;
        }
        None if session.table.is_some() => {}
        None => save_world(world, triggers, &file, kept_of(session)).map(|_| ())?,
    }
    assert!(file.starts_with(folder), "in the saved games' folder");
    assert!(!bare.ends_with(suffix.as_str()) || bare.len() > suffix.len());
    Ok(())
}

/// The server's own copy of a save the save screen asked for is written: its form closes
/// (`SaveGameFromMessage_004b890f`, after a request whose `+0x1d` is clear, on the server alone:
/// `PostThreadMessage419_00661db4(0)` pops the form). A client's form, and a form closed since,
/// stay as they are.
fn saved_shared(session: &mut session::Session) {
    let server = session.network.as_ref().is_some_and(won::peer::Peer::runs_server);
    let before = session.open;
    if server && session.open == Some(saves::SAVE_FORM) {
        session.saves = None;
        session.open = None;
    }
    assert!(!server || session.open != Some(saves::SAVE_FORM), "the server's form closed");
    assert!(server || session.open == before, "a client's forms as they were");
}

/// What a save in the original's format writes: `world`, its `triggers` and what the `session`
/// holds beside them, over `source`, the file the game started from.
fn save_of<'a>(
    (world, triggers): (&'a game::world::World<'a>, Option<&'a game::triggers::Triggers<'a>>),
    session: &'a session::Session,
    source: &'a [u8],
) -> original_saves::Save<'a> {
    assert!(!source.is_empty(), "a file to write over");
    let fresh = session.fresh.as_deref();
    assert!(fresh.is_none() || session.map_seed.is_some(), "a random map's");
    let network = session.network.as_ref();
    original_saves::Save {
        everyone: network.map_or_else(Vec::new, |peer| peer.everyones_groups(world)),
        world,
        triggers,
        source,
        fresh,
        pages: &session.story.pages,
        looking: session.looking,
        remembered: session.remembered.all(),
        groups: &session.control_groups,
        names: &session.presentation.class_names,
        said: &session.said,
        players: &session.players,
    }
}

/// `save` to `path` as the original's saved game: gathered now (`original_saves::Save::gathered`),
/// packed and written beside the game (`save_writer`), which says later what went wrong there.
/// `clock` is the header's last word.
fn save_original(
    save: &original_saves::Save<'_>,
    path: &std::path::Path,
    clock: u32,
) -> Result<u32, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let now = (quick_save::now(), clock);
    let timed = std::env::var_os("EE_FRAME_TIMES").is_some();
    let started = Instant::now();
    let (bytes, unwritten) = save.gathered(&name, now)?;
    if timed {
        eprintln!("save: {:?} to gather the world", started.elapsed());
    }
    if unwritten > 0 {
        eprintln!("saved game: {unwritten} units of classes the file has no entry for");
    }
    let gathered = u32::try_from(bytes.len()).map_err(|e| e.to_string())?;
    let target = path.to_owned();
    save_writer::after(move || {
        let started = Instant::now();
        let packed = original_saves::packed(&bytes)?;
        assert!(scenario::Scenario::parse(&packed).is_ok(), "the original's container still");
        save_writer::whole(&target, &packed)?;
        if timed {
            eprintln!("save: {:?} to pack and write {} bytes", started.elapsed(), packed.len());
        }
        Ok(())
    });
    assert!(gathered > 0, "a header at least");
    let kinds = [saves::ORIGINAL_EXTENSION, saves::SCENARIO_EXTENSION];
    assert!(path.extension().is_some_and(|e| kinds.iter().any(|k| e == *k)), "an .ees or .scn");
    Ok(gathered)
}

/// This machine's clock in milliseconds, which a saved game's header keeps (`+0x4ec`: the
/// original's `TMGetTime`, milliseconds since the machine started). A game over the network keeps
/// the host's in every peer's copy.
fn machine_clock() -> u32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let milliseconds = now.map_or(0, |t| t.as_millis());
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a millisecond counter wraps as the original's"
    )]
    let clock = milliseconds as u32;
    assert!(u128::from(clock) <= milliseconds, "a wrapped count");
    clock
}

/// The load screen's Load (`EEUIESLELoadFile::ProcessEvent` 005d5f89): the selected game opened
/// (`EEOpenSaveGameFile` 005408fc) and, when it reads, started in place of this one
/// (`PostThreadMessage408_00661cb8`), as the menus start a game: a new run of the program with
/// `--saved-game`, this one ending. A game in the port's own format loads back into the running
/// world. Nothing selected does nothing.
fn load_selected(
    strings: Option<&[u8]>,
    (world, triggers): (&mut game::world::World<'_>, Option<&mut game::triggers::Triggers<'_>>),
    session: &mut session::Session,
) -> bool {
    let Some(name) = session.saves.as_ref().and_then(saves::Screen::selected).map(str::to_owned)
    else {
        return false;
    };
    let Some(file) = saves::stored(std::path::Path::new(saves::FOLDER), &name) else {
        return false;
    };
    if file.extension().is_some_and(|e| e == saves::ORIGINAL_EXTENSION) {
        let read = std::fs::read(&file).map_err(|e| e.to_string());
        let opened =
            |b: Vec<u8>| scenario::Scenario::parse(&b).map(|_| ()).map_err(|e| format!("{e:?}"));
        match read.and_then(opened) {
            Ok(_) => {
                // A test never starts another run of itself.
                if !cfg!(test) {
                    start_game(("--saved-game", file.as_os_str()), false, 1);
                }
                session.save_name = Some(name);
                session.quit = true;
            }
            Err(e) => {
                let said = format!("{}: {e}", file.display());
                session.message = Some(message_box::MessageBox::message(strings, said, true));
            }
        }
        assert!(session.quit || session.message.is_some(), "started, or told why not");
        return false;
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string());
    let bytes = bytes.and_then(|b| {
        // Its world is another game's map (`crate::lan_saves`), which the room builds.
        if b.starts_with(&lan_saves::MAGIC) {
            return Err("This game was saved on a LAN. Host it from the LAN screen.".to_owned());
        }
        let (groups, _) = control_groups::split(&b)?;
        let (labels, save) = saved_labels::unwrap(&b)?;
        let save = save.to_vec();
        Ok(((labels, groups), save))
    });
    // The saved names replace the game's own, as the original's saved players carry theirs.
    let ((labels, groups), bytes) = match bytes {
        Ok((beside, save)) => (beside, Ok(save)),
        Err(e) => ((None, None), Err(e)),
    };
    let mut kept = Err(String::new());
    session.remembered.load(|table| {
        kept = bytes.and_then(|bytes| {
            game::save::load_game_remembering(world, triggers, &bytes, table)
                .map_err(|e| format!("{e:?}"))
        });
        kept.as_ref().ok().copied()
    });
    let loaded = kept.is_ok();
    match kept.map(|_| ()) {
        Ok(()) => {
            session.labels.extend(labels.unwrap_or_default());
            // A save from before they were kept leaves the person's as they are.
            session.control_groups = groups.unwrap_or(std::mem::take(&mut session.control_groups));
            session.save_name = Some(name);
            session.saves = None;
            session.open = None;
        }
        Err(e) => {
            let said = format!("{}: {e}", file.display());
            session.message = Some(message_box::MessageBox::message(strings, said, true));
        }
    }
    assert!(session.open.is_none() || session.message.is_some(), "loaded, or told why not");
    assert!(session.saves.is_none() || session.message.is_some(), "the screen closes on a load");
    loaded
}

/// The options form's buttons that ask first, with their questions' strings: Resign (0x273c,
/// `EEUIEMGOEResign::ProcessEvent` 005d0578), Restart Game (0x273d, 005d0602) and Exit (0x273b,
/// `EEUIEMGOEExitGame::ProcessEvent` 005d0afb), each a question box whose Yes does it.
const ASKED_FIRST: [(u32, u32); 3] =
    [(hud::RESIGN, 0x273c), (hud::RESTART_GAME, 0x273d), (hud::EXIT, 0x273b)];

/// Exit Game's refusal after a host migration (`OnExitGame` 005d0b4f): "You cannot exit the
/// game while the server is migrating."
const EXIT_REFUSED: u32 = 0x8027;

/// Return to Editor's question (`EEUIEMGOEReturnToEditor::ProcessEvent` 005d0661: string 0x273e,
/// "Exit Test Mode and return to Editor?"), which replaces Exit's in a test play.
const RETURN_TO_EDITOR_QUESTION: u32 = 0x273e;

/// The save and load screens' Delete (`FUN_005d5f39`): the question (0x271d) whose Yes deletes
/// the selected game, asked with a game selected.
fn ask_delete(
    clicked: Option<u32>,
    (form, dressing): (i32, &hud::Dressing<'_>),
    session: &session::Session,
) -> Option<message_box::MessageBox> {
    let right = matches!(
        (form, clicked),
        (saves::SAVE_FORM, Some(saves::SAVE_DELETE)) | (saves::LOAD_FORM, Some(saves::LOAD_DELETE))
    );
    let selected = session.saves.as_ref().is_some_and(|s| s.selected().is_some());
    if !(right && selected) {
        return None;
    }
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let yes = message_box::Then::Control(saves::DELETE_CONFIRMED);
    Some(message_box::MessageBox::question(strings, saves::DELETE_QUESTION, yes))
}

/// The question a click on `control` of the open `form` asks before acting, if it asks one.
fn ask_first(
    control: u32,
    form: i32,
    (dressing, from_editor): (&hud::Dressing<'_>, bool),
) -> Option<message_box::MessageBox> {
    // In a game the editor started, Exit is bound to `EEUIEMGOEReturnToEditor::ProcessEvent`
    // (005d0661, bound by 005d0bbf), which asks 0x273e: "Exit Test Mode and return to Editor?".
    if from_editor && control == hud::EXIT && form == hud::OPTIONS_FORM {
        let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
        let yes = message_box::Then::Control(control);
        let asked = message_box::MessageBox::question(strings, RETURN_TO_EDITOR_QUESTION, yes);
        assert_eq!(asked.mode, message_box::Mode::Question, "a question");
        return Some(asked);
    }
    let restore = (control, settings_screen::RESTORE_QUESTION);
    let &(_, text) = ASKED_FIRST
        .iter()
        .find(|(c, _)| *c == control && form == hud::OPTIONS_FORM)
        .or_else(|| {
        (control == preferences::RESTORE_DEFAULTS && form == menus::SETTINGS_FORM)
            .then_some(&restore)
    })?;
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let asked =
        message_box::MessageBox::question(strings, text, message_box::Then::Control(control));
    assert_eq!(asked.mode, message_box::Mode::Question, "a question");
    assert!(
        ASKED_FIRST.iter().any(|(c, _)| *c == control) || control == preferences::RESTORE_DEFAULTS,
        "one of the three, or Restore Defaults"
    );
    Some(asked)
}

/// A frame's clicks while the message box shows: a release over one of its buttons closes it
/// and, for a Yes that carries an options button, does what that button does. Every other
/// click is taken and dropped, as the form is modal.
fn answer_message(
    (events, strings): (&[Event], Option<&[u8]>),
    game: Game<'_, '_, '_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let Some(shown) = session.message.clone() else { return };
    let layout = shown.layout(display::frame(), 0);
    let released = events.iter().find_map(|e| match *e {
        Event::MouseUp { button: platform::Button::Left, x, y } => {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let point = (x as f32, y as f32);
            shown.button_at(&layout, point)
        }
        _ => None,
    });
    let Some(button) = released else { return };
    session.message = None;
    let exit = shown.answer(button) == message_box::Then::Control(hud::EXIT);
    if exit
        && !session.from_editor
        && session.network.as_ref().is_some_and(won::peer::Peer::exit_refused)
    {
        // `OnExitGame` (005d0b4f): after a host migration the game will not exit, and says
        // why in a box of its own (`ShowLobbyRefusalMessage_0065c6a9`).
        session.message = Some(message_box::MessageBox::refusal(strings, EXIT_REFUSED));
        assert!(!session.quit, "the game goes on");
        return;
    }
    if shown.answer(button) == message_box::Then::Control(preferences::RESTORE_DEFAULTS) {
        // Restore Defaults' Yes: the settings screen fills its form next frame (`form_clicks`).
        session.restore_confirmed = true;
    } else if let message_box::Then::Control(control) = shown.answer(button) {
        let (world, triggers) = game;
        options_action((control, strings), (&mut *world, triggers), (selection, session));
        session.button(control);
        // Exit leaves for the post-game summary, whose own Exit leaves the game.
        // Return to Editor's Yes (the code at 005d06b5) leaves for the editor, with no summary.
        if control == hud::EXIT && session.from_editor {
            assert!(session.quit, "a test play ends on Yes");
        } else if control == hud::EXIT && presentation::leave_for_summary(world, selection, session)
        {
            session.quit = false;
        } else if control == hud::EXIT {
            // With no summary to show, `LeaveMap` only pops back to the form under the game.
            session.leave_to = session.flow_source.map(game_flow::popped);
        }
    }
    assert!(session.message.is_none(), "an answer closes the box");
    assert!(!session.quit || shown.answer(button) == message_box::Then::Control(hud::EXIT));
}

/// The options form's captions that follow the game: Pause Game's while the person paused, and
/// Exit's "Return to Editor" in a game the editor started.
fn options_titles(form: &hud::Hud, session: &session::Session) -> Vec<(u32, String)> {
    if session.open != Some(hud::OPTIONS_FORM) {
        return Vec::new();
    }
    let strings = form.strings();
    let titles =
        [briefing::pause_caption(session, strings), briefing::exit_caption(session, strings)];
    titles.into_iter().flatten().collect()
}

/// The world's state and its triggers' as bytes (`game::save::save_game`), sized by the save's
/// own report.
fn snapshot(
    world: &game::world::World<'_>,
    triggers: Option<&game::triggers::Triggers<'_>>,
) -> Vec<u8> {
    snapshot_remembering(world, triggers, &[])
}

/// The room a snapshot is first given: an 8-player game on a huge map saves a few mebibytes.
const SNAPSHOT_BYTES: usize = 32 << 20;

/// [`snapshot`] with the players' memory of units lost to the fog.
fn snapshot_remembering(
    world: &game::world::World<'_>,
    triggers: Option<&game::triggers::Triggers<'_>>,
    memory: &[game::remembered::Remembered],
) -> Vec<u8> {
    // Room for the largest saves at once: a buffer too small is found out only by writing the
    // whole save, which is then written again. The system gives the pages as they are touched.
    let mut out = vec![0u8; SNAPSHOT_BYTES];
    let written = match game::save::save_game_remembering(world, triggers, memory, &mut out) {
        Ok(n) => n,
        Err(game::save::SaveError::Small { needed }) => {
            out.resize(needed as usize, 0);
            game::save::save_game_remembering(world, triggers, memory, &mut out).unwrap_or(0)
        }
    };
    out.truncate(written as usize);
    assert!(out.len() == written as usize, "exactly the save");
    assert!(out.is_empty() || out.starts_with(&game::save::GAME_MAGIC), "a save's header");
    assert!(out.is_empty() || out[12..].starts_with(&game::save::MAGIC), "the world's save inside");
    out
}

/// What the port's own save keeps beside the world: the person's memory, the players' names with
/// the person's saved groups, and a LAN game's table (`crate::lan_saves`).
type Kept<'a> = (
    &'a [game::remembered::Remembered],
    (&'a sim::Labels, &'a control_groups::Groups),
    Option<&'a lan_saves::Table>,
);

/// Writes the world's state and its triggers' to `path`, making its folder; returns the bytes
/// written.
fn save_world(
    world: &game::world::World<'_>,
    triggers: Option<&game::triggers::Triggers<'_>>,
    path: &std::path::Path,
    (memory, (labels, groups), table): Kept<'_>,
) -> Result<u32, String> {
    let out = snapshot_remembering(world, triggers, memory);
    let out = if out.is_empty() { out } else { groups.front(&saved_labels::wrap(labels, &out)) };
    let front = table.filter(|_| !out.is_empty());
    let out = front.map_or_else(|| out.clone(), |table| table.front(&out));
    let written = u32::try_from(out.len()).map_err(|e| e.to_string())?;
    if written == 0 {
        return Err("the save would not fit".to_string());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, &out[..written as usize]).map_err(|e| e.to_string())?;
    assert!(written as usize <= out.len(), "within the buffer");
    assert!(written >= 8, "a header at least");
    assert_eq!(std::fs::metadata(path).map(|m| m.len()).ok(), Some(u64::from(written)), "whole");
    Ok(written)
}

/// The diplomacy form (`notes/interface.md` 5): a click on an allied or custom chat check box
/// toggles it, the change held until OK; OK sends a stance command for each player whose box
/// differs from the person's stance (war when unticked), and makes the chat boxes the person's
/// custom recipients, as the form's OK handler does (`EEUIEDSOKButton::ProcessEvent` 005c5995);
/// any other close drops the changes.
fn diplomacy(
    events: &[Event],
    (dressing, clicked): (&hud::Dressing<'_>, Option<u32>),
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let player = selection.player;
    let form = dressing.forms.get(&hud::DIPLOMACY_FORM);
    let toggled = form.and_then(|f| f.diplomacy_clicked(events, (world, player), display::frame()));
    assert!(toggled.is_none_or(|(o, _)| o != player), "never one's own box");
    if let Some((other, false)) = toggled {
        let allied = session.allied.get(&other).copied().unwrap_or(!world.at_war(player, other));
        session.allied.insert(other, !allied);
        assert_eq!(session.allied.get(&other), Some(&!allied), "the change is held");
    }
    if let Some((other, true)) = toggled {
        let custom = session.chat_custom & (1 << other) != 0;
        let ticked = session.chat_boxes.get(&other).copied().unwrap_or(custom);
        session.chat_boxes.insert(other, !ticked);
    }
    if let Some(stockpile) = world.player(player).map(|p| p.stockpile) {
        session.tributes.open(&stockpile);
    }
    let tribute = form.and_then(|f| f.tribute_clicked(events, (world, player), display::frame()));
    assert!(tribute.is_none_or(|(o, _, _)| o != player), "never one's own row");
    if let Some((other, resource, more)) = tribute {
        let (held, tax) = (selection.shift(), world.tribute_tax(player));
        let change = session.tributes.click((other, resource), (more, held), tax);
        if let Some((amount, add)) = change {
            let action =
                game::command::Action::AddRemoveResources { player, resource, amount, add };
            selection.command(world, action);
        }
    }
    if clicked == Some(tributes::CLEAR) {
        refund_tributes(world, selection, session);
    }
    if clicked == Some(hud::DIPLOMACY_OK) {
        for ((to, resource), amount) in core::mem::take(&mut session.tributes.amounts) {
            let action = game::command::Action::Tribute { to, resource, amount };
            selection.command(world, action);
        }
        for (other, allied) in core::mem::take(&mut session.allied) {
            if allied == world.at_war(player, other) {
                selection.command(world, game::command::Action::SetStance { other, war: !allied });
            }
        }
        let mut custom = session.chat_custom;
        for (other, ticked) in core::mem::take(&mut session.chat_boxes) {
            custom = if ticked { custom | 1 << other } else { custom & !(1 << other) };
        }
        session.choose_recipients(custom);
    }
    if session.open != Some(hud::DIPLOMACY_FORM) {
        session.allied.clear();
        session.chat_boxes.clear();
    }
    assert!(session.chat_boxes.keys().all(|o| *o != player && *o != 0), "other players only");
    let amounts = &session.tributes.amounts;
    assert!(clicked != Some(hud::DIPLOMACY_OK) || amounts.is_empty(), "OK pays them");
    assert!(amounts.keys().all(|(o, _)| *o != player && *o != 0), "to others only");
    assert!(amounts.values().all(|a| (1..=tributes::AMOUNT_MAX).contains(a)), "set amounts");
    assert!(session.allied.keys().all(|o| *o != player && *o != 0), "other players only");
    assert!(clicked != Some(hud::DIPLOMACY_OK) || session.allied.is_empty(), "OK sends them all");
    assert_eq!(selection.player, player, "still the person's");
}

/// The diplomacy form closed some other way than OK (Cancel, Clear Tributes,
/// Escape), or Clear Tributes pressed: every tribute amount still set goes back to the person
/// (`RefundTributes` 005c53a4, one change that adds for each resource), and the labels close
/// with the form.
fn refund_tributes(
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
    session: &mut session::Session,
) {
    let player = selection.player;
    let set = !session.tributes.amounts.is_empty();
    let changes = if set { session.tributes.refund(world.tribute_tax(player)) } else { Vec::new() };
    for (resource, amount) in changes {
        let action =
            game::command::Action::AddRemoveResources { player, resource, amount, add: true };
        selection.command(world, action);
    }
    if session.open != Some(hud::DIPLOMACY_FORM) {
        session.tributes.stock = None;
    }
    assert!(session.tributes.amounts.is_empty(), "every amount back");
    assert_eq!(selection.player, player, "the person's");
}

/// Shift, Control and Alt still reach the selection while a form is open, so a key let go over a
/// form is not held.
fn forward_modifiers(
    events: &[Event],
    world: &mut game::world::World<'_>,
    camera: &view::scene::Camera,
    selection: &mut select::Selection,
) {
    let modifiers: Vec<Event> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::KeyDown(platform::KEY_SHIFT | platform::KEY_CONTROL | platform::KEY_ALT)
                    | Event::KeyUp(platform::KEY_SHIFT | platform::KEY_CONTROL | platform::KEY_ALT)
            )
        })
        .copied()
        .collect();
    assert!(modifiers.len() <= events.len(), "only some of the events");
    assert!(modifiers.iter().all(|e| matches!(e, Event::KeyDown(_) | Event::KeyUp(_))), "keys");
    selection.handle_all(&modifiers, world, camera, display::frame());
    assert!(selection.selected.len() <= select::SELECTED_MAX, "a bounded selection");
}

/// The open form's own controls take a frame's input first: its buttons follow the left
/// button to show pressed, its check boxes and radio buttons change on a click, and the chat
/// form's text box takes the typing, up to its record's limit. The in-game panel's buttons
/// show pressed too when no form is open.
fn form_controls(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    person: u8,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let size = display::frame();
    let form = session.open.and_then(|f| dressing.forms.get(&f));
    if let Some(form) = form {
        form.track_press(events, size);
        // The chat form's radio buttons show the person's chat type, as opening it checks
        // them (`EEUIECEOpenChat::ProcessEvent` 005c2496); a click chooses another.
        // For a player who is out it checks "all" and hides all four (005c2496..005c2686).
        let chat_radios = (session.open == Some(hud::CHAT_FORM)).then_some(session::CHAT_RADIOS);
        let (shown_kind, radios_hidden) =
            session::chat_radio_state(session.person_out, session.chat_kind);
        for (position, kind) in chat_radios.into_iter().flatten() {
            form.widgets.set_hidden(position, radios_hidden);
            if kind == shown_kind {
                form.widgets.set_checked(position, true);
            }
        }
        let changes = form.widget_clicks(events, size);
        assert!(changes.len() <= events.len(), "a change per event at most");
        if session.open == Some(menus::SETTINGS_FORM) {
            settings_screen::frame_in_game(form, (&changes, events, size), session, speaker);
        }
        for (position, kind) in chat_radios.into_iter().flatten() {
            if form.widgets.checked(position) == Some(true) {
                session.choose_audience(kind);
            }
        }
        let now = session.now_ms();
        briefing::scroll(form, events, now, session);
        chat_history::scroll(form, (events, now, person), session);
    } else if let Some(panels) = &dressing.panels {
        panels.track_press(events, size);
    }
    let chat = session.open == Some(hud::CHAT_FORM);
    if let Some(limit) = form.filter(|_| chat).and_then(hud::Hud::text_box_limit) {
        session.typing.set_limit(limit);
    }
    session.type_text(events);
    assert!(session.typing.text().len() <= session.typing.limit() as usize, "within the box");
    assert!(!chat || form.is_none_or(|f| f.text_box_limit().is_some()), "chat has its box");
    assert!(session.typing.caret() <= session.typing.limit(), "the caret within the box");
}

/// Escape (`session::Escape`): in a cinematic it skips it (`presentation::skip`); otherwise it
/// closes the chat line or cancels the mode under way, as the original binds it. It never
/// leaves the game. Returns whether Escape was pressed.
fn escape(
    events: &[Event],
    (mut triggers, world): (Option<&mut game::triggers::Triggers<'_>>, &mut game::world::World<'_>),
    session: &mut session::Session,
) -> bool {
    let pressed = events.contains(&Event::KeyDown(KEY_ESCAPE));
    let was_quitting = session.quit;
    let paused = network_pause::shown(session);
    // A watcher skips nothing: the recorded game goes on as it went. Over the network neither,
    // since the end (`EEMEndCinematic`, 0x9d) reaches no other peer: no factory makes one of it,
    // so it would part this peer's triggers from everyone's **[port]**.
    let skips = session.network.is_none() && !session.tape.plays();
    let skipped = presentation::skip(
        (events, paused),
        (triggers.as_deref_mut().filter(|_| skips), world),
        &session.presentation,
    );
    if skipped {
        session.tape.skipped(lockstep::replay::Skipped::Cinematic);
    }
    if pressed && session.escape(skipped) == session::Escape::NextMessage {
        // Not while the game stands paused (`+0x2d`, 005a45ca); over the network the messages
        // are every peer's alike, so there Escape leaves them **[port]**.
        if skips && !network_pause::shown(session) {
            if let Some(triggers) = triggers {
                triggers.skip_dialog();
                session.tape.skipped(lockstep::replay::Skipped::Message);
            }
            session.presentation.skip_message();
        }
    }
    assert!(pressed || !skipped, "only Escape skips");
    assert_eq!(session.quit, was_quitting, "Escape never leaves");
    assert!(!pressed || session.open != Some(hud::CHAT_FORM), "Escape closes the chat line");
    pressed
}

/// A frame's clicks on the form open over the game, `form`: a click outside it does nothing, a
/// button acts (Resign, Restart Game and Exit asking first in the message box), with its sound.
fn form_clicks(
    (events, form): (&[Event], i32),
    dressing: &hud::Dressing<'_>,
    (world, triggers): Game<'_, '_, '_>,
    (selection, session, speaker): (
        &mut select::Selection,
        &mut session::Session,
        &mut speaker::Speaker<'_>,
    ),
) {
    if std::mem::take(&mut session.restore_confirmed)
        && let Some(settings) =
            dressing.forms.get(&menus::SETTINGS_FORM).filter(|_| form == menus::SETTINGS_FORM)
    {
        preferences::Preferences::original().show(settings);
    }
    let clicked = dressing.forms.get(&form).and_then(|f| f.clicked(events, display::frame()));
    // A click outside the open form does nothing: the form is pushed on the interface's stack
    // (`EEUIEMGDisplayOptions` 00649a6f posts it with message 0x414), and `UIManager::UpdateMouse`
    // (lle:100791a1) gives the mouse to the top form alone, which finds no control there.
    // Resign, Restart Game and Exit ask first; the question box does it on Yes.
    let asked = clicked
        .and_then(|c| ask_first(c, form, (dressing, session.from_editor)))
        .or_else(|| ask_delete(clicked, (form, dressing), session));
    let mut acted = clicked.filter(|_| asked.is_none());
    if asked.is_some() {
        session.message = asked;
    }
    // The Game Settings screen's own presses, and the options menu's button that opens it.
    let settings = (&dressing.forms, &dressing.sounds);
    let options_file = std::path::Path::new(preferences::PATH);
    let screen = |c: u32, s: &mut session::Session, p: &mut speaker::Speaker<'_>| {
        settings_screen::press_in_game(c, settings, (s, p), options_file)
    };
    if acted.is_some_and(|c| screen(c, session, speaker)) {
        acted = None;
    }
    if let Some(control) = acted {
        let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
        options_action((control, strings), (world, triggers), (selection, session));
    }
    if form == hud::DIPLOMACY_FORM {
        diplomacy(events, (dressing, clicked), world, (selection, session));
    }
    for name in dressing.forms.get(&form).map(hud::Hud::take_press_sounds).unwrap_or_default() {
        speaker.play(&name);
    }
    if let Some(control) = acted {
        session.button(control);
    }
    saves_screen(events, dressing, session);
    if session.open.is_none() {
        session.allied.clear();
    }
    assert!(clicked.is_none_or(|c| c > 0), "a control position");
    // The options form's Exit and Load Scenario, Back on the briefing before play, and the load
    // screen's Load of a game another run of the program plays (`load_selected`).
    let leaves = [hud::OPTIONS_FORM, hud::BRIEFING_FORM, saves::LOAD_FORM].contains(&form);
    assert!(!session.quit || leaves, "quitting happens from a form that leaves the game");
}

/// Plays the sounds of the presses that went down on the panel this frame: a sub-panel's own
/// controls queue theirs, the panel's event buttons are named by `down`'s event, played when no
/// queued press already was (`UIButton::ButtonDown` 10064f39).
fn press_sounds(
    dressing: &hud::Dressing<'_>,
    down: Option<i32>,
    speaker: &mut speaker::Speaker<'_>,
) {
    let queued = dressing.panels.as_ref().map(hud::Hud::take_press_sounds).unwrap_or_default();
    for name in &queued {
        speaker.play(name);
    }
    if let Some(name) = down.and_then(|e| dressing.panels.as_ref()?.event_sound(e)) {
        if queued.is_empty() {
            speaker.play(name);
        }
    }
}

/// The Cancel UI Mode button ends the mode under way as Escape does (00649fee).
fn cancel_clicked(events: &[Event], dressing: &hud::Dressing<'_>, session: &mut session::Session) {
    let Some(p) = dressing.panels.as_ref() else { return };
    p.flaring.set(session.flaring);
    if p.clicked(events, display::frame()) == Some(hud::CANCEL_MODE) && p.moded.get() {
        session.end_mode();
        p.moded.set(false);
        assert!(session.aim.is_none(), "the mode ended");
    }
    assert!(p.flaring.get() == session.flaring || !p.moded.get(), "the flare as it stands");
}

/// F3 pauses in a cinematic's keyboard mode too, unless the cinematic is ending (`FUN_00659a3b`
/// tests `+0x238`); the other modes' hot keys are held with the input.
fn cinematic_pause(
    hot: &[hotkeys::Hotkey],
    triggers: Option<&game::triggers::Triggers<'_>>,
    session: &mut session::Session,
) {
    let before = session.paused;
    let ending = triggers.is_none_or(game::triggers::Triggers::cinematic_ending);
    if session.presentation.cinematic() && hot.contains(&hotkeys::Hotkey::Pause) && !ending {
        network_pause::toggle(session);
    }
    assert!(session.presentation.cinematic() || session.paused == before, "a cinematic's only");
    assert!(!ending || session.paused == before, "not as it ends");
}

/// The form the pressed button's event opens over the game.
fn open_pressed(
    pressed: Option<i32>,
    world: &game::world::World<'_>,
    (person, session): (u8, &mut session::Session),
) {
    assert!(pressed.is_none_or(|e| e >= 0), "an event has an id");
    if let Some(form) = pressed.and_then(hud::form_for) {
        session.open = Some(form);
    }
    if pressed.is_some_and(|e| hud::CIV_EVENTS.contains(&e)) {
        civ_in_game::open(&game_folder(), world, (person, session));
    }
    if pressed.is_some_and(|e| hud::BRIEFING_EVENTS.contains(&e)) {
        _ = briefing::open_in_game(session);
    }
    assert!(usize::from(person) < game::world::PLAYER_COUNT_MAX, "a player slot");
}

/// The keypad's speed keys while a replay is watched: how fast it is shown, also through its
/// cinematics, which hold the recorded game's input but not the watcher's. Not while a chat line
/// is typed.
fn watch_pace(hot: &[hotkeys::Hotkey], session: &mut session::Session) {
    if !session.tape.plays() || session.open == Some(hud::CHAT_FORM) {
        return;
    }
    for key in hot {
        if let hotkeys::Hotkey::Speed { faster } = *key
            && let Some(pace) = session.tape.watch_faster(faster)
        {
            session.announce(format!("Replay speed: {pace}%"));
        }
    }
    assert!(session.tape.plays(), "still watched");
    assert!(hot.len() < 1 << 12, "a frame's keys");
}

/// The ticks Shift with + or − moves a watched replay: a minute at the game's rate.
const SEEK_TICKS: i64 = 60 * 20;

/// Shift with the keypad's + or − while a replay is watched: a minute of it on or back, back
/// by Restart Game's own way to the start (the recording is shown from there again), and
/// then on to the turn asked for, as fast as frames run ([`tape::SEEK_TICKS_PER_FRAME`]).
fn watch_seek(
    hot: &[hotkeys::Hotkey],
    (world, mut triggers): Game<'_, '_, '_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    if !session.tape.plays() || session.open == Some(hud::CHAT_FORM) {
        return;
    }
    for key in hot {
        let hotkeys::Hotkey::Seek { forward } = *key else { continue };
        let ticks = if forward { SEEK_TICKS } else { -SEEK_TICKS };
        let Some((target, back)) = session.tape.seek_by(ticks) else { continue };
        if back {
            let game = (&mut *world, triggers.as_deref_mut());
            options_action((hud::RESTART_GAME, None), game, (selection, session));
        }
        let tick = u32::try_from(target).unwrap_or(u32::MAX);
        let (minutes, seconds) = (tick / 1200, tick / 20 % 60);
        session.announce(format!("Replay: to {minutes}:{seconds:02}"));
    }
    assert!(session.tape.plays(), "still watched");
    assert!(hot.len() < 1 << 12, "a frame's keys");
}

/// A frame's clicks: those on the panels are the interface's, and a click on the minimap moves
/// the camera there; the rest select and order units in the world.
fn interact(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    (world, mut triggers): Game<'_, '_, '_>,
    Playing { camera, selection, session, speaker }: &mut Playing<'_, '_>,
) {
    let hot = hotkeys::pressed(events, &mut session.held); // Followed with a form open too.
    selection.count_presses(events, Instant::now());
    if escape(events, (triggers.as_deref_mut(), world), session) {
        return;
    }
    cinematic_pause(&hot, triggers.as_deref(), session);
    watch_pace(&hot, session);
    watch_seek(&hot, (world, triggers.as_deref_mut()), (selection, session));
    if session.open != Some(hud::DIPLOMACY_FORM) && session.tributes.stock.is_some() {
        refund_tributes(world, selection, session);
    }
    session.looking = camera.target; // As a save this frame writes it.
    show_flares(world, selection.player, session);
    session.person_out = world.player(selection.player).is_some_and(|p| p.defeated);
    session.scenario_game = world.scenario_game();
    // A cinematic or the game's end takes the rest (`crate::presentation`).
    session.history.sample(world);
    if session.summary.is_some() {
        summary_clicks(events, dressing, (session, speaker));
        return;
    }
    if presentation::hold_input(world, (camera, selection, session), display::frame()) {
        return;
    }
    // The message box over everything takes every click while it shows.
    if session.message.is_some() {
        let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
        answer_message((events, strings), (world, triggers), (selection, session));
        return;
    }
    // The squares the person sees take the mouse, so a press on one starts no drag.
    if let Some(p) = dressing.panels.as_ref() {
        p.show_squares(squares_shown(dressing, world, selection, session));
        p.moded.set(session.aim.is_some() || session.flaring);
        p.rally_left.set(rally_left(world, selection));
    }
    // A drag begun on the world keeps the mouse: its release is the world's, wherever it is.
    // Nothing starts on the world under an open form: a press and its release in one frame, as a
    // tap or a slow frame gives them, are the form's click.
    let form_open = session.open.is_some();
    let covers = |at: (i32, i32)| {
        form_open || dressing.panels.as_ref().is_some_and(|p| p.covers(display::frame(), at))
    };
    let (interface_events, released) =
        drag_release(events, selection.pressing(), session.aim, covers);
    let events = interface_events.as_slice();
    let chatting = session.open == Some(hud::CHAT_FORM);
    form_controls(events, dressing, selection.player, (session, &mut **speaker));
    // The keys of a frame whose Return sent the chat line were the form's: the same Return
    // would open it again, and a letter typed with it would be a command.
    if chatting && session.open.is_none() {
        forward_modifiers(events, world, camera, selection);
        return;
    }
    // The Civilization Builder takes the frame's input as it is drawn.
    if civ_in_game::shows(session.open) {
        session.end_mode();
        for name in civ_in_game::input(events, world, (selection, session)) {
            speaker.play(&name);
        }
        return;
    }
    // While a form is open over the game, it takes every click.
    if let Some(form) = session.open {
        session.end_mode();
        form_clicks((events, form), dressing, (world, triggers), (selection, session, speaker));
        forward_modifiers(events, world, camera, selection);
        // A drag that a form's opening interrupted still ends on its release.
        if let Some((_, release)) = released {
            selection.handle_all(&[release], world, camera, display::frame());
        }
        return;
    }
    cancel_clicked(events, dressing, session);
    let routed = dressing.panels.as_ref().map_or_else(
        || hud::Routed { world: events.to_vec(), ..hud::Routed::default() },
        |p| p.route(events, (display::frame(), camera), world.map().side()),
    );
    assert!(routed.pressed.is_none_or(|e| e >= 0), "a pressed event has an id");
    let kept = flare_aim((routed.world, routed.flare), world, (camera, selection, session));
    let strings = dressing.panels.as_ref().and_then(|p| p.strings());
    speak(world, (camera, selection), session, strings);
    list_cheats(world, session, strings);
    assert!(kept.len() <= events.len(), "routing holds events back, never adds them");
    if let Some(point) = routed.look {
        let (x, y) = scroll::centred(world.map(), point);
        camera.target = (x, y, camera.target.2);
    }
    minimap_order(routed.order, world, selection);
    press_sounds(dressing, routed.down, speaker);
    let on_sub_panel = sub_panel_pressed(events, dressing, world, selection);
    bar_and_groups(events, dressing, world, (selection, session, speaker));
    portrait_click(events, dressing, world, (selection, speaker));
    open_pressed(routed.pressed, world, (selection.player, session));
    statistics_shown(&kept, routed.pressed, selection, session);
    let mut hot = form_keys(hot, events, dressing, world, (selection, session));
    hot.extend(routed.pressed.and_then(hud::button_key));
    hot_keys((&hot, routed.pressed, strings), world, (camera, selection, session));
    airplane_keys(&hot, dressing, world, (camera, selection, session));
    autosave_frame((&mut *world, triggers.as_deref()), session);
    tell_left_out(world, session);
    // What a save's writing beside the game ran into, told as one refused at once is.
    if let Some(error) = save_writer::failures().pop() {
        session.message = Some(message_box::MessageBox::message(strings, error, true));
    }
    quick_save_keys((&hot, strings), (&mut *world, triggers), (selection, session));
    let game = shift_mode::Game::of(world, selection.player);
    for action in shift_mode::frame(events, session.held.shift, game, &mut session.shift_check) {
        selection.command(world, action);
    }
    follow_unit(world, (camera, selection, session));
    // An open sub-panel's buttons lie over Action buttons 7 to 9 and take the click there.
    let keys: Vec<Event> =
        events.iter().filter(|e| hotkeys::letter_key(e).is_some()).cloned().collect();
    let panel_events = if on_sub_panel { keys.as_slice() } else { events };
    let kept = command_panel(panel_events, dressing, world, (camera, selection, session), kept);
    let kept = with_released(kept, released);
    let player = selection.player;
    selection.handle_all(&kept, world, camera, display::frame());
    report_statistics(world, selection);
    if let Some((x, y)) = selection.jump.take() {
        camera.target = (x, y, camera.target.2);
    }
    assert_eq!(selection.player, player, "input never changes whose units these are");
    assert!(
        camera.target.0.is_finite() && camera.target.1.is_finite(),
        "the camera stays on numbers"
    );
}

/// The frame's report of the person's clicks and selections (`FUN_00547365`, from the game's
/// frame `FUN_00546c63`): every 2.5 to 5 s of wall time when either changed, as `0xa6`.
fn report_statistics(world: &mut game::world::World<'_>, selection: &mut select::Selection) {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let seed = seed.map_or(0, |d| u64::try_from(d.as_millis() % 1_000_000).unwrap_or(0));
    let due = selection.statistics.due(Instant::now(), seed);
    if let Some((clicks, selections)) = due {
        selection.command(world, game::command::Action::ReportStatistics { clicks, selections });
    }
    assert!(seed < 1_000_000, "a reading of the clock");
}

/// A right press on the minimap at map point `order`, if any, orders the selection there
/// (`crate::minimap_mouse`, `Selection::order_to`).
fn minimap_order(
    order: Option<(f32, f32)>,
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
) {
    let Some(at) = order else { return };
    let (orders, player) = (selection.orders, selection.player);
    selection.order_to(world, at);
    assert!(selection.orders >= orders || orders == u32::MAX, "orders only add up");
    assert_eq!(selection.player, player, "the person's own orders");
}

/// Gives the person's chat lines to the world as chat commands (`game::command::Action::Chat`;
/// a game over the network sends them itself),
/// each cut to the longest line the game carries at a character's edge. With cheat codes
/// allowed, a line naming one first sends the cheat (`EEUIECESendMessage::ProcessEvent`
/// 005c28d6, `game::cheats::parse_chat`), its phrases read from the language library `strings`;
/// a `goto` or `find` line centres the camera instead (`World::chat_camera_point`), and is
/// said all the same.
fn speak(
    world: &mut game::world::World<'_>,
    (camera, selection): (&mut view::scene::Camera, &mut select::Selection),
    session: &mut session::Session,
    strings: Option<&[u8]>,
) {
    // The person's player, which the cheats that act on one peer alone read.
    world.set_local_player((!selection.watching).then_some(selection.player));
    let cheats = world.options().cheats_allowed != 0 && !session.spoken.is_empty();
    let mut codes = game::cheats::CheatCodes::EMPTY;
    if cheats {
        for (string, code, refused) in game::cheats::PHRASES {
            let phrase = message_box::string(strings, string);
            let _ = codes.add(phrase.as_bytes(), code, refused);
        }
    }
    for line in std::mem::take(&mut session.spoken) {
        let mut end = line.len().min(game::chat::LINE_BYTES_MAX);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let Some(line) = game::chat::Line::new(&line.as_bytes()[..end]) else { continue };
        if cheats {
            let networked = session.network.is_some();
            let parsed = game::cheats::parse_chat(line.bytes(), &codes, networked);
            if let game::cheats::Parsed::Cheat { code, argument } = parsed {
                selection.command(world, game::command::Action::Cheat { code, argument });
            }
            // The camera's commands move this peer's camera alone; the settling recentres it
            // over the ground, as `CenterOn` (0051ec85) does.
            if let Some((x, y)) = world.chat_camera_point(parsed) {
                camera.target = (x, y, camera.target.2);
            }
        }
        // Over the network the line goes out once, as the chat message the host's tick brings
        // back to every peer (`won::playing::Playing::step`, from `Session::outgoing`), which
        // fills the buffer there.
        if session.network.is_none() {
            selection.command(world, game::command::Action::Chat { line });
        }
    }
    assert!(session.spoken.is_empty(), "every line given");
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "a point on numbers");
}

/// Code 23's phrase list on this peer's chat log, once for each time the world ran it since
/// the last frame (`FUN_0051facd`): six game messages, each the title string followed by its
/// five phrases joined by five spaces, posted as `AddChatLogEntry_00661f79` posts them.
fn list_cheats(
    world: &mut game::world::World<'_>,
    session: &mut session::Session,
    strings: Option<&[u8]>,
) {
    let times = world.take_cheats_listed();
    if times == 0 {
        return;
    }
    let lines = cheat_list_lines(strings);
    for _ in 0..times.min(8) {
        for line in &lines {
            if !line.trim().is_empty() {
                session.announce(line.clone());
            }
        }
    }
    assert_eq!(world.take_cheats_listed(), 0, "every listing taken");
    assert_eq!(lines.len(), game::cheats::LIST_LINES.len(), "six lines");
}

/// The six lines of [`list_cheats`] from the language library `strings`: a string of 0 is
/// empty (`FUN_0051facd` assigns the fifth slot `""` on the last two).
fn cheat_list_lines(strings: Option<&[u8]>) -> Vec<String> {
    let separator = String::from_utf8_lossy(game::cheats::LIST_SEPARATOR).into_owned();
    let title = message_box::string(strings, game::cheats::LIST_TITLE);
    let lines: Vec<String> = game::cheats::LIST_LINES
        .iter()
        .map(|phrases| {
            let words: Vec<String> = phrases
                .iter()
                .map(|&id| if id == 0 { String::new() } else { message_box::string(strings, id) })
                .collect();
            format!("{title}{}", words.join(&separator))
        })
        .collect();
    assert_eq!(lines.len(), 6, "six lines");
    assert!(lines.iter().all(|l| l.starts_with(&title)), "each after the title");
    lines
}

/// Sends the flare being aimed (`Session::flaring`): to the minimap point `on_minimap` the
/// minimap gave (nothing for one on no tile of the map), else to the tile under the first press of either button on the world
/// (`SendFlareAtPoint_00658ee3`, the UI mode 0x12's mouse handler: either button just pressed,
/// the tile through `FUN_0066322b`), as `EEMSendFlare` (0x9c); the aim then ends
/// (`FUN_0064fc01(0)`). The press that sends it is the flare's, not the selection's.
fn flare_aim(
    (mut kept, on_minimap): (Vec<Event>, Option<(f32, f32)>),
    world: &mut game::world::World<'_>,
    (camera, selection, session): (
        &view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
) -> Vec<Event> {
    if !session.flaring {
        return kept;
    }
    let mut tile = on_minimap.and_then(|point| minimap_mouse::flare_tile(world.map(), point));
    if tile.is_none() {
        let press = kept.iter().position(|e| matches!(e, Event::MouseDown { .. }));
        if let Some(at) = press {
            let Event::MouseDown { x, y, .. } = kept[at] else { unreachable!("a press") };
            tile = select::ground_under(world.map(), camera, (display::frame(), (x, y)), true);
            let button = kept.remove(at);
            session.aiming.take_press(&button);
        }
    }
    if let Some(tile) = tile {
        selection.command(world, game::command::Action::Flare { tile });
        session.flaring = false;
    }
    assert!(tile.is_none() || !session.flaring, "a flare sent ends the aim");
    assert!(tile.is_none_or(|(x, y)| u32::from(x.max(y)) < world.map().side()), "on the map");
    kept
}

/// Gives the person the flares the world applied since the last frame that reach them
/// (`game::flares`: the sender and its allies), each an event at the tile's centre for Space
/// (`MinimapFlare_0055eda6` with kind 3); the minimap's flash is its announcement's.
fn show_flares(world: &game::world::World<'_>, player: u8, session: &mut session::Session) {
    let (seen, now) = (session.flares_seen, world.tick());
    let mut shown = 0u32;
    for flare in world.flares().filter(|f| f.tick >= seen && f.tick < now) {
        if flare.recipients >> player & 1 == 1 {
            let (x, y) = (f32::from(flare.tile.0) + 0.5, f32::from(flare.tile.1) + 0.5);
            session.presentation.flare((x, y));
            shown += 1;
        }
    }
    session.flares_seen = now;
    assert!(shown as usize <= game::flares::FLARES_MAX, "the flares kept at most");
    assert!(session.flares_seen == now, "seen up to now");
}

/// Keeps the camera on the unit the period follows (`crate::camera_keys`).
fn follow_unit(
    world: &game::world::World<'_>,
    (camera, selection, session): (
        &mut view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
) {
    let player = selection.player;
    let seen = |u: &game::units::Unit| select::in_sight(world, player, u);
    let pace = camera_keys::Pace {
        seen: &seen,
        points: &session.presentation.focus_points,
        game_speed: world.speed(),
    };
    camera_keys::keep(&mut session.follow, world, (player, pace), camera);
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "on numbers");
    assert!(session.follow.is_none_or(|f| world.unit(f.unit).is_some()), "a unit followed");
}

/// The command panel's frame (`EEUIFMGMainGroup::Update` 00651709, `crate::command_squares`):
/// its squares rebuilt when the panel unit changes or the panel was marked changed, else
/// re-dithered (the sub-panels close on a change of unit by `Hud::follow_panel_unit`).
fn squares_frame(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    selection: &select::Selection,
    session: &mut session::Session,
) {
    let Some(buttons) = dressing.buttons.as_ref() else { return };
    let unit = selection.panel_unit(world);
    let held = (selection.player, unit, selection.selected.as_slice());
    let moded = (session.aim, session.flaring);
    let rebuilt = session.squares.update(world, held, moded, buttons);
    assert!(!rebuilt || session.squares.unit() == unit, "rebuilt for the panel unit");
    assert!(unit.is_some() || session.squares.entries().is_empty(), "no unit, no squares");
}

/// The command squares holding a button for the selection's panel unit, a bit per slot, as
/// `draw_panel` draws them: none while the statistics show in their place or without a panel
/// unit of the person's own.
fn squares_shown(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    selection: &select::Selection,
    session: &session::Session,
) -> u128 {
    let unit = selection.panel_unit(world).filter(|_| !session.statistics);
    if unit.is_none() || dressing.buttons.is_none() {
        return 0;
    }
    let entries = session.squares.entries();
    let slots = entries.iter().filter(|e| e.slot < 96).fold(0u128, |m, e| m | 1u128 << e.slot);
    assert!(slots.count_ones() as usize <= entries.len(), "a square per entry at most");
    assert!(slots >> 96 == 0, "the 96 squares");
    slots
}

/// Splits off a frame's left release that ends a drag begun on the world. The original's lasso
/// captures the mouse when the button goes down on the world (`FUN_00643852`:
/// `UIControl::CaptureMouse`, the cursor clipped to the screen) and selects on the release
/// wherever it is (`EEUICSelectUnits::MouseLButtonUp` 0064366c), so a release over a panel
/// presses no button there. `held` is whether the world holds the button from an earlier frame;
/// a press the interface takes (`covers`) or the command panel's aim takes starts no drag.
/// Returns the events for the interface, without that release, and the release itself with
/// whether its drag began in an earlier frame.
fn drag_release(
    events: &[Event],
    held: bool,
    aim: Option<panel::Aim>,
    covers: impl Fn((i32, i32)) -> bool,
) -> (Vec<Event>, Option<(bool, Event)>) {
    let mut down = held;
    let mut pressed_here = false;
    let mut released = None;
    let mut rest = Vec::with_capacity(events.len());
    for event in events {
        match *event {
            Event::MouseDown { button: platform::Button::Left, x, y } if released.is_none() => {
                down = aim.is_none() && !covers((x, y));
                pressed_here = true;
            }
            Event::MouseUp { button: platform::Button::Left, .. } if down && released.is_none() => {
                down = false;
                released = Some((!pressed_here, *event));
                continue;
            }
            _ => {}
        }
        rest.push(*event);
    }
    assert!(rest.len() + usize::from(released.is_some()) == events.len(), "split, not lost");
    assert!(released.is_none_or(|(earlier, _)| !earlier || held), "an earlier drag was held");
    (rest, released)
}

/// The world's events with the captured release (`drag_release`) put back where it came: it
/// ends the drag, so before every press on the world after the drag's own (all of the frame's
/// presses when the drag began in an earlier frame, all but the first otherwise).
fn with_released(mut kept: Vec<Event>, released: Option<(bool, Event)>) -> Vec<Event> {
    let Some((earlier, release)) = released else { return kept };
    let press = |e: &Event| matches!(e, Event::MouseDown { button: platform::Button::Left, .. });
    let skip = usize::from(!earlier);
    let at =
        kept.iter().enumerate().filter(|(_, e)| press(e)).nth(skip).map_or(kept.len(), |(i, _)| i);
    let before = kept.len();
    kept.insert(at, release);
    assert_eq!(kept.len(), before + 1, "the release put back");
    assert!(matches!(kept[at], Event::MouseUp { button: platform::Button::Left, .. }));
    kept
}

/// Acts on the in-game form's hot keys (`crate::hotkeys`, `notes/interface.md` 9) and the
/// panel's button `pressed`, with no form open: the unit-selection keys pick the next unit and centre the camera on it (with Shift,
/// add it and leave the camera), the keypad's + and − change the speed, Return opens the chat
/// form and F10 the options, Alt with a letter sets the selection's stance, and Alt with a
/// digit centres the camera on the group the digit selected.
fn hot_keys(
    (hot, pressed, strings): (&[hotkeys::Hotkey], Option<i32>, Option<&[u8]>),
    world: &mut game::world::World<'_>,
    (camera, selection, session): (
        &mut view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
) {
    use hotkeys::Hotkey;
    // The panel's Idle Citizen button (event 138, made at 0065b051) is Tab's handler, which
    // reads Shift as it runs.
    let button = (pressed == Some(hud::IDLE_CITIZEN))
        .then_some(Hotkey::IdleCitizen { add: session.held.shift });
    for key in button.into_iter().chain(hot.iter().copied()) {
        let seen: &game::world::World<'_> = world;
        let centre = match key {
            Hotkey::IdleCitizen { add } => {
                selection.cycle(seen, |u| select::Selection::idle_citizen(seen, u), add)
            }
            Hotkey::IdleMilitary { add } => {
                selection.cycle(seen, |u| select::Selection::idle_military(seen, u), add)
            }
            Hotkey::Cycle { objects, add } => {
                selection.cycle(seen, |u| objects.contains(&i32::from(u.class)), add)
            }
            // A watcher's seek ran already ([`watch_seek`]).
            Hotkey::Seek { .. } => continue,
            Hotkey::Speed { faster } => {
                // A watcher's pace changed already ([`watch_pace`]); the game's speed stays.
                if session.tape.plays() {
                    continue;
                }
                // Sent to every peer as `EEMGameSpeed` (0x5f), even at either end of the range.
                // The lobby's lock (`DAT_00918812`) sends nothing (`EEUIEMGChangeGameSpeed`
                // 0064a2a3).
                let Some(speeds) = session.speeds else { continue };
                let speed = speeds.keypad_speed(world.speed(), faster).to_bits();
                selection.command(world, game::command::Action::GameSpeed { speed });
                None
            }
            Hotkey::Chat => {
                session.open = Some(hud::CHAT_FORM);
                None
            }
            Hotkey::Options => {
                session.open = Some(hud::OPTIONS_FORM);
                None
            }
            Hotkey::Stance(stance) => {
                use game::command::Action;
                each_selected(world, selection, |unit| Action::SetBehavior { unit, stance });
                None
            }
            // The selection takes it with the digits (`Selection::group`), group and camera.
            Hotkey::CentreGroup(_) => None,
            // The tile's centre (`EEAPlayerEvent::Execute` adds 0.5 to each coordinate).
            #[allow(clippy::cast_precision_loss, reason = "tiles")]
            Hotkey::NextEvent => {
                session.presentation.events.next().map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
            }
            Hotkey::Follow => {
                session.follow = camera_keys::follow(selection).map(camera_keys::start);
                None
            }
            Hotkey::ChatLog => {
                chat_history::open(session);
                None
            }
            // The person's pause, as the options form's Pause Game sets it; over the network
            // the host's server pauses everyone (`crate::network_pause`).
            Hotkey::Pause => {
                network_pause::toggle(session);
                None
            }
            Hotkey::Clock => {
                session.clock_mode = session.clock_mode.next();
                None
            }
            // Not while a replay plays, nor with more than one person in the game
            // (`DAT_0091984c + 0x2e`, 0064a0b9; `EEMStartLoading::Execute` 004bee57 sets it).
            Hotkey::AttackPlayers { defend } => {
                let people = briefing::multiplayer(session);
                if hotkeys::attack_key_sends(session.tape.plays(), people) {
                    selection.command(world, game::command::Action::AttackPlayers { defend });
                }
                None
            }
            Hotkey::Flare => {
                session.aim = None;
                session.flaring = true;
                None
            }
            Hotkey::Aircraft { .. } | Hotkey::SaveOrLoad(_) => None, // their own functions
            Hotkey::Editor => {
                leave_for_editor(session);
                None
            }
            Hotkey::Delete { all } => {
                delete_pressed(all, world, selection);
                None
            }
            Hotkey::SeeThrough => {
                let (mode, line) = see_through::next(session.see_through);
                (session.see_through, selection.see_through) = (mode, mode);
                announce_line(session, strings, line);
                None
            }
            Hotkey::ZoomMode => {
                let (mode, line) = camera.zoom_mode.next();
                camera.set_zoom_mode(mode);
                kept_options::zoom_chosen(session, mode);
                announce_line(session, strings, line);
                None
            }
        };
        if let Some((x, y)) = centre {
            camera.target = (x, y, camera.target.2);
        }
    }
    assert!(hot.len() < 1 << 12, "a frame's keys");
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "on numbers");
    assert!(selection.selected.len() <= select::SELECTED_MAX, "a bounded selection");
}

/// Line `line` of `Language.dll` on the chat log, as the hot keys that change a mode announce
/// it (`EEUserInterface::AddChatLogEntry_00661f79`); nothing when the line is missing.
fn announce_line(session: &mut session::Session, strings: Option<&[u8]>, line: u32) {
    let mut text = [0u16; 64];
    let length = strings.and_then(|dll| db::strings::string(dll, line, &mut text).ok());
    if let Some(length) = length.filter(|n| *n > 0) {
        assert!(length <= text.len(), "within the buffer");
        session.announce(String::from_utf16_lossy(&text[..length]));
    }
}

/// B, A, F and D (`crate::aircraft_keys`): unless the command panel shows a button for the
/// bare letter, the person's airplane of the key's kind nearest the ground under the mouse is
/// selected, or with Shift added; with none, the sound of none.
fn airplane_keys(
    hot: &[hotkeys::Hotkey],
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    (camera, selection, session): (
        &view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
) {
    let asked = hot.iter().filter_map(|h| match *h {
        hotkeys::Hotkey::Aircraft { kind, add } => Some((kind, add)),
        _ => None,
    });
    let letters =
        [false, true].map(|shifted| panel_letters(dressing, world, (selection, session), shifted));
    let fired = |(kind, add): &(u8, bool)| aircraft_keys::fires(*kind, letters[usize::from(*add)]);
    for (kind, add) in asked.filter(fired) {
        // The ground under the mouse as `FUN_0051237d` finds it along the cursor's ray, the
        // tile's centre only when that finds nothing (`FUN_00511f4d` + 0.5): `select::pick_point`.
        let under = select::pick_point(world.map(), camera, display::frame(), selection.pointer());
        let point = under.map_or((camera.target.0, camera.target.1), |(x, y, _)| (x, y));
        let mine = (selection.player, selection.selected.as_slice());
        match aircraft_keys::nearest(world, mine, point, (kind, add)) {
            Some(id) => selection.take_airplane(world, id, add),
            None => {
                if let Some(entry) = dressing.sounds.entry(game_sounds::NO_AIRPLANE) {
                    session.presentation.play(&entry.name);
                }
            }
        }
    }
    assert!(letters.iter().all(|l| l >> 26 == 0), "the 26 letters");
    assert!(letters[1] & !letters[0] == 0, "Shift binds only what is bound bare");
    assert!(selection.selected.len() <= select::SELECTED_MAX, "a bounded selection");
}

/// The form's own hot keys `hot` that fire this frame: none when a letter typed in `events`
/// fires one of the command panel's squares (as `command_panel` takes it: bare, any square's;
/// with Shift, a tech's). The squares' keys are the form's hot key group 2, its own keys groups
/// 0 and 1 (`EEUIFMainGame`'s constructor 0064c8b0 binds H in group 0), and
/// `UIForm::UpdateKeyboard` (lle:1007280c) walks the groups from the last, skipping a group
/// under one that fired.
fn form_keys(
    hot: Vec<hotkeys::Hotkey>,
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    (selection, session): (&select::Selection, &session::Session),
) -> Vec<hotkeys::Hotkey> {
    let letters = panel_letters(dressing, world, (selection, session), session.held.shift);
    // With Control or Alt no square's key fires (`UIHotKey::FireEvents` compares the modifiers).
    let letters = if session.held.control || session.held.alt { 0 } else { letters };
    if typed_bound(events, letters) { Vec::new() } else { hot }
}

/// Whether a letter's key pressed in `events` is one of `letters` (bit 0 `a` to bit 25 `z`).
fn typed_bound(events: &[Event], letters: u32) -> bool {
    let fired = events
        .iter()
        .filter_map(hotkeys::letter)
        .any(|c| letters >> (u32::from(c) - u32::from('a')) & 1 != 0);
    assert!(letters >> 26 == 0, "the 26 letters");
    assert!(!fired || letters != 0, "a square answers the letter");
    fired
}

/// The letters the command panel's buttons for the selection's panel unit answer to, a bit
/// each from `a` (`command_panel` takes them as the panel draws its entries): bare, every
/// square's; with Shift, only the techs', which the rebuild binds with Shift too (modifier
/// 0xe1, `RebuildCommandButtons_00651a19`).
fn panel_letters(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    (selection, session): (&select::Selection, &session::Session),
    shifted: bool,
) -> u32 {
    if selection.panel_unit(world).is_none() || dressing.buttons.is_none() {
        return 0;
    }
    let entries = session.squares.entries();
    let answering = entries.iter().filter(|e| !shifted || matches!(e.what, panel::What::Tech(_)));
    let keys = answering.filter_map(|e| e.key).filter(char::is_ascii_lowercase);
    let letters = keys.fold(0u32, |m, k| m | 1 << (u32::from(k) - u32::from('a')));
    assert!(letters >> 26 == 0, "the 26 letters");
    assert!(letters.count_ones() as usize <= entries.len(), "a letter an entry at most");
    letters
}

/// Shows the statistics group when its event is raised (`hud::STATISTICS`), and puts the
/// command panel back when the world is pressed with units selected. A left press there also
/// lets go of the unit the camera follows (`NormalModeMouse_00659656`:
/// `EECameraControl::ReleaseCenterUnit` and `ReleaseAttachedUnit`); a right press does not.
fn statistics_shown(
    kept: &[Event],
    pressed: Option<i32>,
    selection: &select::Selection,
    session: &mut session::Session,
) {
    let pressed_world = kept.iter().any(|e| matches!(e, Event::MouseDown { .. }));
    if pressed_world && !selection.selected.is_empty() {
        session.statistics = false;
    }
    let left = |e: &Event| matches!(e, Event::MouseDown { button: platform::Button::Left, .. });
    if kept.iter().any(left) {
        session.follow = None;
    }
    if pressed == Some(hud::STATISTICS) {
        session.statistics = true;
    }
    assert!(pressed.is_none_or(|e| e >= 0), "an event id");
    assert!(
        !session.statistics
            || pressed == Some(hud::STATISTICS)
            || !pressed_world
            || selection.selected.is_empty()
    );
}

/// The clicks on the selected-units icon bar and the saved-group buttons (`crate::icon_bar`;
/// `notes/interface.md` 7.1 and 7.2), each with its sound: `dbsounds` 0x207 for a choice, 0x208
/// for a unit picked with Shift or a group button's right click. On a holder's passengers a
/// click lets one out of a transport or scrambles an airplane from its airport
/// (`icon_bar::cargo_click`), with 0x207 when an order goes.
/// The unloads the person asked from the icon bar that the world has now carried out: a holder
/// that kept its passenger raises the person's alert (`crate::icon_bar::REFUSED`): the alert's
/// sound, unless the last one still plays, and the holder's string on the chat log.
fn refusals(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    aim_refusals(dressing, (session, speaker));
    let watched = std::mem::take(&mut session.unloading);
    let count = watched.len();
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    for unloading in watched {
        match unloading.outcome(world) {
            icon_bar::Outcome::Waiting => session.unloading.push(unloading),
            icon_bar::Outcome::Done => {}
            icon_bar::Outcome::Refused(text) => {
                announce_alert(
                    dressing,
                    text.map(|id| message_box::string(strings, id)),
                    (session, speaker),
                );
            }
        }
    }
    // A bound, as the person cannot have more than a few unloads under way at once.
    session.unloading.truncate(UNLOADING_MAX);
    assert!(session.unloading.len() <= count, "watches end, none begin here");
    assert!(session.unloading.len() <= UNLOADING_MAX, "a bounded list");
}

/// The refusals the person's aimed clicks met (`crate::aim_mouse`): each an event Space visits,
/// announced unless one as near still lasts.
fn aim_refusals(
    dressing: &hud::Dressing<'_>,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    for refusal in std::mem::take(&mut session.aiming.refusals) {
        let (x, y) = (f32::from(refusal.tile.0), f32::from(refusal.tile.1));
        session.presentation.flare((x, y));
        let now = session.now_ms();
        if session.aiming.announces(refusal, now) {
            let line = message_box::string(strings, refusal.string);
            announce_alert(dressing, Some(line), (session, speaker));
        }
    }
    assert!(session.aiming.refusals.is_empty(), "each told once");
}

/// Unloads watched at once.
const UNLOADING_MAX: usize = 64;

/// The alerts the world raised for the person since the last frame (`game::alerts`): each
/// plays the alert's sound and puts its string on the chat log, as `EEPPlayerEventList::
/// Announce` (0055f14c) does.
fn world_alerts(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let alerts = world.alerts();
    let seen = session.alerts_seen;
    session.alerts_seen = alerts.raised();
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    for alert in alerts.since(seen).filter(|a| a.player == person) {
        let line = message_box::string(strings, u32::from(alert.string));
        announce_alert(dressing, Some(line), (session, speaker));
    }
    assert!(session.alerts_seen >= seen.min(alerts.raised()), "the count only grows");
    assert_eq!(session.alerts_seen, alerts.raised(), "every alert seen");
}

/// The computer players' lines for the person since the last frame (`game::computer::chat`):
/// each speaker's interaction manager picks the words by the game time it was asked at, and a
/// string with words goes on the chat log under the speaker for the asked time and cools the
/// message down (`FUN_00484eb3`, `FUN_00484fd8`).
fn computer_lines(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    session: &mut session::Session,
) {
    let (lines, said) = world.alerts().computer_lines_since(session.computer_lines_seen);
    let lines: Vec<game::alerts::ComputerLine> = lines.copied().collect();
    session.computer_lines_seen = said;
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let everyone = game::computer::chat::EVERYONE;
    for line in lines.iter().filter(|l| l.viewer == person || l.viewer == everyone) {
        let interaction = &mut session.interactions[usize::from(line.speaker)];
        let Some(string) = interaction.line(line.message, line.at_ms) else { continue };
        let text = message_box::string(strings, string);
        if text.trim().is_empty() {
            continue;
        }
        interaction.said(line.message, line.at_ms);
        session.hear_computer(line.speaker, &text, u64::from(line.duration_ms));
    }
    assert_eq!(session.computer_lines_seen, said, "every line seen");
}

/// The chat lines the executing diplomacy messages post, in the sender's name and colour:
/// `EEMPayTribute::Execute` (004ba6be) tells the two players "You tribute NAME 100 Food " or
/// "NAME tributes you 100 Food " (a line a message, each resource's amount and word in the
/// order food, wood, stone, gold, iron), and `EEMSetDiplomaticStance::Execute` (004bddcc) tells
/// everyone "NAME changes diplomatic stance to Hostile" (or Friendly), each for a chat line's
/// time. A player's result (`SetGameResult_0055bcea`, 0x7c47 or 0x7c46) and its resignation
/// (`EEMResign::Execute` 004bb906, 0x7c40) are lines under "--GAME--", white and for twice the
/// time, on every screen but the player's. The port's tribute is one command a resource, so the amounts of one sender, receiver
/// and tick make one line.
fn diplomacy_lines(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    session: &mut session::Session,
) {
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let (lines, raised) = world.alerts().diplomacy_lines_since(session.diplomacy_seen);
    let lines: Vec<game::alerts::DiplomacyLine> = lines.copied().collect();
    session.diplomacy_seen = raised;
    let name = |session: &session::Session, slot: u8| {
        session.labels.get(&slot).map_or_else(|| format!("Player {slot}"), |l| l.0.clone())
    };
    let text = |id: u32| message_box::string(strings, id);
    let mut next = 0;
    while next < lines.len() {
        let first = lines[next];
        let mut amounts = [0u32; 5];
        let mut taken = 0;
        if first.kind == game::alerts::DiplomacyKind::Tribute {
            let same = |l: &&game::alerts::DiplomacyLine| {
                (l.kind, l.tick, l.from, l.to) == (first.kind, first.tick, first.from, first.to)
            };
            for line in lines[next..].iter().take_while(same) {
                if let Some(slot) = usize::from(line.resource).checked_sub(2).filter(|s| *s < 5) {
                    amounts[slot] = amounts[slot].wrapping_add(line.amount);
                }
                taken += 1;
            }
        }
        next += taken.max(1);
        let from = name(session, first.from);
        let words = match first.kind {
            game::alerts::DiplomacyKind::Stance => {
                let stance = text(if first.amount != 0 { 0x734a } else { 0x7349 });
                format!("{from} {} {stance}", text(0x7b71))
            }
            game::alerts::DiplomacyKind::Tribute if first.from == person => {
                format!(
                    "{} {} {}",
                    text(0x7b72),
                    name(session, first.to),
                    tribute_amounts(&amounts, strings)
                )
            }
            game::alerts::DiplomacyKind::Tribute if first.to == person => {
                format!("{from} {} {}", text(0x7b70), tribute_amounts(&amounts, strings))
            }
            game::alerts::DiplomacyKind::Result | game::alerts::DiplomacyKind::Resigned => {
                if first.from != person {
                    let id = match (first.kind, first.amount) {
                        (game::alerts::DiplomacyKind::Resigned, _) => 0x7c40,
                        (_, 1) => game::victory::VICTORY_TEXT,
                        _ => game::victory::DEFEAT_TEXT,
                    };
                    let line = fill_strings(&text(id), &[&from]);
                    if !line.trim().is_empty() {
                        session.tell_dropped(line);
                    }
                }
                continue;
            }
            game::alerts::DiplomacyKind::Tribute => continue,
        };
        session.hear(first.from, "", &words);
    }
    assert_eq!(session.diplomacy_seen, raised, "every line seen");
}

/// The Wonders begun since the last frame (`EEUGBuildRepair::virtual_29` 0060d7a5): everyone
/// but the owner reads string 0x770e ("%s has started constructing the %s wonder.", filled with
/// the owner's name, `player+0x28`, then the class's, `class+0x560`) on the chat log as a game
/// message (`AddChatLogEntry_00661f79`), and everyone, the owner too (the sound follows the
/// line's `if`, not inside it), hears sound 0x3be when it is loaded (`FUN_00405a58`).
fn wonder_lines(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let (lines, begun) = world.alerts().wonder_lines_since(session.wonders_seen);
    let lines: Vec<game::alerts::WonderLine> = lines.copied().collect();
    session.wonders_seen = begun;
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let class_names = dressing.panels.as_ref().map_or(&[][..], |p| p.help_names().1);
    for line in &lines {
        if line.owner != person {
            let owner = session
                .labels
                .get(&line.owner)
                .map_or_else(|| format!("Player {}", line.owner), |l| l.0.clone());
            let class = class_names
                .get(usize::from(line.class))
                .and_then(|id| u32::try_from(*id).ok())
                .map(|id| message_box::string(strings, id))
                .unwrap_or_default();
            let format = message_box::string(strings, u32::from(game::alerts::WONDER_BEGUN));
            let text = fill_strings(&format, &[&owner, &class]);
            if !format.trim().is_empty() {
                session.announce(text);
            }
        }
        if let Some(entry) = dressing.sounds.entry(game::alerts::WONDER_BEGUN_SOUND) {
            speaker.play(&entry.name);
        }
    }
    assert_eq!(session.wonders_seen, begun, "every Wonder seen");
}

/// The civilization timer's messages run since the last frame (`EEMCivTimerExpired::Execute`
/// 004b4f9c): for a person still in, a warning plays sound 0x3a8 when it is loaded and puts
/// string 0x7c43 on the chat log; the end puts string 0x7c44 there and opens the Civilization
/// Builder's form for the choice not made (004b50b0, `crate::civ_in_game::open`). Neither says
/// anything once the person has opened it (`+0xb46`) or is out.
fn civilization_timer_lines(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let timer = world.civilization_timer();
    let seen = std::mem::replace(&mut session.civ.timer_seen, timer.run_count());
    let expiries: Vec<game::civilization_timer::Expiry> =
        timer.expiries_since(seen).copied().collect();
    let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
    let done = session.person_out || session.civ.closed();
    let heard = if done { &[][..] } else { &expiries[..] };
    for expiry in heard {
        let string = if expiry.warning {
            game::civilization_timer::WARNING_STRING
        } else {
            game::civilization_timer::END_STRING
        };
        let text = message_box::string(strings, u32::from(string));
        if !text.trim().is_empty() {
            session.announce(text);
        }
        if expiry.warning
            && let Some(entry) = dressing.sounds.entry(game::civilization_timer::WARNING_SOUND)
        {
            speaker.play(&entry.name);
        }
        if !expiry.warning {
            civ_in_game::open(&game_folder(), world, (person, session));
        }
    }
    assert_eq!(session.civ.timer_seen, timer.run_count(), "every message seen");
}

/// A format string with each `%s` replaced by the next of `words`, as the original's `sprintf`
/// fills the game's strings; a `%s` past the words stays empty.
fn fill_strings(format: &str, words: &[&str]) -> String {
    let mut text = String::new();
    let mut next = words.iter();
    let mut rest = format;
    while let Some(at) = rest.find("%s") {
        text += &rest[..at];
        text += next.next().copied().unwrap_or("");
        rest = &rest[at + 2..];
    }
    text += rest;
    assert!(!text.contains("%s"), "every %s filled");
    text
}

/// A tribute's amounts as the message's line gives them: "100 Food 50 Gold " for each amount
/// not 0 in the order food, wood, stone, gold, iron (strings 0x75a4 to 0x75a8).
fn tribute_amounts(amounts: &[u32; 5], strings: Option<&[u8]>) -> String {
    let mut line = String::new();
    for (n, amount) in (0u32..).zip(amounts) {
        if *amount != 0 {
            line += &format!("{amount} {} ", message_box::string(strings, 0x75a4 + n));
        }
    }
    assert!(amounts.iter().all(|a| *a == 0) || !line.is_empty(), "an amount is told");
    line
}

/// The attacks and flares the world announced for the person since the last frame
/// (`game::noises`): each plays its sound unless the last announcement's still plays
/// (`EEPPlayerEventList::Announce` 0055f14c: 0x18d for an attack, 8 for a flare) and flashes the
/// minimap at its point.
fn world_announcements(
    dressing: &hud::Dressing<'_>,
    world: &game::world::World<'_>,
    person: u8,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let noises = world.noises();
    let seen = std::mem::replace(&mut session.noises_seen, noises.made());
    let announced = |n: &&game::noises::Noise| {
        n.hearing == game::noises::Hearing::Announced && n.player == person
    };
    for noise in noises.since(seen).filter(announced) {
        announce_sound(dressing, noise.record, (session, speaker));
        // And the minimap flashes at the event's point, sound or not (`FlashMiniMapAt_0055f255`).
        let length_ms = if noise.record == game::noises::FLARE {
            presentation::FLASH_FLARE_MS
        } else {
            presentation::FLASH_ATTACK_MS
        };
        session.presentation.flash_at(noise.at(), length_ms);
    }
    assert_eq!(session.noises_seen, noises.made(), "every noise heard");
}

/// The announcement voice's sound `record`, unless the last announcement's still plays: one
/// voice is shared by every kind (`EEPPlayerEventList` `+0x20`).
fn announce_sound(
    dressing: &hud::Dressing<'_>,
    record: u16,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let sounding = session.alert_voice.is_some_and(|v| speaker.sounding(v));
    if let Some(entry) = dressing.sounds.entry(record)
        && !sounding
    {
        let cue = sound::Cue::plain(sound::FULL);
        session.alert_voice = speaker.start(&entry.name, cue);
    }
}

/// An alert for the person: sound 0x86 unless the last alert's still plays, and `line` on the
/// chat log when it says something.
fn announce_alert(
    dressing: &hud::Dressing<'_>,
    line: Option<String>,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    announce_sound(dressing, icon_bar::REFUSAL_SOUND, (session, speaker));
    let line = line.unwrap_or_default();
    if !line.trim().is_empty() {
        session.announce(line);
    }
}

/// A left press on the status box's portrait (`EEUICPortrait::MouseLButtonDown` 00642657):
/// with the panel unit alive and on the map, its item in production (`+0x25c`) and the first
/// level queued for its class (`FUN_00642e3d`, the player's upgrade map; 0x10 for none) choose:
/// a queued level alone is taken back (`EEMRemoveImprovement`, 0x8b); an item alone is
/// cancelled (`EEMRemoveTechnology`, 0x53, with its current flag; the class's slot 18 must
/// allow it, as the buildings' and carriers' do); with both, a press on the production tint's
/// half (`GetBounds_006422bb` halves the portrait when both the tint `+0xc0` and the upgrade's
/// bar `+0xc1` show; the tint's is the upper **[likely]**) cancels the item, and one elsewhere
/// takes the level back while the upgrade's bar shows. Each plays `dbsounds` 0x207.
fn portrait_click(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (selection, speaker): (&mut select::Selection, &mut speaker::Speaker<'_>),
) {
    use game::command::Action;
    let Some(panels) = dressing.panels.as_ref() else { return };
    let Some(down) = panels.portrait_pressed(events, display::frame()) else { return };
    let Some(id) = selection.panel_unit(world) else { return };
    let Some(unit) = world.unit(id).copied() else { return };
    if !unit.alive || unit.hit_points < 1 || unit.held {
        return;
    }
    let producing = unit.production_milliseconds > 0 && unit.queue_length > 0;
    let kind = world.kind(unit.owner, unit.class);
    let stat = (kind.upgrade_queued > 0).then(|| kind.upgrade_queue[0]);
    // The tint and the upgrade's bar show for the person's own unit (`SetUnit` 006428d7).
    let own = unit.owner == selection.player;
    let action = match (producing, stat) {
        (false, None) => return,
        (false, Some(stat)) => Action::Unimprove { unit: id, stat },
        (true, None) => Action::CancelProduction { building: id },
        (true, Some(_)) if own && down < 0.5 => Action::CancelProduction { building: id },
        (true, Some(stat)) if own => Action::Unimprove { unit: id, stat },
        (true, Some(_)) => return,
    };
    selection.command(world, action);
    if let Some(entry) = dressing.sounds.entry(game_sounds::CHOSEN) {
        speaker.play(&entry.name);
    }
    assert!((0.0..=1.0).contains(&down), "a press on the portrait");
    assert!(producing || stat.is_some(), "something to cancel");
}

fn bar_and_groups(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (selection, session, speaker): (
        &mut select::Selection,
        &mut session::Session,
        &mut speaker::Speaker<'_>,
    ),
) {
    let Some(panels) = dressing.panels.as_ref() else { return };
    let size = display::frame();
    let mut play = |position: u16| {
        if let Some(entry) = dressing.sounds.entry(position) {
            speaker.play(&entry.name);
        }
    };
    for event in events {
        let (left, x, y) = match *event {
            Event::MouseUp { button: platform::Button::Left, x, y } => (true, x, y),
            Event::MouseUp { button: platform::Button::Right, x, y } => (false, x, y),
            _ => continue,
        };
        if let Some(group) = panels.group_button_at(size, (x, y)) {
            if left {
                selection.group_button(usize::from(group), &*world);
            } else {
                selection.clear_group(usize::from(group));
            }
            play(if left { game_sounds::CHOSEN } else { game_sounds::PICKED });
            continue;
        }
        let (units, cargo) = icon_bar::shown(world, &selection.selected);
        let count = u32::try_from(units.len()).unwrap_or(u32::MAX);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let point = (x as f32 + 0.5, y as f32 + 0.5);
        let index = panels.icon_strip(size, count).and_then(|s| s.index_at(point));
        let Some((index, unit)) = index.and_then(|i| Some((i, *units.get(i as usize)?))) else {
            continue;
        };
        if cargo {
            let holder = selection.selected.first().copied();
            if let Some(action) = holder.and_then(|h| icon_bar::cargo_click(world, (h, unit), left))
            {
                if let game::command::Action::UnloadPassenger { transport, unit } = action {
                    let networked = session.network.is_some();
                    let watched = icon_bar::Unloading::new(world, (transport, unit), networked);
                    session.unloading.push(watched);
                }
                selection.command(world, action);
                play(game_sounds::CHOSEN);
            }
            continue;
        }
        let class = world.unit(unit).map_or(0, |u| u.class);
        let held = (selection.control(), selection.shift(), !selection.collected.is_empty());
        let click = icon_bar::click(unit, class, (left, held.0, held.1, held.2));
        selection.icon_clicked(click, index, world);
        let collected = matches!(click, icon_bar::Click::Collect(_));
        play(if collected { game_sounds::PICKED } else { game_sounds::CHOSEN });
    }
    selection.release_collected();
    assert!(selection.selected.len() <= select::SELECTED_MAX, "a bounded selection");
}

/// The lower panels: the command panel, or in its place the statistics group
/// (`hud::STATISTICS`), then the icon bar and the saved groups' buttons, and the players' lag icons.
fn draw_lower(
    p: &hud::Hud,
    (world, selection, session): (&game::world::World<'_>, &select::Selection, &session::Session),
    dressing: &hud::Dressing<'_>,
    pixels: &mut Canvas<'_>,
) {
    let labels = if session.statistics {
        p.draw_statistics((world, selection.player), display::frame(), pixels)
    } else {
        draw_panel(p, (world, selection, session.squares.entries()), dressing, pixels);
        0
    };
    draw_bar(p, (world, selection), dressing, pixels);
    // The players' lag icons (`crate::form_update::lag_icons`), over the main game form.
    let lags = p.draw_lag_icons(session.lag.slots, &dressing.players, display::frame(), pixels);
    assert!(lags <= 8, "eight players' icons at most");
    assert!(labels <= 3, "the statistics' three labels");
    assert!(session.statistics || labels == 0, "labels only in the statistics group");
}

/// Draws the selected-units icon bar and each saved group's leader on its button.
fn draw_bar(
    p: &hud::Hud,
    (world, selection): (&game::world::World<'_>, &select::Selection),
    dressing: &hud::Dressing<'_>,
    pixels: &mut Canvas<'_>,
) {
    let picture =
        |class: u16| p.class_button(class).and_then(|b| dressing.buttons.as_ref()?.icon(b));
    let (units, _) = icon_bar::shown(world, &selection.selected);
    let icons: Vec<hud::BarIcon<'_>> = (0u32..)
        .zip(&units)
        .filter_map(|(index, id)| {
            let unit = world.unit(*id)?;
            let most = world.kind(unit.owner, unit.class).hit_points;
            Some(hud::BarIcon {
                picture: picture(unit.class),
                health: icon_bar::health(unit.hit_points, most),
                collected: selection.collected.iter().any(|(_, at)| *at == index),
            })
        })
        .collect();
    let drawn = p.draw_icon_bar(&icons, display::frame(), pixels);
    let groups: Vec<(u8, &hud::Icon)> = (0u8..10)
        .filter_map(|g| Some((g, picture(selection.group_leader(usize::from(g), world)?)?)))
        .collect();
    let shown = p.draw_group_icons(&groups, display::frame(), pixels);
    assert!(drawn as usize <= icons.len(), "an icon per unit at most");
    assert!(shown as usize <= groups.len(), "an icon per group at most");
}

/// The stance buttons and their `dbunitbehavior` stances (`notes/command_panel.md` 2.1): Scout
/// 0, Stand Ground 1, Guard 2, Aggressive 5.
const STANCE_BUTTONS: [(u32, u8); 4] = [(3006, 0), (3005, 1), (3007, 2), (3004, 5)];

/// A sub-panel's button: a formation button chooses the formation group moves take, a stance
/// button sets the stance of the person's selected units (`EEMSetUnitBehavior`); either closes
/// the sub-panel. Returns whether one was pressed.
fn sub_panel_pressed(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
) -> bool {
    let Some(panels) = dressing.panels.as_ref() else { return false };
    assert!(panels.opened() <= hud::STANCES, "a sub-panel or none");
    let control = panels.clicked(events, display::frame());
    if let Some(c) = control.filter(|c| hud::FORMATION_BUTTONS.contains(c)) {
        selection.formation = u8::try_from(c - hud::FORMATION_BUTTONS.start()).unwrap_or(0);
        assert!(selection.formation < 8, "one of the eight formations");
        panels.open_group(0);
        assert_eq!(panels.opened(), 0, "a pick closes the sub-panel");
    }
    if let Some(&(_, stance)) = STANCE_BUTTONS.iter().find(|(c, _)| Some(*c) == control) {
        let mine: Vec<u32> = selection
            .selected
            .iter()
            .copied()
            .filter(|id| world.unit(*id).is_some_and(|u| u.owner == selection.player))
            .collect();
        for unit in mine {
            selection.command(world, game::command::Action::SetBehavior { unit, stance });
        }
        panels.open_group(0);
        assert!(stance <= 5, "one of the four stances");
        assert_eq!(panels.opened(), 0, "a pick closes the sub-panel");
    }
    assert!(control.is_none_or(|c| c > 0), "a control position");
    let pressed = control.is_some_and(|c| {
        hud::FORMATION_BUTTONS.contains(&c) || STANCE_BUTTONS.iter().any(|(s, _)| *s == c)
    });
    assert!(!pressed || panels.opened() == 0, "a pick closed the sub-panel");
    pressed
}

/// The command panel (`crate::panel`): a press on a square trains, researches, or starts an
/// aim; while aiming, the mouse over the world is the aim's (`crate::aim_mouse`). Returns the
/// world's events less those an aim took.
fn command_panel(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (camera, selection, session): (
        &view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
    kept: Vec<Event>,
) -> Vec<Event> {
    let unit = selection.panel_unit(world);
    let shown = unit.is_some() && dressing.buttons.is_some();
    let entries = if shown { session.squares.entries().to_vec() } else { Vec::new() };
    // A square's hot key fires only with its own modifiers, as the key goes down and again as it
    // comes up (`UIHotKey::FireEvents` compares them): a command's bare, a tech's bare or with
    // Shift (0xe1, `RebuildCommandButtons_00651a19`); Shift+B with no tech on B is the airplane
    // key's (`crate::aircraft_keys`).
    let held = session.held;
    let answers = |n: &&panel::Entry| {
        !held.control && !held.alt && (!held.shift || matches!(n.what, panel::What::Tech(_)))
    };
    let keyed = |c: char| -> Vec<u8> {
        panel::keyed(entries.iter().filter(answers), c).iter().map(|e| e.slot).collect()
    };
    // The statistics lie over the squares and take the mouse there.
    let taken: Vec<Event> = events
        .iter()
        .filter(|e| !session.statistics || hotkeys::letter_key(e).is_some())
        .cloned()
        .collect();
    let presses = dressing
        .panels
        .as_ref()
        .map(|p| p.grid_presses(&taken, display::frame(), &keyed))
        .unwrap_or_default();
    for (slot, left) in presses {
        let on = entries.iter().find(|e| e.slot == slot).copied();
        let (Some(unit), Some(entry)) = (unit, on) else { continue };
        if left {
            // Every press of a panel button first hides both sub-panels; Set Unit Behavior and
            // Set Formation then show theirs, so pressing one again keeps it open and opening
            // one closes the other (`EEUIFMGStatusButton::ButtonUp` 006573d3, `ExecuteCommand`
            // 29, 30).
            if let Some(p) = dressing.panels.as_ref() {
                p.open_group(0);
            }
            press_square(entry, unit, dressing, world, (&mut *selection, &mut *session));
        } else if let panel::What::Tech(tech) = entry.what {
            dequeue(world, selection, unit, tech);
        }
    }
    upgrade_pressed(events, dressing, world, (selection, session));
    rally_timer_pressed(events, dressing, world, selection);
    assert!(entries.iter().all(|e| e.slot < 96), "squares of the grid");
    assert!(unit.is_none_or(|u| world.unit(u).is_some_and(|f| f.owner == selection.player)));
    let pointer = selection.pointer();
    let over = dressing.panels.as_ref().is_some_and(|p| p.covers(display::frame(), pointer));
    aim_mouse::frame(kept, (world, camera, selection, session), over)
}

/// A press on the panel unit `unit`'s square `entry`, by click or hot key: refused when the
/// player cannot use it now, with the error sound and its text (`EEUIFMGStatusButton::ButtonUp`
/// 006573d3, `notes/command_panel.md` 3.1, 3.3); otherwise its order, aim or sub-panel.
fn press_square(
    entry: panel::Entry,
    unit: u32,
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    use game::command::Action;
    let pressed = panel::press(world, unit, &entry);
    // Shift as it stands when the button comes up (`UIControl::ShiftKeyPressed`).
    let held = (selection.player, session.held.shift);
    let refused =
        pressed.and_then(|p| refusal((entry, p), held, (world, unit, &selection.selected)));
    // Shift's five of a unit are refused without a sound or a text (006573d3 goes straight to
    // its end when `CanBuildTech` says no to five).
    let five = held.1 && matches!(pressed, Some(panel::Press::Command(Action::Train { .. })));
    if let Some(text) = refused.filter(|_| !five) {
        // A building's text comes with every press (`BeginBuildingPlacement` 0064f72a); the
        // others' keep the button's period.
        let building = matches!(pressed, Some(panel::Press::Aim(panel::Aim::Build { .. })));
        refuse(dressing, session, (text, building));
    }
    match pressed.filter(|_| refused.is_none()) {
        // Shift queues five of a unit at each building (`notes/economy.md` 4.1).
        Some(panel::Press::Command(action)) if five => {
            let five = match for_selection(world, action) {
                Action::Produce { named, tech, .. } => Action::Produce { named, tech, five: true },
                other => other,
            };
            selection.command(world, five);
        }
        // The fortress's unload and the airport's Cancel are one message each for the selection
        // (`EEMUnloadTransport::Execute` 004bf756, `EEMClearAirportCommands::Execute` 004b5518).
        Some(panel::Press::Command(Action::Unload { x, y, .. })) => {
            each_selected(world, selection, |transport| Action::Unload { transport, x, y });
        }
        Some(panel::Press::Command(Action::ClearAirport { .. })) => {
            each_selected(world, selection, |airport| Action::ClearAirport { airport });
        }
        Some(panel::Press::Command(action)) => {
            let whole = for_selection(world, action);
            selection.command(world, whole);
        }
        // An airplane that a Stop would close the original over flies on instead **[port]**; the
        // others selected stop.
        Some(panel::Press::Each(each @ panel::Each::Stop)) => {
            let kept =
                |world: &game::world::World<'_>, unit: u32| !world.stop_closes_the_original(unit);
            each_kept(world, selection, kept, |unit| each.action(unit));
        }
        Some(panel::Press::Each(each)) => {
            each_selected(world, selection, |unit| each.action(unit));
        }
        Some(panel::Press::Aim(aim)) => {
            session.aim = Some(aim);
            session.wall.start = None;
            session.gate_marks = mark_gate_pieces(world, selection.player, aim);
        }
        Some(panel::Press::Open(group)) => {
            assert!(group == hud::STANCES || group == hud::FORMATIONS, "a sub-panel");
            if let Some(p) = dressing.panels.as_ref() {
                p.open_group(group);
                assert_eq!(p.opened(), group, "shown");
            }
        }
        None => {}
    }
    // An accepted press plays the choice sound once its order, aim or sub-panel is made
    // (`EEUIFMGStatusButton::ButtonUp` 006573d3, `ExecuteCommand` 00658176).
    if pressed.is_some() && refused.is_none() {
        if let Some(entry) = dressing.sounds.entry(interface_sounds::ACCEPTED) {
            session.presentation.play(&entry.name);
        }
    }
    assert!(refused.is_none() || pressed.is_some(), "only a press is refused");
    assert!(entry.slot < 96, "a square of the grid");
}

/// `action`, given to the panel unit, as the original's one message for the whole selection:
/// a unit or a research (`EEMResearchTechnology`, 0x52, sent by `EEUIFMGStatusButton::ButtonUp`
/// 006573d3), which every selected building like the panel's trains and one of them researches
/// (`game::produce_order`); a building placed (`EEMBuildUnit`, 0x56, `PlaceBuildingAtPoint`
/// 004017e3), which every selected citizen builds (`game::build_order`). Any other as it is.
fn for_selection(
    world: &game::world::World<'_>,
    action: game::command::Action,
) -> game::command::Action {
    use game::command::Action;
    if let Action::Research { building, tech } = action {
        return Action::Produce { named: building, tech, five: false };
    }
    let (_, whole) = lockstep::original_encode::as_original(world, action);
    assert!(!matches!(whole, Action::Research { .. }), "a research goes to the selection");
    assert!(whole == action || whole.ordered_unit().is_none_or(|u| world.unit(u).is_some()));
    whole
}

/// How many of a unit a Shift click queues (`EEUIFMGStatusButton::ButtonUp` checks for five).
const SHIFT_COUNT: u32 = 5;

/// The milliseconds between two refusal texts of the panel's buttons: `dbworld` row 75's
/// integer in the user's data (`DAT_00917bb8 + 0x844`).
const REFUSAL_PERIOD_MS: u64 = 3000;

/// The texts a refused press shows: a building that cannot be placed now (0x273a), a power the
/// selection lacks the power for (0x274e), and for a unit or research `CanBuildTech`'s own
/// (`game::can_build`: 0x274b the population, 23000 the limited units, 0x273a or 0x274d the
/// price).
const CANNOT_PLACE: u32 = 0x273a;
const NO_POWER: u32 = 0x274e;

/// Whether pressing `entry` (which `pressed` acts on) on the panel unit `unit` is refused, and
/// the text it shows if any (`EEUIFMGStatusButton::ButtonUp` 006573d3): a unit or research
/// asks `CanBuildTech` (slot 21) at the panel unit's object (the button's `+0x130`) with the
/// price, mode 3 and count 1, or 5 for Shift's units; a building is refused by the same test
/// (`BeginBuildingPlacement` 0064f72a), a wall or a gate never, since their placements
/// begin whatever the person has (`BeginWallPlacement` 0064f92a, `BeginGatePlacement` 0064f86c)
/// and each click asks, and a power when no unit of `selected` that may cast it has its cost, whatever the
/// square, which shows the panel unit's own ([`may_cast`]).
fn refusal(
    (entry, pressed): (panel::Entry, panel::Press),
    (player, shift): (u8, bool),
    (world, unit, selected): (&game::world::World<'_>, u32, &[u32]),
) -> Option<Option<u32>> {
    use game::command::Action;
    let panel::What::Tech(tech) = entry.what else { return None };
    if let panel::Press::Command(action @ (Action::Train { .. } | Action::Research { .. })) =
        pressed
    {
        let t = world.techs().get(tech)?;
        let five = shift && matches!(action, Action::Train { .. });
        let count = if five { SHIFT_COUNT } else { 1 };
        let producer = world.unit(unit).map(|u| u.class);
        let mode = game::can_build::Limited::Both;
        let answer = world.can_build_tech(player, (t, producer), count, true, mode);
        assert!(count == 1 || five, "five only for Shift's units");
        return answer.err().map(|r| r.message(t));
    }
    if let Some(t) = world.techs().get(tech).filter(|t| t.kind == game::techs::POWER_KIND) {
        return (!may_cast(world, t, selected)).then_some(Some(NO_POWER));
    }
    // `BeginBuildingPlacement` asks `CanBuildTech` itself, for the panel unit's object, and
    // names every refusal alike.
    if let panel::Press::Aim(panel::Aim::Build { .. }) = pressed {
        let made = (world.techs().get(tech)?, world.unit(unit).map(|u| u.class));
        let mode = game::can_build::Limited::Both;
        let refused = world.can_build_tech(player, made, 1, true, mode).is_err();
        return refused.then_some(Some(CANNOT_PLACE));
    }
    let begins =
        matches!(pressed, panel::Press::Aim(panel::Aim::Wall { .. } | panel::Aim::Gate { .. }));
    if !entry.dithered || begins {
        return None;
    }
    assert!(entry.dithered, "only a button the player cannot use refuses");
    Some(None)
}

/// Whether a unit of `selected` may cast the power `tech` (`UnitMayCast_005befcb`: the power
/// lists its class) and has the power's cost, as the press of a power's square asks of the whole
/// selection (006573d3).
fn may_cast(world: &game::world::World<'_>, tech: &game::techs::Tech, selected: &[u32]) -> bool {
    assert_eq!(tech.kind, game::techs::POWER_KIND, "a power");
    let power = u8::try_from(tech.calamity).ok().and_then(|c| world.calamity_class(c));
    let Some(cost) = power.map(|c| c.cost) else { return false };
    let mut units = selected.iter().filter_map(|id| world.unit(*id));
    let found = units.any(|u| tech.produced_by(u.class) && u.mana >= cost);
    assert!(!found || !selected.is_empty(), "one of the selected");
    found
}

/// A refused press: the error sound (`dbsounds` 0x208) every time, and the text, when there is
/// one, on the chat line: with `always` each time, else at most once a [`REFUSAL_PERIOD_MS`].
fn refuse(
    dressing: &hud::Dressing<'_>,
    session: &mut session::Session,
    (text, always): (Option<u32>, bool),
) {
    if let Some(entry) = dressing.sounds.entry(game_sounds::PICKED) {
        session.presentation.play(&entry.name);
    }
    let now = session.now_ms();
    let due = session.refused_ms.is_none_or(|last| now.saturating_sub(last) >= REFUSAL_PERIOD_MS);
    if let (Some(id), true) = (text, due || always) {
        let strings = dressing.panels.as_ref().and_then(hud::Hud::strings);
        let line = message_box::string(strings, id);
        if !line.trim().is_empty() {
            session.announce(line);
        }
        if !always {
            session.refused_ms = Some(now);
        }
    }
    assert!(session.refused_ms.is_none_or(|t| t <= now), "a time passed");
    let noted = always || text.is_none() || session.refused_ms == Some(now);
    assert!(!due || noted, "the text noted");
}

/// Sends the order an aimed click made, if it made one, and ends the aim: a garrison, attack
/// ground or heal order goes to every selected unit, each by its own order; any other
/// to the aiming unit. A heal on a unit the panel unit may not heal sends nothing and keeps the
/// aim. A placement or a rally stays while Shift is held, for another; the aims with rules of
/// their own for the click are [`aim_mouse`]'s.
fn send_aimed(
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
    action: Option<game::command::Action>,
) {
    use game::command::Action;
    let Some(aim) = session.aim else { return };
    assert!(action.is_none_or(|a| a.ordered_unit().is_none_or(|u| world.unit(u).is_some())));
    // Shift keeps a placement or a rally for another (`BuildingModeMouse_00658c60` reads the
    // key 0xe1, `RallyModeMouse_006597ff` likewise, and the airport's, 006587bc).
    let kept_by_shift = matches!(
        aim,
        panel::Aim::Build { .. } | panel::Aim::Rally { .. } | panel::Aim::AirportCommand { .. }
    );
    let keep = kept_by_shift && selection.shift() && action.is_some();
    // A building's click asks `CanBuildTech` again (`PlaceBuildingAtPoint_004017e3`): what the
    // person can no longer pay for is not sent, with no sound or text, and the placement ends or
    // stays by Shift all the same (`BuildingModeMouse_00658c60`).
    let unpaid = action.filter(|a| matches!(a, Action::Build { .. })).is_some_and(|a| {
        matches!(for_selection(world, a), Action::PlaceBuilding { tech, .. }
            if !world.may_send_gate(selection.player, tech))
    });
    match action.filter(|_| !unpaid) {
        Some(Action::Garrison { container, .. }) => {
            each_selected(world, selection, |unit| Action::Garrison { unit, container });
        }
        Some(Action::AttackGround { tile, .. }) => {
            each_selected(world, selection, |unit| Action::AttackGround { unit, tile });
        }
        // The unload orders the whole selection (`EEMUnloadTransport::Execute` 004bf756).
        Some(Action::Unload { x, y, .. }) => {
            each_selected(world, selection, |transport| Action::Unload { transport, x, y });
        }
        // Only a target in the panel unit's heal set is sent (`HealModeMouse_00659391`).
        Some(Action::Heal { unit: by, target }) if world.may_heal(by, target) => {
            each_selected(world, selection, |unit| Action::Heal { unit, target });
        }
        Some(Action::Heal { .. }) => return,
        // Every selected airport takes the command, behind its others with Shift
        // (`FUN_006587bc` hands `EEMSetAirportCommand` the key's state as its append byte).
        Some(Action::AirportCommand { command, tile, target, .. }) => {
            let append = selection.shift();
            each_selected(world, selection, |airport| Action::AirportCommand {
                airport,
                command,
                tile,
                target,
                append,
            });
        }
        // With Shift a placement goes behind the citizen's other sites and a rally point behind
        // the building's others (`EEMBuildUnit` and `EEMSetRallyGoal`'s append bytes).
        Some(Action::Build { unit, class, tile }) if selection.shift() => {
            let order = game::command::Queued::Build { class, tile };
            let whole = for_selection(world, Action::Queue { unit, order });
            selection.command(world, whole);
        }
        Some(Action::SetRally { building, tile, target }) if selection.shift() => {
            let target = orders::rally_on(world, selection.player, building, target);
            let order = game::command::Queued::Rally { tile, target };
            selection.command(world, Action::Queue { unit: building, order });
        }
        Some(Action::SetRally { building, tile, target }) => {
            let target = orders::rally_on(world, selection.player, building, target);
            let whole = for_selection(world, Action::SetRally { building, tile, target });
            selection.command(world, whole);
        }
        Some(action) => {
            let whole = for_selection(world, action);
            selection.command(world, whole);
        }
        None if unpaid || matches!(aim, panel::Aim::Gate { .. }) => {}
        None => return,
    }
    if !keep {
        session.aim = None;
    }
    assert!(keep || session.aim.is_none(), "the aim ends with its order");
    assert!(!keep || session.aim == Some(aim), "a kept aim stays the same");
    assert!(selection.player > 0, "the person's player sends it");
}

/// A left click in wall placement (`EEUIBuildWall::Update` 0063fe56): the first takes the tile
/// under the cursor as the wall's start and sends a wall of that tile alone; each one after
/// sends the wall from the last click's tile to its own, which the next then starts from. The
/// placement stays until a right click or Escape ends it. A wall goes as the selection's members
/// (`Action::BuildWall`, the first and last marked), when the person can pay for one piece
/// (`QueueBuildWallMessage_00401934` asks `CanBuildTech`, `World::may_send_gate`); when not,
/// nothing goes and the start moves all the same. A click off the map does nothing.
fn wall_click(
    world: &mut game::world::World<'_>,
    (camera, selection, session): (
        &view::scene::Camera,
        &mut select::Selection,
        &mut session::Session,
    ),
    at: (i32, i32),
) {
    let Some(panel::Aim::Wall { tech, .. }) = session.aim else { return };
    let (Some(tile), _) = selection.under(world, camera, display::frame(), at) else { return };
    let start = session.wall.start.replace(tile).unwrap_or(tile);
    if !world.may_send_gate(selection.player, tech) {
        return;
    }
    let mine: Vec<u32> = selection
        .selected
        .iter()
        .copied()
        .filter(|id| world.unit(*id).is_some_and(|u| u.owner == selection.player))
        .collect();
    let last = mine.len().saturating_sub(1);
    for (index, unit) in mine.iter().enumerate() {
        let mut marks = 0;
        if index == 0 {
            marks |= game::group_move::FIRST;
        }
        if index == last {
            marks |= game::group_move::LAST;
        }
        let wall = game::command::Action::BuildWall { unit: *unit, start, end: tile, tech, marks };
        selection.command(world, wall);
    }
    assert!(session.aim.is_some() && session.wall.start == Some(tile), "the next starts here");
    assert!(mine.len() <= selection.selected.len(), "some of the selection");
}

/// F1 leaves the game the editor's test play started, for the editor waiting on it (`F1`'s
/// handler 00649c49 asks for the single player, no replay and a game the editor started).
fn leave_for_editor(session: &mut session::Session) {
    let replaying = matches!(session.tape, tape::Tape::Play(_));
    let before = session.quit;
    if session.from_editor && session.network.is_none() && !replaying {
        session.quit = true;
    }
    assert!(session.quit >= before, "F1 never keeps a game that was leaving");
    assert!(session.from_editor || session.quit == before, "only a test play is left");
}

/// Delete deletes the group's leader, the first of the selection as the simulation keeps it
/// (`Action::DeleteLeader`);
/// Shift with Delete every selected unit of the person's (`EEMKillUnit::Execute` 004b7ed0 by
/// the key's mode byte).
fn delete_pressed(
    all: bool,
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
) {
    let player = selection.player;
    if all {
        each_selected(world, selection, |unit| game::command::Action::Delete { unit });
    } else if !selection.selected.is_empty() {
        selection.command(world, game::command::Action::DeleteLeader);
    }
    assert!(selection.selected.iter().all(|id| world.unit(*id).is_some()), "units of the world");
    assert_eq!(selection.player, player, "the same sender");
}

/// Tells the log when the port's own bounds keep more from the computer players' groups than the
/// original's lists would (`World::groups_refused`): the first time, then each time it doubles, so
/// that a game that parts from NeoEE afterwards says why.
fn tell_left_out(world: &game::world::World<'_>, session: &mut session::Session) {
    let left = world.groups_left_out();
    if left <= session.left_out_told.saturating_mul(2) {
        // Another game counts from nothing.
        session.left_out_told = session.left_out_told.min(left);
        return;
    }
    for player in 1..u8::try_from(game::world::PLAYER_COUNT_MAX).expect("few players") {
        let refused = world.groups_refused(player);
        if refused.any() {
            let tick = world.tick();
            eprintln!("tick {tick}: player {player}'s groups had no room for {refused:?}");
        }
    }
    session.left_out_told = left;
}

/// The automatic save on the game's server (`crate::autosave`): once the options' interval of
/// ticks has run, the game is saved as `AutoSave` and the date for everyone (`AutoSaveGame_
/// 00545b79`): alone at once, in the folder and format a save from the screen takes, then the
/// folder trimmed; over the original's protocol by the host's request, each peer saving and
/// trimming as the request's tick runs. Kept as the options' `Last Auto Save`. A joiner and a
/// replay make none; the port's own protocol carries no save.
fn autosave_frame(
    (world, triggers): (&mut game::world::World<'_>, Option<&game::triggers::Triggers<'_>>),
    session: &mut session::Session,
) {
    // A test never writes the user's saved games.
    if cfg!(test) {
        return;
    }
    // The counter moves only with the ticks: a frame between two of them reads no file.
    if session.autosave.tick == Some(world.tick()) {
        return;
    }
    let read = || std::fs::read_to_string(preferences::PATH).unwrap_or_default();
    if !autosave_due(world, session, read) {
        return;
    }
    let options_path = std::path::Path::new(preferences::PATH);
    let text = std::fs::read_to_string(options_path).unwrap_or_default();
    let seconds = quick_save::now();
    let name = autosave::name(seconds);
    let file = format!("{name}.{}", saves::ORIGINAL_EXTENSION);
    let saved = match session.network.as_mut() {
        Some(peer) => peer.request_save(&file, won::peer::Asked::Automatic),
        None => {
            session.tape.game_saved(world);
            let written = save_shared((world, triggers), session, (&file, machine_clock()));
            trim_after_saves(session);
            match written {
                Ok(()) => true,
                Err(e) => {
                    eprintln!("automatic save: {e}");
                    false
                }
            }
        }
    };
    if saved && session.saves_to.is_none() {
        let kept = quick_save::remembering(&text, quick_save::LAST_AUTO_SAVE, &name);
        if let Err(e) = std::fs::write(options_path, kept) {
            eprintln!("{}: {e}", options_path.display());
        }
    }
    assert!(session.autosave.elapsed_ms == 0, "the counter cleared");
    assert!(!name.is_empty(), "a name the date makes");
}

/// Whether this peer makes an automatic save now, by its own options, which `read` gives the
/// text of and which are kept for a second (`autosave::Timer::options`):
/// never a joiner, whatever its options say, since a save changes the game (`game::saving`).
fn autosave_due(
    world: &game::world::World<'_>,
    session: &mut session::Session,
    read: impl FnOnce() -> String,
) -> bool {
    if session.network.as_ref().is_some_and(|n| !n.runs_server()) {
        return false;
    }
    let (interval, count) = session.autosave.options(world.tick(), read);
    let replaying = matches!(session.tape, tape::Tape::Play(_));
    let tick_ms = 1000 / world.time_step().rate.max(1);
    let due = session.autosave.due(world.tick(), tick_ms, interval, replaying) && count > 0;
    assert!(!due || !replaying, "a replay saves nothing");
    assert!(!due || session.autosave.elapsed_ms == 0, "the counter cleared");
    due
}

/// The folder the shared and automatic saves go to: the saved games', or a long game's own.
fn saves_folder(session: &session::Session) -> &std::path::Path {
    let folder = session.saves_to.as_deref().unwrap_or(std::path::Path::new(saves::FOLDER));
    assert!(!folder.as_os_str().is_empty(), "a folder");
    assert!(session.saves_to.is_some() || folder.ends_with("Saved Games"), "the saved games'");
    folder
}

/// Trims the automatic saves once those given so far are written, or have failed: the original
/// trims after either (004b890f).
fn trim_after_saves(session: &session::Session) {
    let folder = saves_folder(session).to_owned();
    assert!(!folder.as_os_str().is_empty(), "a folder");
    save_writer::after(move || {
        trim_autosaves(&folder);
        Ok(())
    });
}

/// The trim after an automatic save (`TrimAutoSaves` 0054062b): the saved games'
/// folder kept to the options' `Number Of AutoSaves`.
fn trim_autosaves(folder: &std::path::Path) {
    let text = std::fs::read_to_string(preferences::PATH).unwrap_or_default();
    let (_, keep) = autosave::options(&text);
    let deleted = autosave::trim(folder, keep);
    assert!(deleted.iter().all(|f| f.starts_with(folder)), "in the folder");
    assert!(deleted.len() < 1 << 20, "a bounded folder");
}

/// F4 (`crate::quick_save`): a quick save written to the port's saves and kept as the options'
/// last quick save, or the last quick or automatic save loaded; refusals on the chat log, a
/// failed load in the message box. The host of a game over the network saves too, everybody
/// writing a copy (00649d51: the communicator's slot 4 is the server's, the single player's or a
/// host's).
fn quick_save_keys(
    (hot, strings): (&[hotkeys::Hotkey], Option<&[u8]>),
    (world, triggers): (&mut game::world::World<'_>, Option<&mut game::triggers::Triggers<'_>>),
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let Some(key) = hot.iter().find_map(|h| match h {
        hotkeys::Hotkey::SaveOrLoad(key) => Some(*key),
        _ => None,
    }) else {
        return;
    };
    let tick = world.tick();
    let options_path = std::path::Path::new(preferences::PATH);
    let options = std::fs::read_to_string(options_path).unwrap_or_default();
    let quick = quick_save::remembered(&options, quick_save::LAST_QUICK_SAVE);
    let auto = quick_save::remembered(&options, quick_save::LAST_AUTO_SAVE);
    let seconds = quick_save::now();
    let replaying = matches!(session.tape, tape::Tape::Play(_));
    let shared = session.network.is_some();
    let hosts = session.network.as_ref().is_some_and(won::peer::Peer::runs_server);
    // [port: a host's loads stay refused: the peers' worlds would part from the one loaded.]
    let refused = shared && !(hosts && key == quick_save::Key::Save);
    let outcome =
        quick_save::decide(key, (refused, replaying), seconds, (quick.as_deref(), auto.as_deref()));
    let folder = std::path::Path::new(saves::FOLDER);
    let not_loaded = |session: &mut session::Session| {
        let text = message_box::string(strings, quick_save::NOT_LOADED);
        session.message = Some(message_box::MessageBox::message(strings, text, true));
    };
    match outcome {
        quick_save::Outcome::Said(line) => announce_line(session, strings, line),
        quick_save::Outcome::NotLoaded => not_loaded(session),
        quick_save::Outcome::Save(name) if shared => {
            let file = format!("{name}.{}", saves::ORIGINAL_EXTENSION);
            let asked = session
                .network
                .as_mut()
                .is_some_and(|peer| peer.request_save(&file, won::peer::Asked::Quick));
            // A test never writes the user's options.
            if asked && !cfg!(test) {
                let kept = quick_save::remembering(&options, quick_save::LAST_QUICK_SAVE, &name);
                if let Err(e) = std::fs::write(options_path, kept) {
                    eprintln!("{}: {e}", options_path.display());
                }
            }
        }
        quick_save::Outcome::Save(name) => {
            let file = saves::path(folder, &name).expect("a name the date makes");
            session.tape.game_saved(world);
            let saved = save_world(world, triggers.as_deref(), &file, kept_of(session));
            if saved.is_ok() {
                let kept = quick_save::remembering(&options, quick_save::LAST_QUICK_SAVE, &name);
                if let Err(e) = std::fs::write(options_path, kept) {
                    eprintln!("{}: {e}", options_path.display());
                }
                session.save_name = Some(name);
            } else if let Err(e) = saved {
                eprintln!("quick save: {e}");
            }
        }
        quick_save::Outcome::Load(name) => {
            let read = saves::path(folder, &name).and_then(|f| std::fs::read(f).ok());
            // A LAN game's save has another game's map behind it.
            let alone = read.as_deref().filter(|b| !b.starts_with(&lan_saves::MAGIC));
            let unwrapped = alone.and_then(|b| saved_labels::unwrap(b).ok());
            let (mut kept, mut found) = (None, None);
            if let Some((labels, bytes)) = unwrapped {
                found = labels;
                session.remembered.load(|table| {
                    kept = game::save::load_game_remembering(world, triggers, bytes, table).ok();
                    kept
                });
            }
            if kept.is_some() {
                session.labels.extend(found.unwrap_or_default());
                let groups = read.as_deref().and_then(|b| control_groups::split(b).ok()?.0);
                session.control_groups =
                    groups.unwrap_or(std::mem::take(&mut session.control_groups));
                recording_ended(session);
                session.take_up(world);
                selection.take_up(world, &session.control_groups);
                session.save_name = Some(name);
            } else {
                not_loaded(session);
            }
        }
    }
    assert!(!shared || world.tick() == tick, "nothing loads over the network");
    assert!(key != quick_save::Key::Save || world.tick() == tick, "a save moves no time");
}

/// A click on an upgrade button (`EEUIBUpgrade::ButtonUp` 006402dc, `MouseRButtonUp`
/// 006409bb): left buys the next level of its stat for the panel unit's class when one can be
/// queued ([`buy_level`]), right takes the last queued level back, unchecked.
fn upgrade_pressed(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let unit = selection.panel_unit(world);
    let bars = unit.map_or([None, None], |u| panel::status_bars(world, selection.player, u));
    let clickable = bars.map(|b| b.is_some_and(|b| b.clickable));
    let bar = dressing
        .panels
        .as_ref()
        .and_then(|p| p.status_bar_clicked(events, clickable, display::frame()));
    if let (Some(unit), Some((index, left))) = (unit, bar) {
        // The status bars are upgrade buttons too (type 1006): the hit points' stat 9, flight
        // time's or mana's 8 (`EEUIFMGStatusBar`, through `EEUIBUpgrade`'s click).
        let Some(bar) = bars[index] else { return };
        assert!(bar.clickable, "only a clickable bar is released on");
        assert!(world.unit(unit).is_some_and(|u| u.owner == selection.player), "the player's");
        if left && !bar.dimmed {
            buy_level((unit, bar.stat), dressing, world, (selection, session));
        } else if !left {
            selection.command(world, game::command::Action::Unimprove { unit, stat: bar.stat });
        }
        return;
    }
    let Some(unit) = unit else { return };
    let Some((index, left)) =
        dressing.panels.as_ref().and_then(|p| p.upgrade_clicked(events, display::frame()))
    else {
        return;
    };
    let buttons = panel::upgrade_buttons(world, selection.player, unit);
    let Some((stat, dimmed)) = buttons.get(usize::from(index)).map(|b| (b.stat, b.dimmed)) else {
        return;
    };
    assert!(index < 9, "one of nine");
    assert!(world.unit(unit).is_some_and(|u| u.owner == selection.player), "the player's unit");
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    assert!(!left || buttons.len() > usize::from(index), "a left click on a shown button");
    if left && !dimmed {
        buy_level((unit, stat), dressing, world, (selection, session));
    } else if !left {
        selection.command(world, game::command::Action::Unimprove { unit, stat });
    }
}

/// A left click on the upgrade button of `stat`, not dimmed, for the panel unit `unit`
/// (`EEUIBUpgrade::ButtonUp` 006402dc): the order with the choice sound, or, when the player
/// cannot pay for the level, the error sound and "Not Enough Resources for Construction"
/// (`CanPayUpgrade_00555a06`'s 0x273a) and no order.
fn buy_level(
    (unit, stat): (u32, u8),
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    (selection, session): (&mut select::Selection, &mut session::Session),
) {
    let Some(class) = world.unit(unit).map(|u| u.class) else { return };
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    if !world.upgrade_payable(selection.player, class, stat) {
        refuse(dressing, session, (Some(CANNOT_PLACE), false));
        return;
    }
    if let Some(entry) = dressing.sounds.entry(interface_sounds::ACCEPTED) {
        session.presentation.play(&entry.name);
    }
    selection.command(world, game::command::Action::Improve { unit, stat });
    assert!(world.unit(unit).is_some(), "the order changes nothing yet");
}

/// Sends the exact ground point of an aimed click ahead of the rally, airport command or attack
/// on the ground it made (`Action::ClickPoint`, `game::clicked_point`): the original's messages
/// carry the point under the cursor (`FUN_0066326e`), not its tile. Nothing for another order,
/// for a tile's centre, or where the order names another tile than the point's (a click on the
/// rallying building itself).
fn tell_click(
    world: &mut game::world::World<'_>,
    (camera, selection): (&view::scene::Camera, &mut select::Selection),
    action: Option<game::command::Action>,
    at: (i32, i32),
) {
    use game::command::Action;
    let Some(
        Action::SetRally { tile, .. }
        | Action::AirportCommand { tile, .. }
        | Action::AttackGround { tile, .. },
    ) = action
    else {
        return;
    };
    let picked = select::pick_point(world.map(), camera, display::frame(), at);
    let Some((x, y, _)) = picked else { return };
    let (x, y) = (x.to_bits(), y.to_bits());
    let named = game::clicked_point::tile_of((x, y)) == Some(tile);
    if named && game::clicked_point::off_centre((x, y)) {
        selection.command(world, Action::ClickPoint { x, y });
    }
    assert!(u32::from(tile.0) < world.map().side(), "a tile of the map");
    assert!(u32::from(tile.1) < world.map().side(), "a tile of the map");
}

/// What is left of the panel unit's three command timers (`UpdateTimedRallyButtons_006522c6`),
/// for its timed-rally buttons: none for any unit but an airport, whose timers alone run.
fn rally_left(
    world: &game::world::World<'_>,
    selection: &select::Selection,
) -> [u32; game::rally_timers::TIMERS] {
    let unit = selection.panel_unit(world);
    let left = unit.map_or([0; game::rally_timers::TIMERS], |id| {
        core::array::from_fn(|kind| world.rally_timer_left(id, kind))
    });
    assert!(unit.is_some() || left == [0; game::rally_timers::TIMERS], "no unit, no timer");
    assert!(!selection.selected.is_empty() || unit.is_none(), "the first selected");
    left
}

/// A click on a timed-rally button (the handler at 00649b8e): with an airport selected, the
/// button's goal queue (1 to 3) is timed a minute longer (`EEMIncrementRallyTimer`) at every
/// selected airport.
fn rally_timer_pressed(
    events: &[Event],
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
) {
    let pressed = dressing.panels.as_ref().and_then(|p| p.clicked(events, display::frame()));
    let Some(queue) = (1u8..).zip(hud::RALLY_TIMES).find(|(_, c)| Some(*c) == pressed) else {
        return;
    };
    assert!((1..=3).contains(&queue.0), "the fighters', the bombers' or the rest's");
    let airport = |id: u32| {
        let found = world.unit(id).filter(|u| u.alive && u.owner == selection.player);
        found.is_some_and(|u| world.class(u.class).is_some_and(|c| c.airport))
    };
    let airports: Vec<u32> = selection.selected.iter().copied().filter(|id| airport(*id)).collect();
    for airport in &airports {
        let action =
            game::command::Action::IncrementRallyTimer { airport: *airport, queue: queue.0 };
        selection.command(world, action);
    }
    assert!(airports.len() <= selection.selected.len(), "one each at most");
}

/// The command an aim becomes on a left click at `at`: the tile and unit under it; a click on
/// the rallying building itself gives its own tile, which clears its rally.
fn aimed_click(
    world: &game::world::World<'_>,
    (camera, selection): (&view::scene::Camera, &select::Selection),
    (aim, marks): (panel::Aim, &[game::chains::GateMark]),
    at: (i32, i32),
) -> Option<game::command::Action> {
    let (tile, under) = selection.under(world, camera, display::frame(), at);
    let own = match aim {
        panel::Aim::Rally { building } if under == Some(building) => {
            world.unit(building).map(|b| b.tile())
        }
        _ => None,
    };
    let tile =
        own.and_then(|(bx, by)| Some((u16::try_from(bx).ok()?, u16::try_from(by).ok()?))).or(tile);
    // A power cast on a unit names the unit's own tile, not the cursor's
    // (`SendCastCalamity_00401b59`).
    let tile = match (aim, under) {
        (panel::Aim::Cast { on_unit: true, .. }, Some(target)) => world.cast_tile(target),
        _ => tile,
    };
    // A gate goes over the wall piece under the cursor, else the piece on the ground's tile,
    // marked at the placement's start with its orientation (`0063fbf4`,
    // `World::gate_mark_at`), when the person may build it (`EEABuild::BuildGate` 004018c7
    // asks `CanBuildTech`, `World::may_send_gate`); otherwise the click sends nothing and ends
    // the placement (`send_aimed`).
    if let panel::Aim::Gate { tech, .. } = aim {
        let at = gate_tile(world, (tile, under), marks)?;
        let orientation = world.gate_mark_at(at, marks)?;
        if !world.may_send_gate(selection.player, tech) {
            return None;
        }
        return Some(game::command::Action::BuildGate { tech, tile: at, orientation });
    }
    // A building centres on the cursor's tile and goes only where every tile of it may be
    // built on; elsewhere the click does nothing and the placement goes on
    // (`BuildingModeMouse_00658c60`, `PlaceBuildingAtPoint_004017e3`).
    let tile = match (aim, tile) {
        (panel::Aim::Build { class, .. }, Some(at)) => {
            let ghost =
                placement::ghost(world, selection.player, class, at, None).filter(|g| g.clear)?;
            Some(ghost.corner)
        }
        // A cast on a unit names the unit's tile, not the cursor's (00401b59).
        (panel::Aim::Cast { on_unit: true, .. }, _) => {
            under.and_then(|target| world.kept_tile_of(target)).or(tile)
        }
        _ => tile,
    };
    assert!(own.is_none() || matches!(aim, panel::Aim::Rally { .. }), "only a rally clears");
    assert!(under.is_none_or(|u| world.unit(u).is_some()), "a unit of the world");
    assert!(tile.is_none_or(
        |(x, y)| u32::from(x) < world.map().side() && u32::from(y) < world.map().side()
    ));
    panel::aimed(aim, tile, under)
}

/// The command panel's squares for the selection's panel unit, `entries` as last rebuilt
/// (`crate::command_squares`).
fn draw_panel(
    panels: &hud::Hud,
    (world, selection, entries): (&game::world::World<'_>, &select::Selection, &[panel::Entry]),
    dressing: &hud::Dressing<'_>,
    pixels: &mut Canvas<'_>,
) {
    // Another player's unit being looked at shows its stats as its owner has them, every button
    // dimmed (`IsDimmed_0064050d` reads the person's selection, empty here), and no squares: it
    // takes no orders, and `upgrade_pressed` buys only for the person's own panel unit.
    let inspected = selection.inspected.filter(|_| selection.selected.is_empty());
    if let Some((unit, owner)) = inspected.and_then(|id| world.unit(id).map(|u| (id, u.owner))) {
        // Another's queued levels are not shown: the original counts them only for the
        // person's own panel unit (`EEUIFMainGroup::UpdateQueueCounts` 0065241c).
        let mut upgrades = panel::box_buttons(world, (selection.player, owner), unit);
        upgrades.iter_mut().for_each(|b| b.queued = 0);
        let shown = panels.draw_upgrades(&upgrades, display::frame(), pixels);
        assert!(owner != selection.player, "only another's unit is inspected");
        assert!(shown as usize <= upgrades.len(), "a button per stat at most");
        return;
    }
    let (Some(unit), Some(buttons)) = (selection.panel_unit(world), dressing.buttons.as_ref())
    else {
        return;
    };
    let (stance, formation) = current_buttons(world, selection, unit);
    let counts = panel::queue_counts(world, selection.player, unit, entries);
    let squares: Vec<hud::GridButton<'_>> = entries
        .iter()
        .zip(&counts)
        .map(|(e, count)| hud::GridButton {
            count: *count,
            slot: e.slot,
            // Set Unit Behavior and Set Formation show the current stance's and formation's
            // button (`notes/command_panel.md` 2.1 step 3); `ub_orders` is only their fallback.
            control: match e.what {
                panel::What::Command(panel::SET_BEHAVIOR) => Some(stance),
                panel::What::Command(panel::SET_FORMATION) => Some(formation),
                _ => None,
            },
            icon: buttons.icon(e.button),
            dithered: e.dithered,
            action: matches!(e.what, panel::What::Command(_)),
        })
        .collect();
    let drawn = panels.draw_grid(&squares, display::frame(), pixels);
    let upgrades = panel::upgrade_buttons(world, selection.player, unit);
    let shown = panels.draw_upgrades(&upgrades, display::frame(), pixels);
    panels.draw_rally_times(display::frame(), pixels);
    assert!(shown as usize <= upgrades.len(), "a button per stat at most");
    assert!(drawn as usize <= squares.len(), "a square per entry at most");
    assert_eq!(squares.len(), entries.len(), "a square per entry");
}

/// The stance button and the formation button (by `dbuicontrols` position) whose icons the
/// panel unit's Set Unit Behavior and Set Formation commands show: its stance (its class's when
/// none was set; stances 0, 1, 2 and 5 to Scout, Stand Ground, Guard and Aggressive, form
/// slots 0x3a0, 0x390, 0x3a4, 0x394), and the formation the person's moves take (form slots
/// 0x3b0.. for formations 0 to 7).
fn current_buttons(
    world: &game::world::World<'_>,
    selection: &select::Selection,
    unit: u32,
) -> (u32, u32) {
    let found = world.unit(unit);
    let stance =
        found.map_or(0, |u| u.stance.map_or(world.kind(u.owner, u.class).unit_behavior, i32::from));
    let behaviour = STANCE_BUTTONS
        .iter()
        .find(|(_, s)| i32::from(*s) == stance)
        .map_or(STANCE_BUTTONS[0].0, |(c, _)| *c);
    let formation = hud::FORMATION_BUTTONS.start() + u32::from(selection.formation.min(7));
    assert!(hud::FORMATION_BUTTONS.contains(&formation), "one of the eight");
    assert!(STANCE_BUTTONS.iter().any(|(c, _)| *c == behaviour), "one of the four");
    (behaviour, formation)
}

/// A right click on a tech's square (`EEUIFMGStatusButton::MouseRButtonUp` 0065806a): every
/// selected building of the panel unit's type drops one queued item of it, five with Shift when
/// the tech trains a unit (006580ee), in one message (0x53); powers have nothing to drop.
fn dequeue(
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
    unit: u32,
    tech: usize,
) {
    let Some(made) = world.techs().get(tech).copied() else { return };
    if world.unit(unit).is_none() {
        return;
    }
    if made.kind == game::techs::POWER_KIND {
        return;
    }
    assert!(made.kind != game::techs::POWER_KIND, "powers drop nothing");
    let object = u16::try_from(made.object).ok().filter(|object| *object > 0);
    let trained = object.and_then(|object| Some((object, world.class(object)?)));
    // A unit, not a building or a wall; the kinds 6 and 10 place walls and heal.
    let trains = trained.is_some_and(|(object, class)| {
        (!game::units::is_building(class) || class.unit_class == 21)
            && class.unit_class != 25
            && !matches!(made.kind, 6 | 10)
            && object > 0
    });
    let five = selection.shift() && trains;
    let action = game::command::Action::Unproduce { named: unit, tech: made.id, five };
    selection.command(world, action);
    assert!(!five || selection.shift(), "five only with Shift");
    assert!(!five || made.object > 0, "five of a unit");
}

/// Sends `action` for each of the person's selected units (the Stop and Explore buttons, which
/// act on the whole selection).
fn each_selected(
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
    action: impl Fn(u32) -> game::command::Action,
) {
    each_kept(world, selection, |_, _| true, action);
}

/// [`each_selected`] for those of the selection that `kept` keeps.
fn each_kept(
    world: &mut game::world::World<'_>,
    selection: &mut select::Selection,
    kept: impl Fn(&game::world::World<'_>, u32) -> bool,
    action: impl Fn(u32) -> game::command::Action,
) {
    let mine: Vec<u32> = selection
        .selected
        .iter()
        .copied()
        .filter(|id| world.unit(*id).is_some_and(|u| u.owner == selection.player))
        .filter(|id| kept(world, *id))
        .collect();
    assert!(mine.len() <= selection.selected.len(), "some of the selection");
    assert!(mine.iter().all(|u| selection.selected.contains(u)), "selected units only");
    // An order the original acknowledges per group (attack ground) goes as the selection's
    // members, first and last marked (`game::group_move::member_of`), so the simulation draws
    // as the original's `Execute` does.
    let last = mine.len().saturating_sub(1);
    for (at, unit) in mine.iter().enumerate() {
        let mut marks = 0;
        if at == 0 {
            marks |= game::group_move::FIRST;
        }
        if at == last {
            marks |= game::group_move::LAST;
        }
        let plain = action(*unit);
        selection.command(world, game::group_move::member_of(plain, marks).unwrap_or(plain));
    }
    assert!(mine.iter().all(|u| world.unit(*u).is_some()), "units of the world");
}

/// What a save in the original's format of a random map game takes from its set-up and making
/// (`save_options::Fresh`): none for a scenario or a saved game, whose file is behind its saves.
fn fresh_save(
    simulation: &sim::Sim,
    world: Option<&scene::World>,
    options: &Options,
) -> Option<save_options::Fresh> {
    let skirmish = simulation.skirmish()?;
    let (shading, _) = shading_and_water(world);
    let fresh = save_options::fresh_of(skirmish, &shading, options.player, options.networked());
    assert_eq!(fresh.map.shown.len(), skirmish.map.terrains.len(), "an entry a tile");
    assert!(options.scenario.is_none(), "a random map's");
    Some(fresh)
}

/// A scenario's terrain shading and water terrain, or the defaults with no scenario.
fn shading_and_water(world: Option<&scene::World>) -> (scene::Shading, Option<(u8, u32)>) {
    let made = world.map_or_else(Default::default, |w| (w.shading.clone(), w.water_state()));
    assert!(world.is_some() || made.1.is_none(), "no scenario, no water");
    assert!(made.1.is_none_or(|w| world.is_some_and(|s| s.water == Some(w.0))), "its own");
    made
}

/// The map's side in tiles, as the camera measures it; 1 with no map.
fn side_of(map: Option<&rts_engine::map::Map<'_>>) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "small maps")]
    let side = map.map_or(1.0, |m| m.side() as f32);
    assert!(side >= 1.0, "a map has tiles");
    assert!(side <= 65_536.0, "a bounded map");
    side
}

/// Selects the unit `--select` names once the interface shows and nothing is selected, as a
/// click on it would, so a capture can show the unit information panel.
/// `--select ID[,ID...]`: the person's units are selected; another player's is inspected, as a
/// click on it would.
fn select_asked(
    asked: &[u32],
    session: &session::Session,
    selection: &mut select::Selection,
    world: &game::world::World<'_>,
) {
    // Only a unit on the map can be clicked; a dead or absent one is not selected.
    let living = |id: &&u32| world.unit(**id).is_some_and(|u| u.alive);
    let Some(first) = asked.iter().find(living).and_then(|id| world.unit(*id)) else { return };
    if session.presentation.interface_shown() && selection.selected.is_empty() {
        if first.owner == selection.player {
            let own = |id: &&u32| world.unit(**id).is_some_and(|u| u.owner == first.owner);
            selection.selected.extend(asked.iter().filter(living).filter(own));
        } else if selection.inspected.is_none() {
            selection.inspected = Some(first.id);
        }
    }
    assert!(!session.presentation.interface_shown() || !selection.shown().is_empty());
    assert!(selection.selected.len() < 1 << 16, "a bounded selection");
}

/// What the frame takes from the running world each frame: the time of day the camera sees
/// (`game::day`'s sun, else the start's) and the weather's drift the clouds scroll by.
fn follow_world(
    frame: &mut scene::Frame,
    camera: &mut view::scene::Camera,
    (running, free): (Option<&game::world::World<'_>>, Option<bool>),
) {
    camera.time_of_day = running.map_or(view::scene::TIME_OF_DAY_START, game::world::World::sun);
    if let Some(world) = running {
        frame.set_drift(world.environment().drift);
        match free {
            Some(free) => keep_above_ground(camera, world, free),
            None => camera.lift = 0.0,
        }
    }
    assert!(camera.time_of_day.is_finite(), "a time of day");
    assert!(running.is_some() || camera.time_of_day == view::scene::TIME_OF_DAY_START);
}

/// Whether the person's camera is kept above the ground this frame, and if so whether it is free
/// (no unit followed): none while the cinematic camera stands, which clears its own.
fn free_eye(session: &session::Session) -> Option<bool> {
    let held = session.presentation.holds_camera() || session.presentation.directed();
    (!held).then(|| session.follow.is_none())
}

/// `KeepAboveGround_0051cc45` for the person's camera: the frame's eye is raised to the ground
/// under it and ahead of it plus 0.4, and with no unit followed (`free`) to at least 0.4, by
/// lifting the whole view; the camera's key, the point it looks at, is not touched. The
/// cinematic camera, already cleared at 0.1 (mode 3), is lifted by nothing more.
fn keep_above_ground(camera: &mut view::scene::Camera, world: &game::world::World<'_>, free: bool) {
    camera.lift = 0.0;
    if !matches!(camera.lens, view::scene::Lens::Perspective { .. }) {
        return;
    }
    keep_above(camera, world.map(), free);
}

/// [`keep_above_ground`] over `map`, for a perspective camera; the scenario editor's is never
/// free, whose eye the original holds to no least height (`DAT_0091986c`).
fn keep_above(camera: &mut view::scene::Camera, map: &rts_engine::map::Map<'_>, free: bool) {
    let pose = view::cinematic::Pose::of(camera);
    let cleared = pose.cleared_by(|x, y| map.height_at(x, y), free, view::cinematic::FREE_FLOOR);
    camera.lift = cleared.focus[2] - pose.focus[2];
    assert!(camera.lift >= 0.0 && camera.lift.is_finite(), "raised, never lowered");
}

/// The camera a game starts with: normal play's perspective camera, as the original always
/// plays (its top-down view is only for drawing the whole map, `EEGraphics::virtual_9`), in the
/// run's zoom mode (`kept_options`; a run with no window in the normal one) at its farthest zoom
/// (`--zoom` for another) over the point `opens` gives (`camera_start`), or the
/// map's middle without one.
fn start_camera(
    opens: Option<camera_start::Start>,
    (map, side): (Option<&rts_engine::map::Map<'_>>, f32),
    options: &Options,
) -> view::scene::Camera {
    let opens = opens.unwrap_or(camera_start::Start::Middle).point(side);
    let mut camera = view::scene::Camera::top_down((opens.0, opens.1, 0.0), 4.0);
    assert!(camera.lens == view::scene::Lens::Orthographic, "a point picked from above");
    if let Some(point) = options.look {
        camera.look_at(point, ground_at(map, point));
    }
    let (x, y, _) = camera.target;
    let zoom = options.zoom.unwrap_or(1.0);
    let mut slanted = view::scene::Camera::perspective((x, y), ground_at(map, (x, y)), zoom);
    if !options.headless() {
        slanted.set_zoom_mode(kept_options::zoom_mode());
    }
    assert!(slanted.target.0 == x && slanted.target.1 == y, "over the same point");
    slanted
}

/// Where the person's camera opens (`camera_start`): the generated map's start, or the point of
/// the scenario or saved game played.
fn opening_point(options: &Options, simulation: Option<&sim::Sim>) -> Option<camera_start::Start> {
    if options.random.is_some() {
        return simulation?.camera_start(options.player);
    }
    let file = std::fs::read(options.scenario.as_deref()?).ok()?;
    let opens = camera_start::of_file(&file, options.player, options.networked());
    assert!(!file.is_empty() || opens.is_none(), "an empty file says nothing");
    opens
}

/// The ground's height under `(x, y)`: the nearest map vertex's, 0 off the map or with none.
fn ground_at(map: Option<&rts_engine::map::Map<'_>>, (x, y): (f32, f32)) -> f32 {
    assert!(x.is_finite() && y.is_finite(), "a point");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above 0")]
    let (vx, vy) = ((x.max(0.0) + 0.5) as u32, (y.max(0.0) + 0.5) as u32);
    let height = map.and_then(|m| m.vertex_height(vx, vy)).unwrap_or(0.0);
    assert!(height.is_finite(), "heights are numbers");
    assert!(map.is_some() || height == 0.0, "no map, no height");
    height
}

/// What the fog of war was last drawn from: the world's tick and latest sight stamp, the
/// player, the tints (where they are and how many) and whether for a GPU.
type FoggedFrom = Option<(u32, u64, u8, usize, usize, bool)>;

/// The tints to draw: darkened by `player`'s fog of war into `fogged` (and the water's
/// brightness into `light`) while a world runs, else the scenario's own. For a GPU backend
/// (`gpu`), which scales the terrain by the fog's brightness itself, the brightness alone and
/// the tints as they are. Sight changes only in the world's ticks, so a frame between them
/// keeps what the last made (`from`).
fn fogged_tints<'t>(
    running: Option<&game::world::World<'_>>,
    player: u8,
    tints: &'t [[u8; 3]],
    (fogged, light, from): (&'t mut Vec<[u8; 3]>, &mut Vec<u8>, &mut FoggedFrom),
    gpu: bool,
) -> &'t [[u8; 3]] {
    let Some(world) = running else {
        light.clear();
        *from = None;
        return tints;
    };
    // Whole-map sight (trigger player kinds 9 and 10, `notes/triggers.md` 4.7): all in sight.
    if world.sees_all(player) {
        light.clear();
        light.resize(tints.len(), 0xff);
        *from = None;
        return tints;
    }
    let now = (world.tick(), world.map().stamps(), player, tints.as_ptr() as usize, tints.len());
    let now = Some((now.0, now.1, now.2, now.3, now.4, gpu));
    let kept = *from == now && light.len() == tints.len();
    if kept && gpu {
        return tints;
    }
    if kept && fogged.len() == tints.len() {
        return fogged;
    }
    *from = now;
    if gpu {
        scene::fog_light(world, player, tints.len(), light);
        assert_eq!(light.len(), tints.len(), "a brightness per grid point");
        assert!(fogged.is_empty() || fogged.len() == tints.len(), "no stale darkened tints");
        return tints;
    }
    scene::fog(world, player, tints, (fogged, light));
    assert_eq!(fogged.len(), tints.len(), "a tint per grid point");
    assert_eq!(light.len(), tints.len(), "a brightness per grid point");
    fogged
}

/// With no scenario and no image, the game opens on its main menu (form 12), if the user's
/// interface databases are there.
fn opening_menu(options: &Options, backdrop: Option<&Image>) -> Option<menus::Menus> {
    if options.scenario.is_some() || options.random.is_some() || backdrop.is_some() {
        return None;
    }
    // The edge's clock seeds the setup's random choices (the map and a random epoch).
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| u32::try_from(d.as_secs() % u64::from(u32::MAX)).unwrap_or(1));
    let mut menu = menus::Menus::load(std::path::Path::new("."), seed);
    if let Some(menus) = menu.as_mut() {
        // The menus' music (`crate::menu_music`), decoded once and played by its own speaker.
        menus.music = Some(menu_music::MenuMusic::load(std::path::Path::new("."), options.muted()));
        // The logos and intro play first (`PlayIntroMovies_00538867`), before the main menu.
        let intro = !options.headless() && !options.no_intro;
        menus.intro =
            intro.then(|| movies::Intro::new(std::path::Path::new("."), !options.muted()));
        if let Some(screen) = &options.menus {
            menus.played_as.clone_from(&options.played_as);
            menus.open_at(screen);
            options.refusal.iter().for_each(|id| menus.show_refusal(*id));
        }
        if let Some(name) = &options.lan {
            let opened =
                won::lan::LanSession::open(std::path::Path::new("."), name, display::frame());
            menus.lan = opened.map_err(|e| eprintln!("the LAN screen: {e}")).ok();
            // `-hostgame` or `-joinbyip` (`command_line`): hosting or joining at once.
            if let (Some(lan), Some(command)) = (menus.lan.as_mut(), &options.lan_command) {
                lan.command(name, command);
            }
        }
    }
    assert!(options.scenario.is_none(), "a menu only without a scenario");
    assert!(backdrop.is_none(), "and without an image to show");
    assert!(menu.as_ref().is_none_or(|m| m.current().has_backgrounds()), "a menu with art");
    menu
}

/// [`idle_frame`], saved when F9 asks for it under `here`.
fn idle_picture(
    menus: (Option<&mut menus::Menus>, Option<&Image>),
    (input, frames, read_back): (Input<'_>, u64, bool),
    frame: (&mut scene::Frame, &mut Timings),
    (pictures, here, pixels): (&mut screenshots::Keys, &std::path::Path, &mut [u32]),
) -> Option<display::Situation> {
    let shot = pictures.asked(input.events, false);
    let going = idle_frame(menus, (input, frames, read_back || shot.is_some()), frame, pixels);
    if shot.is_some() {
        screenshots::save_frame(here, pixels);
    }
    assert!(shot.is_none_or(|s| s == screenshots::Shot::Shown), "no map behind a menu");
    going
}

/// A frame with no scenario: the main menu if there is one, else the image or the test card.
/// With a GPU (attached only for a menu), the menu's forms are recorded as quads over a
/// cleared frame and shown from the GPU, as a game's interface is; `pixels` are then read back
/// only when `read_back`.
fn idle_frame(
    (menu, backdrop): (Option<&mut menus::Menus>, Option<&Image>),
    (input, frames, read_back): (Input<'_>, u64, bool),
    (frame, timings): (&mut scene::Frame, &mut Timings),
    pixels: &mut [u32],
) -> Option<display::Situation> {
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    if let Some(menu) = menu {
        if let Some(intro) = menu.intro.as_mut() {
            frame.resize(display::frame());
            let cleared = frame.begin_cleared(0);
            assert_eq!(cleared, frame.uses_gpu(), "a GPU's frame starts cleared");
            let mut canvas = Canvas { quads: frame.quads(), pixels: &mut *pixels };
            if intro.frame(input.events, &mut canvas, display::frame()) {
                if frame.present(pixels, None, read_back) {
                    timings.lap(Stage::Present);
                }
                return Some(display::Situation { awake: true, ..display::Situation::default() });
            }
            menu.intro = None;
        }
        menu.play_music();
        // The menus' clock, for a held arrow's repeats: the frames, paced at 60 a second.
        let now = frames.saturating_mul(1000) / 60;
        frame.resize(display::frame()); // a resolution chosen since the last frame
        let cleared = frame.begin_cleared(0);
        assert_eq!(cleared, frame.uses_gpu(), "a GPU's frame starts cleared");
        let mut canvas = Canvas { quads: frame.quads(), pixels: &mut *pixels };
        let going = main_menu(menu, (input, now), &mut canvas);
        // A room waits for people without anyone touching the mouse.
        let awake = menu.lan.is_some();
        if frame.present(pixels, None, read_back) {
            timings.lap(Stage::Present);
        }
        return going.then_some(display::Situation { awake, ..display::Situation::default() });
    }
    assert!(!frame.uses_gpu(), "a GPU only for a scene or a menu");
    assert!(menu.is_none(), "no menu to draw");
    draw(pixels, backdrop, frames, input.mouse);
    // Escape no longer leaves the viewer: Command-Q or closing the window does.
    assert!(pixels.len() as u64 == u64::from(display::frame().0) * u64::from(display::frame().1));
    Some(display::Situation::default())
}

/// A menu frame: the form showing, with its backgrounds, buttons and captions; its buttons
/// lead between the menus, and Exit Game quits. Escape does nothing: no menu form of the original
/// binds it (the chat line's is its only Escape hot key, `session::Escape`) **[likely]**.
/// Returns whether to go on.
fn main_menu(
    menus: &mut menus::Menus,
    (input, now): (Input<'_>, u64),
    pixels: &mut Canvas<'_>,
) -> bool {
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    pixels.fill(0);
    let size = display::frame();
    // A message box over the menus takes every click while it shows.
    let modal = menus.answer_message(input.events, size);
    let events: &[Event] = if modal { &[] } else { input.events };
    if let Some(lan) = menus.lan.as_mut() {
        lan.frame(input.events, size);
        lan.present(pixels, size);
        // Logout: the lobby closes and the main menu shows again.
        if lan.take_closed() {
            menus.lan = None;
            return true;
        }
        // The room started and connected: the menus close and the game is built and played.
        menus.lan_started = lan.take_started();
        menus.play_presses();
        return menus.lan_started.is_none();
    }
    menus.draw_below(size, pixels);
    menus.dress_setup();
    let menu = menus.current();
    menu.track_press(events, size);
    let under = menus.underlay();
    let drawn = menu.draw_over(display::frame().0, display::frame().1, (false, under), pixels);
    assert!(drawn > 0, "the menu draws its backgrounds");
    assert!(
        drawn <= 8 * display::frame().0 * display::frame().1,
        "backgrounds overlap a little at most"
    );
    let titles = menus.caption_titles();
    let titles: Vec<(u32, &str)> = titles.iter().map(|(c, t)| (*c, t.as_str())).collect();
    let menu = menus.current();
    menu.draw_captions_with(size, pixels, &titles);
    if menus.showing == hud::MAIN_MENU_FORM {
        menu.draw_number((hud::VERSION_LABEL, hud::VERSION, hud::Align::Left), size, pixels);
    }
    if menus.showing == menus::SETTINGS_FORM {
        for (label, text) in settings_screen::numbers(menu) {
            menu.draw_number((label, &text, hud::Align::Left), size, pixels);
        }
    }
    let mut outcome = menus::Outcome::Stay;
    if let Some(settings) = menus.setup_frame(events, size, pixels) {
        outcome = menus::Outcome::StartRandom(settings);
    }
    let rows = menus.list_frame(events, (input.mouse, now), size, pixels);
    let double_pressed = menus.take_double_click();
    menus.campaign_frame(events, size, pixels);
    menus.campaign_hover(input.mouse, size, pixels);
    menus.tools_frame(events, (input.mouse, now), size, pixels);
    assert!(rows <= display::frame().1, "a screen's rows at most");
    menus.settings_frame(events, size);
    menus.video_tab_frame(events, size, pixels);
    menus.campaign_editor_frame((events, input.mouse, now), size, pixels);
    let pressed = menus.current().clicked(events, size).or(double_pressed);
    if let Some(control) = pressed {
        outcome = menus.press(control);
    }
    menus.draw_message(size, pixels);
    menus.draw_tip((input.mouse, now), size, pixels);
    menus.play_presses();
    assert!(outcome == menus::Outcome::Stay || !input.events.is_empty(), "only input acts");
    if matches!(outcome, menus::Outcome::Start(_) | menus::Outcome::StartRandom(_)) {
        menus.keep_difficulty();
    }
    match &outcome {
        menus::Outcome::Start(scenario) => {
            // A saved game resumes where it was saved (`--saved-game`); a scenario starts.
            let saved = scenario
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(menus::SAVED_GAME_EXTENSION));
            let flag = if saved { "--saved-game" } else { "--scenario" };
            start_game((flag, scenario.as_os_str()), !saved, menus.difficulty());
        }
        menus::Outcome::StartRandom(settings) => {
            start_game(("--random-map", std::ffi::OsStr::new(&settings.encode())), false, 1);
        }
        menus::Outcome::Edit(scenario) => {
            start_game(("--edit", scenario.as_os_str()), false, 1);
        }
        menus::Outcome::Stay | menus::Outcome::Quit => {}
    }
    outcome == menus::Outcome::Stay
}

/// Starts a game: for now a new run of this program with `argument` (`--scenario` and its path,
/// `--random-map` and its settings, or `--edit` and a scenario for the editor), the menus
/// closing behind it (a game loads as it starts); a scenario with `briefing` shows its briefing
/// first (`--briefing`) and takes the menus' `difficulty` (`--difficulty`); a random map's
/// settings carry their own.
fn start_game((flag, value): (&str, &std::ffi::OsStr), briefing: bool, difficulty: u8) {
    assert!(
        matches!(flag, "--scenario" | "--saved-game" | "--random-map" | "--edit"),
        "a game or the editor to start"
    );
    assert!(!value.is_empty(), "what to start");
    assert!(value.len() < 4096, "a path or the settings, not more");
    let arguments = if flag == "--scenario" {
        game_flow::scenario_arguments(value, (briefing, difficulty))
    } else {
        let mut arguments = vec![std::ffi::OsString::from(flag), value.to_os_string()];
        if flag == "--saved-game" {
            // Its triggers compare the menus' difficulty too ([`trigger_level`]).
            arguments.push(std::ffi::OsString::from("--difficulty"));
            arguments.push(std::ffi::OsString::from(difficulty.to_string()));
        }
        arguments
    };
    let started = failure::start_again(arguments);
    assert!(!briefing || flag == "--scenario", "only a scenario is briefed");
    if let Err(e) = started {
        eprintln!("start {}: {e}", value.to_string_lossy());
    }
}

/// Which help string the mouse is on in the in-game panel: a control's own, else a command
/// panel square's or an upgrade button's.
fn resting(dressing: &hud::Dressing<'_>, mouse: (i32, i32)) -> Option<session::Hover> {
    use session::Hover;
    let panels = dressing.panels.as_ref()?;
    let spot = match panels.panel_at(mouse, display::frame()) {
        hud::PanelSpot::Square(slot) => Some(Hover::Square(slot)),
        hud::PanelSpot::Upgrade(index) => Some(Hover::Upgrade(index)),
        hud::PanelSpot::Portrait(upper) => Some(Hover::Portrait(upper)),
        hud::PanelSpot::Nothing => None,
    };
    let own = panels.tooltip_at(mouse, display::frame()).map(Hover::Help);
    assert!(own.is_none() || dressing.panels.is_some(), "help comes from the panel");
    assert!(mouse.0 >= 0 || spot.is_none(), "an unseen mouse is nowhere");
    own.or(spot)
}

/// Draws the tool tip of what the mouse rests on (`crate::tool_tips`): the open form's, the
/// summary's, or with neither the in-game panel's.
fn help(
    session: &mut session::Session,
    (dressing, playing): (
        &hud::Dressing<'_>,
        Option<(&game::world::World<'_>, &select::Selection)>,
    ),
    mouse: (i32, i32),
    pixels: &mut Canvas<'_>,
) {
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    let now = session.now_ms();
    let summary = session.summary.map(|screen| screen.form());
    let covered = session.message.is_some();
    if let Some(open) = session.open.or(summary) {
        session.tips.panel = tool_tips::Rest::default();
        if let Some(form) = dressing.forms.get(&open) {
            let own = (open == hud::OPTIONS_FORM)
                .then(|| briefing::exit_tip(session, form.strings()))
                .flatten();
            let shown = ((open, form), covered);
            let rest = &mut session.tips.form;
            tool_tips::show(rest, shown, own.as_ref(), (mouse, now), display::frame(), pixels);
        }
        return;
    }
    session.tips.form = tool_tips::Rest::default();
    let Some(panels) = dressing.panels.as_ref() else { return };
    let over = resting(dressing, mouse).filter(|_| !covered);
    let Some((spot, at)) = session.tips.panel.follow(over, (now, panels.help_delay()), mouse)
    else {
        return;
    };
    let text = match spot {
        session::Hover::Help(index) => panels.help_string(index).unwrap_or_default().to_owned(),
        _ => playing.map_or(String::new(), |p| {
            let given = &session.presentation.class_names;
            panel_help(p, (dressing, panels, given), (spot, session.squares.entries()))
        }),
    };
    if panels.help_covers((&text, at), mouse, display::frame()) {
        session.tips.panel.dismiss();
        return;
    }
    let written = panels.draw_help_text(&text, at, display::frame(), pixels);
    assert!(written <= 2 * display::frame().0 * display::frame().1, "a small box");
}

/// The help string of the command panel square or upgrade button `spot`
/// (`crate::help_text`): a square's and an upgrade button's for the selection's panel unit, none
/// for another player's unit looked at.
fn panel_help(
    (world, selection): (&game::world::World<'_>, &select::Selection),
    (dressing, panels, given): (&hud::Dressing<'_>, &hud::Hud, &help_text::GivenNames),
    (spot, entries): (session::Hover, &[panel::Entry]),
) -> String {
    let dll = panels.strings();
    let panel_unit = selection.panel_unit(world);
    match spot {
        session::Hover::Square(slot) => {
            let (Some(unit), Some(_)) = (panel_unit, dressing.buttons.as_ref()) else {
                return String::new();
            };
            let Some(entry) = entries.iter().find(|e| e.slot == slot) else {
                return String::new();
            };
            let (techs, names) = panels.help_names();
            let names = (dll, techs, names);
            help_text::square((world, selection.player, unit), entry, names, given)
        }
        session::Hover::Upgrade(index) => {
            // `GetHelpString` 006405bd reads the selection's first unit and gives no text
            // with the selection empty, so another player's unit looked at has none.
            let Some(found) = panel_unit.and_then(|u| world.unit(u)) else {
                return String::new();
            };
            let seen = (selection.player, found.owner);
            let buttons = panel::box_buttons(world, seen, found.id);
            let Some(stat) = buttons.get(usize::from(index)).map(|b| b.stat) else {
                return String::new();
            };
            assert!(index < 9, "one of nine buttons");
            help_text::upgrade(world, (found.owner, found.id), stat, dll)
        }
        session::Hover::Portrait(upper) => {
            let Some(unit) = selection.selected.first().copied() else { return String::new() };
            let (techs, names) = panels.help_names();
            help_text::portrait((world, selection.player, unit), upper, (dll, techs, names))
        }
        session::Hover::Help(_) => String::new(),
    }
}

/// The chat log in the main game form's chat lines (`crate::chat_log`), moved under the
/// message label while it shows a message (`EEUIFMainGame::SetChatTop` 0064fb04, from
/// `ShowMessage_0064e711`: the label's height plus 5, rounded). A speaker is named by the
/// session's labels and coloured by the player's colour.
fn draw_said(
    dressing: &hud::Dressing<'_>,
    (session, person): (&session::Session, u8),
    pixels: &mut Canvas<'_>,
) {
    let Some(panels) = dressing.panels.as_ref() else { return };
    let message = session.presentation.message().is_some();
    let label = panels.dialog_places(display::frame()).map(|(place, _)| place);
    let margin = label.filter(|_| message).map_or(0.0, |l| (l.bottom - l.top + 5.0).round());
    let speaker = |who: chat_log::Speaker| {
        let player = match who {
            chat_log::Speaker::Game => return (String::new(), 0x00ff_ffff),
            chat_log::Speaker::Tagged => return (session.dropped.tag().to_owned(), 0x00ff_ffff),
            chat_log::Speaker::Person => person,
            chat_log::Speaker::Player(p) => p,
        };
        let name =
            session.labels.get(&player).map_or_else(|| format!("Player {player}"), |l| l.0.clone());
        let [r, g, b] = dressing.players.get(usize::from(player)).copied().unwrap_or([255; 3]);
        (name, u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
    };
    let now = (session.now_ms(), margin);
    let drawn = panels.draw_chat_log(&session.chat_log, now, &speaker, display::frame(), pixels);
    assert!(drawn as usize <= chat_log::SLOTS, "six lines at most");
    assert!(margin >= 0.0, "moved down, never up");
}

/// The status box of the selection and the top bar's epoch title, in the in-game form `p`.
fn draw_status(
    p: &hud::Hud,
    (world, selection, session): (&game::world::World<'_>, &select::Selection, &session::Session),
    dressing: &hud::Dressing<'_>,
    epoch: Option<u8>,
    pixels: &mut Canvas<'_>,
) {
    let owner = selection.shown().iter().find_map(|id| world.unit(*id)).map(|u| u.owner);
    let civilization = owner.and_then(|o| session.labels.get(&o)).map_or("", |l| l.1.as_str());
    if let Some(epoch) = epoch {
        p.draw_title(epoch, display::frame(), pixels);
    }
    let first = selection.shown().iter().find_map(|id| world.unit(*id));
    let names = &session.presentation.class_names;
    let given = first.and_then(|u| names.get(&(u.owner, u.class))).map(String::as_str);
    let shown = (civilization, dressing.buttons.as_ref(), selection.player, given);
    let texts = p.draw_unit_info(world, selection.shown(), shown, display::frame(), pixels);
    assert!(texts <= hud::STATUS_TEXTS_MAX, "the box's texts");
    assert!(owner.is_some() || texts == 0, "a box only for a selection");
}

/// Draws the game clock label in the mode F11 left it (`crate::clock`): the game's speed and
/// game time, or the frame rate; nothing when hidden. Returns whether it drew.
fn draw_clock(
    panels: &hud::Hud,
    world: &game::world::World<'_>,
    session: &session::Session,
    pixels: &mut Canvas<'_>,
) -> bool {
    let text = match session.clock_mode {
        clock::Mode::Hidden => return false,
        clock::Mode::Time => {
            // The game speed and the game clock (`+0x94`), as the original formats them.
            clock::time_text(world.speed(), world.game_clock().milliseconds())
        }
        clock::Mode::FrameRate => {
            let Some(word) = panels.frame_rate_word() else { return false };
            clock::frame_rate_text(word, session.frame_rate.rate)
        }
    };
    assert!(!text.is_empty(), "a shown clock says something");
    assert_ne!(session.clock_mode, clock::Mode::Hidden, "hidden draws nothing");
    panels.draw_clock(&text, display::frame(), pixels)
}

/// Draws what lies over the scene under the panels: the selection's health bars, the
/// drag's box, and a building's footprint while one is being placed.
fn on_the_ground(
    (selection, session): (&select::Selection, &session::Session),
    world: &game::world::World<'_>,
    (camera, dressing, mouse): (&view::scene::Camera, &hud::Dressing<'_>, (i32, i32)),
    pixels: &mut Canvas<'_>,
) {
    let hovered = hovered_unit((selection, session), world, dressing, (camera, mouse));
    selection.health_bars(world, camera, (display::frame(), hovered), pixels);
    unit_name((selection, session), world, (camera, dressing, hovered), pixels);
    selection.draw_drag_box(display::frame(), pixels);
    let ghost = session.ghost.filter(|_| matches!(session.aim, Some(panel::Aim::Build { .. })));
    if let Some(ghost) = ghost {
        // The lines' phase, as the area effect's outline marches (`DAT_008d2b90`).
        let (cycle, now) = (1_000.0 / view::area_lines::PHASE_SPEED, session.now_ms());
        #[allow(clippy::cast_precision_loss, reason = "a share of a cycle")]
        let phase = (now % 5_000) as f32 / cycle % 1.0;
        for footprint in placement::footprints(world, selection.player, &ghost) {
            let view = (camera, display::frame(), phase);
            placement::draw_footprint(&footprint, world, view, pixels);
        }
    }
    assert!(ghost.is_none() || session.aim.is_some(), "a footprint only while placing");
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
}

/// The sounds as the top bar's buttons begin to blink: the civilization's `points` given by a
/// trigger, and a changed page of the briefing.
fn alert_sounds(
    dressing: &hud::Dressing<'_>,
    points: Option<u16>,
    (session, speaker): (&mut session::Session, &mut speaker::Speaker<'_>),
) {
    let paged = std::mem::take(&mut session.briefing.sounding).then_some(briefing::PAGE_SOUND);
    for sound in [points, paged].into_iter().flatten() {
        if let Some(entry) = dressing.sounds.entry(sound) {
            speaker.play(&entry.name);
        }
    }
    assert!(!session.briefing.sounding, "heard once");
    assert!(points.is_none_or(|p| p == civ_in_game::POINTS_SOUND), "the points' own");
}

/// The sounds tech effects of kind 11 played in the frame's ticks (`TechEffectPlaySound`
/// 005baebf, `game::tech_sound`), each the `dbsounds` record at its position, at full volume
/// and unpanned (`FUN_004d4a51`); a position with no record plays nothing.
fn tech_sounds(
    dressing: &hud::Dressing<'_>,
    world: &mut game::world::World<'_>,
    speaker: &mut speaker::Speaker<'_>,
) {
    let sounds = world.take_tech_sounds();
    for &position in sounds.positions() {
        if let Some(entry) = dressing.sounds.entry(position) {
            speaker.play(&entry.name);
        }
    }
    assert!(world.take_tech_sounds().positions().is_empty(), "heard once");
    assert!(sounds.positions().len() <= game::tech_sound::OUTBOX_MAX, "bounded");
}

/// The options button blinks once the game is over (`EndGame_00545d2a`), from the moment the
/// session saw the end.
fn blink_options(session: &session::Session, dressing: &hud::Dressing<'_>) {
    let Some(p) = dressing.panels.as_ref() else { return };
    let blinking = session.ended_ms.map(|at| {
        let elapsed = session.now_ms().saturating_sub(at);
        (hud::OPTIONS_BUTTON, hud::blink_opacity(elapsed))
    });
    let civ = session.civ.blink(session.now_ms());
    let briefing = session.briefing.blink(session.now_ms());
    p.set_blinking([
        blinking,
        civ.map(|opacity| (hud::CIV_BUTTON, opacity)),
        civ.map(|opacity| (hud::CIV_ALERT, opacity)),
        briefing.map(|opacity| (form_update::BRIEFING_BUTTON, opacity)),
        briefing.map(|opacity| (form_update::BRIEFING_ALERT, opacity)),
    ]);
    assert!(blinking.is_none() || session.presentation.over.is_some(), "only at the end");
}

/// "GAME PAUSED" at the top right while paused, as the in-game form shows it; once the game is
/// over, the result in the same label (`FUN_0064fd4e`'s order: the pause first).
fn draw_notice(session: &session::Session, dressing: &hud::Dressing<'_>, pixels: &mut Canvas<'_>) {
    match (dressing.panels.as_ref(), network_pause::shown(session), session.presentation.over) {
        (Some(p), true, _) => _ = p.draw_paused(display::frame(), pixels),
        (Some(p), false, Some(_)) => {
            _ = p.draw_notice(&session.presentation.headline, display::frame(), pixels);
        }
        _ => {}
    }
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "the frame");
}

/// The unit under the mouse over the world (`FillRenderRecord_00502622`'s `param_4`): none over
/// the panels or an open form.
/// The owner's name over the hovered unit of another player (`crate::unit_names`).
fn unit_name(
    (selection, session): (&select::Selection, &session::Session),
    world: &game::world::World<'_>,
    (camera, dressing, hovered): (&view::scene::Camera, &hud::Dressing<'_>, Option<u32>),
    pixels: &mut Canvas<'_>,
) -> u32 {
    let Some(unit) = selection.hovered_record(world, hovered) else { return 0 };
    if !unit_names::speaks(unit.owner, selection.player, unit.action) {
        return 0;
    }
    let size = display::frame();
    let Some(point) = selection.bar_point(world, (camera, size), unit) else { return 0 };
    let Some(font) = dressing.panels.as_ref().and_then(hud::Hud::unit_name_font) else { return 0 };
    let name = unit_names::owner_name(&session.labels, unit.owner, world.is_human(unit.owner));
    let [r, g, b] = dressing.players.get(usize::from(unit.owner)).copied().unwrap_or([255; 3]);
    let colour = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    let side_panel = !selection.selected.is_empty();
    let mut frame = pixels.frame(size.0, size.1);
    // The health rows: the unit's own and its passengers', a friend's alone.
    let aboard = selection.passengers_health(world, unit).len();
    let rows = 1 + u32::try_from(aboard).expect("a transport's few");
    let drawn = unit_names::draw(&font, (name, colour), (point, rows), side_panel, &mut frame);
    assert!(drawn <= 2, "one clip or both");
    assert!(unit.owner != selection.player, "another player's unit");
    drawn
}

fn hovered_unit(
    (selection, session): (&select::Selection, &session::Session),
    world: &game::world::World<'_>,
    dressing: &hud::Dressing<'_>,
    (camera, mouse): (&view::scene::Camera, (i32, i32)),
) -> Option<u32> {
    let over_panels = dressing.panels.as_ref().is_some_and(|p| p.covers(display::frame(), mouse));
    let hovered = (!over_panels && session.open.is_none())
        .then(|| selection.under(world, camera, display::frame(), mouse).1)
        .flatten();
    assert!(hovered.is_none() || !over_panels, "not under the panels");
    hovered
}

/// The in-game form's art follows the person's interface graphic (`crate::skin`).
fn set_form_art(
    running: Option<&game::world::World<'_>>,
    player: u8,
    dressing: &hud::Dressing<'_>,
) {
    let state = running.and_then(|w| w.player(player));
    if let (Some(p), Some(state)) = (dressing.panels.as_ref(), state) {
        p.set_graphic(state.interface_graphic);
    }
}

/// The main game form's controls its update hides now (`crate::form_update::hidden`), while a
/// game runs.
fn hide_in_game(session: &session::Session, running: bool, dressing: &hud::Dressing<'_>) {
    let Some(form) = dressing.panels.as_ref().filter(|_| running) else { return };
    let hidden = form_update::hidden(&session.story.pages[0], session.said.len());
    form.hide_captions(&hidden);
    assert!(hidden.len() <= 3, "the update's three controls at most");
}

/// Draws over the scene: the selection's outlines, then the in-game panels and the minimap.
fn overlay(
    (selection, session): (&select::Selection, &session::Session),
    running: Option<&game::world::World<'_>>,
    dressing: &hud::Dressing<'_>,
    (camera, mouse): (&view::scene::Camera, (i32, i32)),
    pixels: &mut Canvas<'_>,
) {
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    if let Some(game_world) = running {
        on_the_ground((selection, session), game_world, (camera, dressing, mouse), pixels);
    }
    let selected = !selection.shown().is_empty();
    set_form_art(running, selection.player, dressing);
    let epoch = running.and_then(|w| w.player(selection.player)).map(|p| p.epoch);
    blink_options(session, dressing);
    hide_in_game(session, running.is_some(), dressing);
    let written = dressing
        .panels
        .as_ref()
        .map_or(0, |p| p.draw(display::frame().0, display::frame().1, selected, pixels));
    if let (Some(p), Some(game_world)) = (dressing.panels.as_ref(), running) {
        assert!(!dressing.terrain.is_empty(), "a running world has a terrain palette");
        let players = &dressing.players;
        let palette = view::Palette { terrain: dressing.terrain, players, tints: &[] };
        let seen = (game_world, selection.player, session.remembered.all());
        p.draw_minimap(seen, palette, (camera, display::frame()), pixels);
        p.draw_labels(game_world, selection.player, display::frame(), pixels);
        let named = (&session.labels, dressing.players.as_slice());
        p.draw_countdowns(game_world, named, display::frame(), pixels);
        draw_status(p, (game_world, selection, session), dressing, epoch, pixels);
        draw_lower(p, (game_world, selection, session), dressing, pixels);
    }
    assert!(written as usize <= 4 * pixels.len(), "panels overlap a little at most");
    draw_notice(session, dressing, pixels);
    if let (Some(p), Some(game_world)) = (dressing.panels.as_ref(), running) {
        draw_clock(p, game_world, session, pixels);
    }
    draw_said(dressing, (session, selection.player), pixels);
    civ_in_game::draw(session, mouse, pixels);
    // The open form over everything.
    if let Some(form) = session.open.and_then(|f| dressing.forms.get(&f)) {
        if !form.has_backgrounds() {
            form.draw_backdrop(display::frame(), pixels);
        }
        // The scenario's map picture behind the briefing: a full background of the form
        // (`EEUIBMapBackground`, a `UIBFull` the opening adds), which the Map page uncovers by
        // hiding the title, the text and background 0x49 (`EEUIESIEMap::ProcessEvent` 005d7129).
        let on_map = session.open == Some(hud::BRIEFING_FORM) && session.page == hud::MAP_PAGE;
        let briefing = session.open == Some(hud::BRIEFING_FORM);
        let map = session.story.map.as_ref().filter(|_| briefing);
        let map = map.map(campaign_screen::Picture::view);
        if briefing {
            form.open_group(if on_map { hud::BRIEFING_MAP_GROUP } else { 0 });
            form.hide_captions(&briefing::hidden(&session.story, &session.briefing));
        }
        if session.open == Some(hud::OPTIONS_FORM) {
            form.hide_captions(&briefing::options_hidden(session));
        }
        form.draw_over(display::frame().0, display::frame().1, (false, map), pixels);
        let options_titles = options_titles(form, session);
        let titles: Vec<(u32, String)> =
            briefing_title(form, session).into_iter().chain(options_titles).collect();
        let titles: Vec<(u32, &str)> = titles.iter().map(|(c, t)| (*c, t.as_str())).collect();
        let captions = form.draw_captions_with(display::frame(), pixels, &titles);
        if session.open == Some(hud::CHAT_LOG_FORM) {
            let text = chat_history::form_text(session, selection.player, form.strings());
            let scroll = (&session.chat_scroll.lines, session.chat_scroll.scrolling.held());
            form.draw_text_area_from(&text, Some(scroll), display::frame(), pixels);
        }
        if session.open == Some(hud::BRIEFING_FORM) && !on_map {
            assert!(session.page < 3, "one of the three pages");
            let page = &session.story.pages[session.page];
            let scroll = (&session.briefing.lines, session.briefing.scrolling.held());
            form.draw_text_area_from(page, Some(scroll), display::frame(), pixels);
        }
        if let (Some(game_world), Some(hud::DIPLOMACY_FORM)) = (running, session.open) {
            let colours: Vec<[u8; 3]> = dressing.players.to_vec();
            let stock = session.tributes.stock.unwrap_or_else(|| {
                let held = game_world.player(selection.player).map(|p| p.stockpile);
                core::array::from_fn(|i| held.map_or(0, |h| h[i + 2]))
            });
            form.draw_diplomacy_status(
                (game_world, selection.player),
                (&session.labels, stock, &colours),
                display::frame(),
                pixels,
            );
            form.draw_diplomacy(
                (game_world, selection.player),
                (&session.allied, &session.labels, &colours),
                (session.chat_custom, &session.chat_boxes),
                display::frame(),
                pixels,
            );
            form.draw_tributes(
                (game_world, selection.player),
                &session.tributes.amounts,
                &colours,
                display::frame(),
                pixels,
            );
        }
        if session.open == Some(hud::CHAT_FORM) {
            let typed = (&session.typing, session.caret_on());
            let boxed = form.draw_text_box(typed, display::frame(), pixels);
            assert!(boxed || !form.has_backgrounds(), "the chat form has its text box");
        }
        draw_settings(form, session, pixels);
        draw_saves(form, session, pixels);
        assert!(captions < 1 << 12, "a form's captions");
        assert!(session.open.is_some_and(|f| f != hud::IN_GAME_FORM), "a form over the game");
    }
}

/// The Game Settings screen's words drawn in code over a game: the autosave sliders' numbers
/// on the interface tab, and on the video tab the warning that the resolution cannot change
/// in a game (`EEUIEGSEInGameOpen` 005c66f6 shows it). Returns the lines drawn.
fn draw_settings(form: &hud::Hud, session: &session::Session, pixels: &mut Canvas<'_>) -> u32 {
    if session.open != Some(menus::SETTINGS_FORM) {
        return 0;
    }
    let mut drawn = 0;
    for (label, text) in settings_screen::numbers(form) {
        drawn +=
            u32::from(form.draw_number((label, &text, hud::Align::Left), display::frame(), pixels));
    }
    if form.tab_shown() == Some(1) {
        let warning = message_box::string(form.strings(), settings_screen::WARNING_STRING);
        let place = (settings_screen::IN_GAME_WARNING, warning.as_str(), hud::Align::Centre);
        drawn +=
            u32::from(!warning.is_empty() && form.draw_number(place, display::frame(), pixels));
    }
    // The interface tab's network adapter combo, with the choice the screen holds.
    let lines = network_adapters::lines(form.strings(), &session.adapters);
    let held = session.settings_opened.as_ref().map_or(&session.options, |o| o);
    network_adapters::draw(form, &held.extra, &lines, display::frame(), pixels);
    assert!(drawn <= 3, "two numbers or the warning");
    assert!(form.tab_shown() != Some(1) || drawn <= 1, "the video tab's warning alone");
    drawn
}

/// The briefing's title: its page's word, as each page's button sets it, else the scenario's
/// name; none on the Map page, which hides the title (`EEUIESIEMap::ProcessEvent` 005d7129).
fn briefing_title(form: &hud::Hud, session: &session::Session) -> Option<(u32, String)> {
    let name = session.story.name.clone();
    if session.open != Some(hud::BRIEFING_FORM) {
        return Some((hud::BRIEFING_TITLE, name)).filter(|(_, n)| !n.is_empty());
    }
    if session.page == hud::MAP_PAGE {
        return Some((hud::BRIEFING_TITLE, String::new()));
    }
    let word = message_box::string(form.strings(), hud::BRIEFING_PAGE_TITLES[session.page.min(2)]);
    let title = if word.is_empty() { name } else { word };
    assert!(session.page < hud::MAP_PAGE, "a text page");
    Some((hud::BRIEFING_TITLE, title)).filter(|(_, t)| !t.is_empty())
}

/// The message box over the forms (`crate::message_box`), when one shows.
fn draw_message(dressing: &hud::Dressing<'_>, session: &session::Session, pixels: &mut Canvas<'_>) {
    let Some(shown) = session.message.as_ref() else { return };
    let drawn =
        dressing.panels.as_ref().map_or(0, |p| p.draw_message_box(shown, display::frame(), pixels));
    assert!(drawn <= 16 * display::frame().0 * display::frame().1, "a box over the frame");
    assert!(!shown.text.is_empty() || shown.labels.iter().any(Option::is_some), "something shows");
}

/// Draws one frame from the held keys, the mouse, the frame number, into the pixels; returns
/// what is on screen (whether a match is played, a dialog open over it), or none to stop.
type DrawFrame<'a> =
    dyn FnMut(Input<'_>, u64, &mut [u32], &mut Timings) -> Option<display::Situation> + 'a;

/// A frame's input: the keys held, the mouse's position, the events since the last frame, and
/// what the wheel and the middle button did over them.
#[derive(Clone, Copy)]
struct Input<'a> {
    held: &'a [u16],
    mouse: (i32, i32),
    events: &'a [Event],
    turns: hand::Turns,
}

/// Opens the window and runs frames until it closes, Command-Q, the frame says to stop, or the
/// frame limit:
/// polling input, drawing each frame with `draw_frame` (held keys, mouse, frame number,
/// pixels), presenting it, and pacing frames as [`frame_interval`] says.
fn event_loop(
    options: &Options,
    window: Option<Window>,
    draw_frame: &mut DrawFrame<'_>,
    (hide_cursor, drawn_with): (bool, preferences::Renderer),
) -> Result<String, String> {
    let Some(mut window) = window else {
        #[cfg(test)]
        if let Some(storm) = &options.storm {
            return storm.run(draw_frame);
        }
        let Some(count) = options.bench else { return capture_loop(options, draw_frame) };
        if options.endurance {
            return Ok(endurance_loop((count, options.sections), draw_frame));
        }
        let (report, pixels) = bench_loop((count, options.sections), draw_frame, drawn_with);
        // The last frame, written if asked: every benchmark draws the same frames.
        finish(options, &pixels, 0, Duration::from_secs(1))?;
        return Ok(report);
    };
    assert!(!options.headless(), "a benchmark or a capture draws with no window");
    // With a GPU each frame was shown from the GPU as it was drawn (`scene::Frame::present`).
    let shown_by_gpu = drawn_with.is_gpu();
    let mut timings = Timings::new(Timings::asked());
    assert_eq!(timings.on(), Timings::asked(), "timed live only when asked");
    assert_eq!(timings.frames(), 0, "no frames yet");
    assert_eq!(window.size(), display::frame(), "the window shows our frame size");
    let flags = (options.fullscreen, options.confine, options.monitor, options.resolution);
    let mut controls = display::Controls::start(&mut window, std::path::Path::new("."), flags);
    let mut mouse_options = mouse_options::Mouse::start(&mut window, std::path::Path::new("."));
    assert_eq!(window.size(), display::frame(), "the window scales the frame");
    // Made after the controls start, which may size the frame to the window.
    let mut pixels = vec![0u32; (display::frame().0 * display::frame().1) as usize];
    let (mut events, mut held, mut mouse, mut frames) =
        (Vec::new(), Vec::new(), (-1i32, -1i32), 0u64);
    let (mut hand, mut edge_poll) = (hand::Hand::default(), presses::EdgePoll::default());
    let started = session::clock();
    let mut repeat = key_repeat::Repeat::default();
    let kept = preferences::Preferences::load(std::path::Path::new("."));
    let interval = frame_interval(drawn_with, options.vsync.unwrap_or(kept.vsync), kept.max_fps);
    let mut deadline = started.nanoseconds() + interval.unwrap_or(0);
    assert!(interval.is_some() || drawn_with.is_gpu(), "software paced");
    assert!(kept.max_fps <= 1000, "a cap within reason");
    loop {
        timings.begin_frame();
        events.clear();
        window.poll(&mut events);
        mouse_options.frame(&mut window, &mut events, std::path::Path::new("."));
        let changed = controls.shortcuts(&mut window, &events);
        if changed.resized {
            // Only on a new size: a resize, full screen, a fixed resolution chosen.
            pixels = vec![0u32; (display::frame().0 * display::frame().1) as usize];
        }
        if changed.quit || !take_input(&events, &mut held, &mut mouse) {
            controls.finish(&window);
            return finish(options, &pixels, frames, started.elapsed());
        }
        repeat.retime(&mut events, &held, started.nanoseconds() / 1_000_000);
        let counts = window.take_counts();
        let mut turns = hand.take_counted(&events, counts);
        // The pointer waits where the grab began while the middle button holds the view.
        window.set_pointer_frozen(hand.grabbing());
        #[allow(clippy::cast_possible_truncation, reason = "the engine's 32-bit millisecond clock")]
        let now = (started.nanoseconds() / 1_000_000) as u32;
        // No edge scroll while the grab scroll holds the view: its state byte
        // (`DAT_009197a8 + 0xa4`, set by `EEUIEGrabScroll` 005c8f00) gates
        // `SetEdgeScrollDirections_004051a0`.
        let on_edge = hand::edge(&mut edge_poll, mouse, display::frame(), now);
        turns.edge = on_edge && !hand.grabbing();
        let input = Input { held: &held, mouse, events: &events, turns };
        let drawn = draw_frame(input, frames, &mut pixels, &mut timings);
        let playing = drawn.is_some_and(|s| s.playing) && hide_cursor;
        let situation = display::Situation { playing, ..drawn.unwrap_or_default() };
        controls.confine(&mut window, &events, situation);
        window.set_awake(situation.awake);
        // The game draws its own pointer over the frame; the system's arrow hides over it.
        let over = (0..display::frame().0 as i32).contains(&mouse.0)
            && (0..display::frame().1 as i32).contains(&mouse.1);
        window.set_cursor_hidden(hide_cursor && over);
        if drawn.is_none() {
            controls.finish(&window);
            return finish(options, &pixels, frames, started.elapsed());
        }
        if !shown_by_gpu {
            window.present(&pixels).map_err(|e| format!("present: {e:?}"))?;
        }
        timings.lap(Stage::Present);
        assert!(!timings.on() || timings.frames() < timing::LIVE_FRAMES, "reported in time");
        timings.end_frame();
        if timings.on() && timings.frames() >= timing::LIVE_FRAMES {
            eprintln!("{}", timings.report());
            timings.reset();
        }
        frames += 1;
        assert!(frames > 0);
        if options.frames.is_some_and(|max| frames >= max) {
            return finish(options, &pixels, frames, started.elapsed());
        }
        // A window nobody can see has no display to wait for: the clock paces it.
        if let Some(interval) = interval.or_else(|| window.hidden().then_some(FRAME_NANOSECONDS)) {
            deadline = rest_to_deadline(started.nanoseconds(), deadline, interval);
        }
    }
}

/// Sleeps until the frame due at `deadline` (frames `interval` apart, as [`pace`] keeps them).
/// Returns the next frame's deadline.
fn rest_to_deadline(now: u64, deadline: u64, interval: u64) -> u64 {
    let (rest, next) = pace(now, deadline, interval);
    assert!(rest <= interval, "a frame's rest at most");
    assert!(next > now, "the next frame is ahead");
    if rest > 0 {
        std::thread::sleep(Duration::from_nanos(rest));
    }
    next
}

/// Follows a frame's events: the keys held and the mouse's place. False when the window closed
/// (Escape never quits: see `session::Escape`; Command-Q is the display's shortcut).
fn take_input(events: &[Event], held: &mut Vec<u16>, mouse: &mut (i32, i32)) -> bool {
    for event in events {
        match *event {
            Event::Closed => return false,
            Event::KeyDown(key) if !held.contains(&key) => held.push(key),
            Event::KeyUp(key) => held.retain(|k| *k != key),
            // Keys let go while away are never reported up: hold none on coming back.
            Event::Focus(false) => held.clear(),
            Event::MouseMoved { x, y } => *mouse = (x, y),
            _ => {}
        }
    }
    assert!(events.iter().all(|e| *e != Event::Closed), "the window still open");
    assert!(held.iter().all(|k| held.iter().filter(|h| *h == k).count() == 1), "once each");
    assert!(held.len() <= 256, "a key is held once");
    assert!(!events.contains(&Event::Focus(false)) || held.len() <= events.len(), "cleared");
    true
}

/// Frames drawn before a benchmark's timing starts: the first frame takes the world's starting
/// snapshot and loads the effects, which a running game does once.
const BENCH_WARM_UP_FRAMES: u64 = 10;

/// Draws `--frames N` frames (when not given, as many as `--input` takes, or one) with no
/// window, each playing a 60th of a second, and writes the last to the capture: a capture never
/// opens a window. The input is the script's (`crate::input_script`); without one, the mouse
/// rests mid-screen.
fn capture_loop(options: &Options, draw_frame: &mut DrawFrame<'_>) -> Result<String, String> {
    assert!(options.capture.is_some() && options.bench.is_none(), "a capture, not a benchmark");
    let count = options.frames.unwrap_or(options.input.frames()).max(1);
    let mut pixels = vec![0u32; (display::frame().0 * display::frame().1) as usize];
    let mut timings = Timings::new(false);
    let mut mouse = (display::frame().0 as i32 / 2, display::frame().1 as i32 / 4);
    let mut held = Vec::new();
    let mut drawn = 0u64;
    for frame in 0..count {
        let events = options.input.events(frame);
        let open = take_input(&events, &mut held, &mut mouse);
        assert!(open, "a script closes no window");
        let input = Input { held: &held, mouse, events: &events, turns: hand::Turns::default() };
        if draw_frame(input, frame, &mut pixels, &mut timings).is_none() {
            break;
        }
        options.input.captures(frame).try_for_each(|path| write_frame(path, &pixels))?;
        drawn += 1;
    }
    assert!(drawn <= count, "no more frames than asked");
    assert!(options.headless() && options.muted(), "a capture is headless and silent");
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    #[allow(clippy::cast_precision_loss, reason = "a frame count")]
    let played = Duration::from_nanos(drawn.saturating_mul(FRAME_NANOSECONDS));
    finish(options, &pixels, drawn, played)
}

/// `--endurance`: `count` frames of a tick each with no window (`crate::endurance`), the mouse
/// resting mid-screen.
fn endurance_loop((count, sections): (u64, bool), draw_frame: &mut DrawFrame<'_>) -> String {
    let mut pixels = vec![0u32; (display::frame().0 * display::frame().1) as usize];
    let mouse = (display::frame().0 as i32 / 2, display::frame().1 as i32 / 4);
    let input = Input { held: &[], mouse, events: &[], turns: hand::Turns::default() };
    assert!(mouse.0 > 0 && mouse.1 > 0, "the mouse rests on the frame");
    let report = endurance::run(count, sections, &mut |frame, timings| {
        draw_frame(input, frame, &mut pixels, timings).is_some()
    });
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    // The run's own saves have served: none is left when none was made, which is no error.
    save_writer::finish();
    let _ = std::fs::remove_dir_all(endurance::saves_folder());
    report
}

/// Draws `count` frames with no window and no input but the mouse resting mid-screen, each
/// playing a 60th of a second of game time (`session::Session::fixed_frame`), and reports the
/// time of each stage a frame, after [`BENCH_WARM_UP_FRAMES`] frames of warming up. There is no
/// window: in software the present stage reads zero; with a GPU it is the overlay drawn over
/// the scene and the wait for the GPU to finish the frame before (one frame in flight, as a
/// window's double buffering has it: a frame costs the slower of its CPU's and its GPU's work),
/// and the last frame is read back to hash. With OpenGL's timer queries the GPU's own time for
/// each frame is reported too.
fn bench_loop(
    (count, sections): (u64, bool),
    draw_frame: &mut DrawFrame<'_>,
    drawn_with: preferences::Renderer,
) -> (String, Vec<u32>) {
    assert!(count > 0, "frames to time");
    assert!(Some(drawn_with) == preferences::Renderer::named(drawn_with.name()), "named");
    let mut pixels = vec![0u32; (display::frame().0 * display::frame().1) as usize];
    let mut timings = Timings::new(true).with_sections(sections);
    let mouse = (display::frame().0 as i32 / 2, display::frame().1 as i32 / 4);
    let input = Input { held: &[], mouse, events: &[], turns: hand::Turns::default() };
    assert!(timings.on() && timings.frames() == 0, "a benchmark times from nothing");
    assert_eq!(timings.sections(), sections, "sections timed as asked");
    assert!(
        mouse.0 < display::frame().0 as i32 && mouse.1 < display::frame().1 as i32,
        "the mouse rests on the frame"
    );
    for frame in 0..BENCH_WARM_UP_FRAMES + count {
        if frame == BENCH_WARM_UP_FRAMES {
            timings.reset();
        }
        timings.begin_frame();
        if draw_frame(input, frame, &mut pixels, &mut timings).is_none() {
            break;
        }
        timings.end_frame();
    }
    assert!(timings.frames() <= count, "only the timed frames");
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize, "a whole frame");
    // The last frame's FNV-1a hash: an optimisation that keeps it keeps the pixels.
    let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, pixel| {
        (hash ^ u64::from(*pixel)).wrapping_mul(0x0100_0000_01b3)
    });
    assert_ne!(hash, 0, "an FNV digest of a frame");
    let report = format!(
        "{} x {}, {}, last frame {hash:016x}, {}",
        display::frame().0,
        display::frame().1,
        drawn_with.name(),
        timings.report()
    );
    (report, pixels)
}

/// How long to rest at `now` before the frame due at `deadline` (both in nanoseconds on the
/// platform's clock), and the next frame's deadline, for frames `interval` apart. Deadlines
/// advance a frame at a time, so the rate holds without drift; a frame more than a whole frame
/// late starts the schedule afresh from now rather than rushing frames to catch up.
fn pace(now: u64, deadline: u64, interval: u64) -> (u64, u64) {
    assert!(interval > 0, "frames some time apart");
    let (rest, next) = if now < deadline {
        (deadline - now, deadline + interval)
    } else if now - deadline <= interval {
        (0, deadline + interval)
    } else {
        (0, now + interval)
    };
    assert!(rest == 0 || now + rest == deadline, "a rest until the deadline, or none");
    assert!(next > now, "the next frame is ahead");
    assert!(next - now <= rest + interval, "and a frame after the rest at most");
    (rest, next)
}

/// How far apart the event loop paces frames, or `None` when it does not pace them: a GPU (OpenGL or Metal) with
/// vertical sync waits for the display's refresh in its swap, so the loop adds no wait of its
/// own; a GPU without it runs as fast as it can, or at `max_fps` when that is set; the
/// software renderer, whose present never waits, keeps 60 a second unless `max_fps` says
/// otherwise. A benchmark has no window and never paces. The simulation's 50 ms ticks run on
/// their own clock (`sim::advance`), whatever the frame rate.
fn frame_interval(drawn_with: preferences::Renderer, vsync: bool, max_fps: u32) -> Option<u64> {
    let capped = (max_fps > 0).then(|| 1_000_000_000 / u64::from(max_fps));
    let interval = match drawn_with {
        preferences::Renderer::OpenGl | preferences::Renderer::Metal if vsync => None,
        preferences::Renderer::OpenGl | preferences::Renderer::Metal => capped,
        preferences::Renderer::Software => Some(capped.unwrap_or(FRAME_NANOSECONDS)),
    };
    assert!(interval.is_none_or(|i| i >= 1_000_000), "at most a thousand frames a second");
    assert!(drawn_with.is_gpu() || interval.is_some(), "software paced");
    interval
}

/// Writes the last frame if asked, and reports the frame rate.
fn finish(
    options: &Options,
    pixels: &[u32],
    frames: u64,
    elapsed: Duration,
) -> Result<String, String> {
    if let Some(path) = &options.capture {
        write_frame(path, pixels)?;
    }
    assert_eq!(pixels.len(), (display::frame().0 * display::frame().1) as usize);
    Ok(report(frames, elapsed))
}

/// Writes the frame in `pixels` to the BMP file `path`.
fn write_frame(path: &str, pixels: &[u32]) -> Result<(), String> {
    let (width, height) = display::frame();
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
    let of_pixel = |c: &u32| {
        let [_, r, g, b] = c.to_be_bytes();
        [r, g, b]
    };
    let mut rgb: Vec<[u8; 3]> = pixels.iter().map(of_pixel).collect();
    let image = view::Image { width, height, pixels: &mut rgb };
    let mut file = vec![0u8; view::bmp_bytes(width, height) as usize];
    let written = view::write_bmp(&image, &mut file);
    assert_eq!(written, file.len(), "the whole file");
    std::fs::write(path, &file).map_err(|e| format!("{path}: {e}"))
}

fn report(frames: u64, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f64().max(1.0e-9);
    assert!(seconds > 0.0);
    #[allow(clippy::cast_precision_loss, reason = "a frame count")]
    let rate = frames as f64 / seconds;
    assert!(rate >= 0.0 && rate.is_finite(), "a rate");
    format!("{frames} frames in {seconds:.2} s ({rate:.1} per second)")
}

/// What the command line asked for.
#[derive(Debug, Default)]
struct Options {
    image: Option<String>,
    scenario: Option<String>,
    /// Whether the scenario is a saved game in the original's format, to resume where it was
    /// saved (`game::original`) rather than start from its beginning.
    saved_game: bool,
    /// Show the scenario's briefing before play, as the campaign screen's Start Game opens it
    /// (`--briefing`, which the menus pass; `crate::briefing::open_before_play`).
    briefing: bool,
    /// Play a random map with these setup settings (`setup::Settings::encode`).
    random: Option<String>,
    /// Open the WON LAN screen as this player (`--lan NAME`, `crate::won::lan`).
    lan: Option<String>,
    /// And host a game of this name there (`--lan-host GAME`) or join the game at this address
    /// (`--lan-join ADDRESS`): the original's `-hostgame` and `-joinbyip` (`command_line`).
    lan_command: Option<command_line::Network>,
    capture: Option<String>,
    /// The mouse, keys and captures of a headless run's frames (`--input FILE`).
    input: input_script::Script,
    frames: Option<u64>,
    /// Record the game to this replay (`true`), or play this replay back (`false`).
    tape: Option<(bool, String)>,
    /// Open this scenario in the editor.
    edit: Option<String>,
    /// The game was started from the scenario editor (`--from-editor`, which the editor's test
    /// play passes): `EEUIManager`'s `+0x13c`, which captions the options form's Exit "Return to
    /// Editor".
    from_editor: bool,
    /// A room's option boxes (`--lobby-checks`, a digit each): the map revealed, points limiting
    /// a civilization purchase in play (`game::civilization_purchase`), the teams' and the
    /// speed's locks, and the cheat codes. A random map's own setup carries them otherwise.
    checks: Option<[bool; lobby_messages::CHECK_COUNT]>,
    /// The difficulty the menus keep as they start a scenario (`--difficulty 0|1|2`, easy to
    /// hard; `sim::Sim::set_difficulty`).
    difficulty: Option<u8>,
    /// The slot the person plays.
    player: u8,
    /// Never open the audio output (`--mute`); headless runs imply it.
    mute: bool,
    /// Start at the menus without the logo and intro movies (`--no-intro`), as every headless
    /// run does: the port's own flag, the original always plays them.
    no_intro: bool,
    /// The menu screen the menus open on (`--menus WHERE`, `crate::game_flow`): where a game the
    /// person left goes back to.
    menus: Option<game_flow::Menu>,
    /// The string a message box shows over those menus (`--refusal ID`): why a game's file did
    /// not load (`load_screens::not_loaded`).
    refusal: Option<u32>,
    /// The name the person had in the LAN game just left (`--played-as NAME`, [`go_back`]).
    played_as: Option<String>,
    /// Whether the window takes the whole screen, as the original always does.
    fullscreen: bool,
    /// Whether `--bench N --size WxH` times the scene through the perspective camera rather
    /// than the top-down view (`--perspective`); play always uses the perspective camera.
    perspective: bool,
    /// The perspective camera's starting zoom level, 0 nearest to 1 farthest (`--zoom Z`).
    zoom: Option<f32>,
    /// The map point the camera starts over (`--look X,Y`, in tiles).
    look: Option<(f32, f32)>,
    /// The units to select once the interface shows (`--select ID[,ID...]`), for captures of the
    /// panel.
    select: Vec<u32>,
    /// Time this many frames with no window and print where their time went (`--bench N`,
    /// which `cargo bench-frame` runs).
    bench: Option<u64>,
    /// With `--bench`, play a long game a tick a frame, every seat a computer player's
    /// (`--endurance`, `crate::endurance`).
    endurance: bool,
    /// With `--bench`, also time each section of the world's tick (`--sections`,
    /// `timing::section_probe`).
    sections: bool,
    /// The backend that draws the 3D view (`--renderer software|opengl|metal`), over the options'.
    renderer: Option<preferences::Renderer>,
    /// With `--bench`, time the scenario's scene alone at this size (`--size WxH`).
    size: Option<(u32, u32)>,
    /// Whether a GPU's frames wait for the display's refresh (`--vsync on|off`), over the
    /// options'.
    vsync: Option<bool>,
    /// The resolution to draw at (`--resolution window`, `fixed:WxH` or `WxH`), over the options'.
    resolution: Option<display::Resolution>,
    /// Show more map across past 4:3 (`--wide-view on|off`), over the options' `wide_view`.
    wide_view: Option<bool>,
    /// The farther zoom (`--far-zoom on|off`), over the options' `far_zoom`.
    far_zoom: Option<bool>,
    /// Whether a click into a match captures the cursor (`--confine on|off`), over the options'.
    confine: Option<bool>,
    /// The screen full screen takes (`--monitor N`, 0 the main one), over the options'.
    monitor: Option<u32>,
    /// Exercise the window's display calls and report (`--smoke-display`, `display::smoke`).
    smoke: bool,
    /// A LAN game over the original's protocol, which the LAN screen's room started (never a
    /// flag: `play_lan` sets it), with the synchronized generator's seed a scenario starts
    /// from; and the world players its people play, a bit each.
    won: Option<u32>,
    people: Option<u32>,
    /// What its saves keep of a random map's start, and the save a resumed game goes on from
    /// (`crate::lan_saves`).
    table: Option<lan_saves::Table>,
    /// The people of a LAN game on a file, as its lobby's blocks seat them.
    sitting: Vec<saved_players::Sitting>,
    resume: Option<String>,
    /// The storm of input that drives the frames instead of a window (`crate::storm`).
    #[cfg(test)]
    storm: Option<std::rc::Rc<storm::Storm>>,
}

impl Options {
    /// Whether the game is played over the network: a LAN game.
    fn networked(&self) -> bool {
        let networked = self.won.is_some();
        assert!(self.won.is_none() || self.lan.is_none(), "a LAN game after its screen");
        assert!(self.people.is_none() || networked, "people come with a game over the network");
        networked
    }

    /// The lobby's option boxes: a room's (`--lobby-checks`), else the random map's setup's.
    fn lobby_checks(&self) -> Option<[bool; lobby_messages::CHECK_COUNT]> {
        let setup = || self.random.as_deref().and_then(|text| setup::Settings::parse(text).ok());
        self.checks.or_else(|| setup().map(|settings| settings.extras.checks))
    }

    /// What the game starts from, in words, for a recording's settings record: the scenario or
    /// saved game, or the random map's settings, and the person's slot.
    fn start_described(&self) -> String {
        let source = match (&self.scenario, &self.random) {
            (Some(path), _) if self.saved_game => format!("saved game {path}"),
            (Some(path), _) => format!("scenario {path}"),
            (None, Some(settings)) => format!("random map {settings}"),
            (None, None) => String::from("the default scenario"),
        };
        let described = format!("{source}; player {}", self.player);
        assert!(!described.is_empty(), "something said");
        assert!(described.ends_with(&self.player.to_string()), "the slot named");
        described
    }

    /// Whether a replay is watched (`--replay`).
    fn watches(&self) -> bool {
        matches!(self.tape, Some((false, _)))
    }

    /// The command line words that build this game again, each followed by its value, for a
    /// recording (`tape::START_WORDS`); none for the editor's test play or the default scenario.
    fn start_arguments(&self) -> Vec<String> {
        let mut words = Vec::new();
        let mut add = |word: &str, value: String| words.extend([word.to_owned(), value]);
        match (&self.scenario, &self.random) {
            _ if self.from_editor => return Vec::new(),
            (Some(path), _) if self.saved_game => add("--saved-game", path.clone()),
            (Some(path), _) => add("--scenario", path.clone()),
            (None, Some(settings)) => add("--random-map", settings.clone()),
            (None, None) => return Vec::new(),
        }
        add("--player", self.player.to_string());
        if let Some(path) = &self.resume {
            add("--resume", path.clone());
        }
        if let Some(checks) = self.checks {
            add("--lobby-checks", setup::checks_text(checks));
        }
        if let Some(difficulty) = self.difficulty {
            add("--difficulty", difficulty.to_string());
        }
        if let Some(seed) = self.won {
            add("--lan-seed", seed.to_string());
        }
        if let Some(people) = self.people {
            add("--lan-people", people.to_string());
        }
        assert!(words.len() % 2 == 0, "a value each");
        assert!(words.iter().step_by(2).all(|w| tape::START_WORDS.contains(&w.as_str())));
        words
    }

    /// Whether the game runs with no window: a benchmark, or a capture (`--capture` always
    /// renders offscreen, so no capture opens a window).
    fn headless(&self) -> bool {
        let headless = self.bench.is_some() || self.capture.is_some();
        assert!(!headless || self.bench.is_some() || self.capture.is_some(), "either asks");
        assert!(headless || self.bench.is_none(), "a benchmark is headless");
        headless
    }

    /// Whether a storm of input drives the game (`crate::storm`), as a window would; the scene
    /// is then drawn once in eight frames, being most of a frame's time and none of its input.
    fn stormed(&self) -> bool {
        #[cfg(test)]
        let stormed = self.storm.is_some();
        #[cfg(not(test))]
        let stormed = false;
        assert!(!stormed || self.headless(), "a storm opens no window");
        stormed
    }

    /// Whether the game is silent: `--mute`, or any headless run (a capture or a benchmark),
    /// which never opens the audio output.
    fn muted(&self) -> bool {
        let muted = self.mute || self.headless();
        assert!(!self.headless() || muted, "headless runs are silent");
        assert!(!self.mute || muted, "and so is a muted one");
        muted
    }
}

/// The display's flags (`--resolution`, `--confine`, `--monitor`, `--refusal`) into `options`; false for
/// any other flag.
fn display_flag(
    options: &mut Options,
    flag: &str,
    value: &mut dyn FnMut() -> Result<String, String>,
) -> Result<bool, String> {
    match flag {
        "--resolution" => {
            let message = "--resolution takes window, fixed:WxH or WxH (320x240 to 4096x4096)";
            options.resolution = Some(display::Resolution::parse(&value()?).ok_or(message)?);
        }
        "--confine" => {
            options.confine = match value()?.as_str() {
                "on" => Some(true),
                "off" => Some(false),
                _ => return Err("--confine takes on or off".to_owned()),
            };
        }
        "--wide-view" => {
            options.wide_view = match value()?.as_str() {
                "on" => Some(true),
                "off" => Some(false),
                _ => return Err("--wide-view takes on or off".to_owned()),
            };
        }
        "--far-zoom" => {
            options.far_zoom = match value()?.as_str() {
                "on" => Some(true),
                "off" => Some(false),
                _ => return Err("--far-zoom takes on or off".to_owned()),
            };
        }
        "--smoke-display" => options.smoke = true,
        "--refusal" => {
            let id = value()?.parse().ok().filter(|id| load_screens::REFUSALS.contains(id));
            options.refusal = Some(id.ok_or("--refusal takes a load refusal's string")?);
        }
        "--played-as" => options.played_as = Some(value()?),
        "--monitor" => {
            let limit = preferences::MONITORS_MAX;
            let monitor = value()?.parse().ok().filter(|m| *m < limit);
            options.monitor = Some(monitor.ok_or(format!("--monitor takes 0 to {}", limit - 1))?);
        }
        _ => return Ok(false),
    }
    assert!(options.resolution.is_none_or(display::Resolution::drawable), "a size to draw");
    assert!(flag.starts_with("--"), "a flag");
    assert!(options.monitor.is_none_or(|m| m < preferences::MONITORS_MAX), "a screen");
    assert!(flag != "--confine" || options.confine.is_some(), "on or off taken");
    Ok(true)
}

/// A zoom level written as a number, 0 (nearest) to 1 (farthest).
fn zoom_level(text: &str) -> Result<f32, String> {
    let zoom: f32 = text.parse().map_err(|_| "--zoom takes a number".to_owned())?;
    if !(0.0..=1.0).contains(&zoom) {
        return Err("--zoom takes 0 (nearest) to 1 (farthest)".to_owned());
    }
    assert!(zoom.is_finite(), "a number");
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    Ok(zoom)
}

/// A map point written `X,Y` in tiles, neither negative.
fn map_point(text: &str) -> Result<(f32, f32), String> {
    let (x, y) = text.split_once(',').ok_or("--look takes X,Y in tiles")?;
    let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) else {
        return Err("--look takes X,Y in tiles".to_owned());
    };
    if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0) {
        return Err("--look takes a point on the map".to_owned());
    }
    assert!(x >= 0.0 && y >= 0.0, "on the map's side of the origin");
    assert!(x.is_finite() && y.is_finite(), "a point on numbers");
    Ok((x, y))
}

/// A frame size written `WxH`, each side 1 to 4096.
fn frame_size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.split_once('x')?;
    let size = (width.parse().ok()?, height.parse().ok()?);
    let sides = 1..=render::raster::SIDE_MAX;
    assert!(!text.is_empty(), "a size was given");
    assert!(text.contains('x'), "sides apart by an x");
    (sides.contains(&size.0) && sides.contains(&size.1)).then_some(size)
}

fn parse(arguments: &[String]) -> Result<Options, String> {
    let usage = "usage: empire-earth [IMAGE.bmp | --scenario PATH | --saved-game PATH | --random-map SETTINGS] [--player N] [--frames N] [--capture OUT.bmp [--input FILE]] [--fullscreen] [--perspective] [--mute] [--no-intro] [--menus WHERE [--refusal ID]] [--zoom Z] [--look X,Y] [--select ID,...] [--record REPLAY | --replay REPLAY] [--edit SCENARIO] [--from-editor] [--custom-civilizations] [--bench N [--size WxH] [--sections] [--endurance]] [--renderer software|opengl|metal] [--vsync on|off] [--resolution window|fixed:WxH] [--confine on|off] [--wide-view on|off] [--far-zoom on|off] [--monitor N] [--smoke-display]";
    let mut options = Options { player: sim::PERSON, ..Options::default() };
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        let mut value = || rest.next().cloned().ok_or(usage.to_owned());
        if extra_flag(&mut options, argument, &mut value)? {
            continue;
        }
        match argument.as_str() {
            "--frames" => options.frames = Some(value()?.parse().map_err(|_| usage.to_owned())?),
            "--bench" => {
                let count: u64 = value()?.parse().map_err(|_| usage.to_owned())?;
                options.bench = Some(count).filter(|c| (1..=1_000_000).contains(c));
                if options.bench.is_none() {
                    return Err("--bench takes 1 to 1000000 frames".to_owned());
                }
            }
            "--scenario" => options.scenario = Some(value()?),
            "--briefing" => options.briefing = true,
            "--sections" => options.sections = true,
            "--saved-game" => {
                options.scenario = Some(value()?);
                options.saved_game = true;
            }
            "--random-map" => options.random = Some(value()?),
            "--lan" => options.lan = Some(value()?),
            "--lan-host" => options.lan_command = Some(command_line::Network::Host(value()?)),
            "--lan-join" => options.lan_command = Some(command_line::Network::JoinByIp(value()?)),
            "--player" => {
                let player: u8 = value()?.parse().map_err(|_| usage.to_owned())?;
                if player == 0 || usize::from(player) >= game::world::PLAYER_COUNT_MAX {
                    return Err(format!(
                        "--player takes a slot from 1 to {}",
                        game::world::PLAYER_COUNT_MAX - 1
                    ));
                }
                options.player = player;
            }
            "--capture" => options.capture = Some(value()?),
            "--record" => options.tape = Some((true, value()?)),
            "--edit" => options.edit = Some(value()?),
            "--from-editor" => options.from_editor = true,
            "--lobby-checks" => {
                let checks = setup::parse_checks(&value()?);
                options.checks = Some(checks.ok_or("--lobby-checks takes five digits, 0 or 1")?);
            }
            "--difficulty" => {
                let chosen = value()?.parse().ok().filter(|d| *d < setup::DIFFICULTIES);
                options.difficulty = Some(chosen.ok_or("--difficulty takes 0, 1 or 2")?);
            }
            "--replay" => options.tape = Some((false, value()?)),
            "--fullscreen" => options.fullscreen = true,
            "--renderer" => {
                let named = preferences::Renderer::named(&value()?);
                options.renderer = Some(named.ok_or("--renderer takes software, opengl or metal")?);
            }
            "--vsync" => {
                options.vsync = match value()?.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => return Err("--vsync takes on or off".to_owned()),
                };
            }
            "--size" => {
                options.size = Some(frame_size(&value()?).ok_or("--size takes WxH, 1 to 4096")?);
            }
            "--perspective" => options.perspective = true,
            "--mute" => options.mute = true,
            "--no-intro" => options.no_intro = true,
            "--menus" => {
                let word = value()?;
                let screen = game_flow::decode(&word);
                options.menus = Some(screen.ok_or(format!("--menus: no menu screen {word}"))?);
            }
            "--zoom" => options.zoom = Some(zoom_level(&value()?)?),
            "--look" => options.look = Some(map_point(&value()?)?),
            "--select" => {
                let units: Result<Vec<u32>, _> = value()?.split(',').map(str::parse).collect();
                options.select = units.map_err(|_| usage.to_owned())?;
            }
            _ if options.image.is_none() && !argument.starts_with("--") => {
                options.image = Some(argument.clone())
            }
            _ => return Err(usage.to_owned()),
        }
    }
    assert!(options.image.as_ref().is_none_or(|i| !i.starts_with("--")), "options are not images");
    assert!(options.frames.is_none_or(|f| f < u64::MAX));
    assert!(options.player > 0, "the person plays a slot, never the world's");
    check_games(&options)?;
    Ok(options)
}

/// The display's flags into `options`; false for any other flag.
fn extra_flag(
    options: &mut Options,
    flag: &str,
    value: &mut dyn FnMut() -> Result<String, String>,
) -> Result<bool, String> {
    if flag == "--endurance" {
        options.endurance = true;
        return Ok(true);
    }
    if flag == "--input" {
        let path = value()?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
        options.input = input_script::Script::parse(&text)?;
        return Ok(true);
    }
    if flag == "--resume" {
        options.resume = Some(value()?);
        return Ok(true);
    }
    // A recorded LAN game's start (`Options::start_arguments`).
    if flag == "--lan-seed" {
        let seed = value()?.parse().map_err(|_| "--lan-seed takes a number".to_owned())?;
        options.won = Some(seed);
        return Ok(true);
    }
    if flag == "--lan-people" {
        let people = value()?.parse().map_err(|_| "--lan-people takes a number".to_owned())?;
        options.people = Some(people);
        return Ok(true);
    }
    let taken = display_flag(options, flag, value)?;
    assert!(!taken || flag.starts_with("--"), "only flags");
    assert!(flag.len() < 4096, "a word of the command line");
    Ok(taken)
}

/// One game at a time: a scenario (or saved game) or a random map, not both.
fn check_games(options: &Options) -> Result<(), String> {
    if options.scenario.is_some() && options.random.is_some() {
        return Err("a scenario or a random map, not both".to_owned());
    }
    if options.endurance && options.bench.is_none() {
        return Err("--endurance takes --bench N, the frames to play".to_owned());
    }
    if options.input.frames() > 0 && options.capture.is_none() {
        return Err("--input goes with --capture, a run with no window".to_owned());
    }
    if options.resume.is_some() && options.random.is_none() {
        return Err("--resume goes with the --random-map its game was started from".to_owned());
    }
    let lan = options.won.is_some() || options.people.is_some();
    if lan && (!options.watches() || options.won.is_none() || options.lan.is_some()) {
        return Err("--lan-seed and --lan-people go with --replay, for a LAN game's".to_owned());
    }
    if options.people.is_some_and(|p| p & 1 != 0 || p & (1 << options.player) == 0) {
        return Err("--lan-people takes the people's players, --player among them".to_owned());
    }
    assert!(!lan || options.watches(), "a LAN game's start is a replay's");
    assert!(options.scenario.is_none() || options.random.is_none(), "one game");
    Ok(())
}

/// A decoded image: its size and `0x00RRGGBB` pixels, top row first.
struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
}

/// Reads an uncompressed 24-bit BMP.
fn bmp(file: &[u8]) -> Result<Image, String> {
    let word =
        |at: usize| file.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let half = |at: usize| file.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if file.get(..2) != Some(b"BM") || half(28) != Some(24) || word(30) != Some(0) {
        return Err("not an uncompressed 24-bit BMP".to_owned());
    }
    let (offset, width, height) =
        (word(10).ok_or("short")?, word(18).ok_or("short")?, word(22).ok_or("short")?);
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("an image of no size or too large".to_owned());
    }
    let row = (width as usize * 3).div_ceil(4) * 4;
    let mut pixels = vec![0u32; width as usize * height as usize];
    for y in 0..height as usize {
        // BMP rows run bottom to top.
        let start = offset as usize + (height as usize - 1 - y) * row;
        let line = file.get(start..start + width as usize * 3).ok_or("short pixel data")?;
        for (x, bgr) in line.chunks_exact(3).enumerate() {
            pixels[y * width as usize + x] =
                u32::from(bgr[2]) << 16 | u32::from(bgr[1]) << 8 | u32::from(bgr[0]);
        }
    }
    assert_eq!(pixels.len(), width as usize * height as usize);
    assert!(pixels.iter().all(|p| p >> 24 == 0));
    Ok(Image { width, height, pixels })
}

/// One frame: the image centred (or a moving gradient), and a crosshair at the mouse.
fn draw(pixels: &mut [u32], backdrop: Option<&Image>, frame: u64, mouse: (i32, i32)) {
    let (w, h) = (i64::from(display::frame().0), i64::from(display::frame().1));
    assert_eq!(
        pixels.len(),
        (display::frame().0 * display::frame().1) as usize,
        "one word per pixel"
    );
    // Every index below is a non-negative position inside the frame or the image.
    let at = |x: i64, y: i64, width: i64| usize::try_from(y * width + x).expect("inside");
    let phase = i64::try_from(frame % 256).expect("small");
    for y in 0..h {
        for x in 0..w {
            let colour = match backdrop {
                Some(image) => {
                    let (iw, ih) = (i64::from(image.width), i64::from(image.height));
                    let (ix, iy) = (x - (w - iw) / 2, y - (h - ih) / 2);
                    if (0..iw).contains(&ix) && (0..ih).contains(&iy) {
                        image.pixels[at(ix, iy, iw)]
                    } else {
                        0x0010_1018
                    }
                }
                None => {
                    let (r, g, b) =
                        ((x * 255 / w + phase) & 255, (y * 255 / h) & 255, (255 - phase) & 255);
                    u32::try_from(r << 16 | g << 8 | b).expect("three bytes")
                }
            };
            pixels[at(x, y, w)] = colour;
        }
    }
    let (mx, my) = (i64::from(mouse.0), i64::from(mouse.1));
    for d in -8..=8 {
        for (x, y) in [(mx + d, my), (mx, my + d)] {
            if (0..w).contains(&x) && (0..h).contains(&y) {
                pixels[at(x, y, w)] = 0x00ff_ffff;
            }
        }
    }
    assert!(pixels.iter().all(|p| p >> 24 == 0), "no alpha byte: 0x00RRGGBB");
}

#[cfg(test)]
mod tests {
    pub mod replays;
    mod whole_saves;

    use super::{FRAME_NANOSECONDS, fill_strings, pace};

    /// A frame whose typed letter fires a command square fires none of the form's own keys
    /// (`UIForm::UpdateKeyboard` skips the groups under the panel's group 2): H typed while a
    /// square answers `h` is the square's; another letter, or none bound, leaves the keys.
    #[test]
    fn a_square_s_letter_holds_back_the_form_s_keys() {
        let h = 1u32 << (u32::from('h') - u32::from('a'));
        assert!(super::typed_bound(&[key('h')], h), "the square takes H");
        assert!(!super::typed_bound(&[key('g')], h), "another letter");
        assert!(!super::typed_bound(&[key('h')], 0), "no square bound");
        let digit = super::Event::KeyDown(platform::KEY_DIGITS[0]);
        assert!(!super::typed_bound(&[digit], h), "not a letter");
        assert!(!super::typed_bound(&[super::Event::Text('h')], h), "nor a held key's text");
    }

    /// The key of `letter` going down.
    fn key(letter: char) -> platform::Event {
        let down = (0..=platform::Key::MAX).map(platform::Event::KeyDown);
        let mut down = down.filter(|e| crate::hotkeys::letter(e) == Some(letter));
        down.next().expect("a letter's key")
    }

    /// The level a scenario's triggers compare (`DAT_009193f0`, read at 005aac26): the one the
    /// menus handed over, for a scenario and for a saved game, and medium, the option's default,
    /// when none did: in a WON room and from the command line.
    #[test]
    fn triggers_compare_medium_until_a_level_is_chosen() {
        let level = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| (*a).to_owned()).collect();
            super::trigger_level(&super::parse(&arguments).unwrap())
        };
        assert_eq!(level(&["--scenario", "x.scn"]), 1, "nothing chosen");
        assert_eq!(level(&["--lan", "Ann"]), 1, "straight to the LAN screen");
        assert_eq!(level(&["--scenario", "x.scn", "--difficulty", "2"]), 2, "hard");
        assert_eq!(level(&["--saved-game", "x.ees", "--difficulty", "0"]), 0, "a saved game");
    }

    /// Checks that the Wonder line's `%s` marks take the owner's name and then the class's, as
    /// the `sprintf` of `EEUGBuildRepair::virtual_29` (0060d7a5) fills string 0x770e.
    #[test]
    fn the_wonder_line_fills_owner_then_class() {
        let line = fill_strings("%s has started constructing the %s wonder.", &["Ann", "Pyramids"]);
        assert_eq!(line, "Ann has started constructing the Pyramids wonder.");
        assert_eq!(fill_strings("no marks", &["x"]), "no marks");
        assert_eq!(fill_strings("%s and %s", &["a"]), "a and ");
    }

    /// The briefing's opening hides Map without a map picture and Movie without a movie or a
    /// sound (`EEUIESIEOpen::ProcessEvent` 005d73f9); a sound alone shows Movie, and its press
    /// asks for the sound and returns to the Briefing page.
    #[test]
    fn the_briefing_hides_what_did_not_open() {
        use crate::hud::{BRIEFING_MAP, BRIEFING_MOVIE};
        let mut story = crate::sim::Story::default();
        let opened = crate::briefing::Briefing::default();
        assert_eq!(crate::briefing::hidden(&story, &opened), [BRIEFING_MAP, BRIEFING_MOVIE]);
        story.sound = Some("British11_Introduction.mp3".to_owned());
        let shown = crate::briefing::hidden(&story, &opened);
        assert_eq!(shown, [BRIEFING_MAP], "the sound shows Movie");
        let mut session = crate::session::Session::new();
        session.button(BRIEFING_MOVIE);
        assert!(!session.briefing_asked, "nothing to play");
        session.story = story;
        session.page = 2;
        session.button(BRIEFING_MOVIE);
        assert!(session.briefing_asked && session.page == 0, "the sound, then the briefing");
    }

    /// One frame of the person's input as `step_game` runs it, then the interface update that
    /// follows the panel's unit.
    fn frame(
        events: &[platform::Event],
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
    ) {
        super::interact(events, dressing, (world, None), playing);
        super::squares_frame(dressing, world, playing.selection, playing.session);
        let p = dressing.panels.as_ref().unwrap();
        p.follow_panel_unit(playing.selection.panel_unit(world));
    }

    /// A left click at `at`, its press and release in frames of their own.
    fn click(
        at: (i32, i32),
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
    ) {
        use platform::{Button, Event};
        frame(
            &[Event::MouseDown { button: Button::Left, x: at.0, y: at.1 }],
            dressing,
            world,
            playing,
        );
        frame(
            &[Event::MouseUp { button: Button::Left, x: at.0, y: at.1 }],
            dressing,
            world,
            playing,
        );
    }

    /// Two faults seen in play (2026-11-26): a click on a citizen's build square deselected the
    /// citizens instead of placing the building, and the stance sub-panel stayed up after its
    /// unit was no longer the panel's. Checked over Waterloo's running world with the in-game
    /// form and synthetic clicks, each press and release in its own frame. The squares: a click
    /// on a citizen's build square starts placing the building and keeps the citizens; a click on
    /// every other kind of square (train, research, command) reaches the panel and keeps the
    /// selection. The sub-panel: the stance sub-panel opens from Set Unit Behavior, stays open
    /// when it is pressed again, closes for the formation sub-panel, for another square's press,
    /// for a stance chosen (which reaches the panel as a stance order), when the selection
    /// changes to another unit and when it empties.
    #[test]
    fn panel_clicks_reach_the_panel_and_sub_panels_close() {
        use crate::{hud, panel};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let terrain = [[0u8; 3]];
        let mut dressing = hud::Dressing::new(
            Some(hud::Hud::load(&root, hud::IN_GAME_FORM).unwrap()),
            &terrain,
            &[],
        );
        dressing.buttons = Some(panel::Buttons::load(&root).unwrap());
        let buttons = dressing.buttons.as_ref().unwrap();
        // Enough of everything that no square is refused for its price.
        for player in 1..world.player_count() {
            world.set_stockpile(player, [100_000; game::world::STOCKPILE_SLOTS]);
        }
        let [build, tech, behaviour, command] = square_kinds(&world, buttons);
        let owners = [build, tech, behaviour, command].map(|k| world.unit(k.0).unwrap().owner);
        let (unit_x, unit_y) = world.unit(build.0).map(|u| (u.x, u.y)).unwrap();
        let mut camera = view::scene::Camera::top_down((unit_x, unit_y, 0.0), 1.0);
        let mut selection = crate::select::Selection::new(owners[0]);
        selection.outbox = Some(Vec::new());
        let mut session = crate::session::Session::new();
        let bank = Vec::new();
        let mut speaker = crate::speaker::Speaker::new(&bank, true);
        let mut playing = super::Playing {
            camera: &mut camera,
            selection: &mut selection,
            session: &mut session,
            speaker: &mut speaker,
        };
        let squares = [(build, owners[0]), (tech, owners[1]), (command, owners[3])];
        squares_reach_the_panel(&dressing, &mut world, &mut playing, squares);
        playing.selection.player = owners[2];
        stance_sub_panel_closes(&dressing, &mut world, &mut playing, behaviour);
        chat_closes_as_it_sends(&dressing, &mut world, &mut playing);
        edge_buttons_do_as_their_keys(&dressing, &mut world, &mut playing);
    }

    /// A click on the middle of each button at the edges of the main game form that shares a
    /// hot key's handler does what the key does: the flare is aimed, the see-through mode steps,
    /// and the envelope opens the chat log, once there is a line in it.
    fn edge_buttons_do_as_their_keys(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
    ) {
        use crate::hud;
        let panels = dressing.panels.as_ref().unwrap();
        assert!(panels.button_centre(139, (800, 600)).is_none(), "no idle military button");
        let click = |event: i32| {
            let (x, y) = panels.button_centre(event, crate::display::frame()).unwrap();
            let button = platform::Button::Left;
            [platform::Event::MouseDown { button, x, y }, platform::Event::MouseUp { button, x, y }]
        };
        (playing.session.open, playing.session.flaring) = (None, false);
        frame(&click(hud::FLARE), dressing, world, playing);
        assert!(playing.session.flaring, "a flare aimed");
        playing.session.flaring = false;
        let before = playing.session.see_through;
        frame(&click(hud::HIDDEN_UNITS), dressing, world, playing);
        assert_ne!(playing.session.see_through, before, "the next see-through mode");
        panels.hide_captions(&[crate::form_update::PREVIOUS_MESSAGES]);
        frame(&click(hud::DISPLAY_CHAT_LOG), dressing, world, playing);
        assert_eq!(playing.session.open, None, "a hidden button takes no click");
        panels.hide_captions(&[]);
        frame(&click(hud::DISPLAY_CHAT_LOG), dressing, world, playing);
        assert_eq!(playing.session.open, Some(hud::CHAT_LOG_FORM), "the log opened");
        playing.session.open = None;
    }

    /// Return opens the chat form; a letter typed and the Return that sends the line, in one
    /// frame, leave the form closed, with neither key taken as one of the game's.
    fn chat_closes_as_it_sends(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
    ) {
        use platform::{Event, KEY_RETURN};
        playing.session.open = None;
        let (down, up) = (Event::KeyDown(KEY_RETURN), Event::KeyUp(KEY_RETURN));
        frame(&[down], dressing, world, playing);
        frame(&[up], dressing, world, playing);
        assert_eq!(playing.session.open, Some(crate::hud::CHAT_FORM), "opened");
        let said = playing.session.said.len();
        frame(&[Event::Text('h'), down], dressing, world, playing);
        assert_eq!(playing.session.said.len(), said + 1, "the line sent");
        assert_eq!(playing.session.open, None, "closed, and not opened again");
        frame(&[up], dressing, world, playing);
        assert_eq!(playing.session.open, None, "still closed");
    }

    /// A skirmish walked through as a person would play its first minutes (2026-11-27), over a
    /// tiny Continental map from the setup's defaults started in epoch 0, with the in-game form
    /// and synthetic clicks: a citizen's House square starts the placement; a click on the
    /// citizens' own tiles is refused and keeps it (nothing sent); a click on clear ground with
    /// Shift held sends the build with the footprint centred on the clicked tile and keeps the
    /// placement for another; with an empty stockpile the square refuses (no placement, the
    /// refusal's text noted). Then three minutes play with the computer player, and the start
    /// snapshot that Restart Game takes is made (a skirmish panicked there before).
    #[test]
    fn a_skirmish_walkthrough() {
        use crate::{hud, panel, setup};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut built = setup::Setup::new(choices.clone(), 7);
        built.settings.map_size = 0;
        built.set_epoch_start(0);
        let types = crate::skirmish::map_types(&root);
        built.settings.map_type =
            u16::try_from(types.iter().position(|t| t == "Continental").unwrap()).unwrap();
        let skirmish = crate::skirmish::build(&root, &built.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let start = super::snapshot(&world, None);
        assert!(!start.is_empty(), "the start snapshot is taken");
        let terrain = [[0u8; 3]];
        let mut dressing = hud::Dressing::new(
            Some(hud::Hud::load(&root, hud::IN_GAME_FORM).unwrap()),
            &terrain,
            &[],
        );
        dressing.buttons = Some(panel::Buttons::load(&root).unwrap());
        let (citizen, house) = house_square(&world, dressing.buttons.as_ref().unwrap());
        let at = world.unit(citizen).map(|u| (u.x, u.y)).unwrap();
        let mut camera = view::scene::Camera::top_down((at.0, at.1, 0.0), 1.0);
        let mut selection = crate::select::Selection::new(1);
        selection.outbox = Some(Vec::new());
        let mut session = crate::session::Session::new();
        let bank = Vec::new();
        let mut speaker = crate::speaker::Speaker::new(&bank, true);
        let mut playing = super::Playing {
            camera: &mut camera,
            selection: &mut selection,
            session: &mut session,
            speaker: &mut speaker,
        };
        placing_a_house(&dressing, &mut world, &mut playing, (citizen, house));
        aims_take_their_clicks(&dressing, &mut world, &mut playing, citizen);
        the_whole_selection_takes_an_order(&dressing, &mut world, &mut playing);
        backspace_under_a_form_deletes_nothing(&dressing, &mut world, &mut playing, citizen);
        let data = crate::sim::computer_data(&root).unwrap();
        let mut computers =
            crate::sim::computers((&world, &data), 1, game::computer::Difficulty::Medium);
        let began = world.tick();
        for _ in 0..3600 {
            world.step_with(&mut |w| computers.step(w));
        }
        assert_eq!(world.tick() - began, 3600, "three minutes of play");
        assert!(!super::snapshot(&world, None).is_empty(), "and the game saves");
    }

    /// The save screen or the summary, whichever `session` has open, over a plain frame.
    fn screens_picture(
        (session, world): (&crate::session::Session, &game::world::World<'_>),
        dressing: &crate::hud::Dressing<'_>,
        size: (u32, u32),
    ) -> Vec<u32> {
        let mut pixels = vec![0x0020_4020u32; (size.0 * size.1) as usize];
        let form = dressing.forms.get(&session.open.unwrap_or(0));
        if let (Some(form), Some(screen)) = (form, session.saves.as_ref()) {
            let canvas = &mut view::interface::Canvas::new(&mut pixels);
            form.draw(size.0, size.1, false, canvas);
            form.draw_captions(size, canvas);
            form.draw_list((&screen.names, &screen.list), size, canvas);
            form.draw_text_box((&session.typing, true), size, canvas);
        }
        if let (Some(form), Some(crate::hud::DIPLOMACY_FORM)) = (form, session.open) {
            let canvas = &mut view::interface::Canvas::new(&mut pixels);
            form.draw(size.0, size.1, false, canvas);
            form.draw_captions(size, canvas);
            let colours = dressing.players.to_vec();
            let who = (world, 1);
            form.draw_diplomacy_status(who, (&session.labels, [800; 5], &colours), size, canvas);
            let rows = (&session.allied, &session.labels, colours.as_slice());
            form.draw_diplomacy(who, rows, (0, &session.chat_boxes), size, canvas);
            form.draw_tributes(who, &session.tributes.amounts, &colours, size, canvas);
        }
        if let (Some(screen), Some(record)) = (session.summary, &session.record) {
            let labels = &session.labels;
            let canvas = &mut view::interface::Canvas::new(&mut pixels);
            let state = (world, record);
            let teams = (labels, &session.teams);
            let summary = (screen, &session.history, teams, session.starting);
            super::draw_summary(summary, state, dressing, size, canvas);
        }
        pixels
    }

    /// The post-game Time Line over a random map's first minutes: two computer players on a
    /// tiny Continental map from epoch 1 train citizens at their own pace, so rows 13 and 14
    /// grow differently and the graphs have lines; drawn to
    /// `game/compare/skirmish/port-summary-time-line-{army,citizens,total}.bmp` for the eye
    /// (`notes/interface.md` 13.2).
    #[test]
    fn the_time_line_draws_growing_populations() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/textures").exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut setup = crate::setup::Setup::new(choices.clone(), 2026);
        assert!(setup.cycle_kind(2), "a third player");
        setup.settings.map_size = 0;
        let types = crate::skirmish::map_types(&root);
        let continental = types.iter().position(|t| t == "Continental").unwrap();
        setup.settings.map_type = u16::try_from(continental).unwrap();
        for (slot, team) in [1, 2, 1].into_iter().enumerate() {
            setup.settings.slots[slot].team = team;
        }
        assert_eq!(setup.check(), Ok(()));
        let skirmish = crate::skirmish::build(&root, &setup.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let teams = simulation.player_teams();
        assert_eq!(teams.values().copied().collect::<Vec<_>>(), [1, 2, 1]);
        let mut world = simulation.world().unwrap();
        let data = crate::sim::computer_data(&root).unwrap();
        let mut computers =
            crate::sim::computers((&world, &data), 1, game::computer::Difficulty::Medium);
        let mut session = crate::session::Session::new();
        for _ in 0..4800 {
            session.history.sample(&world);
            world.step_with(&mut |w| computers.step(w));
        }
        session.history.sample(&world);
        let grew = |slot: usize| session.history.row(slot, 14).len();
        assert!(grew(1) > 2 && grew(2) > 2, "both computer players train citizens");
        session.record = Some(world.summarize(1, [0; 5]));
        let terrain = [[0u8; 3]];
        let dressing =
            crate::hud::Dressing::load(&root, (true, None), &terrain, &[[1.0, 0.0, 0.0]; 9])
                .unwrap();
        let directory = root.join("game/compare/skirmish");
        std::fs::create_dir_all(&directory).unwrap();
        let mut screen = crate::summary::Screen::new();
        screen.click(crate::summary::TABS[1]);
        for name in ["total", "army", "citizens"] {
            session.summary = Some(screen);
            let shown = screens_picture((&session, &world), &dressing, (800, 600));
            let file = format!("port-summary-time-line-{name}.bmp");
            crate::hud::tests::save_bmp(&directory.join(file), (800, 600), &shown);
            screen.click(crate::summary::NEXT_GRAPH);
        }
        assert_eq!(screen.graph, crate::summary::GRAPHS[2], "round to Total Population");
        // Three players on teams, on a 16:9 screen and a taller wide one, for the eye.
        session.teams = teams;
        for (slot, name) in [(1, "Person"), (2, "Computer #1"), (3, "Computer #2")] {
            session.labels.insert(slot, (name.to_owned(), String::new()));
        }
        let mut dressing = dressing;
        (dressing.players[1], dressing.players[2]) = ([0, 0, 255], [255, 0, 0]);
        dressing.players[3] = [150; 3];
        for size in [(1920, 1080), (2992, 1870)] {
            for (tab, name) in [(0, "summary"), (1, "timeline")] {
                screen.click(crate::summary::TABS[tab]);
                session.summary = Some(screen);
                let shown = screens_picture((&session, &world), &dressing, size);
                let file = format!("port-summary-teams-{name}-{}.bmp", size.0);
                crate::hud::tests::save_bmp(&directory.join(file), size, &shown);
            }
        }
    }

    /// Command-T as the person presses it steps the clock label through its three states, and
    /// the two that show draw it over the world.
    #[test]
    fn command_t_draws_the_clock() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        let panels = crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap();
        let mut session = crate::session::Session::new();
        let mut selection = crate::select::Selection::new(1);
        let mut camera = view::scene::Camera::perspective((20.0, 20.0), 0.0, 1.0);
        let size = crate::display::frame();
        let mut held = crate::hotkeys::Modifiers::default();
        let mut pictures = Vec::new();
        for _ in 0..4 {
            let mut pixels = vec![0x0020_4020u32; (size.0 * size.1) as usize];
            let canvas = &mut view::interface::Canvas::new(&mut pixels);
            super::draw_clock(&panels, &world, &session, canvas);
            pictures.push(pixels);
            let press = [platform::Event::Shortcut(platform::KEY_T)];
            let hot = crate::hotkeys::pressed(&press, &mut held);
            let parts = (&mut camera, &mut selection, &mut session);
            super::hot_keys((&hot, None, None), &mut world, parts);
        }
        let blank = pictures.iter().filter(|p| p.iter().all(|c| *c == 0x0020_4020)).count();
        assert_eq!(blank, 2, "hidden at the start and after the third press, drawn between");
        assert!(pictures[0] == pictures[3], "round again");
        assert!(pictures[1] != pictures[2], "the time, then the frame rate");
    }

    /// A click on the load screen's Load, through the form as the person makes it, may end the
    /// run: another plays the game chosen (`load_selected`, which starts none in a test, so the
    /// run is ending already here). Neither the button nor the form's clicks stop the program,
    /// as they did on 2026-12-23.
    #[test]
    fn the_load_screen_may_leave_the_game() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut sim = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap().0.unwrap();
        let mut world = sim.world().unwrap();
        let terrain = [[0u8; 3]];
        let dressing =
            crate::hud::Dressing::load(&root, (true, None), &terrain, &[[1.0, 0.0, 0.0]; 9])
                .unwrap();
        let mut session = crate::session::Session::new();
        let mut selection = crate::select::Selection::new(1);
        let mut speaker = crate::speaker::Speaker::new(&[], true);
        session.open = Some(crate::saves::LOAD_FORM);
        session.quit = true;
        let form = &dressing.forms[&crate::saves::LOAD_FORM];
        let (x, y) = form.centre_of(None, crate::saves::LOAD_BUTTON, crate::display::frame());
        let button = platform::Button::Left;
        for event in
            [platform::Event::MouseDown { button, x, y }, platform::Event::MouseUp { button, x, y }]
        {
            let parts = (&mut selection, &mut session, &mut speaker);
            let game = (&mut *world, None);
            super::form_clicks((&[event], crate::saves::LOAD_FORM), &dressing, game, parts);
        }
        assert!(session.quit, "the run still ends");
        assert!(session.message.is_none(), "nothing refused");
    }

    /// The save screen opens from Save Game over the options form with its list and name box,
    /// Save with no name refuses in the message box, and the post-game summary opens from a
    /// click on the game-over screen, its tabs drawing different pictures; Exit leaves. Drawn
    /// to `game/compare/skirmish/port-{save-screen,summary-*}.bmp`.
    #[test]
    fn the_save_screen_and_the_summary_draw() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        let terrain = [[0u8; 3]];
        let dressing =
            crate::hud::Dressing::load(&root, (true, None), &terrain, &[[1.0, 0.0, 0.0]; 9])
                .unwrap();
        let mut session = crate::session::Session::new();
        session.button(crate::hud::SAVE_GAME);
        assert_eq!(session.open, Some(crate::saves::SAVE_FORM), "Save Game opens the screen");
        super::saves_screen(&[], &dressing, &mut session);
        assert!(session.saves.is_some(), "the saves are listed");
        super::save_named((crate::saves::SAVE_BUTTON, None), (&mut world, None), &mut session);
        assert!(session.message.is_some(), "no name, a message");
        session.message = None;
        let size = (800, 600);
        let picture = |session: &crate::session::Session, world: &game::world::World<'_>| {
            screens_picture((session, world), &dressing, size)
        };
        let directory = root.join("game/compare/skirmish");
        std::fs::create_dir_all(&directory).unwrap();
        let save = picture(&session, &world);
        crate::hud::tests::save_bmp(&directory.join("port-save-screen.bmp"), size, &save);
        let wide = (1920, 1080);
        for c in "AutoSave 1".chars() {
            session.typing.insert(c);
        }
        if let Some(screen) = session.saves.as_mut() {
            screen.names = (1..=30).map(|n| format!("AutoSave {n}")).collect();
            screen.list = view::controls::ListBox::new(30, screen.list.page());
        }
        let save = screens_picture((&session, &world), &dressing, wide);
        crate::hud::tests::save_bmp(&directory.join("port-save-screen-1920.bmp"), wide, &save);
        session.labels.insert(1, ("Person".to_owned(), String::new()));
        session.labels.insert(2, ("Computer".to_owned(), "Kingdom of Italy".to_owned()));
        let (form, saves) =
            (session.open.replace(crate::hud::DIPLOMACY_FORM), session.saves.take());
        let diplomacy = screens_picture((&session, &world), &dressing, wide);
        crate::hud::tests::save_bmp(&directory.join("port-diplomacy-1920.bmp"), wide, &diplomacy);
        (session.open, session.saves) = (form, saves);
        session.open = None;
        session.saves = None;
        for _ in 0..1800 {
            session.history.sample(&world);
            world.step();
        }
        session.history.sample(&world);
        assert!(session.history.tick.is_some(), "samples over the game");
        session.record = Some(world.summarize(1, [0; 5]));
        let mut screen = crate::summary::Screen::new();
        screen.click(crate::summary::TABS[2]);
        session.summary = Some(screen);
        let military = picture(&session, &world);
        crate::hud::tests::save_bmp(&directory.join("port-summary-military.bmp"), size, &military);
        screen.click(crate::summary::TABS[1]);
        session.summary = Some(screen);
        let line = picture(&session, &world);
        crate::hud::tests::save_bmp(&directory.join("port-summary-time-line.bmp"), size, &line);
        assert_ne!(military, line, "the tabs draw different groups");
        for (tab, name) in
            [(0, "summary"), (3, "economy"), (4, "epoch"), (5, "society"), (6, "misc")]
        {
            screen.click(crate::summary::TABS[tab]);
            session.summary = Some(screen);
            let shown = picture(&session, &world);
            let file = format!("port-summary-{name}.bmp");
            crate::hud::tests::save_bmp(&directory.join(file), size, &shown);
        }
        // A click on a tab through the form, as the person makes it, shows its group: the tabs
        // are radio buttons, whose changes the summary must read (they never come back as a
        // plain click).
        session.summary = Some(crate::summary::Screen::new());
        let form = &dressing.forms[&crate::summary::SUMMARY_FORM];
        let frame = crate::display::frame();
        for (tab, group) in [(2, 3), (6, 7), (0, 1)] {
            let items = form.widgets.items();
            let item = items.iter().find(|w| w.position == crate::summary::TABS[tab]).unwrap();
            let place = form.place_of(&item.layout, frame);
            #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
            let (x, y) = (
                ((place.left + place.right) / 2.0) as i32,
                ((place.top + place.bottom) / 2.0) as i32,
            );
            let press = [platform::Event::MouseDown { button: platform::Button::Left, x, y }];
            let release = [platform::Event::MouseUp { button: platform::Button::Left, x, y }];
            let mut speaker = crate::speaker::Speaker::new(&[], true);
            super::summary_clicks(&press, &dressing, (&mut session, &mut speaker));
            super::summary_clicks(&release, &dressing, (&mut session, &mut speaker));
            assert_eq!(session.summary.unwrap().group, group, "the tab clicked shows its group");
            assert!(!session.quit, "a tab does not leave");
        }
        // One person's scenario: no Economy tab, and the top row's others over the row below.
        let dressing = dressing.with_alone_summary(&root, true).unwrap();
        let alone = crate::summary::Screen { alone: true, ..crate::summary::Screen::new() };
        session.summary = Some(alone);
        let shown = screens_picture((&session, &world), &dressing, size);
        crate::hud::tests::save_bmp(&directory.join("port-summary-alone.bmp"), size, &shown);
        let form = &dressing.forms[&alone.form()];
        let place = |tab: usize| {
            let mut items = form.widgets.items().iter();
            let tab = items.find(|w| w.position == crate::summary::TABS[tab]).unwrap();
            (tab.layout.left, tab.layout.right, tab.layout.top)
        };
        for (above, below) in [(0, 1), (2, 4), (5, 6)] {
            let (above, below) = (place(above), place(below));
            assert_eq!((above.0, above.1), (below.0, below.1), "one column");
            assert_ne!(above.2, below.2, "in their own row");
        }
        assert!(screen.click(crate::summary::EXIT), "Exit leaves");
    }

    /// The setup's speed travels in the settings' argument (the world takes it from `dbworld`
    /// rows 81 and 82 as it is built, `crate::sim`).
    #[test]
    fn the_setup_speed_travels() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbworld.dat").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut built = crate::setup::Setup::new(choices, 7);
        assert_eq!(built.settings.speed, crate::setup::SPEED_DEFAULT, "the lobby's default");
        built.cycle(crate::setup::Choice::Speed, true);
        let parsed = crate::setup::Settings::parse(&built.settings.encode()).unwrap();
        assert_eq!(parsed.speed, 2, "the speed chosen travels");
        let table = game::speed::SpeedTable::DEFAULT;
        assert_eq!(game::speed::speed_of_setting(u32::from(parsed.speed), table.lobby), 2.0);
    }

    /// The panel's refusal texts are spaced by the user's `dbworld` row 75.
    #[test]
    fn the_refusal_period_is_the_databases() {
        use db::generated::dbworld::{RECORD_BYTES, Row};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbworld.dat")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let table = db::Table::parse(&bytes, RECORD_BYTES).unwrap();
        let row = table.record(75).and_then(Row::new).unwrap();
        assert_eq!(u64::try_from(row.integer_value()).unwrap(), super::REFUSAL_PERIOD_MS);
    }

    /// A power's press asks every selected unit (006573d3): a citizen alone may not cast, and a
    /// caster with its mana behind the citizen on the panel may, where the square follows the
    /// panel unit.
    #[test]
    fn a_power_asks_the_whole_selection() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join("game/data/scenarios/multiplayer/Battle of Waterloo_(5).scn");
        if !scenario.exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, scenario.to_str()).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        let power = |t: &&game::techs::Tech| {
            t.kind == game::techs::POWER_KIND && t.calamity > 0 && t.producer_count > 0
        };
        let tech = *world.techs().iter().find(power).expect("a power someone casts");
        let cost = world.calamity_class(u8::try_from(tech.calamity).unwrap()).unwrap().cost;
        let other = *world.units().iter().find(|u| u.alive && u.owner == 1).unwrap();
        assert!(!tech.produced_by(other.class), "no caster");
        let class = u16::try_from(tech.producers[0]).unwrap();
        let caster = world.spawn(1, class, other.x + 1.0, other.y + 1.0, None).unwrap();
        assert!(world.unit(caster).unwrap().mana >= cost, "placed with its mana full");
        assert!(!super::may_cast(&world, &tech, &[]), "nobody");
        assert!(!super::may_cast(&world, &tech, &[other.id]), "not its power");
        assert!(super::may_cast(&world, &tech, &[other.id, caster]), "one of them may");
    }

    /// A wall drawn with three clicks: the first builds its own tile, each later one the line
    /// from the click before, and the placement stays; a click the person cannot pay for sends
    /// nothing, and a right click ends it (`EEUIBuildWall::Update` 0063fe56).
    fn a_wall_goes_corner_by_corner(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        near: (u16, u16),
    ) {
        use crate::panel::Aim;
        use platform::{Button, Event};
        // Walls come with the later epochs.
        world.advance_to_epoch(1, 3);
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        let class_of = |t: &game::techs::Tech| u16::try_from(t.object).ok();
        let wall = world
            .techs()
            .iter()
            .find(|t| t.kind == 6 && class_of(t).is_some() && world.may_send_gate(1, t.id));
        let (tech, class) = wall.and_then(|t| Some((t.id, class_of(t)?))).expect("a wall");
        let clear = |(x, y): (u16, u16)| {
            (0..9u16).all(|d| crate::placement::site_clear(world, 1, class, (x + d, y)))
        };
        let first = (-20i16..20)
            .flat_map(|dx| (-20i16..20).map(move |dy| (dx, dy)))
            .filter_map(|(dx, dy)| {
                Some((near.0.checked_add_signed(dx)?, near.1.checked_add_signed(dy)?))
            })
            .find(|t| clear(*t))
            .expect("a clear row");
        let target = playing.camera.target;
        playing.camera.target = (f32::from(first.0) + 4.0, f32::from(first.1), target.2);
        let builder = playing.selection.selected[0];
        playing.session.aim = Some(Aim::Wall { builder, tech });
        playing.session.wall = crate::wall_preview::Builder::default();
        let pieces = |world: &game::world::World<'_>| {
            world.units().iter().filter(|u| u.alive && u.owner == 1 && u.class == class).count()
        };
        let mut click = |world: &mut game::world::World<'_>, along: u16| {
            let tile = (first.0 + along, first.1);
            let at = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
            let z = world.map().height_at(at.0, at.1).unwrap_or(0.0);
            let size = crate::display::frame();
            let (x, y) = playing.camera.project([at.0, at.1, z], size.0, size.1).unwrap();
            #[allow(clippy::cast_possible_truncation, reason = "pixels")]
            let pixel = (x.round() as i32, y.round() as i32);
            super::wall_click(world, (playing.camera, playing.selection, playing.session), pixel);
            assert!(playing.session.aim.is_some(), "the placement stays");
            assert_eq!(playing.session.wall.start, Some(tile), "the next starts here");
            world.step();
            pieces(world)
        };
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        assert_eq!([click(world, 0), click(world, 4), click(world, 6)], [1, 5, 7]);
        world.set_stockpile(1, [0; game::world::STOCKPILE_SLOTS]);
        assert_eq!(click(world, 8), 7, "not paid for");
        for event in [
            Event::MouseDown { button: Button::Right, x: 400, y: 200 },
            Event::MouseUp { button: Button::Right, x: 400, y: 200 },
        ] {
            frame(&[event], dressing, world, playing);
        }
        assert!(playing.session.aim.is_none(), "a right click ends it");
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        playing.camera.target = target;
    }

    /// Tab goes round the idle citizens and never to one at work; one that stops is found, by
    /// the key and by the panel's button, and is not once it is inside a building, where the
    /// original's walk finds it on no tile (005d8bf0).
    fn tab_finds_the_idle(
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        citizens: &[u32],
        town: u32,
    ) {
        use crate::hotkeys::Hotkey;
        use game::command::Action;
        let round = |world: &mut game::world::World<'_>,
                     playing: &mut super::Playing<'_, '_>,
                     button: Option<i32>| {
            let keys = [Hotkey::IdleCitizen { add: false }];
            let keys = if button.is_some() { &[][..] } else { &keys[..] };
            playing.selection.selected.clear();
            let mut found = Vec::new();
            for _ in 0..64 {
                let to = (&mut *playing.camera, &mut *playing.selection, &mut *playing.session);
                super::hot_keys((keys, button, None), world, to);
                found.extend(playing.selection.selected.iter().copied());
            }
            found
        };
        let one = citizens[0];
        let at_work = round(world, playing, None);
        assert!(citizens.iter().all(|c| !at_work.contains(c)), "all at work: {at_work:?}");
        playing.selection.command(world, Action::Stop { unit: one });
        world.step();
        assert!(round(world, playing, None).contains(&one), "the one that stopped");
        let button = Some(crate::hud::IDLE_CITIZEN);
        assert!(round(world, playing, button).contains(&one), "the button");
        playing.selection.command(world, Action::Garrison { unit: one, container: town });
        let inside = (0..1200).any(|_| {
            world.step();
            world.unit(one).unwrap().held
        });
        assert!(inside, "the citizen went in");
        assert!(!round(world, playing, None).contains(&one), "nor inside a building");
        // Nor does a saved group take it, which the peers' groups leave out too.
        playing.selection.selected = vec![one, citizens[1]];
        let (control, digit) = (platform::KEY_CONTROL, platform::KEY_DIGITS[4]);
        for event in [
            platform::Event::KeyDown(control),
            platform::Event::KeyDown(digit),
            platform::Event::KeyUp(control),
            platform::Event::KeyDown(digit),
        ] {
            let size = crate::display::frame();
            playing.selection.handle(&event, world, playing.camera, size);
        }
        assert_eq!(playing.selection.selected, [citizens[1]], "the one on the map");
    }

    /// The step of [`a_skirmish_walkthrough`] for Backspace, which deletes units on a Mac:
    /// with the chat or the save screen's name box open it takes a letter and sends nothing.
    fn backspace_under_a_form_deletes_nothing(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        citizen: u32,
    ) {
        use game::command::Action;
        use platform::{Event, KEY_BACKSPACE};
        playing.selection.selected = vec![citizen];
        frame(&[], dressing, world, playing);
        for form in [crate::hud::CHAT_FORM, crate::saves::SAVE_FORM] {
            playing.session.open = Some(form);
            frame(&[Event::Text('a'), Event::Text('b')], dressing, world, playing);
            let typed = playing.session.typing.text().len();
            let before = playing.selection.outbox.as_ref().unwrap().len();
            frame(&[Event::KeyDown(KEY_BACKSPACE)], dressing, world, playing);
            assert_eq!(playing.session.typing.text().len(), typed - 1, "one letter");
            let sent = &playing.selection.outbox.as_ref().unwrap()[before..];
            let deletes = |a: &Action| matches!(a, Action::DeleteLeader | Action::Delete { .. });
            assert!(!sent.iter().any(deletes), "{form}: {sent:?}");
            playing.session.open = None;
        }
    }

    /// Orders of the panel with several units selected, given to the world as in a game alone:
    /// a building placed goes to every selected citizen; a unit's square trains at every
    /// selected building like the panel's, five at each with Shift and none, silently, without
    /// the price of five; its right click drops one at each, five with Shift; too little for
    /// all trains at the first alone; and a research starts at one.
    fn the_whole_selection_takes_an_order(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
    ) {
        use crate::panel::{Press, What, entries, press};
        use game::command::Action;
        use platform::Event;
        // What the orders sent so far selected is told unselected, for the world never had it.
        playing.selection.selected.clear();
        playing.session.aiming.refusals.clear();
        frame(&[], dressing, world, playing);
        let outbox = playing.selection.outbox.take();
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        let mine = |u: &&game::units::Unit| u.alive && u.owner == 1;
        let buttons = dressing.buttons.as_ref().unwrap();
        let (first, _) = house_square(world, buttons);
        let class = world.unit(first).unwrap().class;
        let citizens: Vec<u32> =
            world.units().iter().filter(mine).filter(|u| u.class == class).map(|u| u.id).collect();
        assert!(citizens.len() >= 2, "the start's citizens");
        playing.selection.selected.clone_from(&citizens);
        frame(&[], dressing, world, playing);
        let town = *world
            .units()
            .iter()
            .filter(mine)
            .find(|u| world.kind(1, u.class).maximum_velocity <= 0.0)
            .unwrap();
        let near = (u16::try_from(town.tile().0).unwrap(), u16::try_from(town.tile().1).unwrap());
        let (_, house) = house_square(world, buttons);
        let Some(Press::Aim(crate::panel::Aim::Build { class: house, .. })) =
            press(world, first, &house)
        else {
            panic!("the House square");
        };
        let corner = (-16i16..16)
            .flat_map(|dx| (-16i16..16).map(move |dy| (dx, dy)))
            .filter_map(|(dx, dy)| {
                Some((near.0.checked_add_signed(dx)?, near.1.checked_add_signed(dy)?))
            })
            .find(|t| crate::placement::ghost(world, 1, house, *t, None).is_some_and(|g| g.clear))
            .and_then(|t| crate::placement::corner(t, 2))
            .expect("clear ground");
        playing.session.aim = Some(crate::panel::Aim::Build { builder: first, class: house });
        let build = Action::Build { unit: first, class: house, tile: corner };
        // Not paid for any more, nothing is sent and the placement ends; at the square it is
        // refused with every press, a wall's never.
        world.set_stockpile(1, [0; game::world::STOCKPILE_SLOTS]);
        let before = playing.selection.outbox.replace(Vec::new());
        super::send_aimed(world, (playing.selection, playing.session), Some(build));
        assert_eq!(playing.selection.outbox.take(), Some(Vec::new()), "nothing to send");
        playing.selection.outbox = before;
        assert!(playing.session.aim.is_none(), "the placement ends");
        let (_, square) = house_square(world, buttons);
        let refused = |aim: crate::panel::Aim| {
            super::refusal((square, Press::Aim(aim)), (1, false), (world, first, &citizens))
        };
        let aim = crate::panel::Aim::Build { builder: first, class: house };
        assert_eq!(refused(aim), Some(Some(super::CANNOT_PLACE)), "with its text");
        let wall = crate::panel::Aim::Wall { builder: first, tech: 0 };
        assert_eq!(refused(wall), None, "a wall");
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        playing.session.aim = Some(crate::panel::Aim::Build { builder: first, class: house });
        super::send_aimed(world, (playing.selection, playing.session), Some(build));
        for _ in 0..3 {
            world.step();
        }
        let site = world.units().iter().find(|u| mine(u) && u.class == house).unwrap().id;
        for id in &citizens {
            let target = world.unit(*id).unwrap().goal.target;
            let builds =
                matches!(target, game::behavior::Target::Build { site: s, .. } if s == site);
            assert!(builds, "citizen {id} builds the one house: {target:?}");
        }
        tab_finds_the_idle(world, playing, &citizens, town.id);
        let twin = world.spawn(1, town.class, town.x + 12.0, town.y + 12.0, None).unwrap();
        playing.selection.selected = vec![town.id, twin];
        let squares = entries(world, 1, town.id, buttons);
        let square = |wanted: fn(&Action) -> bool| {
            squares.iter().copied().find(|e| {
                let pressed = press(world, town.id, e);
                !e.dithered && matches!(pressed, Some(Press::Command(a)) if wanted(&a))
            })
        };
        let train = square(|a| matches!(a, Action::Train { .. })).expect("a unit to train");
        let research = square(|a| matches!(a, Action::Research { .. }));
        let What::Tech(tech) = train.what else { panic!("a tech") };
        let lines = |world: &game::world::World<'_>| {
            [town.id, twin].map(|id| world.queue(world.unit(id).unwrap()).len())
        };
        // Sends one press, or a right click, and lets the orders run without finishing a unit.
        let mut go =
            |world: &mut game::world::World<'_>, entry: Option<crate::panel::Entry>, shift| {
                let key = platform::KEY_SHIFT;
                let held = if shift { Event::KeyDown(key) } else { Event::KeyUp(key) };
                frame(&[held], dressing, world, playing);
                match entry {
                    Some(e) => {
                        let to = (&mut *playing.selection, &mut *playing.session);
                        super::press_square(e, town.id, dressing, world, to);
                    }
                    None => super::dequeue(world, playing.selection, town.id, tech),
                }
                world.step();
                frame(&[Event::KeyUp(key)], dressing, world, playing);
                (lines(world), playing.session.refused_ms)
            };
        let full = world.player(1).unwrap().stockpile;
        let (started, refused) = go(world, Some(train), false);
        assert_eq!(started, [1, 1], "one at each");
        let left = world.player(1).unwrap().stockpile;
        let price: [i32; game::world::STOCKPILE_SLOTS] =
            core::array::from_fn(|r| (full[r] - left[r] + 1) / 2);
        assert!(price.iter().any(|p| *p > 0), "each paid");
        assert_eq!(go(world, Some(train), true).0, [6, 6], "five more at each with Shift");
        assert_eq!(go(world, None, false).0, [5, 5], "one dropped at each");
        assert_eq!(go(world, None, true).0, [0, 0], "five at each with Shift");
        world.set_stockpile(1, price);
        let silent = go(world, Some(train), true);
        assert_eq!(silent, ([0, 0], refused), "five not paid for: nothing, and no text");
        assert_eq!(go(world, Some(train), false).0, [1, 0], "enough for the first alone");
        assert_eq!(go(world, None, false).0, [0, 0], "dropped");
        if let Some(research) = research {
            world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
            assert_eq!(go(world, Some(research), false).0, [1, 0], "a research at one");
        }
        // The unit's key held down, repeating and typing its letter as the system does, trains
        // one at each; with Control it is not the square's.
        world.set_stockpile(1, [5000; game::world::STOCKPILE_SLOTS]);
        let before = lines(world);
        let letter = train.key.expect("the unit's key");
        let down = key(letter);
        let Event::KeyDown(code) = down else { panic!("a press") };
        frame(&[down, Event::Text(letter)], dressing, world, playing);
        for _ in 0..10 {
            frame(&[Event::KeyRepeat(code), Event::Text(letter)], dressing, world, playing);
        }
        frame(&[Event::KeyUp(code)], dressing, world, playing);
        let control = platform::KEY_CONTROL;
        frame(&[Event::KeyDown(control), down], dressing, world, playing);
        frame(&[Event::KeyUp(control)], dressing, world, playing);
        playing.selection.selected = vec![town.id, twin];
        world.step();
        assert_eq!(lines(world), before.map(|n| n + 1), "one press, one unit at each");
        // The key acts as it comes up, on the units selected then, and not when a form took the
        // release.
        let before = lines(world);
        frame(&[down], dressing, world, playing);
        world.step();
        assert_eq!(lines(world), before, "nothing while the key is down");
        playing.session.open = Some(crate::hud::OPTIONS_FORM);
        frame(&[Event::KeyUp(code)], dressing, world, playing);
        playing.session.open = None;
        world.step();
        assert_eq!(lines(world), before, "the form took the release");
        frame(&[down], dressing, world, playing);
        frame(&[Event::KeyUp(code)], dressing, world, playing);
        world.step();
        assert_eq!(lines(world), before.map(|n| n + 1), "the next press acts once");
        // A fortress's Unload and an airport's Cancel go to every selected one.
        let made = |wanted: &dyn Fn(&game::classes::Class) -> bool| {
            (1..2000u16).find(|c| world.class(*c).is_some_and(wanted)).expect("a class")
        };
        let kinds = [
            (made(&|c| c.unit_class == crate::panel::UNLOADS_IN_PLACE), crate::panel::UNLOAD),
            (made(&|c| c.airport), crate::panel::AIRPORT_CANCEL),
        ];
        for (at, (class, command)) in (0u8..).zip(kinds) {
            let x = town.x + 20.0 + 10.0 * f32::from(at);
            let pair =
                [0.0f32, 10.0].map(|dy| world.spawn(1, class, x, town.y + dy, None).unwrap());
            playing.selection.selected = pair.to_vec();
            frame(&[], dressing, world, playing);
            playing.selection.outbox = Some(Vec::new());
            let entry =
                crate::panel::Entry { what: What::Command(command), dithered: false, ..train };
            let to = (&mut *playing.selection, &mut *playing.session);
            super::press_square(entry, pair[0], dressing, world, to);
            let sent = playing.selection.outbox.take().unwrap();
            let ordered = |unit: &u32| {
                sent.iter().any(|a| match *a {
                    Action::Member { order: 0x68, unit: member, .. } => member == *unit,
                    Action::ClearAirport { airport } => airport == *unit,
                    _ => false,
                })
            };
            assert!(pair.iter().all(ordered), "both of class {class}: {sent:?}");
        }
        playing.selection.selected = citizens;
        a_wall_goes_corner_by_corner(dressing, world, playing, near);
        playing.selection.outbox = outbox;
    }

    /// Player 1's first citizen and its House square.
    fn house_square(
        world: &game::world::World<'_>,
        buttons: &crate::panel::Buttons,
    ) -> (u32, crate::panel::Entry) {
        use crate::panel::{self, Aim, Press};
        for unit in world.units().iter().filter(|u| u.alive && u.owner == 1) {
            for e in panel::entries(world, 1, unit.id, buttons) {
                if let Some(Press::Aim(Aim::Build { class, .. })) = panel::press(world, unit.id, &e)
                    && world.class(class).is_some_and(|c| c.tile_size == 2)
                {
                    return (unit.id, e);
                }
            }
        }
        panic!("player 1 has a citizen with a two-tile building to place");
    }

    /// The aims' clicks of [`a_skirmish_walkthrough`] (`crate::aim_mouse`), with the right
    /// button over the citizen's own ground: a garrison with nothing to enter there refuses and
    /// ends on the press, an attack on the ground goes on the press, and neither press's
    /// release orders the selection, where a right click of its own does.
    fn aims_take_their_clicks(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        citizen: u32,
    ) {
        use crate::panel::Aim;
        use game::command::Action;
        use platform::{Button, Event};
        let size = crate::display::frame();
        let (x, y) = (i32::try_from(size.0 / 2).unwrap(), i32::try_from(size.1 / 2).unwrap());
        let down = Event::MouseDown { button: Button::Right, x, y };
        let up = Event::MouseUp { button: Button::Right, x, y };
        let sent =
            |playing: &super::Playing<'_, '_>| playing.selection.outbox.as_ref().unwrap().len();
        playing.selection.selected = vec![citizen];
        frame(&[], dressing, world, playing);
        let before = sent(playing);
        playing.session.aim = Some(Aim::Garrison { citizen });
        frame(&[down], dressing, world, playing);
        assert!(playing.session.aim.is_none(), "the press ends it");
        assert_eq!(playing.session.aiming.refusals.len(), 1, "nothing to enter");
        assert_eq!(playing.session.aiming.refusals[0].string, crate::aim_mouse::NO_GARRISON);
        frame(&[up], dressing, world, playing);
        assert_eq!(sent(playing), before, "the release orders nothing");
        playing.session.aim = Some(Aim::AttackGround { unit: citizen });
        frame(&[down], dressing, world, playing);
        assert!(playing.session.aim.is_none(), "the press ends it");
        // Order 0x9f, attack ground, as a member of the selection's order.
        let attacks =
            |a: &Action| matches!(a, Action::Member { order: 0x9f, unit, .. } if *unit == citizen);
        let orders = &playing.selection.outbox.as_ref().unwrap()[before..];
        assert!(orders.iter().any(attacks), "sent at the press: {orders:?}");
        let attacked = sent(playing);
        frame(&[up], dressing, world, playing);
        assert_eq!(sent(playing), attacked, "the release orders nothing");
        frame(&[down, up], dressing, world, playing);
        assert!(sent(playing) > attacked, "a right click of its own orders");
    }

    /// The placement's steps of [`a_skirmish_walkthrough`].
    fn placing_a_house(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        (citizen, house): (u32, crate::panel::Entry),
    ) {
        use platform::{Button, Event};
        let p = dressing.panels.as_ref().unwrap();
        let size = crate::display::frame();
        playing.selection.selected = vec![citizen];
        frame(&[], dressing, world, playing);
        click(p.centre_of(Some(house.slot), 0, size), dressing, world, playing);
        let Some(crate::panel::Aim::Build { class, .. }) = playing.session.aim else {
            panic!("the House square starts the placement");
        };
        let screen =
            |world: &game::world::World<'_>, (x, y): (u16, u16), camera: &view::scene::Camera| {
                let (cx, cy) = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                let z = world.map().height_at(cx, cy).unwrap_or(0.0);
                let (sx, sy) = camera.project([cx, cy, z], size.0, size.1).unwrap();
                #[allow(clippy::cast_possible_truncation, reason = "pixels")]
                (sx as i32, sy as i32)
            };
        // The person's own citizen will move aside (`game::sites`); the town's building stays,
        // so a click on it sends nothing and the aim stays.
        let player = playing.selection.player;
        let mover = world.unit(citizen).unwrap();
        assert_eq!(world.obstacle(mover, (player, class), false), game::sites::Obstacle::Moves);
        let still = |u: &&game::units::Unit| world.kind(player, u.class).maximum_velocity <= 0.0;
        let mut owned = world.units().iter().filter(|u| u.alive && u.owner == player);
        let town = owned.find(still).map(|u| u.tile()).expect("the person's town");
        let own = (u16::try_from(town.0).unwrap(), u16::try_from(town.1).unwrap());
        let blocked = crate::placement::ghost(world, player, class, own, None).unwrap();
        assert!(!blocked.clear, "occupied by a building");
        let sent = playing.selection.outbox.as_ref().map_or(0, Vec::len);
        click(screen(world, own, playing.camera), dressing, world, playing);
        assert_eq!(playing.selection.outbox.as_ref().map_or(0, Vec::len), sent, "nothing sent");
        assert!(playing.session.aim.is_some(), "the placement goes on");
        // A clear site near by, clicked with Shift: built centred there, and the aim stays.
        let clear = (2u16..12)
            .flat_map(|d| [(own.0 + d, own.1), (own.0, own.1 + d), (own.0 + d, own.1 + d)])
            .find(|t| {
                crate::placement::ghost(world, player, class, *t, None).is_some_and(|g| g.clear)
            })
            .expect("clear ground near the town");
        let shift = Event::KeyDown(platform::KEY_SHIFT);
        frame(&[shift], dressing, world, playing);
        let at = screen(world, clear, playing.camera);
        frame(
            &[Event::MouseDown { button: Button::Left, x: at.0, y: at.1 }],
            dressing,
            world,
            playing,
        );
        frame(
            &[Event::MouseUp { button: Button::Left, x: at.0, y: at.1 }],
            dressing,
            world,
            playing,
        );
        let orders = &playing.selection.outbox.as_ref().unwrap()[sent..];
        let corner = crate::placement::corner(clear, 2).unwrap();
        let tech = world.class(class).unwrap().tech_id;
        let (x, y) = (f32::from(corner.0).to_bits(), f32::from(corner.1).to_bits());
        let built = game::command::Action::PlaceBuilding { x, y, tech, shift: true };
        assert!(orders.contains(&built), "queued, centred on the click: {orders:?}");
        assert!(playing.session.aim.is_some(), "Shift keeps the placement");
        frame(&[Event::KeyUp(platform::KEY_SHIFT)], dressing, world, playing);
        frame(
            &[Event::MouseUp { button: Button::Right, x: at.0, y: at.1 }],
            dressing,
            world,
            playing,
        );
        assert!(playing.session.aim.is_none(), "a right click ends it");
        // Nothing to pay with: the square refuses.
        world.set_stockpile(1, [0; game::world::STOCKPILE_SLOTS]);
        frame(&[], dressing, world, playing);
        let lines = playing.session.chat_log.posted();
        for _ in 0..2 {
            click(p.centre_of(Some(house.slot), 0, size), dressing, world, playing);
        }
        assert!(playing.session.aim.is_none(), "no placement without the means");
        assert_eq!(
            playing.session.chat_log.posted(),
            lines + 2,
            "the refusal's text with each press"
        );
    }

    /// Waterloo's squares by kind of press, each with its unit: a build, another tech, Set
    /// Unit Behavior, and a command acting at once.
    fn square_kinds(
        world: &game::world::World<'_>,
        buttons: &crate::panel::Buttons,
    ) -> [(u32, crate::panel::Entry); 4] {
        use crate::panel::{self, Aim, Press, What};
        let mut kinds: [Option<(u32, panel::Entry)>; 4] = [None; 4];
        for unit in world.units().iter().filter(|u| u.alive) {
            // A dithered square refuses its press (the player cannot pay), so only one the
            // player can use is taken for a tech.
            for e in panel::entries(world, unit.owner, unit.id, buttons) {
                let kind = match (e.what, panel::press(world, unit.id, &e)) {
                    (What::Tech(_), _) if e.dithered => continue,
                    (_, Some(Press::Aim(Aim::Build { .. }))) => 0,
                    (What::Tech(_), Some(_)) => 1,
                    (What::Command(panel::SET_BEHAVIOR), _) => 2,
                    (What::Command(_), Some(Press::Each(_))) => 3,
                    _ => continue,
                };
                kinds[kind].get_or_insert((unit.id, e));
            }
        }
        let [Some(a), Some(b), Some(c), Some(d)] = kinds else {
            panic!("Waterloo has every kind of square: {kinds:?}");
        };
        [a, b, c, d]
    }

    /// 18: the build square starts the placement and keeps the citizen selected; the other
    /// kinds act and keep their unit selected. Each square comes with its unit's owner.
    fn squares_reach_the_panel(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        squares: [((u32, crate::panel::Entry), u8); 3],
    ) {
        let p = dressing.panels.as_ref().unwrap();
        let size = crate::display::frame();
        for (index, ((unit, entry), owner)) in squares.into_iter().enumerate() {
            playing.selection.player = owner;
            playing.selection.selected = vec![unit];
            frame(&[], dressing, world, playing);
            let sent = playing.selection.outbox.as_ref().map_or(0, Vec::len);
            click(p.centre_of(Some(entry.slot), 0, size), dressing, world, playing);
            assert_eq!(playing.selection.selected, [unit], "kept: the click was the panel's");
            let now = playing.selection.outbox.as_ref().map_or(0, Vec::len);
            if index == 0 {
                let aim = playing.session.aim;
                assert!(
                    matches!(aim, Some(crate::panel::Aim::Build { builder, .. }) if builder == unit),
                    "placing the building"
                );
            }
            assert!(now > sent || playing.session.aim.is_some(), "the square acted: {entry:?}");
            playing.session.aim = None;
        }
    }

    /// 15: the stance sub-panel opens from Set Unit Behavior and closes as the original's does.
    fn stance_sub_panel_closes(
        dressing: &crate::hud::Dressing<'_>,
        world: &mut game::world::World<'_>,
        playing: &mut super::Playing<'_, '_>,
        (unit, set_behaviour): (u32, crate::panel::Entry),
    ) {
        use crate::{hud, panel};
        let p = dressing.panels.as_ref().unwrap();
        let size = crate::display::frame();
        let square = |e: &panel::Entry| p.centre_of(Some(e.slot), 0, size);
        let player = playing.selection.player;
        let other = world.units().iter().find(|u| u.alive && u.owner == player && u.id != unit);
        let other = other.map(|u| u.id).unwrap();
        playing.selection.selected = vec![unit];
        frame(&[], dressing, world, playing);
        click(square(&set_behaviour), dressing, world, playing);
        assert_eq!(p.opened(), hud::STANCES, "Set Unit Behavior opens it");
        // Open, the stance row lies over Set Unit Behavior's own square (slot 32 under Scout),
        // so it is pressed again by its hot key.
        if let Some(key) = set_behaviour.key {
            frame(&[self::key(key)], dressing, world, playing);
            assert_eq!(p.opened(), hud::STANCES, "pressed again it stays");
        }
        let entries = panel::entries(world, player, unit, dressing.buttons.as_ref().unwrap());
        let find = |command| entries.iter().find(|e| e.what == panel::What::Command(command));
        if let Some(formation) = find(panel::SET_FORMATION) {
            // The formation square lies under the stance row too: close it with a stance first.
            click(p.centre_of(None, 3007, size), dressing, world, playing);
            assert_eq!(p.opened(), 0, "a stance chosen closes it");
            click(square(formation), dressing, world, playing);
            assert_eq!(p.opened(), hud::FORMATIONS, "Set Formation opens its own");
            click(square(&set_behaviour), dressing, world, playing);
            assert_eq!(p.opened(), hud::STANCES, "the other sub-panel replaces it");
        }
        if let Some(stop) = find(panel::STOP).filter(|e| !(32..36).contains(&e.slot)) {
            click(square(stop), dressing, world, playing);
            assert_eq!(p.opened(), 0, "another square's press closes it");
            click(square(&set_behaviour), dressing, world, playing);
        }
        let sent = playing.selection.outbox.as_ref().map_or(0, Vec::len);
        click(p.centre_of(None, 3005, size), dressing, world, playing);
        assert_eq!(p.opened(), 0, "a stance chosen closes it");
        let orders = &playing.selection.outbox.as_ref().unwrap()[sent..];
        let stand = |a: &game::command::Action| {
            matches!(a, game::command::Action::SetBehavior { stance: 1, .. })
        };
        assert!(orders.iter().any(stand), "Stand Ground reached the panel: {orders:?}");
        assert_eq!(playing.selection.selected, [unit], "and kept the selection");
        click(square(&set_behaviour), dressing, world, playing);
        playing.selection.selected = vec![other];
        frame(&[], dressing, world, playing);
        assert_eq!(p.opened(), 0, "another unit selected closes it");
        playing.selection.selected = vec![unit];
        frame(&[], dressing, world, playing);
        click(square(&set_behaviour), dressing, world, playing);
        assert_eq!(p.opened(), hud::STANCES);
        playing.selection.selected.clear();
        frame(&[], dressing, world, playing);
        assert_eq!(p.opened(), 0, "the selection emptied closes it");
    }

    /// A drag begun on the world keeps the mouse, as the original's lasso does: over frames,
    /// a press on the world, a move and a release over the interface (the panels cover y ≥ 100
    /// here) give the release to the world, after the move, and not to the interface; a press
    /// and release on the interface stay the interface's; in one frame a drag then a click put
    /// the drag's release between the two presses; with an aim under way a press starts no
    /// drag.
    #[test]
    fn a_drag_keeps_its_release_over_the_interface() {
        use platform::{Button, Event};
        let covers = |(_, y): (i32, i32)| y >= 100;
        let down = |x, y| Event::MouseDown { button: Button::Left, x, y };
        let up = |x, y| Event::MouseUp { button: Button::Left, x, y };
        let moved = Event::MouseMoved { x: 50, y: 150 };
        let (rest, released) = super::drag_release(&[down(10, 10)], false, None, covers);
        assert_eq!((rest.as_slice(), released), (&[down(10, 10)][..], None), "still held");
        let frame = [moved, up(50, 150)];
        let (rest, released) = super::drag_release(&frame, true, None, covers);
        assert_eq!(rest, [moved], "the interface never sees the release");
        assert_eq!(released, Some((true, up(50, 150))), "the world's, from an earlier press");
        assert_eq!(super::with_released(vec![moved], released), [moved, up(50, 150)], "in order");
        let on_panel = [down(10, 150), up(10, 150)];
        let (rest, released) = super::drag_release(&on_panel, false, None, covers);
        assert_eq!((rest.as_slice(), released), (&on_panel[..], None), "the panel's click");
        let both = [down(10, 10), up(50, 150), down(20, 20), up(20, 20)];
        let (rest, released) = super::drag_release(&both, false, None, covers);
        assert_eq!(rest, [down(10, 10), down(20, 20), up(20, 20)], "only the drag's release");
        let world = super::with_released(rest, released);
        assert_eq!(world, both, "the drag ends before the click");
        let aim = Some(crate::panel::Aim::Build { builder: 1, class: 34 });
        let aimed = [down(10, 10), up(50, 150)];
        let (rest, released) = super::drag_release(&aimed, false, aim, covers);
        assert_eq!((rest.as_slice(), released), (&aimed[..], None), "an aim's press is no drag");
    }

    /// The scroll settings at their sliders' starts: the side scroll's 200 and the grab
    /// scroll's 50, over 100.
    const SETTINGS: (f32, f32) = (2.0, 0.5);
    const SQUARE: crate::scroll::Limits<'static, 'static> =
        crate::scroll::Limits { side: 100.0, map: None };

    /// Frames rest until their deadline and the next is a frame later; a slightly late frame
    /// keeps the schedule, so the rate holds without drift; one more than a frame late starts
    /// afresh from now instead of rushing to catch up.
    #[test]
    fn frames_are_paced_by_deadline() {
        let frame = FRAME_NANOSECONDS;
        assert_eq!(pace(frame - 4_000_000, frame, frame), (4_000_000, 2 * frame), "early rests");
        assert_eq!(
            pace(frame + 1_000_000, frame, frame),
            (0, 2 * frame),
            "a little late keeps time"
        );
        assert_eq!(pace(5 * frame, frame, frame), (0, 6 * frame), "far behind starts afresh");
        let (mut deadline, mut now) = (frame, 0u64);
        for _ in 0..60 {
            let (rest, next) = pace(now, deadline, frame);
            now += rest + 1_000; // A frame's work done in a microsecond, then the rest slept.
            deadline = next;
        }
        assert!(now.abs_diff(60 * frame) < 2_000, "sixty frames take a second, without drift");
    }

    /// Who paces frames: a GPU with vertical sync leaves it to the swap; a GPU without it runs
    /// uncapped, or at `max_fps`; software keeps 60 a second unless `max_fps` says otherwise.
    #[test]
    fn frames_are_paced_only_when_nothing_else_paces_them() {
        use crate::preferences::Renderer::{Metal, OpenGl, Software};
        assert_eq!(super::frame_interval(OpenGl, true, 0), None, "the swap waits");
        assert_eq!(super::frame_interval(OpenGl, true, 30), None, "the display paces");
        assert_eq!(super::frame_interval(OpenGl, false, 0), None, "uncapped");
        assert_eq!(super::frame_interval(OpenGl, false, 200), Some(5_000_000), "capped");
        assert_eq!(super::frame_interval(Metal, true, 0), None, "Metal's drawable waits");
        assert_eq!(super::frame_interval(Metal, false, 200), Some(5_000_000), "capped");
        assert_eq!(super::frame_interval(Software, false, 0), Some(FRAME_NANOSECONDS));
        assert_eq!(super::frame_interval(Software, true, 100), Some(10_000_000));
    }

    /// F1 leaves a game the editor's test play started, and does nothing in any other (the
    /// handler 00649c49 asks for the single player and the editor's flag).
    #[test]
    fn f1_leaves_only_the_editors_test_play() {
        let mut session = crate::session::Session::new();
        super::leave_for_editor(&mut session);
        assert!(!session.quit, "a plain game stays");
        session.from_editor = true;
        super::leave_for_editor(&mut session);
        assert!(session.quit, "a test play returns to the editor");
    }

    /// The wheel and the grab steer the camera: a notch forward comes a twentieth nearer, and a
    /// middle-button drag right and up moves the camera right and up, `GRAB_STEP` a pixel at
    /// the middle zoom and setting.
    #[test]
    fn the_wheel_and_the_grab_steer() {
        let mut camera = view::scene::Camera::top_down((50.0, 50.0, 0.0), 1.0);
        crate::scene::set_zoom(&mut camera, 0.5);
        let turns = crate::hand::Turns { notches: 1, grab: (0, 0), edge: false };
        crate::scene::steer(&mut camera, (&[], (-1, -1), (800, 600)), turns, (&SQUARE, SETTINGS));
        assert!((crate::scene::zoom_of(&camera) - 0.45).abs() < 1.0e-5, "a twentieth nearer");
        let (right, up) = crate::scene::grab_travel(0.5, (10, -20), 0.5);
        assert!((right - 0.7).abs() < 1.0e-5 && (up - 1.4).abs() < 1.0e-5, "0.07 a pixel");
        let before = camera.target;
        let turns = crate::hand::Turns { notches: 0, grab: (10, 0), edge: false };
        crate::scene::steer(&mut camera, (&[], (-1, -1), (800, 600)), turns, (&SQUARE, SETTINGS));
        assert!(camera.target != before, "the grab moved the camera");
    }

    /// A game starts through the perspective camera the original always plays with, with no
    /// option asking for it: at the farthest zoom, 35° down; `--zoom` levels tilt it as
    /// `CameraPitchForZoom`'s normal mode does, −5° at 0 and −20° half way.
    #[test]
    fn the_game_starts_with_the_camera_that_tilts_as_it_zooms() {
        let start = super::start_camera(None, (None, 64.0), &super::Options::default());
        assert_eq!(start.lens, view::scene::Lens::Perspective { zoom: 1.0 }, "the farthest");
        assert!((start.pitch.to_degrees() + 35.0).abs() < 1.0e-3, "35° down");
        for (zoom, degrees) in [(0.0, -5.0), (0.5, -20.0), (1.0, -35.0)] {
            let options = super::Options { zoom: Some(zoom), ..super::Options::default() };
            let camera = super::start_camera(None, (None, 64.0), &options);
            assert!((camera.pitch.to_degrees() - degrees).abs() < 1.0e-3, "{zoom}: {degrees}");
        }
    }

    /// `]` held comes nearer and `[` goes farther, a step of the zoom's own law a frame; = and −,
    /// which change the game's speed, leave the camera alone.
    #[test]
    fn the_brackets_zoom_and_the_speed_keys_do_not() {
        let key = |code: u8| {
            (0..=0xffu16).find(|k| platform::scan_code(*k) == Some(code)).expect("a key's code")
        };
        let none = crate::hand::Turns::default();
        let mut camera = view::scene::Camera::top_down((32.0, 32.0, 0.0), 1.0);
        crate::scene::set_zoom(&mut camera, 0.5);
        let mut press = |code: u8| {
            let before = crate::scene::zoom_of(&camera);
            let held = [key(code)];
            let held = (&held[..], (-1, -1), (800, 600));
            crate::scene::steer(&mut camera, held, none, (&SQUARE, SETTINGS));
            crate::scene::zoom_of(&camera) - before
        };
        assert!((-0.0101..-0.003).contains(&press(0x1b)), "nearer");
        assert!((0.003..0.0101).contains(&press(0x1a)), "farther");
        assert_eq!((press(0x0d), press(0x0c)), (0.0, 0.0), "= and − are the speed's");
    }

    /// The perspective camera zooms by its own level: a wheel notch forward from the farthest
    /// brings it a twentieth nearer, tilting it from −35° to −33.5° and bringing it from 20.5 to
    /// 19.47 behind the point it looks at; recentring raises that point 0.4 over the ground.
    #[test]
    fn the_perspective_camera_steers_by_its_zoom() {
        let mut camera = view::scene::Camera::perspective((50.0, 50.0), 0.0, 1.0);
        let turns = crate::hand::Turns { notches: 1, grab: (0, 0), edge: false };
        crate::scene::steer(&mut camera, (&[], (-1, -1), (800, 600)), turns, (&SQUARE, SETTINGS));
        assert!((crate::scene::zoom_of(&camera) - 0.95).abs() < 1.0e-5, "a twentieth nearer");
        assert!((camera.pitch.to_degrees() + 33.5).abs() < 1.0e-3, "{}", camera.pitch);
        assert!((camera.distance - 19.47).abs() < 1.0e-4, "{}", camera.distance);
        camera.look_at((10.0, 20.0), 2.0);
        assert_eq!(camera.target, (10.0, 20.0, 2.4));
        assert_eq!(super::ground_at(None, (10.0, 20.0)), 0.0, "no map, no height");
    }

    /// `--saved-game PATH` opens the file as a scenario to resume; `--scenario` does not, and a
    /// saved game with a random map as well is refused.
    #[test]
    fn the_command_line_opens_saved_games() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let options = super::parse(&words(&["--saved-game", "game/saves/a.sav"])).unwrap();
        assert_eq!(options.scenario.as_deref(), Some("game/saves/a.sav"));
        assert!(options.saved_game);
        assert!(!super::parse(&words(&["--scenario", "a.scn"])).unwrap().saved_game);
        assert!(super::parse(&words(&["--saved-game", "a.sav", "--random-map", "x"])).is_err());
        assert!(super::parse(&words(&["--saved-game"])).is_err(), "a path is needed");
        let back = words(&["--menus", "saved-games", "--refusal", "7153"]);
        assert_eq!(super::parse(&back).unwrap().refusal, Some(crate::load_screens::DAMAGED));
        assert!(super::parse(&words(&["--refusal", "1"])).is_err(), "only a load's refusals");
    }

    /// Over Waterloo's running world: Save Game's writer saves the world, play goes on, and
    /// loading the file brings back the very state saved (its checksum), as Play Saved Game
    /// does; and the snapshot taken at the start brings the start back, as Restart Game does.
    /// The save is written under the git-ignored `game/`.
    #[test]
    fn a_saved_game_loads_back() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let start = (world.tick(), world.checksum(), super::snapshot(&world, None));
        for _ in 0..20 {
            world.step();
        }
        let saved = (world.tick(), world.checksum());
        let file = root.join("game/saves/test.eesv");
        let mut kept = crate::control_groups::Groups { player: 1, ..Default::default() };
        kept.groups[3] = vec![world.units()[0].id];
        let written =
            super::save_world(&world, None, &file, (&[], (&Default::default(), &kept), None))
                .unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert_ne!(world.tick(), saved.0, "play went on");
        let file_bytes = std::fs::read(&file).unwrap();
        let (labels, save) = super::saved_labels::unwrap(&file_bytes).unwrap();
        assert!(labels.is_some(), "the names ride with the save");
        let groups = super::control_groups::split(&file_bytes).unwrap().0;
        assert_eq!(groups, Some(kept), "and the person's saved groups");
        game::save::load_game(&mut world, None, save).unwrap();
        assert_eq!((world.tick(), world.checksum()), saved, "the saved state, {written} bytes");
        // Restart Game loads the snapshot taken as the game began.
        game::save::load_game(&mut world, None, &start.2).unwrap();
        assert_eq!((world.tick(), world.checksum()), (start.0, start.1), "back to the start");
    }

    /// Restart Game takes the session back with the world: the next frame plays one frame's
    /// ticks (the original's restart begins the clock again), the result shown is gone and the
    /// time line's samples start over.
    #[test]
    fn a_restarted_game_begins_its_clock_again() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let mut session = crate::session::Session::new();
        let mut selection = crate::select::Selection::new(1);
        session.fixed_frame = Some(50_000_000);
        session.start = super::snapshot(&world, None);
        let start = world.tick();
        // The game began with units seen and lost to the fog, as one from a saved game does.
        let doppelganger =
            scenario::map_fields::Doppelganger { unit_id: 1, player: 1, complex: None };
        session.begun_with = (vec![doppelganger; 2], crate::control_groups::Groups::default());
        let frame = |world: &mut game::world::World<'_>, session: &mut crate::session::Session| {
            let played = session.tick();
            let mut tape = crate::tape::Tape::Off;
            crate::sim::advance(world, &mut (), played, &mut tape).unwrap();
            session.history.sample(world);
        };
        for _ in 0..40 {
            frame(&mut world, &mut session);
        }
        assert_eq!(world.tick(), start + 40, "a tick a frame");
        session.presentation.end(true);
        // Units selected, grouped and told to the simulation in the game before.
        let own = world.units().iter().filter(|u| u.owner == 1 && u.alive).map(|u| u.id);
        let own: Vec<u32> = own.take(3).collect();
        assert_eq!(own.len(), 3, "the person's units");
        selection.take_groups(&crate::control_groups::Groups {
            player: 1,
            selected: own.clone(),
            groups: core::array::from_fn(|_| own.clone()),
        });
        let restart = (crate::hud::RESTART_GAME, None);
        super::options_action(restart, (&mut world, None), (&mut selection, &mut session));
        assert_eq!(world.tick(), start, "back to the start");
        assert_eq!(selection.selected, world.selection(1), "what the simulation has selected");
        let mut left = crate::control_groups::Groups::default();
        selection.give_groups(&mut left);
        assert!(left.groups.iter().all(Vec::is_empty), "no group of the game before");
        assert_eq!(session.remembered.waiting(), 2, "what the fog hid as the game began");
        assert!(session.presentation.over.is_none(), "nobody has won");
        let before = session.history.points.iter().flatten().flatten();
        assert!(before.clone().all(|t| t.tick < start), "no points of the game before");
        for played in 1..=5 {
            frame(&mut world, &mut session);
            assert_eq!(world.tick(), start + played, "a tick a frame again, no catching up");
        }
    }

    /// A game recorded with `--record` plays back with `--replay` to the same state: Waterloo,
    /// with move orders given at tick 10, recorded for 120 ticks, then played from the start
    /// snapshot, every checksum agreeing. A recording with one checksum changed stops there.
    #[test]
    fn a_recorded_game_plays_back() {
        use std::time::Duration;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let start = super::snapshot(&world, None);
        // One file a process, so test runs in other checkouts cannot overwrite it mid-test.
        let name = format!("empire-earth-app-test-{}.replay", std::process::id());
        let file = std::env::temp_dir().join(name);
        let file = file.to_str().unwrap().to_owned();
        let settings = "scenario Waterloo; player 1";
        let recorder =
            crate::tape::Recorder::new(file.clone(), &start, world.player_count(), (settings, &[]));
        let mut tape = crate::tape::Tape::Record(recorder);
        let run = |world: &mut game::world::World<'_>, tape: &mut crate::tape::Tape, to: u32| {
            for _ in 0..to {
                let due = Duration::from_millis(u64::from(world.tick() + 1) * 50);
                crate::sim::advance(world, &mut (), due, tape).unwrap();
            }
        };
        run(&mut world, &mut tape, 10);
        let movers: Vec<u32> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == 1 && world.kind(1, u.class).maximum_velocity > 0.0)
            .take(8)
            .map(|u| u.id)
            .collect();
        assert!(!movers.is_empty(), "player 1 has units that move");
        for (sequence, unit) in (0u32..).zip(&movers) {
            let action = game::command::Action::Move { unit: *unit, goal: (40, 40) };
            let command =
                game::command::Command { tick: world.tick(), player: 1, sequence, action };
            world.submit(command).unwrap();
        }
        run(&mut world, &mut tape, 110);
        let end = (world.tick(), world.checksum());
        let crate::tape::Tape::Record(recorder) = &mut tape else { unreachable!() };
        recorder.write().unwrap();
        game::save::load_game(&mut world, None, &start).unwrap();
        let playback = crate::tape::Playback::load(&file, &start).unwrap();
        let mut tape = crate::tape::Tape::Play(Box::new(playback));
        run(&mut world, &mut tape, 120);
        let crate::tape::Tape::Play(playback) = &tape else { unreachable!() };
        assert_eq!(playback.failed, None, "every checksum agreed");
        assert_eq!(playback.progress(), (120, 120), "the whole recording");
        assert_eq!(playback.settings.as_deref(), Some(settings), "the settings record");
        assert_eq!((world.tick(), world.checksum()), end, "the recorded game's end");
        // Change the last checksum's lowest byte: playback stops at it.
        let mut bytes = std::fs::read(&file).unwrap();
        let last = bytes.len() - 8;
        bytes[last] ^= 1;
        std::fs::write(&file, &bytes).unwrap();
        game::save::load_game(&mut world, None, &start).unwrap();
        let mut tape =
            crate::tape::Tape::Play(Box::new(crate::tape::Playback::load(&file, &start).unwrap()));
        run(&mut world, &mut tape, 120);
        let crate::tape::Tape::Play(playback) = &tape else { unreachable!() };
        assert!(playback.failed.is_some(), "a changed checksum is caught");
        assert!(crate::tape::Playback::load(&file, &[1, 2, 3]).is_err(), "another start refused");
        std::fs::remove_file(&file).unwrap();
    }

    /// Watching a replay, the person's pause paces it as it paces a game: the session's played
    /// time (`Session::tick`, fixed 50 ms frames here) is what `sim::advance` plays the recorded
    /// turns to. Paused, no turn plays; running, a frame plays one; every checksum still agrees.
    /// The game's speed is the recording's own (its `GameSpeed` commands set the world's step):
    /// a `GameSpeed` command from a watcher's selection is never submitted, so the world's
    /// speed stays and the replay goes on agreeing.
    #[test]
    fn a_replay_pauses() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(crate::triggers::WATERLOO);
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let start = super::snapshot(&world, None);
        let name = format!("empire-earth-app-pace-{}.replay", std::process::id());
        let file = std::env::temp_dir().join(name).to_str().unwrap().to_owned();
        let recorder =
            crate::tape::Recorder::new(file.clone(), &start, world.player_count(), ("", &[]));
        let mut tape = crate::tape::Tape::Record(recorder);
        for _ in 0..40 {
            let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
            crate::sim::advance(&mut world, &mut (), due, &mut tape).unwrap();
        }
        let crate::tape::Tape::Record(recorder) = &mut tape else { unreachable!() };
        recorder.write().unwrap();
        game::save::load_game(&mut world, None, &start).unwrap();
        let mut session = crate::session::Session::new();
        session.tape =
            crate::tape::Tape::Play(Box::new(crate::tape::Playback::load(&file, &start).unwrap()));
        session.fixed_frame = Some(50_000_000);
        let frames = |world: &mut game::world::World<'_>,
                      session: &mut crate::session::Session,
                      count: u32| {
            let before = world.tick();
            for _ in 0..count {
                let played = session.tick();
                crate::sim::advance(world, &mut (), played, &mut session.tape).unwrap();
            }
            world.tick() - before
        };
        session.paused = true;
        assert_eq!(frames(&mut world, &mut session, 5), 0, "paused: nothing plays");
        session.paused = false;
        assert_eq!(frames(&mut world, &mut session, 4), 4, "a tick a 50 ms frame");
        session.paused = true;
        assert_eq!(frames(&mut world, &mut session, 3), 0, "paused again");
        session.paused = false;
        let mut watcher = crate::select::Selection::new(1);
        watcher.watching = true;
        let speed = world.speed();
        let faster = session.speeds.unwrap().keypad_speed(speed, true).to_bits();
        watcher.command(&mut world, game::command::Action::GameSpeed { speed: faster });
        assert_eq!(frames(&mut world, &mut session, 4), 4, "on from where it stopped");
        assert_eq!(world.speed().to_bits(), speed.to_bits(), "a watcher sends no speed");
        let crate::tape::Tape::Play(playback) = &session.tape else { unreachable!() };
        assert_eq!(playback.failed, None, "every checksum agreed");
        assert_eq!(playback.progress(), (8, 40), "eight of the forty turns");
        std::fs::remove_file(&file).unwrap();
    }

    /// A random-map game records and plays back as a scenario's does: a small Continental
    /// map with the computer player running inside every tick, the person's citizens sent
    /// across the map at tick 10, recorded for 300 ticks from the generated world's start
    /// snapshot; played back from that snapshot with a fresh computer player, every checksum
    /// agrees and the world ends where the recording did.
    #[test]
    fn a_random_map_game_plays_back() {
        use std::time::Duration;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut built = crate::setup::Setup::new(choices.clone(), 11);
        built.settings.map_size = 0;
        built.set_epoch_start(0);
        let types = crate::skirmish::map_types(&root);
        built.settings.map_type =
            u16::try_from(types.iter().position(|t| t == "Continental").unwrap()).unwrap();
        let skirmish = crate::skirmish::build(&root, &built.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let start = super::snapshot(&world, None);
        let data = crate::sim::computer_data(&root).unwrap();
        let difficulty = game::computer::Difficulty::Medium;
        let name = format!("empire-earth-app-random-{}.replay", std::process::id());
        let file = std::env::temp_dir().join(name).to_str().unwrap().to_owned();
        let settings = "random map Continental; player 1";
        let recorder =
            crate::tape::Recorder::new(file.clone(), &start, world.player_count(), (settings, &[]));
        let mut tape = crate::tape::Tape::Record(recorder);
        let mut computers = crate::sim::computers((&world, &data), 1, difficulty);
        let run = |world: &mut game::world::World<'_>,
                   players: &mut dyn lockstep::Players,
                   tape: &mut crate::tape::Tape,
                   to: u32| {
            for _ in 0..to {
                let due = Duration::from_millis(u64::from(world.tick() + 1) * 50);
                crate::sim::advance(world, players, due, tape).unwrap();
            }
        };
        run(&mut world, &mut computers, &mut tape, 10);
        let movers: Vec<u32> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == 1 && world.kind(1, u.class).maximum_velocity > 0.0)
            .map(|u| u.id)
            .collect();
        assert!(!movers.is_empty(), "the person has units that move");
        for (sequence, unit) in (0u32..).zip(&movers) {
            let action = game::command::Action::Move { unit: *unit, goal: (20, 20) };
            let command =
                game::command::Command { tick: world.tick(), player: 1, sequence, action };
            world.submit(command).unwrap();
        }
        run(&mut world, &mut computers, &mut tape, 290);
        let end = (world.tick(), world.checksum());
        let crate::tape::Tape::Record(recorder) = &mut tape else { unreachable!() };
        recorder.write().unwrap();
        game::save::load_game(&mut world, None, &start).unwrap();
        let mut computers = crate::sim::computers((&world, &data), 1, difficulty);
        let playback = crate::tape::Playback::load(&file, &start).unwrap();
        let mut tape = crate::tape::Tape::Play(Box::new(playback));
        run(&mut world, &mut computers, &mut tape, 300);
        let crate::tape::Tape::Play(playback) = &tape else { unreachable!() };
        assert_eq!(playback.failed, None, "every checksum agreed");
        assert_eq!(playback.progress(), (300, 300), "the whole recording");
        assert_eq!(playback.settings.as_deref(), Some(settings), "the settings record");
        assert_eq!((world.tick(), world.checksum()), end, "the recorded game's end");
        std::fs::remove_file(&file).unwrap();
    }

    /// A resumed saved game records and plays back too: Waterloo made a saved game ninety
    /// seconds in (its multiplayer chunk's clock set, as `sim`'s test makes it), resumed as
    /// `--saved-game` does, its units ordered at once and recorded for 120 ticks from the
    /// resumed world's snapshot; playback from that snapshot starts at tick 1200 (Waterloo runs
    /// at 1.5) and agrees on every checksum to the recording's end.
    #[test]
    fn a_saved_game_records_and_plays_back() {
        use std::time::Duration;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let file = std::fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&file).unwrap();
        let chunk = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Other(8));
        let chunk = chunk.unwrap();
        let mut physics = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut physics).unwrap();
        let version = (chunk.major, chunk.minor);
        scenario::physics::set_game_milliseconds(&mut physics, version, 90_000.0).unwrap();
        let mut saved = vec![0u8; file.len() + physics.len()];
        let bodies = [(scenario::ChunkKind::Other(8), &physics[..])];
        let length = scenario::replace_chunks(&file, &bodies, &mut saved).unwrap();
        saved.truncate(length as usize);
        let mut simulation = crate::sim::Sim::load(&root, &saved).unwrap();
        simulation.resume_saved_game(&saved).unwrap();
        let mut world = simulation.world().unwrap();
        // Ninety seconds in Waterloo's own 75 ms steps (its world chunk's speed 1.5).
        assert_eq!(world.tick(), 1200, "resumed ninety seconds in");
        let start = super::snapshot(&world, None);
        let name = format!("empire-earth-app-saved-{}.replay", std::process::id());
        let replay = std::env::temp_dir().join(name).to_str().unwrap().to_owned();
        let settings = "saved game Waterloo; player 1";
        let recorder = crate::tape::Recorder::new(
            replay.clone(),
            &start,
            world.player_count(),
            (settings, &[]),
        );
        let mut tape = crate::tape::Tape::Record(recorder);
        let run = |world: &mut game::world::World<'_>, tape: &mut crate::tape::Tape, to: u32| {
            for _ in 0..to {
                let due = Duration::from_millis(u64::from(world.tick() + 1) * 50);
                crate::sim::advance(world, &mut (), due, tape).unwrap();
            }
        };
        let movers: Vec<u32> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == 1 && world.kind(1, u.class).maximum_velocity > 0.0)
            .take(8)
            .map(|u| u.id)
            .collect();
        assert!(!movers.is_empty(), "player 1 has units that move");
        for (sequence, unit) in (0u32..).zip(&movers) {
            let action = game::command::Action::Move { unit: *unit, goal: (40, 40) };
            let command =
                game::command::Command { tick: world.tick(), player: 1, sequence, action };
            world.submit(command).unwrap();
        }
        run(&mut world, &mut tape, 120);
        let end = (world.tick(), world.checksum());
        assert_eq!(end.0, 1320, "120 ticks recorded");
        let crate::tape::Tape::Record(recorder) = &mut tape else { unreachable!() };
        recorder.write().unwrap();
        game::save::load_game(&mut world, None, &start).unwrap();
        assert_eq!(world.tick(), 1200, "the snapshot is the resumed game");
        let playback = crate::tape::Playback::load(&replay, &start).unwrap();
        let mut tape = crate::tape::Tape::Play(Box::new(playback));
        run(&mut world, &mut tape, 120);
        let crate::tape::Tape::Play(playback) = &tape else { unreachable!() };
        assert_eq!(playback.failed, None, "every checksum agreed");
        assert_eq!(playback.settings.as_deref(), Some(settings), "the settings record");
        assert_eq!((world.tick(), world.checksum()), end, "the recorded game's end");
        std::fs::remove_file(&replay).unwrap();
    }
}

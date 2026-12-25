//! The editor's tools on the scenario being edited: the terrain brush's squares and strokes,
//! undo and redo, the rotation, a player's settings and diplomacy, and a new blank map.
//!
//! The terrain brush paints the square of side `2r + 1` tiles centred on the tile under the
//! mouse (`EEUIFSEPaint::MouseLButtonDown` 00593dfa passes `(x − r, y + r, x + r, y − r)` to
//! `EESEAPaintTerrain::PaintArea` 00598d81, which queues the rectangle when any of its tiles is
//! on the map, and `Execute` 00598ca8 paints every tile of it). While the button is held, each
//! move paints the square at every tile on the line from the last tile to the new one
//! (`EEUIFSEPaint::MouseMove` 0059400b steps the line a tile at a time). The brush's radius is
//! the chosen brush size: Tiny 2, Small 3, Medium 4, Large 5, Huge 6 (`EEUIFSEBrushGroup`
//! 005900bb builds the five radio buttons, strings 0x5015 to 0x5019, with those radii, Tiny
//! checked).
//!
//! Undo and redo (`EEUIFSEUndo`, `EEUIFSERedo`, strings 0x501a and 0x501b) step through whole
//! states of the scenario: the map, the players chunk, the scenario chunk, the file's header
//! and the units drawn. A press of the
//! mouse that edits keeps the state before it, [`UNDO_DEPTH`] of them (`history`).

use super::Editing;
use super::history::{HISTORY_BYTES_MAX, Kept};
use crate::scene;

/// The states undo keeps: the interface drops its oldest action past 100
/// (`EEUserInterface::ProcessActions` 006608d7).
pub(super) const UNDO_DEPTH: usize = 100;
const _: () = assert!(UNDO_DEPTH >= 1, "at least one step back");

/// The brush sizes' radii, Tiny to Huge (`EEUIFSEBrushGroup` 005900bb).
pub(super) const BRUSH_RADII: [u32; 5] = [2, 3, 4, 5, 6];

/// The tiles the brush covers around `tile` with radius `radius`, as the outline `[x0, x1) by
/// [y0, y1)` the editor draws under the mouse before the button goes down (the brush's rectangle
/// `EEUIFSEPaint::MouseLButtonDown` 00593dfa gives `PaintArea`, `(x - r, y + r, x + r, y - r)`,
/// which `FUN_0059051e` keeps as the elevation tab's brush rectangle for the mouse's tile).
pub(super) fn brush_outline(tile: (u32, u32), radius: u32) -> ((i32, i32), (i32, i32)) {
    assert!((2..=6).contains(&radius), "one of the five brushes");
    let (x, y, r) = (i64::from(tile.0), i64::from(tile.1), i64::from(radius));
    let corner = |a: i64| i32::try_from(a).expect("a tile of a small map");
    let outline = ((corner(x - r), corner(y - r)), (corner(x + r + 1), corner(y + r + 1)));
    assert_eq!(outline.1.0 - outline.0.0, 2 * corner(r) + 1, "a square of 2r + 1 tiles");
    outline
}

/// The steps a stroke paints at most between two moves of the mouse.
const STROKE_STEPS_MAX: u32 = 1024;

/// A whole state of the scenario being edited, for undo.
#[derive(Clone, Debug)]
pub(super) struct Snapshot {
    map: Kept,
    players: Kept,
    placed: Vec<scene::Placed>,
    ids: Vec<u32>,
    base: Kept,
    triggers: Option<Kept>,
    classes: Kept,
}

impl Snapshot {
    /// The bytes the state holds that the one it was kept after does not.
    fn own(&self) -> usize {
        let triggers = self.triggers.as_ref().map_or(0, Kept::own);
        let chunks = [&self.map, &self.players, &self.base, &self.classes];
        let own = chunks.iter().map(|k| k.own()).sum::<usize>() + triggers;
        assert!(own >= triggers && own >= self.map.own(), "a sum");
        own + self.placed.len() * size_of::<scene::Placed>() + self.ids.len() * 4
    }
}

/// A player as the players tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlayerRow {
    pub index: u32,
    pub name: String,
    pub epoch: Option<u32>,
    pub end_epoch: Option<u32>,
    pub stockpile: [i32; 7],
    pub diplomacy: [u32; 17],
    pub computer: bool,
    /// The civilization's name (`+0x34` record's name), empty for none.
    pub civilization: String,
    pub shared_sight: bool,
    /// Whether only a computer may play it (the header's options, `player_pages`).
    pub computer_only: bool,
    /// The colour button: the colour as a pixel, and which of the sixteen the options name.
    pub color: u32,
    pub color_index: u32,
    /// A computer player's boxes and citizen share (`player_pages`).
    pub ai: Option<([bool; 8], u32)>,
}

/// A colour's three parts as a pixel.
fn pixel(color: [f32; 3]) -> u32 {
    let [red, green, blue] = color.map(|part| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
        let byte = (part.clamp(0.0, 1.0) * 255.0) as u32;
        byte
    });
    let found = red << 16 | green << 8 | blue;
    assert!(found <= 0x00ff_ffff, "three bytes");
    found
}

impl Editing {
    /// The scenario as it is, sharing with the state `before` what is the same in both.
    pub(super) fn snapshot(&self, before: Option<&Snapshot>) -> Snapshot {
        let triggers = before.and_then(|b| b.triggers.as_ref());
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        assert!(!self.players.is_empty(), "a players chunk");
        Snapshot {
            map: Kept::of(self.world.map_chunk(), before.map(|b| &b.map)),
            players: Kept::of(&self.players, before.map(|b| &b.players)),
            placed: self.placed.clone(),
            ids: self.ids.clone(),
            base: Kept::of(&self.base, before.map(|b| &b.base)),
            triggers: self.triggers.as_ref().map(|t| Kept::of(t, triggers)),
            classes: Kept::of(&self.classes, before.map(|b| &b.classes)),
        }
    }

    pub(super) fn restore(&mut self, state: Snapshot) {
        let (map, players) = (state.map.bytes(), state.players.bytes());
        assert!(!map.is_empty(), "a map to restore");
        assert!(!players.is_empty(), "a players chunk to restore");
        if self.world.replace_map_chunk(map).is_ok() {
            (self.players, self.placed, self.ids, self.base) =
                (players, state.placed, state.ids, state.base.bytes());
            self.triggers = state.triggers.map(|t| t.bytes());
            self.classes = state.classes.bytes();
        }
    }

    /// Keeps the state before an edit for undo, and forgets what redo would bring back.
    pub(super) fn checkpoint(&mut self) {
        let state = self.snapshot(self.undo.last());
        self.undo.push(state);
        let own = |states: &[Snapshot]| states.iter().skip(1).map(Snapshot::own).sum::<usize>();
        for _ in 0..UNDO_DEPTH {
            let full = self.undo.len() > UNDO_DEPTH || own(&self.undo) > HISTORY_BYTES_MAX;
            if !full {
                break;
            }
            self.undo.remove(0);
        }
        self.redo.clear();
        assert!(self.undo.len() <= UNDO_DEPTH, "a bounded history");
        assert!(self.redo.is_empty(), "a new edit ends the redo chain");
    }

    /// Goes back to the state before the last edit; whether there was one.
    pub(super) fn step_back(&mut self) -> bool {
        let Some(state) = self.undo.pop() else { return false };
        let now = self.snapshot(Some(&state));
        self.redo.push(now);
        self.restore(state);
        assert!(!self.redo.is_empty(), "redo can bring it back");
        assert!(self.undo.len() < UNDO_DEPTH, "one state fewer behind");
        true
    }

    /// Brings back the state the last undo left; whether there was one.
    pub(super) fn step_forward(&mut self) -> bool {
        let Some(state) = self.redo.pop() else { return false };
        let now = self.snapshot(Some(&state));
        self.undo.push(now);
        self.restore(state);
        assert!(!self.undo.is_empty(), "undo can go back again");
        assert!(self.undo.len() <= UNDO_DEPTH + 1, "a bounded history");
        true
    }

    /// Paints terrain `terrain`, in its own colour, on the square of radius `radius` centred
    /// on `tile` (`ground`); the tiles painted (those on the map).
    #[cfg(test)]
    pub(super) fn paint_square(&mut self, tile: (u32, u32), radius: u32, terrain: u8) -> u32 {
        assert!(radius <= 64, "a small brush");
        let painted = self.paint_terrain(tile, radius, (terrain, None)).unwrap_or(0);
        assert!(painted <= (2 * radius + 1) * (2 * radius + 1), "inside the square");
        painted
    }

    /// The tiles a stroke paints as the mouse moves from tile `from` to `to`
    /// (`EEUIFSEPaint::MouseMove` 0059400b): `GE2DPoint::InterpolateTo` (lle 10025325) with a
    /// step of one gives the points a tile's length apart along the straight line, `from` the
    /// first, then `to`; each is cut to its tile. The action's deque is emptied from its back
    /// (`EESEAPaintTerrain::Execute` 00598ca8), so they come here from `to` back to `from`.
    pub(super) fn line(from: (u32, u32), to: (u32, u32)) -> Vec<(u32, u32)> {
        if from == to {
            return Vec::new();
        }
        #[allow(clippy::cast_precision_loss, reason = "tiles of a small map")]
        let [ax, ay, bx, by] = [from.0, from.1, to.0, to.1].map(|v| v as f32);
        let (dx, dy) = (bx - ax, by - ay);
        let scale = 1.0 / (dx * dx + dy * dy).sqrt();
        let (ux, uy) = (dx * scale, dy * scale);
        // `SolveForX`, or along the other axis when the line is upright.
        let length = if ux == 0.0 { dy / uy } else { dx / ux };
        let mut tiles = Vec::new();
        for step in 0..STROKE_STEPS_MAX {
            #[allow(clippy::cast_precision_loss, reason = "bounded steps")]
            let along = step as f32;
            if along >= length {
                break;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the original's _ftol of a point between two tiles"
            )]
            tiles.push(((ax + ux * along) as u32, (ay + uy * along) as u32));
        }
        tiles.push(to);
        tiles.reverse();
        assert!(tiles.first() == Some(&to), "the last point painted first");
        assert!(tiles.len() > 1 && tiles.len() <= STROKE_STEPS_MAX as usize + 1, "bounded");
        tiles
    }

    /// Turns drawn unit `at` to facing `facing` (`scenario::facing`), in the players chunk and
    /// in the drawing; whether it turned (plain units have no facing).
    pub(super) fn rotate(&mut self, at: usize, facing: u32) -> bool {
        assert!(at < self.ids.len(), "a unit of the scenario");
        assert!(facing < 8, "one of eight facings");
        self.turn(at, scenario::facing::TURNS[facing as usize])
    }

    /// Turns drawn unit `at` to the yaw whose cosine and sine these are, in the players chunk
    /// and in the drawing; whether it turned.
    pub(super) fn turn(&mut self, at: usize, (cos, sin): (f32, f32)) -> bool {
        let turned = scenario::facing::set_turn(&mut self.players, self.ids[at], (cos, sin));
        let Ok(true) = turned else { return false };
        self.placed[at].rotation = [cos, -sin, 0.0, sin, cos, 0.0, 0.0, 0.0, 1.0];
        assert!(cos.is_finite() && sin.is_finite(), "a turn");
        assert!(self.placed[at].rotation[8] == 1.0, "upright");
        true
    }

    /// The players as the players tab shows them, the world (0) left out.
    pub(super) fn player_rows(&self) -> Vec<PlayerRow> {
        let mut rows = Vec::new();
        let read = scenario::players::read(
            &self.players,
            &mut |p| {
                if p.index > 0 {
                    rows.push(PlayerRow {
                        index: p.index,
                        name: super::triggers::latin(p.name),
                        epoch: p.epoch,
                        end_epoch: p.tree.map(|t| t.highest_epoch),
                        stockpile: p.stockpile,
                        diplomacy: p.diplomacy,
                        computer: p.kind == scenario::players::PlayerKind::Computer,
                        civilization: super::triggers::latin(p.civilization),
                        shared_sight: p.shared_sight,
                        computer_only: false,
                        color: pixel(p.color),
                        color_index: 0,
                        ai: None,
                    });
                }
            },
            &mut |_| {},
        );
        let Ok(summary) = read else { return Vec::new() };
        rows.truncate(summary.players_in_use.saturating_sub(1) as usize);
        let header = scenario::Scenario::parse(&self.base).map(|p| p.header_bytes);
        if let Ok(header) = header.and_then(scenario::header::read) {
            for (row, options) in rows.iter_mut().zip(&header.options.players) {
                row.computer_only = options.flags[2] != 0;
                row.color_index = options.words[1];
            }
        }
        for row in rows.iter_mut().filter(|r| r.computer) {
            row.ai = scenario::players::computer_page(&self.players, row.index).ok().flatten();
        }
        assert!(rows.iter().all(|r| r.index > 0), "the world is not a player here");
        assert!(rows.len() < 17, "at most sixteen players");
        rows
    }

    /// The players in use besides the world, as the player combo boxes list them
    /// (`FUN_005660de`).
    pub(super) fn playing(&self) -> u32 {
        let read = scenario::players::read(&self.players, &mut |_| {}, &mut |_| {});
        let playing = read.map_or(1, |s| s.players_in_use.saturating_sub(1).max(1));
        assert!(playing < scenario::players::PLAYER_COUNT_MAX, "within the slots");
        assert!(!self.players.is_empty(), "a players chunk");
        playing
    }

    /// The players the scenario has besides the world (the editor's Max Players choice,
    /// `EESECBMaxPlayer`), and the most it offers: every player of the chunk
    /// (005660fd lists from 2 to the players loaded, the world left out).
    pub(super) fn max_players(&self) -> (u32, u32) {
        let read = scenario::players::read(&self.players, &mut |_| {}, &mut |_| {});
        let Ok(summary) = read else { return (1, 1) };
        let most = summary.players.saturating_sub(1).clamp(1, super::player_pages::MAX_PLAYERS);
        let now = summary.players_in_use.saturating_sub(1).clamp(1, most);
        assert!(now <= most, "within what is offered");
        (now, most)
    }

    /// Line `line` of Max Players chosen, two players being the first (0056399f); whether the
    /// count changed.
    pub(super) fn choose_max_players(&mut self, line: u32) -> bool {
        let ((now, most), next) = (self.max_players(), line.saturating_add(2));
        if next == now || next > most {
            return false;
        }
        let done = scenario::players::set_players_in_use(&mut self.players, next + 1) == Ok(true);
        assert!((2..=most).contains(&next), "a count offered");
        assert!(!done || self.max_players().0 == next, "the count chosen");
        done
    }

    /// Renames player `player`; whether the chunk has the player and the name is one it takes.
    pub(super) fn rename(&mut self, player: u32, name: &str) -> bool {
        let bytes = super::triggers::bytes_of(name);
        let mut out = vec![0u8; self.players.len() + bytes.len() + 8];
        let renamed = scenario::players::rename_player(&self.players, player, &bytes, &mut out);
        let Ok(Some(length)) = renamed else { return false };
        out.truncate(length as usize);
        self.players = out;
        assert!(!self.players.is_empty(), "a players chunk");
        assert!(bytes.len() <= scenario::players::NAME_BYTES_MAX as usize, "a name it takes");
        true
    }

    /// Replaces the map with a new blank one (`EESEACreateBlankMap::Execute` 005955fe, the map
    /// tab's Create Map): `sides` tiles of terrain `terrain` (`scenario::blank`), each vertex
    /// coloured from the terrain's palette run, with no units or triggers ([`Self::reset_to`]).
    pub(super) fn new_map(&mut self, sides: (u32, u32), terrain: u8) -> Result<(), String> {
        let map = self.blank_scenario(sides, terrain)?;
        self.reset_to(map)?;
        self.classes.clear();
        assert!(!self.players.is_empty(), "the players stay");
        assert!(self.ids.is_empty(), "a new map has no units");
        Ok(())
    }

    /// The world reset over the new map `map` (`EEWorld::Reset` 00530b4e, then a new
    /// `EEScenarioManager` and a new `EEEnvironmentManager`, 00523ffc, in both 005955fe and
    /// 00596426): every unit goes, every trigger and text of the story with the old manager, and
    /// the environment is a new one's (`scenario::small::new_environment`); the players keep their names, civilizations,
    /// trees, stockpiles and stances, which `EEPlayer::Reset` (005592bf) does not touch.
    pub(super) fn reset_to(&mut self, map: Vec<u8>) -> Result<(), String> {
        self.world.replace_map_chunk(map)?;
        self.strip_units()?;
        (self.triggers, self.triggers_locked) = (Some(super::triggers::empty_chunk()), false);
        // The file the world is loaded from takes the new map too, whose side differs.
        let packed = super::packed_file(self)?;
        let environment = scenario::small::new_environment();
        self.base = super::with_chunk(&packed, scenario::ChunkKind::Environment, &environment)?;
        assert!(self.ids.is_empty(), "no units");
        assert!(!self.base.is_empty(), "a file");
        Ok(())
    }

    /// The map's centre, which the camera goes to over a new map (`EECameraControl::CenterOn`
    /// in 005955fe and 00596426).
    pub(super) fn map_centre(&mut self) -> Option<(f32, f32)> {
        let side = self.world.map().ok()?.side();
        assert!(side > 0, "a map with tiles");
        assert!(side <= 1 << 12, "a bounded map");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let half = side as f32 * 0.5;
        Some((half, half))
    }

    /// A blank scenario of `sides` and `terrain`: its map chunk.
    pub(super) fn blank_scenario(&self, sides: (u32, u32), terrain: u8) -> Result<Vec<u8>, String> {
        self.blank_seeded((sides, 1), terrain)
    }

    /// [`Editing::blank_scenario`] with the seed of its mesh's colour noise.
    pub(super) fn blank_seeded(
        &self,
        (sides, seed): ((u32, u32), u32),
        terrain: u8,
    ) -> Result<Vec<u8>, String> {
        let run = self.world.shading.runs.get(usize::from(terrain)).copied().flatten();
        let fractal = view::fractal::Fractal::new(0.0, view::fractal::ROUGHNESS, seed);
        let shade = |x: u32, y: u32| {
            let Some((first, count)) = run else { return 0 };
            let f = f64::from(fractal.at(x, y));
            let pick = random_map::random::round_ties_even((f64::from(count) - 1.0) * f);
            first.saturating_add(u8::try_from(pick.clamp(0, i32::from(count) - 1)).unwrap_or(0))
        };
        let bytes =
            scenario::blank::scratch_bytes(sides.0, sides.1).map_err(|e| format!("{e:?}"))?;
        let mut scratch = vec![0u8; bytes as usize];
        let mut written = vec![0u8; scratch.len() * 2 + 4096];
        let colours = crate::skirmish::colour_table(self.live.root()).unwrap_or_default();
        let length = scenario::blank::coloured_scenario(
            (b"New Map", &colours),
            (sides, terrain, seed),
            &shade,
            &mut scratch,
            &mut written,
        )
        .map_err(|e| format!("new map: {e:?}"))?;
        written.truncate(length as usize);
        let map = super::chunk_body(&written, scenario::ChunkKind::Map)?;
        assert!(!map.is_empty(), "a map chunk");
        assert!(!written.is_empty(), "a file");
        Ok(map)
    }
}

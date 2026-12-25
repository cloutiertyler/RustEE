//! The real-time strategy engine: what any game of the genre needs, and nothing of Empire
//! Earth's rules. The original kept this layer in its own source tree (`RTS Engine\Map`,
//! `RTS Engine\Physics`, `RTS Engine\Units`), between the `Low-Level Engine` DLL and the game
//! (`Empire Earth\...`); `crates/game` builds the rules on top of it.
//!
//! Everything here is part of the deterministic simulation, under its rules (`PORT.md`,
//! "Architecture"): time in ticks of a set length ([`time`]), one synchronized generator ([`random`]),
//! and `f32` restricted to correctly rounded operations ([`scalar`]). The crate never
//! allocates: callers lend it fixed-capacity storage.
//!
//! # Modules
//!
//! - `cliffs`: cliff faces, found from the heights as a map is restored, and their terrains.
//! - `map`: the world map: tiles, heights, passability and visibility.
//! - `path`: tile pathfinding, the original's tile A*, in caller-provided storage.
//! - `points`: the engine's sparse point sets of tiles (`U2DSparseArrayPointContainer`): their
//!   layout, random draw and nearest point, and the convex hull (`U2DConvexHull<>`) beside them.
//! - `random`: the engine's `URandom`, the one synchronized generator.
//! - `room`: the room of the fixed lists that stand for the original's growing ones: the game stops
//!   when one is full.
//! - `scalar`: deterministic `f32` arithmetic built from correctly rounded operations, and
//!   `X87`, the original's FPU stack at 53 bits, for expressions it keeps unrounded.
//! - `tile_line`: the tiles on a line from one tile to another, as the original lists them.
//! - `transformation`: the engine's transformations and quaternions (`GETransformation`,
//!   `GEQuaternion`): orientations, composition, conversion and the slerp, in the x87 order.
//! - `trig`: the original's trigonometry, `UMCos`, `UMArcCos` and `UMArcTan2`, and their
//!   tables.
//! - `time`: simulation time in ticks, the physics step a tick covers (game speed and rate), the
//!   game clock, and milliseconds converted to ticks.

#![no_std]

pub mod cliffs;
pub mod map;
pub mod path;
pub mod points;
pub mod random;
pub mod room;
pub mod scalar;
pub mod tile_line;
pub mod time;
pub mod transformation;
pub mod trig;

/// Player slots, the world (slot 0) included.
pub const PLAYER_COUNT_MAX: usize = 17;

const _: () = assert!(PLAYER_COUNT_MAX >= 2, "the world and at least one player");

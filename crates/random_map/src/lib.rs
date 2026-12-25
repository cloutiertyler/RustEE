//! Empire Earth's random maps (`notes/random_maps.md`): the `.rmv`
//! scripts that carry every number, and the generator that turns a seed into a map.
//!
//! Deep core: `#![no_std]`, no allocation. Generation is part of the deterministic simulation:
//! every peer builds the same map from the same seed, script files and inputs.
//!
//! # Modules
//!
//! - `ambients`: the terrains' ambient object offers, read from `dbterrain`.
//! - `catalog`: what the generator needs from the game's data and lobby, and the start box.
//! - `cliffs`: the EXE's cliff painter: cliff tiles and their faces.
//! - `clumps`: the clump machinery the land stage grows with: starts, growth, new clumps.
//! - `corridors`: the engine's line interpolation and the corridors resources keep open.
//! - `flat`: the flat-areas stage.
//! - `forests`: the forests stage, and the choice of each object's unit.
//! - `fractal`: the engine's `U2DFractal`, shared with the view's terrain noise.
//! - `heights`: the heights stage, and the heights' path into the mesh.
//! - `herds`: herds, placed after the ring resources.
//! - `keywords`: the script keywords with their ids and value types.
//! - `land`: the land and water stage.
//! - `objects`: each resource object's unit, and the ground it repaints.
//! - `paint`: which terrain each tile of a random map shows.
//! - `pipeline`: the stages in order, with the playability check and retries.
//! - `placing`: how the resources stage places, accepts and commits one resource.
//! - `positions`: map sizes, placement rings and start positions.
//! - `resources`: the resources stage.
//! - `script`: the `.rmv` script reader.
//! - `settings`: the generator's settings from a script.
//! - `units`: the starting-units stage.

#![no_std]

pub mod ambients;
pub mod catalog;
pub mod cliffs;
mod clumps;
pub mod corridors;
pub mod flat;
pub mod forests;
pub mod fractal;
pub mod heights;
pub mod herds;
pub mod keywords;
pub mod land;
pub mod objects;
pub mod paint;
pub mod pipeline;
pub mod placing;
pub mod positions;
/// The engine's `URandom`: one implementation, the engine's, for the maps' generators and the
/// simulation's synchronized one.
pub use rts_engine::random;
pub mod resources;
pub mod script;
pub mod settings;
pub mod units;

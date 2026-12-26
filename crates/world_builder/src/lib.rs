//! From the user's files to a game's world, the one way: everything a world borrows is read and
//! laid out here, for the game's executable (`crates/app`) and the tools (`cargo lan`,
//! `cargo randommap`, `cargo play` and the rest) alike, so that a headless game is the game
//! people play and the tools cannot fall behind it.
//!
//! This is the edge: it reads files and owns storage, and decides nothing about the game. What
//! a file means is read by the deterministic crates (`game`, `random_map`, `tai`, `model`, `db`),
//! and the order a game starts in is `game::agreed`'s. Equal files and an equal agreed game give
//! an equal world on every machine: nothing here depends on the order a folder lists its files
//! in ([`files::by_stem`]).
//!
//! # Modules
//!
//! - `agreed_game`: an agreed random-map game (`game::agreed`) built: its terms, its map and its
//!   world before the first tick, with its computer players.
//! - `arena`: the storage a world borrows.
//! - `files`: the user's files: a database by name, a folder's files by stem, names in paths.
//! - `map`: a random map generated from the user's scripts, with the units it places.
//! - `model_files`: the models' files as the engine holds them once loaded.
//! - `model_table`: every graphic's models, as the simulation reads them.
//! - `rule_files`: which of the user's files decide a game.
//! - `scenario_game`: a scenario or saved game read and its world started or resumed.
//! - `scripts`: the unit AI scripts and stances.
//! - `tables`: the rules, the databases' tables a world borrows.
//! - `turrets`: every graphic's turrets.

pub mod agreed_game;
pub mod arena;
pub mod files;
pub mod map;
pub mod model_files;
pub mod model_table;
pub mod rule_files;
pub mod scenario_game;
pub mod scripts;
pub mod tables;
pub mod turrets;

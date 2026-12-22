//! What the apps' own files have in common. `load` reads `config.toml` the
//! one way they all do: a missing file is written from the app's default
//! file, and a broken one never stops the app, the defaults standing in and
//! the problem named with its line. Each app keeps its own structs and its
//! `config.default.toml`.
//!
//! rAgents, rDictate, rKeys, rProjects, rServers, rShelf, rTasks and rWalls
//! share this (`grep -l settings apps/*/Cargo.toml` lists them), so a change
//! here needs all their tests. rTasks builds for Windows too, so nothing here
//! may be Unix only.

mod config;

pub use config::{load, modified, parse};

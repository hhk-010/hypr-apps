//! What the apps' own files have in common. `Home` says where they are: the
//! XDG folders, or the one folder an app's `*_HOME` variable names, and the
//! socket a later start reaches the running copy through. `load` reads
//! `config.toml` the one way they all do: a missing file is written from the
//! app's default file, and a broken one never stops the app, the defaults
//! standing in and the problem named with its line. Each app keeps its own
//! structs, its `config.default.toml` and a `paths.rs` naming its files.
//!
//! rAgents, rDictate, rKeys, rProjects, rServers, rShelf, rTasks and rWalls
//! share this (`grep -l settings apps/*/Cargo.toml` lists them), so a change
//! here needs all their tests. rTasks builds for Windows too, so nothing here
//! may be Unix only.

mod config;
mod home;

pub use config::{Watched, load, modified, parse};
pub use home::{Home, cache_root, config_root, expand, expand_in, home_folder, state_root};

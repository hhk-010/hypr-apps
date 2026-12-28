//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rMatrix: the defaults
//! stand in, and a note at the bottom of the screen says what was wrong.

use std::ops::RangeInclusive;
use std::path::Path;

use serde::Deserialize;

use crate::characters::Set;
use crate::colours::Rgb;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

/// What speed and density go from and to.
pub const STEPS: RangeInclusive<u8> = 1..=10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub rain: Rain,
    pub look: Look,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rain {
    pub speed: u8,
    pub density: u8,
    pub characters: Set,
    pub custom: String,
}

impl Default for Rain {
    fn default() -> Self {
        Self { speed: 5, density: 5, characters: Set::Film, custom: String::new() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    pub colour: String,
    pub first: String,
}

/// The config, with each value usable as it is, and the first thing that was
/// wrong with it.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let (config, problem) = settings::load(path, DEFAULT_FILE);
    let (config, wrong) = checked(config);
    (config, problem.or(wrong.map(|wrong| format!("config.toml: {wrong}"))))
}

/// TOML cannot say that a number is out of range or that a colour is not one,
/// so those are put right here.
fn checked(mut config: Config) -> (Config, Option<String>) {
    let mut wrong = Vec::new();
    for (name, step) in [("speed", &mut config.rain.speed), ("density", &mut config.rain.density)] {
        if !STEPS.contains(step) {
            wrong.push(format!("{name} is from {} to {}, not {step}", STEPS.start(), STEPS.end()));
            *step = (*step).clamp(*STEPS.start(), *STEPS.end());
        }
    }
    for (name, colour) in [("colour", &mut config.look.colour), ("first", &mut config.look.first)] {
        if !colour.is_empty() && Rgb::from_hex(colour).is_none() {
            wrong.push(format!("{name} is written like \"#00ff41\", not \"{colour}\""));
            colour.clear();
        }
    }
    (config, wrong.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(settings::parse::<Config>(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn a_value_out_of_range_is_moved_into_it_and_named() {
        let (config, wrong) = checked(settings::parse("[rain]\nspeed = 40\ndensity = 0").unwrap());
        assert_eq!((config.rain.speed, config.rain.density), (10, 1));
        assert_eq!(wrong.unwrap(), "speed is from 1 to 10, not 40");
    }

    #[test]
    fn a_colour_that_is_not_one_leaves_the_terminals_own() {
        let (config, wrong) = checked(settings::parse("[look]\ncolour = \"green\"\nfirst = \"#ffffff\"").unwrap());
        assert_eq!((config.look.colour.as_str(), config.look.first.as_str()), ("", "#ffffff"));
        assert!(wrong.unwrap().contains("green"));
    }
}

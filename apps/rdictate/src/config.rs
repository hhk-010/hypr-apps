//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rDictate: the defaults
//! stand in and the cue says what was wrong.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::paths;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub model: Model,
    pub recording: Recording,
    pub cue: Cue,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub file: String,
    pub gpu: bool,
    pub threads: u32,
    pub prompt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recording {
    pub shortest_seconds: f32,
    pub quiet_peak: f32,
    pub longest_seconds: u64,
    pub pause_players: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cue {
    pub show: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            file: "~/.local/share/whisper/ggml-base.en.bin".to_owned(),
            gpu: false,
            threads: 0,
            prompt: concat!(
                "Medical thesis dictation. Pathophysiology, aetiology, histopathology and comorbidity; ",
                "perioperative, intraoperative and postoperative care; laparoscopic cholecystectomy, appendicectomy and ",
                "anastomosis; colorectal adenocarcinoma and metastasis; sepsis, thrombosis, embolism, tachycardia and ",
                "bradycardia; oesophageal carcinoma; keratoconus, corneal topography, intraocular pressure, ",
                "phacoemulsification, astigmatism, glaucoma and retinopathy; otitis media, rhinosinusitis, tonsillectomy ",
                "and septoplasty; morbidity and mortality."
            )
            .to_owned(),
        }
    }
}

impl Default for Recording {
    fn default() -> Self {
        Self { shortest_seconds: 0.4, quiet_peak: 0.01, longest_seconds: 300, pause_players: true }
    }
}

impl Default for Cue {
    fn default() -> Self {
        Self { show: true }
    }
}

impl Model {
    pub fn path(&self) -> PathBuf {
        paths::expand(&self.file)
    }

    /// The configured count, or every core for 0.
    pub fn thread_count(&self) -> u32 {
        match self.threads {
            0 => std::thread::available_parallelism().map_or(4, |count| count.get() as u32),
            count => count,
        }
    }
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it, line and all, if it could not be read.
pub fn load(path: &Path) -> (Config, Option<String>) {
    settings::load(path, DEFAULT_FILE)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(settings::parse::<Config>(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn a_missing_file_is_written_and_a_broken_one_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rDictate").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
        fs::write(&path, "[model]\nfiel = \"x\"\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("fiel"));
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[model]\nthreads = 3\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.model.threads, config.model.file, problem), (3, Model::default().file, None));
        assert_eq!((config.recording, config.cue), (Recording::default(), Cue::default()));
    }

    #[test]
    fn the_prompt_stays_within_what_whisper_reads() {
        // Whisper keeps the last 224 tokens of a prompt; English runs at about
        // four characters a token, and medical words at fewer, so stay well under.
        let prompt = Config::default().model.prompt;
        assert!(prompt.len() < 224 * 3, "{} characters", prompt.len());
        assert!(!prompt.contains("  ") && !prompt.contains('\n'));
    }

    #[test]
    fn the_graphics_card_is_used_only_when_asked_for() {
        assert!(!Config::default().model.gpu);
        let config: Config = settings::parse("[model]\ngpu = true\n").unwrap();
        assert!(config.model.gpu);
        assert_eq!(config.model.file, Model::default().file);
    }

    #[test]
    fn no_threads_means_every_core() {
        let model = Model { threads: 0, ..Model::default() };
        assert!(model.thread_count() >= 1);
        assert_eq!(Model { threads: 3, ..Model::default() }.thread_count(), 3);
    }
}

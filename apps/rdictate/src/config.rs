//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rDictate: the defaults
//! stand in and the cue says what was wrong.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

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
    pub free_after_minutes: u64,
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
    pub glow: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            file: "~/.local/share/whisper/ggml-base.en.bin".to_owned(),
            gpu: false,
            free_after_minutes: 10,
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
        Self { show: true, glow: true }
    }
}

impl Model {
    pub fn path(&self) -> PathBuf {
        paths::expand(&self.file)
    }

    /// How long without a dictation before the model is let go, or `None` to
    /// keep it. Only on the graphics card, whose memory a game may want.
    pub fn free_after(&self) -> Option<Duration> {
        (self.gpu && self.free_after_minutes > 0).then(|| Duration::from_secs(self.free_after_minutes * 60))
    }

    /// The configured count, or one for each real core for 0. Whisper's threads
    /// wait for each other, so with one on every thread of the processor, any
    /// other program that needs a moment holds them all up: on an i7-13700KF,
    /// 24 threads took over twice as long as 16.
    pub fn thread_count(&self) -> u32 {
        match self.threads {
            0 => {
                let threads = std::thread::available_parallelism().map_or(4, |count| count.get() as u32);
                real_cores(Path::new("/sys/devices/system/cpu")).map_or(threads, |cores| cores.min(threads))
            }
            count => count,
        }
    }
}

/// How many cores the processor has, each counted once however many threads it
/// runs: the threads of one core all name the same siblings. `None` if the
/// folder does not say.
fn real_cores(cpus: &Path) -> Option<u32> {
    let cores: HashSet<String> = fs::read_dir(cpus)
        .ok()?
        .flatten()
        .filter_map(|cpu| fs::read_to_string(cpu.path().join("topology/thread_siblings_list")).ok())
        .collect();
    (!cores.is_empty()).then_some(cores.len() as u32)
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it, line and all, if it could not be read.
pub fn load(path: &Path) -> (Config, Option<String>) {
    settings::load(path, DEFAULT_FILE)
}

#[cfg(test)]
mod tests {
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
    fn only_a_model_on_the_graphics_card_is_let_go_and_zero_keeps_it() {
        let card = Model { gpu: true, ..Model::default() };
        assert_eq!(card.free_after(), Some(Duration::from_secs(600)));
        assert_eq!(Model { free_after_minutes: 0, ..card }.free_after(), None);
        assert_eq!(Model::default().free_after(), None);
    }

    /// A folder like `/sys/devices/system/cpu`, with these siblings for each thread.
    fn processor(siblings: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (number, siblings) in siblings.iter().enumerate() {
            let topology = folder.path().join(format!("cpu{number}/topology"));
            fs::create_dir_all(&topology).unwrap();
            fs::write(topology.join("thread_siblings_list"), format!("{siblings}\n")).unwrap();
        }
        fs::create_dir(folder.path().join("cpufreq")).unwrap();
        folder
    }

    #[test]
    fn no_threads_means_one_for_each_real_core() {
        let every_thread = std::thread::available_parallelism().unwrap().get() as u32;
        let count = Model { threads: 0, ..Model::default() }.thread_count();
        assert!((1..=every_thread).contains(&count), "{count} of {every_thread}");
        assert_eq!(Model { threads: 3, ..Model::default() }.thread_count(), 3);
    }

    #[test]
    fn two_threads_of_one_core_count_once() {
        let mixed = processor(&["0-1", "0-1", "2-3", "2-3", "4", "5"]);
        assert_eq!(real_cores(mixed.path()), Some(4));
    }

    #[test]
    fn unreadable_cores_fall_back_to_every_thread() {
        assert_eq!(real_cores(processor(&[]).path()), None);
        assert_eq!(real_cores(Path::new("/nowhere")), None);
    }
}

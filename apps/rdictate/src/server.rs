//! The running copy (`rDictate --serve`). Its main thread takes the presses
//! from the socket and owns the recording; a second thread owns Whisper and
//! the typing, so the next recording can start while the last one is still
//! being transcribed, and texts are typed in the order they were spoken.
//!
//! The model loads on that thread as soon as the copy starts, so a first
//! press that starts the copy records at once and only its typing waits. On the
//! graphics card it is let go after a while without a dictation, and the next
//! press loads it again while the recording goes on.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use resident::Resident;

use crate::audio::{self, Verdict};
use crate::config::{self, Config};
use crate::cue::{self, Cue};
use crate::keyboard;
use crate::layout;
use crate::microphone::{self, Recording};
use crate::overlay::Overlay;
use crate::paths;
use crate::players::{Players, Session};
use crate::transcribe::Whisper;

/// The longest message read: a word.
const LONGEST: u64 = 64;
/// How often a forgotten recording is looked for.
const TICK: Duration = Duration::from_secs(1);
/// How soon after a release that found nothing recording a press is taken for
/// that release's own press, come in second.
const OVERTAKEN: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Start,
    Stop,
    Toggle,
    /// Stops recording and types nothing.
    Cancel,
    Quit,
}

impl Message {
    pub fn word(self) -> &'static str {
        match self {
            Message::Start => "start",
            Message::Stop => "stop",
            Message::Toggle => "toggle",
            Message::Cancel => "cancel",
            Message::Quit => "quit",
        }
    }

    pub fn of(word: &[u8]) -> Option<Message> {
        [Message::Start, Message::Stop, Message::Toggle, Message::Cancel, Message::Quit]
            .into_iter()
            .find(|message| message.word().as_bytes() == word.trim_ascii())
    }
}

/// What the running copy does outside itself, apart for the tests.
pub trait System {
    fn muted(&mut self) -> bool;
    fn listen(&mut self) -> Result<(), String>;
    /// Ends the recording: what it heard at 16 kHz in one channel.
    fn heard(&mut self) -> Vec<f32>;
    /// Pauses whatever is playing.
    fn pause_players(&mut self);
    /// Lets what `pause_players` paused play on, if anything.
    fn resume_players(&mut self);
    /// Shows the light that follows the voice; false if it cannot be shown.
    fn light_up(&mut self) -> bool;
    /// Lets the light go, if it shows.
    fn lights_out(&mut self);
    fn cue(&mut self, cue: Cue);
}

/// A recording to transcribe, with the settings of when it was made.
pub struct Job {
    pub samples: Vec<f32>,
    pub model: config::Model,
    pub show: bool,
}

pub enum Next {
    Wait,
    /// A recording began: this model will be wanted soon.
    Prepare(config::Model),
    Transcribe(Job),
    Quit,
}

/// The presses: what each message does to the recording.
pub struct Dictation<S: System> {
    system: S,
    config: Config,
    config_file: PathBuf,
    config_changed: Option<SystemTime>,
    /// The config's problem, said once at the next recording.
    problem: Option<String>,
    since: Option<Instant>,
    /// When a release last came with nothing recording. The press lock keeps
    /// a tap's `--start` and `--stop` apart but cannot order them, so a start
    /// just after such a release is its own press, and must not record until
    /// `longest_seconds`.
    stray_stop: Option<Instant>,
}

impl<S: System> Dictation<S> {
    pub fn new(system: S, config_file: &Path) -> Self {
        let (config, problem) = config::load(config_file);
        let config_changed = settings::modified(config_file);
        Dictation {
            system,
            config,
            config_file: config_file.to_owned(),
            config_changed,
            problem,
            since: None,
            stray_stop: None,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn take(&mut self, message: Message, now: Instant) -> Next {
        match message {
            Message::Start if self.stray_stop.take().is_some_and(|stop| now.duration_since(stop) < OVERTAKEN) => {}
            Message::Start if self.since.is_none() => return self.start(now),
            Message::Stop if self.since.is_none() => self.stray_stop = Some(now),
            Message::Toggle if self.since.is_none() => return self.start(now),
            Message::Stop | Message::Toggle => return self.stop(),
            Message::Cancel => self.cancel(Cue::Cancelled),
            Message::Quit => {
                self.cancel(Cue::Cancelled);
                return Next::Quit;
            }
            Message::Start => {}
        }
        Next::Wait
    }

    /// Stops a recording that ran past the longest.
    pub fn tick(&mut self, now: Instant) -> Next {
        let longest = Duration::from_secs(self.config.recording.longest_seconds);
        match self.since {
            // Whoever is there has most likely moved on, so minutes of the
            // room are not typed into whatever has the focus now.
            Some(since) if now.duration_since(since) >= longest => {
                let after = match longest.as_secs() {
                    60 => "1 minute".to_owned(),
                    seconds if seconds % 60 == 0 => format!("{} minutes", seconds / 60),
                    seconds => format!("{seconds} seconds"),
                };
                self.cancel(Cue::Problem(format!("Recording stopped after {after}; nothing typed")));
            }
            _ => {}
        }
        Next::Wait
    }

    fn start(&mut self, now: Instant) -> Next {
        let changed = settings::modified(&self.config_file);
        if changed != self.config_changed {
            self.config_changed = changed;
            (self.config, self.problem) = config::load(&self.config_file);
        }
        // Recording starts before PipeWire is asked about the mute, so the
        // time `wpctl` takes does not clip the first word.
        match self.system.listen() {
            Ok(()) if self.system.muted() => {
                self.system.heard();
                self.say(Cue::Muted);
            }
            Ok(()) => {
                self.since = Some(now);
                if self.config.recording.pause_players {
                    self.system.pause_players();
                }
                let lit = self.config.cue.show && self.config.cue.glow && self.system.light_up();
                match self.problem.take() {
                    Some(problem) => self.say(Cue::Problem(problem)),
                    // The light says it is listening.
                    None if lit => {}
                    None => self.say(Cue::Listening),
                }
                return Next::Prepare(self.config.model.clone());
            }
            Err(problem) => self.say(Cue::Problem(problem)),
        }
        Next::Wait
    }

    /// Ends a recording and drops what it heard.
    fn cancel(&mut self, cue: Cue) {
        if self.since.take().is_some() {
            self.system.heard();
            self.system.lights_out();
            self.system.resume_players();
            self.say(cue);
        }
    }

    fn stop(&mut self) -> Next {
        if self.since.take().is_none() {
            return Next::Wait;
        }
        let samples = self.system.heard();
        self.system.lights_out();
        self.system.resume_players();
        let recording = self.config.recording;
        match audio::judge(&samples, recording.shortest_seconds, recording.quiet_peak) {
            Verdict::TooShort => self.say(Cue::Cancelled),
            Verdict::Quiet => self.say(Cue::HeardNothing),
            Verdict::Speech => {
                return Next::Transcribe(Job { samples, model: self.config.model.clone(), show: self.config.cue.show });
            }
        }
        Next::Wait
    }

    fn say(&mut self, cue: Cue) {
        if self.config.cue.show || matches!(cue, Cue::Problem(_)) {
            self.system.cue(cue);
        }
    }
}

/// The transcribing side, apart for the tests.
pub trait Scribe {
    /// The model the settings name, loading it if it is not the one held.
    fn ready(&mut self, model: &config::Model) -> Result<(), String>;
    /// Lets the model go, and the memory it took.
    fn free(&mut self);
    fn transcribe(&mut self, samples: &[f32], model: &config::Model) -> Result<String, String>;
    fn type_text(&mut self, text: &str) -> Result<(), String>;
    fn cue(&mut self, cue: Cue);
}

/// One recording through to typed text.
pub fn work(job: &Job, scribe: &mut impl Scribe) {
    if let Err(problem) = scribe.ready(&job.model) {
        return say(scribe, job.show, Cue::Problem(problem));
    }
    say(scribe, job.show, Cue::Transcribing);
    let cue = match scribe.transcribe(&job.samples, &job.model) {
        Err(problem) => Cue::Problem(problem),
        Ok(text) if text.is_empty() => Cue::HeardNothing,
        // A space after, so the next dictation does not run into this one.
        Ok(text) => match scribe.type_text(&format!("{text} ")) {
            Ok(()) => Cue::Typed,
            Err(problem) => Cue::Problem(problem),
        },
    };
    say(scribe, job.show, cue);
}

/// A problem shows even with the cues off.
fn say(scribe: &mut impl Scribe, show: bool, cue: Cue) {
    if show || matches!(cue, Cue::Problem(_)) {
        scribe.cue(cue);
    }
}

/// The real system: cpal, wpctl, the media players, the light and Noctalia's
/// OSD.
struct Machine {
    recording: Option<Recording>,
    players: Players,
    light: Option<Overlay>,
}

impl System for Machine {
    fn muted(&mut self) -> bool {
        microphone::muted()
    }

    fn listen(&mut self) -> Result<(), String> {
        self.recording = Some(Recording::start()?);
        Ok(())
    }

    fn heard(&mut self) -> Vec<f32> {
        self.recording.take().map(Recording::finish).unwrap_or_default()
    }

    fn pause_players(&mut self) {
        self.players.pause();
    }

    fn resume_players(&mut self) {
        self.players.resume();
    }

    fn light_up(&mut self) -> bool {
        let ear = self.recording.as_ref().map(Recording::ear);
        self.light = ear.and_then(|ear| Overlay::show(ear, &paths::scratch_folder()).ok());
        self.light.is_some()
    }

    fn lights_out(&mut self) {
        self.light = None;
    }

    fn cue(&mut self, cue: Cue) {
        cue::show(&cue);
    }
}

/// The real scribe: whisper.cpp and the virtual keyboard.
#[derive(Default)]
pub struct Desk {
    whisper: Option<Whisper>,
}

impl Scribe for Desk {
    fn ready(&mut self, model: &config::Model) -> Result<(), String> {
        if self.whisper.as_ref().is_none_or(|whisper| !whisper.is(model)) {
            self.whisper = None;
            let whisper = Whisper::load(model)?;
            whisper.warm_up(model);
            self.whisper = Some(whisper);
        }
        Ok(())
    }

    fn free(&mut self) {
        self.whisper = None;
    }

    fn transcribe(&mut self, samples: &[f32], model: &config::Model) -> Result<String, String> {
        self.whisper.as_ref().ok_or("no model")?.transcribe(samples, model)
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        keyboard::type_text(text, layout::current().as_deref(), &paths::scratch_folder())
    }

    fn cue(&mut self, cue: Cue) {
        cue::show(&cue);
    }
}

pub fn serve(socket: &Path, config_file: &Path) -> Result<(), String> {
    let Some(mut resident) = Resident::claim(socket).map_err(|error| format!("{}: {error}", socket.display()))? else {
        return Ok(());
    };
    let messages = resident.messages(LONGEST);
    let mut dictation =
        Dictation::new(Machine { recording: None, players: Players::new(Session), light: None }, config_file);

    let (jobs, queue) = mpsc::channel::<Work>();
    let first_model = dictation.config().model.clone();
    let scribe = thread::spawn(move || {
        transcribe_all(first_model, &queue, &mut Desk::default(), config::Model::free_after);
    });

    loop {
        let next = match messages.recv_timeout(TICK) {
            Ok(word) => match Message::of(&word) {
                Some(message) => dictation.take(message, Instant::now()),
                None => Next::Wait,
            },
            Err(RecvTimeoutError::Timeout) => dictation.tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => Next::Quit,
        };
        match next {
            Next::Wait => {}
            Next::Prepare(model) => {
                let _ = jobs.send(Work::Prepare(model));
            }
            Next::Transcribe(job) => {
                let _ = jobs.send(Work::Transcribe(job));
            }
            Next::Quit => break,
        }
    }
    // The socket goes first, so a press now starts a new copy, while this one
    // types what it was already given.
    drop(resident);
    drop(jobs);
    let _ = scribe.join();
    Ok(())
}

/// What the transcribing thread is asked for.
enum Work {
    Prepare(config::Model),
    Transcribe(Job),
}

/// Takes the work in order until there will be no more, and lets the model go
/// when `free_after` has passed without any.
fn transcribe_all(
    first_model: config::Model,
    queue: &Receiver<Work>,
    scribe: &mut impl Scribe,
    free_after: impl Fn(&config::Model) -> Option<Duration>,
) {
    // Loaded now, before the first press needs it; a failure is said then.
    let _ = scribe.ready(&first_model);
    let mut idle = free_after(&first_model);
    loop {
        let next = match idle {
            Some(idle) => queue.recv_timeout(idle),
            None => queue.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        idle = match next {
            Ok(Work::Prepare(model)) => {
                let _ = scribe.ready(&model);
                free_after(&model)
            }
            Ok(Work::Transcribe(job)) => {
                work(&job, scribe);
                free_after(&job.model)
            }
            Err(RecvTimeoutError::Timeout) => {
                scribe.free();
                None
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        muted: bool,
        refuse: Option<String>,
        listening: bool,
        sound: Vec<f32>,
        cues: Vec<Cue>,
        players: Vec<&'static str>,
        can_light: bool,
        light: Vec<&'static str>,
        asked_muted_while_listening: Option<bool>,
    }

    impl System for Fake {
        fn muted(&mut self) -> bool {
            self.asked_muted_while_listening = Some(self.listening);
            self.muted
        }

        fn listen(&mut self) -> Result<(), String> {
            match self.refuse.clone() {
                Some(problem) => Err(problem),
                None => {
                    self.listening = true;
                    Ok(())
                }
            }
        }

        fn heard(&mut self) -> Vec<f32> {
            assert!(self.listening, "stopped a recording that never started");
            self.listening = false;
            self.sound.clone()
        }

        fn pause_players(&mut self) {
            self.players.push("pause");
        }

        fn resume_players(&mut self) {
            self.players.push("resume");
        }

        fn light_up(&mut self) -> bool {
            self.light.push("up");
            self.can_light
        }

        fn lights_out(&mut self) {
            self.light.push("out");
        }

        fn cue(&mut self, cue: Cue) {
            self.cues.push(cue);
        }
    }

    fn speech() -> Vec<f32> {
        (0..audio::RATE).map(|index| if index % 100 == 0 { 0.3 } else { 0.0 }).collect()
    }

    fn dictation(fake: Fake) -> (tempfile::TempDir, Dictation<Fake>) {
        let folder = tempfile::tempdir().unwrap();
        let dictation = Dictation::new(fake, &folder.path().join("config.toml"));
        (folder, dictation)
    }

    #[test]
    fn a_press_records_and_its_release_hands_over_the_sound() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let now = Instant::now();
        assert!(matches!(dictation.take(Message::Start, now), Next::Prepare(_)));
        assert!(dictation.system.listening);
        // A second press while recording changes nothing.
        assert!(matches!(dictation.take(Message::Start, now), Next::Wait));
        let Next::Transcribe(job) = dictation.take(Message::Stop, now) else { panic!("nothing to transcribe") };
        assert_eq!(job.samples.len(), audio::RATE as usize);
        assert!(job.model.prompt.contains("aetiology"));
        assert_eq!(dictation.system.cues, vec![Cue::Listening]);
        // A release with nothing recording does nothing.
        assert!(matches!(dictation.take(Message::Stop, now), Next::Wait));
    }

    #[test]
    fn toggle_starts_then_stops() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let now = Instant::now();
        assert!(matches!(dictation.take(Message::Toggle, now), Next::Prepare(_)));
        assert!(matches!(dictation.take(Message::Toggle, now), Next::Transcribe(_)));
        assert!(matches!(dictation.take(Message::Toggle, now), Next::Prepare(_)));
        assert!(dictation.system.listening);
    }

    #[test]
    fn a_tap_silence_and_cancel_type_nothing() {
        let (_folder, mut dictation) = dictation(Fake { sound: vec![0.3; 1_000], ..Fake::default() });
        let now = Instant::now();
        dictation.take(Message::Start, now);
        assert!(matches!(dictation.take(Message::Stop, now), Next::Wait));
        dictation.system.sound = vec![0.0; 32_000];
        dictation.take(Message::Start, now);
        assert!(matches!(dictation.take(Message::Stop, now), Next::Wait));
        dictation.system.sound = speech();
        dictation.take(Message::Start, now);
        assert!(matches!(dictation.take(Message::Cancel, now), Next::Wait));
        let expected =
            [Cue::Listening, Cue::Cancelled, Cue::Listening, Cue::HeardNothing, Cue::Listening, Cue::Cancelled];
        assert_eq!(dictation.system.cues, expected);
    }

    #[test]
    fn a_muted_or_missing_microphone_says_so() {
        let (_folder, mut dictation) = dictation(Fake { muted: true, ..Fake::default() });
        dictation.take(Message::Start, Instant::now());
        assert!(!dictation.system.listening);
        dictation.system.muted = false;
        dictation.system.refuse = Some("no microphone".to_owned());
        dictation.take(Message::Start, Instant::now());
        assert!(matches!(dictation.take(Message::Stop, Instant::now()), Next::Wait));
        assert_eq!(dictation.system.cues, vec![Cue::Muted, Cue::Problem("no microphone".to_owned())]);
    }

    #[test]
    fn a_forgotten_recording_is_stopped_at_the_longest_and_nothing_is_typed() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let start = Instant::now();
        dictation.take(Message::Start, start);
        assert!(matches!(dictation.tick(start + Duration::from_secs(299)), Next::Wait));
        assert!(dictation.system.listening);
        assert!(matches!(dictation.tick(start + Duration::from_secs(300)), Next::Wait));
        assert!(!dictation.system.listening);
        let problem = Cue::Problem("Recording stopped after 5 minutes; nothing typed".to_owned());
        assert_eq!(dictation.system.cues, vec![Cue::Listening, problem]);
        assert!(matches!(dictation.tick(start + Duration::from_secs(400)), Next::Wait));
    }

    #[test]
    fn a_press_that_comes_just_after_its_own_release_records_nothing() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let now = Instant::now();
        assert!(matches!(dictation.take(Message::Stop, now), Next::Wait));
        dictation.take(Message::Start, now + Duration::from_millis(50));
        assert!(!dictation.system.listening);
        // A press of its own, later, records as ever.
        dictation.take(Message::Stop, now + Duration::from_secs(1));
        dictation.take(Message::Start, now + Duration::from_secs(2));
        assert!(dictation.system.listening);
    }

    #[test]
    fn the_microphone_is_listening_before_the_mute_is_asked_about() {
        let (_folder, mut dictation) = dictation(Fake { muted: true, ..Fake::default() });
        dictation.take(Message::Start, Instant::now());
        assert_eq!(dictation.system.asked_muted_while_listening, Some(true));
        assert!(!dictation.system.listening);
        assert!(matches!(dictation.take(Message::Stop, Instant::now()), Next::Wait));
        assert_eq!(dictation.system.cues, vec![Cue::Muted]);
    }

    #[test]
    fn players_pause_for_a_recording_however_it_ends_and_not_when_turned_off() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let now = Instant::now();
        for end in [Message::Stop, Message::Cancel, Message::Quit] {
            dictation.take(Message::Start, now);
            dictation.take(end, now);
            assert_eq!(std::mem::take(&mut dictation.system.players), ["pause", "resume"], "{end:?}");
        }
        dictation.take(Message::Start, now);
        dictation.tick(now + Duration::from_secs(300));
        assert_eq!(std::mem::take(&mut dictation.system.players), ["pause", "resume"]);

        dictation.config.recording.pause_players = false;
        dictation.take(Message::Start, now);
        assert!(dictation.system.players.is_empty());
        dictation.take(Message::Cancel, now);

        // A muted microphone records nothing, so nothing is paused for it.
        dictation.config.recording.pause_players = true;
        dictation.system.players.clear();
        dictation.system.muted = true;
        dictation.take(Message::Start, now);
        assert!(dictation.system.players.is_empty());
    }

    #[test]
    fn the_light_ends_however_the_recording_ends() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), can_light: true, ..Fake::default() });
        let now = Instant::now();
        for end in [Message::Stop, Message::Toggle, Message::Cancel] {
            dictation.take(Message::Start, now);
            dictation.take(end, now);
        }
        dictation.take(Message::Start, now);
        dictation.tick(now + Duration::from_secs(300));
        dictation.take(Message::Start, now);
        dictation.take(Message::Quit, now);
        assert_eq!(dictation.system.light, ["up", "out"].repeat(5));
        assert!(!dictation.system.cues.contains(&Cue::Listening), "the light says it");
    }

    #[test]
    fn without_a_glow_the_listening_pill_shows() {
        // A compositor that cannot show it.
        let (_folder, mut unable) = dictation(Fake::default());
        unable.take(Message::Start, Instant::now());
        assert_eq!(unable.system.cues, vec![Cue::Listening]);

        for (off, cues) in [("glow = false", vec![Cue::Listening]), ("show = false", vec![])] {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("config.toml");
            std::fs::write(&file, format!("[cue]\n{off}\n")).unwrap();
            let mut dictation = Dictation::new(Fake { can_light: true, ..Fake::default() }, &file);
            dictation.take(Message::Start, Instant::now());
            assert_eq!((dictation.system.cues, dictation.system.light), (cues, vec![]), "{off}");
        }
    }

    #[test]
    fn quit_ends_a_recording_without_typing() {
        let (_folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        dictation.take(Message::Start, Instant::now());
        assert!(matches!(dictation.take(Message::Quit, Instant::now()), Next::Quit));
        assert!(!dictation.system.listening);
    }

    #[test]
    fn a_changed_config_applies_at_the_next_press_and_a_broken_one_is_said_once() {
        let (folder, mut dictation) = dictation(Fake { sound: speech(), ..Fake::default() });
        let file = folder.path().join("config.toml");
        std::fs::write(&file, "[model]\nprompt = \"Keratoconus.\"\n[cue]\nshow = false\n").unwrap();
        // Make sure the change is seen even on a coarse clock.
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        dictation.take(Message::Start, Instant::now());
        let Next::Transcribe(job) = dictation.take(Message::Stop, Instant::now()) else { panic!() };
        assert_eq!((job.model.prompt.as_str(), job.show), ("Keratoconus.", false));
        assert!(dictation.system.cues.is_empty());

        std::fs::write(&file, "[cue]\nshwo = true\n").unwrap();
        let later = later + Duration::from_secs(5);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        dictation.take(Message::Start, Instant::now());
        dictation.take(Message::Stop, Instant::now());
        dictation.take(Message::Start, Instant::now());
        assert!(matches!(&dictation.system.cues[0], Cue::Problem(problem) if problem.contains("shwo")));
        assert_eq!(dictation.system.cues[1], Cue::Listening);
    }

    #[test]
    fn messages_are_plain_words() {
        assert_eq!(Message::of(b"start\n"), Some(Message::Start));
        assert_eq!(Message::of(b"quit"), Some(Message::Quit));
        assert_eq!(Message::of(b"begin"), None);
    }

    #[derive(Default)]
    struct FakeScribe {
        missing: bool,
        loads: Vec<&'static str>,
        heard: String,
        typed: Vec<String>,
        cues: Vec<Cue>,
    }

    impl Scribe for FakeScribe {
        fn ready(&mut self, model: &config::Model) -> Result<(), String> {
            self.loads.push("ready");
            if self.missing { Err(format!("No speech model at {}", model.path().display())) } else { Ok(()) }
        }

        fn free(&mut self) {
            self.loads.push("free");
        }

        fn transcribe(&mut self, _: &[f32], _: &config::Model) -> Result<String, String> {
            Ok(self.heard.clone())
        }

        fn type_text(&mut self, text: &str) -> Result<(), String> {
            self.typed.push(text.to_owned());
            Ok(())
        }

        fn cue(&mut self, cue: Cue) {
            self.cues.push(cue);
        }
    }

    fn job(show: bool) -> Job {
        Job { samples: speech(), model: config::Model::default(), show }
    }

    #[test]
    fn what_was_heard_is_typed_with_a_space_after() {
        let mut scribe = FakeScribe { heard: "The cornea thinned.".to_owned(), ..FakeScribe::default() };
        work(&job(true), &mut scribe);
        assert_eq!(scribe.typed, vec!["The cornea thinned. "]);
        assert_eq!(scribe.cues, vec![Cue::Transcribing, Cue::Typed]);
    }

    #[test]
    fn an_idle_model_is_let_go_once_and_a_press_loads_it_again() {
        let (jobs, queue) = mpsc::channel();
        let mut scribe = FakeScribe { heard: "Yes.".to_owned(), ..FakeScribe::default() };
        let presses = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            jobs.send(Work::Prepare(config::Model::default())).unwrap();
            jobs.send(Work::Transcribe(job(true))).unwrap();
        });
        transcribe_all(config::Model::default(), &queue, &mut scribe, |_| Some(Duration::from_millis(50)));
        presses.join().unwrap();
        assert_eq!(scribe.loads, ["ready", "free", "ready", "ready"]);
        assert_eq!(scribe.typed, vec!["Yes. "]);
    }

    #[test]
    fn nothing_heard_or_no_model_types_nothing() {
        let mut scribe = FakeScribe::default();
        work(&job(true), &mut scribe);
        scribe.missing = true;
        work(&job(false), &mut scribe);
        assert!(scribe.typed.is_empty());
        assert_eq!(scribe.cues[..2], [Cue::Transcribing, Cue::HeardNothing]);
        // A problem shows even with cues off.
        assert!(matches!(&scribe.cues[2], Cue::Problem(problem) if problem.contains("No speech model")));
    }
}

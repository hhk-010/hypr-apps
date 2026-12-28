//! rMatrix: the falling characters of The Matrix, in the terminal's own
//! colours. `rain` decides what should be seen, `screen` sends only what
//! changed, and `show` below turns the keys into changes to the two.

mod characters;
mod colours;
mod config;
mod input;
mod keys;
mod paths;
mod rain;
mod screen;
mod terminal;

use std::io;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use characters::Set;
use colours::Shades;
use config::{Config, STEPS};
use input::{Input, Reader};
use keys::Action;
use rain::Rain;
use screen::Screen;
use terminal::Terminal;

const USAGE: &str = "rMatrix: the falling characters of The Matrix.

  rMatrix    rains until q, Esc or Ctrl + C

  j k        slower, faster
  h l        fewer drops, more drops
  c          the next characters: film, numbers, letters, binary, custom
  Space      pause
  ?          the keys, on screen

~/.config/rMatrix/config.toml says how it starts.
";

/// 30 pictures a second: a drop moves about a row in each when it is fast.
const PICTURE: Duration = Duration::from_millis(33);
/// While paused, only a new size or a note's end needs a look.
const PAUSED: Duration = Duration::from_millis(250);
/// How often the terminal is asked for its colours, to follow a new theme.
const ASK_AGAIN: Duration = Duration::from_secs(5);
/// How long the end waits for answers still on their way, which would
/// otherwise be typed into the shell.
const LAST_ANSWERS: Duration = Duration::from_millis(200);
/// How long after an escape the rest of a sequence may still come.
const ESCAPE_WAIT: Duration = Duration::from_millis(50);
const NOTE: Duration = Duration::from_millis(1500);
const LONG_NOTE: Duration = Duration::from_secs(6);
/// After a sleep or a stop, the rain goes on as if this much time had passed.
const LONGEST_STEP: Duration = Duration::from_millis(100);

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprint!("rMatrix: unknown option {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    let (config, problem) = config::load(&paths::config_file());
    let shown = Terminal::take().and_then(|terminal| Show::new(config, problem).run(&terminal));
    match shown {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rMatrix: {error}");
            ExitCode::FAILURE
        }
    }
}

struct Show {
    config: Config,
    rain: Rain,
    screen: Screen,
    colours: colours::Terminal,
    shades: Shades,
    reader: Reader,
    note: Option<(String, Instant)>,
    paused: bool,
    size: (usize, usize),
    /// When the terminal was last asked for its colours, and whether it has
    /// answered.
    asked: Option<Instant>,
    answered: bool,
}

impl Show {
    fn new(mut config: Config, problem: Option<String>) -> Show {
        let mut characters = config.rain.characters.characters(&config.rain.custom);
        let mut problem = problem;
        if characters.is_empty() {
            problem = problem.or(Some("config.toml: custom has no characters that can be shown".to_owned()));
            config.rain.characters = Set::Film;
            characters = Set::Film.characters("");
        }
        let colours = colours::Terminal::default();
        Show {
            rain: Rain::new(characters, config.rain.density, fastrand::Rng::new()),
            screen: Screen::default(),
            shades: Shades::new(&colours, &config.look),
            colours,
            reader: Reader::default(),
            note: problem.map(|problem| (problem, Instant::now() + LONG_NOTE)),
            paused: false,
            size: (0, 0),
            asked: None,
            answered: true,
            config,
        }
    }

    fn run(mut self, terminal: &Terminal) -> io::Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        for signal in [SIGHUP, SIGINT, SIGTERM] {
            signal_hook::flag::register(signal, Arc::clone(&stop))?;
        }
        let (mut picture, mut out) = (Vec::new(), Vec::new());
        let mut last = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let now = Instant::now();
            let size = terminal.size()?;
            if size != self.size {
                self.size = size;
                self.rain.resize(size.0, size.1);
                self.screen.start_over(size.0);
            }
            if !self.paused {
                let seconds = (now - last).min(LONGEST_STEP).as_secs_f32();
                self.rain.fall(rows_a_second(self.config.rain.speed) * seconds, seconds);
            }
            last = now;
            self.note.take_if(|(_, until)| *until <= now);
            self.rain.picture(self.note.as_ref().map(|(note, _)| note.as_str()), &mut picture);
            out.clear();
            self.screen.draw(&picture, &self.shades, &mut out);
            if self.answered && self.asked.is_none_or(|asked| now - asked >= ASK_AGAIN) {
                out.extend_from_slice(input::QUESTION);
                (self.asked, self.answered) = (Some(now), false);
            }
            if !out.is_empty() {
                terminal.write(&out)?;
            }
            if self.listen(terminal, now + if self.paused { PAUSED } else { PICTURE }, &stop)? {
                break;
            }
        }
        self.wait_for_last_answers(terminal)
    }

    /// Takes in what is typed and answered until `until`, or until something
    /// changed that should be seen at once. Whether it is time to quit.
    fn listen(&mut self, terminal: &Terminal, until: Instant, stop: &AtomicBool) -> io::Result<bool> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let waiting = self.reader.is_waiting();
            let bytes = terminal.read(if waiting { left.max(ESCAPE_WAIT) } else { left })?;
            let inputs = match bytes.as_slice() {
                [] if waiting => self.reader.give_up().into_iter().collect(),
                bytes => self.reader.read(bytes),
            };
            let mut changed = false;
            for input in inputs {
                match input {
                    Input::Key(key) => match keys::action(key) {
                        Some(Action::Quit) => return Ok(true),
                        Some(action) => {
                            self.act(action);
                            changed = true;
                        }
                        None => {}
                    },
                    Input::Colour(slot, colour) => changed |= self.learn(slot, colour),
                    Input::Answered => self.answered = true,
                }
            }
            if changed || stop.load(Ordering::Relaxed) || Instant::now() >= until {
                return Ok(false);
            }
        }
    }

    fn learn(&mut self, slot: colours::Slot, colour: colours::Rgb) -> bool {
        let news = self.colours.learn(slot, colour);
        if news {
            self.shades = Shades::new(&self.colours, &self.config.look);
            self.screen.start_over(self.size.0);
        }
        news
    }

    fn act(&mut self, action: Action) {
        let rain = &mut self.config.rain;
        let (note, time) = match action {
            Action::Slower | Action::Faster => {
                rain.speed = step(rain.speed, action == Action::Faster);
                (format!("speed {}", rain.speed), NOTE)
            }
            Action::Thinner | Action::Thicker => {
                let density = step(rain.density, action == Action::Thicker);
                if density != rain.density {
                    rain.density = density;
                    self.rain.set_density(density);
                }
                (format!("density {density}"), NOTE)
            }
            Action::NextCharacters => {
                rain.characters = rain.characters.next(&rain.custom);
                self.rain.choose(rain.characters.characters(&rain.custom));
                (rain.characters.name().to_owned(), NOTE)
            }
            Action::Pause => {
                self.paused = !self.paused;
                (if self.paused { "paused" } else { "on" }.to_owned(), NOTE)
            }
            Action::Help => (keys::HELP.to_owned(), LONG_NOTE),
            Action::Quit => return,
        };
        self.note = Some((note, Instant::now() + time));
    }

    fn wait_for_last_answers(&mut self, terminal: &Terminal) -> io::Result<()> {
        let until = self.asked.map_or_else(Instant::now, |asked| asked + LAST_ANSWERS);
        while !self.answered {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let bytes = terminal.read(left)?;
            self.answered = self.reader.read(&bytes).contains(&Input::Answered);
        }
        Ok(())
    }
}

fn step(from: u8, up: bool) -> u8 {
    let to = if up { from + 1 } else { from - 1 };
    to.clamp(*STEPS.start(), *STEPS.end())
}

/// Each step is a third faster than the one before: 4 rows a second at 1, 12
/// at 5 and 49 at 10.
fn rows_a_second(speed: u8) -> f32 {
    4.0 * 1.32f32.powi(i32::from(speed) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(config: &str) -> Show {
        Show::new(settings::parse(config).unwrap(), None)
    }

    #[test]
    fn speed_and_density_stop_at_their_ends() {
        let mut show = show("");
        for _ in 0..20 {
            show.act(Action::Faster);
            show.act(Action::Thinner);
        }
        assert_eq!((show.config.rain.speed, show.config.rain.density), (10, 1));
        for _ in 0..20 {
            show.act(Action::Slower);
            show.act(Action::Thicker);
        }
        assert_eq!((show.config.rain.speed, show.config.rain.density), (1, 10));
    }

    #[test]
    fn a_custom_set_with_nothing_to_show_falls_back_to_the_film() {
        let show = show("[rain]\ncharacters = \"custom\"");
        assert_eq!(show.config.rain.characters, Set::Film);
        assert!(show.note.unwrap().0.contains("custom"));
    }
}

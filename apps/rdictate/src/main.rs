//! rDictate: voice typing. Hold the push-to-talk key, talk, let go, and what
//! you said is typed into the focused window. The key's binds run
//! `rDictate --start` and `--stop`, which hand the press to the running copy;
//! that copy keeps Whisper's model in memory, so text comes soon after the
//! key is let go.

#[cfg(target_os = "linux")]
mod audio;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod cue;
#[cfg(target_os = "linux")]
mod keyboard;
#[cfg(target_os = "linux")]
mod keymap;
#[cfg(target_os = "linux")]
mod layout;
#[cfg(target_os = "linux")]
mod microphone;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(target_os = "linux")]
mod server;
#[cfg(target_os = "linux")]
mod text;
#[cfg(target_os = "linux")]
mod transcribe;
#[cfg(target_os = "linux")]
mod wav;

use std::process::ExitCode;

/// The workspace still builds for Windows, for the older apps, so rDictate
/// builds there too, as this.
#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("rDictate runs on Linux only.");
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
const USAGE: &str = "rDictate: voice typing.

  rDictate --start             start recording (the push-to-talk key goes down)
  rDictate --stop              stop, transcribe and type (the key comes up)
  rDictate --toggle            start, or stop if recording
  rDictate --cancel            stop recording and type nothing
  rDictate --serve             the running copy; the first --start starts it
  rDictate --quit              stops the running copy (the next --start starts the new build)
  rDictate --type TEXT         types TEXT into the focused window, as dictation would
  rDictate --transcribe FILE   prints what Whisper hears in a WAV file
";

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use server::Message;

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let socket = paths::socket();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        // Starting brings up the running copy if none answers; the rest have
        // nothing to stop without one.
        ["--start"] => press(&socket, |socket| resident::deliver(socket, Message::Start.word().as_bytes(), "--serve")),
        ["--toggle"] => {
            press(&socket, |socket| resident::deliver(socket, Message::Toggle.word().as_bytes(), "--serve"))
        }
        ["--stop"] => press(&socket, |socket| quietly(resident::send(socket, Message::Stop.word().as_bytes()))),
        ["--cancel"] => press(&socket, |socket| quietly(resident::send(socket, Message::Cancel.word().as_bytes()))),
        ["--quit"] => match resident::send(&socket, Message::Quit.word().as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => {
                eprintln!("rDictate is not running.");
                ExitCode::FAILURE
            }
        },
        ["--serve"] => match server::serve(&socket, &paths::config_file()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(problem) => fail(&problem),
        },
        ["--type", text] => match keyboard::type_text(text, layout::current().as_deref(), &paths::scratch_folder()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(problem) => fail(&problem),
        },
        ["--transcribe", file] => transcribe_file(file),
        ["--help" | "-h"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// No running copy means nothing was recording.
#[cfg(target_os = "linux")]
fn quietly(sent: std::io::Result<()>) -> std::io::Result<()> {
    match sent {
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => {
            Ok(())
        }
        sent => sent,
    }
}

/// Presses take turns: a quick tap runs `--start` and `--stop` at once, and
/// the stop must not slip past a start that is still bringing up the running
/// copy.
#[cfg(target_os = "linux")]
fn press(socket: &std::path::Path, send: impl FnOnce(&std::path::Path) -> std::io::Result<()>) -> ExitCode {
    let turn = std::fs::File::create(socket.with_extension("press"));
    if let Ok(turn) = &turn {
        let _ = turn.lock();
    }
    match send(socket) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // A key press has no terminal to say this in.
            cue::show(&cue::Cue::Problem(format!("rDictate: {error}")));
            fail(&error.to_string())
        }
    }
}

#[cfg(target_os = "linux")]
fn transcribe_file(file: &str) -> ExitCode {
    let (config, problem) = config::load(&paths::config_file());
    if let Some(problem) = problem {
        eprintln!("{problem}");
    }
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) => return fail(&format!("{file}: {error}")),
    };
    let wav = match wav::read(&bytes) {
        Ok(wav) => wav,
        Err(problem) => return fail(&format!("{file}: {problem}")),
    };
    let samples = audio::resample(&audio::mono(&wav.samples, wav.channels), wav.rate);
    let heard =
        transcribe::Whisper::load(&config.model.path()).and_then(|whisper| whisper.transcribe(&samples, &config.model));
    match heard {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(problem) => fail(&problem),
    }
}

#[cfg(target_os = "linux")]
fn fail(problem: &str) -> ExitCode {
    eprintln!("rDictate: {problem}");
    ExitCode::FAILURE
}

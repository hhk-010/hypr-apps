//! Noctalia sets the wallpaper, as the plugin's `noctalia.setWallpaper` did,
//! through its command line: `noctalia msg wallpaper-set [<connector>] <path>`,
//! which also keeps the choice in Noctalia's settings for the next start.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Noctalia answers at once when it is running; a shell that has frozen can
/// leave `noctalia msg` waiting for good, and the threads that ask it would
/// then never answer the window again.
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Noctalia {
    program: PathBuf,
    limit: Duration,
}

impl Default for Noctalia {
    fn default() -> Self {
        Self { program: PathBuf::from("noctalia"), limit: LIMIT }
    }
}

impl Noctalia {
    /// Noctalia reached through another program, a stand-in in the tests.
    #[cfg(test)]
    pub fn at(program: PathBuf) -> Self {
        Self { program, limit: LIMIT }
    }

    fn ask(&self, words: &[&str]) -> Result<String, String> {
        let mut command = Command::new(&self.program);
        command.arg("msg").args(words).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = spawn(&mut command).map_err(|error| format!("Could not run noctalia: {error}"))?;
        let (stdout, stderr) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
        let deadline = Instant::now() + self.limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Noctalia did not answer: is it frozen?".to_owned());
                }
            }
        };
        // The release profile aborts on a panic, so the readers cannot have left one.
        let (stdout, stderr) =
            (stdout.join().expect("stdout's reader panicked"), stderr.join().expect("stderr's reader panicked"));
        // Noctalia says "error: …" when it refuses, whatever its exit code.
        let refusal = [&stdout, &stderr].into_iter().find(|text| text.starts_with("error"));
        match refusal {
            Some(refusal) => Err(format!("Noctalia: {refusal}")),
            None if !status.success() => {
                let said = if stderr.is_empty() { stdout } else { stderr };
                Err(if said.is_empty() {
                    "Noctalia did not answer: is it running?".to_owned()
                } else {
                    format!("Noctalia: {said}")
                })
            }
            None => Ok(stdout),
        }
    }

    /// Shows `path` on the monitor `connector`, or on every monitor.
    pub fn set(&self, connector: Option<&str>, path: &Path) -> Result<(), String> {
        let path = path.to_string_lossy();
        let mut words = vec!["wallpaper-set"];
        words.extend(connector);
        words.push(&path);
        self.ask(&words).map(|_| ())
    }

    /// The wallpaper `connector` shows now.
    pub fn current(&self, connector: &str) -> Option<PathBuf> {
        let answer = self.ask(&["wallpaper-get", connector]).ok()?;
        let line = answer.lines().next()?.trim();
        (!line.is_empty()).then(|| crate::paths::expand(line))
    }
}

/// Starts `command`, trying again for a moment while its file is busy, as
/// rServers does: a script just written (the tests' stand-in for noctalia)
/// can still be open in a process another thread is starting at that moment,
/// and Linux refuses to run a file open for writing.
fn spawn(command: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(25));
            }
            started => return started,
        }
    }
}

/// A pipe read to its end on a thread of its own, so a full pipe never stops
/// the program while it is waited for.
fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).trim().to_owned()
    })
}

/// Removes the older fitted copies of the picture `stem` in `folder`, keeping
/// `keep`: the one just set and whatever another monitor still shows.
pub fn sweep_fitted(folder: &Path, stem: &str, keep: &[PathBuf]) {
    let prefix = format!("{stem}-fit-");
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kept = keep.iter().any(|kept| *kept == path || fs::canonicalize(kept).ok() == fs::canonicalize(&path).ok());
        if name.starts_with(&prefix) && path.is_file() && !kept {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A stand-in for `noctalia` that logs its words to `log` and answers
    /// `wallpaper-get` with `current`.
    pub fn stand_in(folder: &Path, current: &str) -> (Noctalia, PathBuf) {
        let log = folder.join("noctalia.log");
        let program = folder.join("noctalia");
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nif [ \"$2\" = wallpaper-get ]; then echo '{current}'; fi\n",
            log.display()
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        (Noctalia::at(program), log)
    }

    #[test]
    fn a_wallpaper_is_set_on_one_monitor_or_on_all() {
        let folder = tempfile::tempdir().unwrap();
        let (noctalia, log) = stand_in(folder.path(), "~/Pictures/Wallpapers/a.jpg");
        noctalia.set(Some("DP-1"), Path::new("/w/a b.jpg")).unwrap();
        noctalia.set(None, Path::new("/w/c.jpg")).unwrap();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        assert_eq!(noctalia.current("DP-1"), Some(home.join("Pictures/Wallpapers/a.jpg")));
        assert_eq!(
            fs::read_to_string(log).unwrap(),
            "msg wallpaper-set DP-1 /w/a b.jpg\nmsg wallpaper-set /w/c.jpg\nmsg wallpaper-get DP-1\n"
        );
    }

    #[test]
    fn noctalias_refusal_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("noctalia");
        fs::write(&program, "#!/bin/sh\necho 'error: path required'\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let refusal = Noctalia::at(program).set(None, Path::new("/none.jpg")).unwrap_err();
        assert_eq!(refusal, "Noctalia: error: path required");
        let missing = Noctalia::at(folder.path().join("nothing")).set(None, Path::new("/none.jpg")).unwrap_err();
        assert!(missing.starts_with("Could not run noctalia"), "{missing}");
    }

    #[test]
    fn a_noctalia_that_never_answers_is_given_up_on() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("noctalia");
        fs::write(&program, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let noctalia = Noctalia { program, limit: Duration::from_millis(200) };
        let started = Instant::now();
        let problem = noctalia.set(None, Path::new("/none.jpg")).unwrap_err();
        assert_eq!(problem, "Noctalia did not answer: is it frozen?");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(noctalia.current("DP-1"), None);
    }

    #[test]
    fn older_fitted_copies_go_unless_a_monitor_shows_them() {
        let folder = tempfile::tempdir().unwrap();
        let names = [
            "wallhaven-abc.jpg",
            "wallhaven-abc-fit-1x1-0-0-1x1.jpg",
            "wallhaven-abc-fit-2x2-0-0-2x2.jpg",
            "wallhaven-abc-fit-3x3-0-0-3x3.jpg",
            "wallhaven-abd-fit-1x1-0-0-1x1.jpg",
        ];
        for name in names {
            fs::write(folder.path().join(name), b"x").unwrap();
        }
        let keep = [folder.path().join(names[3]), folder.path().join(names[2])];
        sweep_fitted(folder.path(), "wallhaven-abc", &keep);
        let mut left: Vec<String> = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let mut wanted = [names[0], names[2], names[3], names[4]];
        wanted.sort();
        assert_eq!(left, wanted);
    }
}

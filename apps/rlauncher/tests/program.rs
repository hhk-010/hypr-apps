//! Tests that run the built `rLauncher` the way the sign-in entry, a hotkey
//! and the Quit command do. Each copy gets its own `RLAUNCHER_HOME`, which
//! also gives it its own identity, so these tests neither touch nor talk to the
//! copy in everyday use.
//!
//! Two Windows tests reach outside that home and are ignored: one copies to
//! the real clipboard and the other opens the window on screen. Run them on
//! purpose, one at a time: `cargo test -- --ignored --test-threads=1`.
//!
//! On Linux the window needs a Wayland session, so without one the tests say
//! so and pass.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, RECT};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowRect, GetWindowThreadProcessId, HWND_MESSAGE, IsWindowVisible,
};
#[cfg(windows)]
use windows::core::{HSTRING, PCWSTR, w};

/// Long enough for a debug build to open its window on a busy machine.
const PATIENCE: Duration = Duration::from_secs(30);
const POLL_EVERY: Duration = Duration::from_millis(50);
/// rLauncher parks its window at -30000 until it is first asked for; no
/// monitor layout reaches this far left.
#[cfg(windows)]
const OFF_SCREEN_BEYOND: i32 = -20000;

/// Keeps a test copy to itself: no global hotkeys, no folders to scan, no
/// clipboard reads, and a window that stays open when it loses the focus.
const QUIET_CONFIG: &str = r#"
[hotkeys]
launcher = ""
clipboard = ""

[files]
folders = []

[clipboard]
enabled = false

[window]
close_on_focus_loss = false
"#;

/// The two tests that run on the default config bind its hotkeys in a running
/// Hyprland. They take turns, so that neither finds the other's bind on the
/// keys, leaves the key alone, and so has nothing to show when it quits.
static DEFAULT_HOTKEYS: Mutex<()> = Mutex::new(());

/// The home folder of one test copy of rLauncher.
struct Home {
    folder: TempDir,
}

impl Home {
    /// An empty home, as on the first run.
    fn empty() -> Self {
        Self { folder: tempfile::tempdir().unwrap() }
    }

    fn with_config(text: &str) -> Self {
        let home = Self::empty();
        fs::write(home.config_file(), text).unwrap();
        home
    }

    fn quiet() -> Self {
        Self::with_config(QUIET_CONFIG)
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn config_file(&self) -> PathBuf {
        self.path().join("config.toml")
    }

    fn log_file(&self) -> PathBuf {
        self.path().join("data").join("rLauncher.log")
    }

    fn history_file(&self) -> PathBuf {
        self.path().join("data").join("clipboard").join("history.json")
    }

    fn spawn(&self, flag: &str) -> Instance {
        let program = env!("CARGO_BIN_EXE_rLauncher");
        let child = Command::new(program).arg(flag).env("RLAUNCHER_HOME", self.path()).spawn().unwrap();
        Instance { child }
    }

    /// Starts a copy in the background, as at sign-in, and returns once a
    /// second process would find it.
    fn start(&self) -> Instance {
        let copy = self.spawn("--background");
        wait_for("rLauncher to start", || self.is_running());
        copy
    }

    /// Runs rLauncher with `flag` and waits for it to exit, as a second process
    /// does once it has passed the flag on.
    fn run(&self, flag: &str) -> ExitStatus {
        self.spawn(flag).wait_for_exit()
    }

    /// Stops the running copy the way the Quit command and `--quit` do.
    fn quit(&self, mut copy: Instance) {
        assert!(self.run("--quit").success());
        assert!(copy.wait_for_exit().success());
        assert!(!self.is_running());
    }

    /// Looks for the copy the way a second rLauncher does: by the hidden
    /// message window named after its home.
    #[cfg(windows)]
    fn is_running(&self) -> bool {
        let instance = self.path().to_string_lossy().to_lowercase();
        let title = HSTRING::from(format!("rLauncherMessages:{instance}"));
        let found = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("STATIC"), &title) };
        found.is_ok_and(|window| !window.is_invalid())
    }

    /// Looks for the copy the way a second rLauncher does: by the socket
    /// named after its home.
    #[cfg(target_os = "linux")]
    fn is_running(&self) -> bool {
        let instance = self.path().to_string_lossy().to_lowercase();
        let hash = instance
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::os::unix::net::UnixStream::connect(runtime.join(format!("rLauncher-{hash:016x}.sock"))).is_ok()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.log_file()).unwrap_or_default()
    }

    /// The binds this copy left in Hyprland, which should be none once it has
    /// quit: its home is about to go. Outside Hyprland there are none.
    #[cfg(target_os = "linux")]
    fn binds_left(&self) -> Vec<String> {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
            return Vec::new();
        }
        let listed = Command::new("hyprctl").args(["binds", "-j"]).output().unwrap();
        let binds: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        let owner = format!("rLauncher at {}: ", self.path().display());
        let descriptions = binds.as_array().unwrap().iter().filter_map(|bind| bind["description"].as_str());
        descriptions.filter(|description| description.starts_with(&owner)).map(str::to_owned).collect()
    }

    #[cfg(windows)]
    fn binds_left(&self) -> Vec<String> {
        Vec::new()
    }
}

/// An rLauncher process started by a test. Dropping it stops the process, so a
/// failed test leaves nothing running.
struct Instance {
    child: Child,
}

impl Instance {
    fn has_exited(&mut self) -> bool {
        self.child.try_wait().unwrap().is_some()
    }

    fn wait_for_exit(&mut self) -> ExitStatus {
        let mut status = None;
        wait_for("rLauncher to exit", || {
            status = self.child.try_wait().unwrap();
            status.is_some()
        });
        status.unwrap()
    }

    /// The launcher window itself, which exists from start even while hidden.
    #[cfg(windows)]
    fn window(&self) -> HWND {
        let mut window = None;
        wait_for("the window to be created", || {
            window = window_of_process(self.child.id());
            window.is_some()
        });
        window.unwrap()
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < PATIENCE, "gave up waiting for {what}");
        thread::sleep(POLL_EVERY);
    }
}

/// The window needs a display; without one a test cannot start rLauncher.
fn has_display() -> bool {
    if cfg!(windows) || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return true;
    }
    eprintln!("skipped: no Wayland session to open the window in");
    false
}

/// The top-level window titled rLauncher that belongs to `process`. Other
/// copies, the everyday one included, have windows with the same title.
#[cfg(windows)]
fn window_of_process(process: u32) -> Option<HWND> {
    let mut after = None;
    loop {
        let found = unsafe { FindWindowExW(None, after, PCWSTR::null(), w!("rLauncher")) };
        let window = found.ok().filter(|window| !window.is_invalid())?;
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner == process {
            return Some(window);
        }
        after = Some(window);
    }
}

#[cfg(windows)]
fn is_visible(window: HWND) -> bool {
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// Shown where it can be seen. The window starts far off screen and is
/// briefly visible there, which does not count.
#[cfg(windows)]
fn is_on_screen(window: HWND) -> bool {
    let mut area = RECT::default();
    let placed = unsafe { GetWindowRect(window, &mut area) }.is_ok();
    is_visible(window) && placed && area.left > OFF_SCREEN_BEYOND
}

#[test]
fn first_run_writes_the_documented_config() {
    if !has_display() {
        return;
    }
    let _turn = DEFAULT_HOTKEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let home = Home::empty();
    let copy = home.start();
    #[cfg(windows)]
    let documented = include_str!("../config.default.toml");
    #[cfg(target_os = "linux")]
    let documented = include_str!("../config.default.linux.toml");
    assert_eq!(fs::read_to_string(home.config_file()).unwrap(), documented);
    home.quit(copy);
    assert_eq!(home.binds_left(), Vec::<String>::new());
}

#[test]
fn starts_and_quits_without_a_word_in_the_log() {
    if !has_display() {
        return;
    }
    let home = Home::quiet();
    let copy = home.start();
    home.quit(copy);
    assert_eq!(home.log(), "");
}

#[test]
fn a_second_start_leaves_the_running_copy_in_charge() {
    if !has_display() {
        return;
    }
    let home = Home::quiet();
    let mut copy = home.start();
    assert!(home.run("--background").success());
    assert!(!copy.has_exited());
    home.quit(copy);
}

#[test]
fn quit_with_nothing_running_starts_nothing_and_writes_nothing() {
    let home = Home::empty();
    assert!(home.run("--quit").success());
    assert!(!home.is_running());
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn copies_with_different_homes_run_side_by_side() {
    if !has_display() {
        return;
    }
    let (first, second) = (Home::quiet(), Home::quiet());
    let first_copy = first.start();
    let mut second_copy = second.start();
    first.quit(first_copy);
    assert!(!second_copy.has_exited());
    assert!(second.is_running());
    second.quit(second_copy);
}

#[test]
fn a_broken_config_is_left_alone_and_does_not_stop_it() {
    if !has_display() {
        return;
    }
    let _turn = DEFAULT_HOTKEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let broken = "[window\nwidth = ";
    let home = Home::with_config(broken);
    let copy = home.start();
    assert_eq!(fs::read_to_string(home.config_file()).unwrap(), broken);
    home.quit(copy);
    assert_eq!(home.binds_left(), Vec::<String>::new());
}

#[cfg(windows)]
#[test]
#[ignore = "opens the window on screen"]
fn the_flag_a_hotkey_tool_sends_opens_and_closes_the_window() {
    let home = Home::quiet();
    let copy = home.start();
    let window = copy.window();
    assert!(home.run("--clipboard").success());
    wait_for("the window to open", || is_on_screen(window));
    assert!(home.run("--clipboard").success());
    wait_for("the window to close", || !is_visible(window));
    home.quit(copy);
}

/// Runs the stress script from `tests/manual` against a copy of its own and
/// checks that the last copy reached the history. The copies also replace
/// what is on the clipboard and land in the everyday copy's history.
#[cfg(windows)]
#[test]
#[ignore = "copies to the real clipboard"]
fn copies_are_all_recorded_and_none_of_them_fail() {
    let home = Home::with_config(&QUIET_CONFIG.replace("enabled = false", "enabled = true"));
    let copy = home.start();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("manual").join("clipboard-stress.ps1");
    let output = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .args(["-CopiesPerRound", "10"])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("PASS"), "{report}");
    // The script's last copy is the tenth of the round with no gap.
    let last_copy = "rLauncher stress, gap 0 ms, copy 10";
    wait_for("the last copy to be recorded", || {
        fs::read_to_string(home.history_file()).is_ok_and(|history| history.contains(last_copy))
    });
    home.quit(copy);
}

/// Copies with `wl-copy`, as any Wayland program would, and checks that the
/// copy reached the history. It replaces what is on the clipboard.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "copies to the real clipboard"]
fn a_copy_in_another_program_is_recorded() {
    if !has_display() {
        return;
    }
    let home = Home::with_config(&QUIET_CONFIG.replace("enabled = false", "enabled = true"));
    let copy = home.start();
    let text = format!("rLauncher program test {}", std::process::id());
    // A moment for the watcher to connect, since a copy made before that is
    // the clipboard rLauncher found and not a new one.
    thread::sleep(Duration::from_millis(500));
    assert!(Command::new("wl-copy").arg(&text).status().unwrap().success());
    wait_for("the copy to be recorded", || {
        fs::read_to_string(home.history_file()).is_ok_and(|history| history.contains(&text))
    });
    // wl-copy stays behind to serve the copy until the clipboard changes.
    let _ = Command::new("wl-copy").arg("--clear").status();
    home.quit(copy);
}

//! What Enter does: a task opens in rTasks and a server in rServers, started
//! by Hyprland so they outlive this terminal, and a project or a session in
//! tmux, as rProjects opens it. Nothing here changes anything.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use agents::Session;
use hyprland::{Hyprland, lua_string};
use projects::open::{Act, run};

use crate::config::Open;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Task(String),
    Servers,
    Project { session: String, folder: String },
    Session(Session),
}

/// Opens it, and says what was done or what went wrong. `hyprland` is `None`
/// outside Hyprland.
pub fn open(
    target: Target,
    config: &Open,
    tmux: &projects::config::Open,
    hyprland: Option<&Hyprland>,
) -> Result<String, String> {
    match target {
        Target::Task(id) => {
            let id = format!("'{}'", id.replace('\'', r"'\''"));
            start(&config.task.replace("{id}", &id), hyprland).map(|()| "Opened it in rTasks".to_owned())
        }
        Target::Servers => start(&config.servers, hyprland).map(|()| "Opened rServers".to_owned()),
        Target::Project { session, folder } => run(&Act::Open { session, folder }, tmux, hyprland),
        Target::Session(session) => run(&Act::GoTo(session), tmux, hyprland),
    }
}

fn start(command: &str, hyprland: Option<&Hyprland>) -> Result<(), String> {
    if let Some(hyprland) = hyprland {
        let started = hyprland.dispatch(&format!("hl.dsp.exec_cmd({})", lua_string(command)));
        return started.map_err(|problem| format!("Could not run {command}: {problem}"));
    }
    let mut shell = Command::new("sh");
    shell.args(["-c", command]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let mut child = shell.spawn().map_err(|problem| format!("Could not run {command}: {problem}"))?;
    // Waited for on a thread, so it does not stay as a zombie once it ends.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use hyprland::fake::FakeHyprland;

    use super::*;

    #[test]
    fn hyprland_starts_rtasks_on_the_task_and_the_id_is_quoted() {
        let fake = FakeHyprland::start(|_| "ok".to_owned());
        let config = Open { task: "rTasks --task {id}".into(), servers: "rServers".into() };
        let open = |target| open(target, &config, &projects::config::Open::default(), Some(&fake.hyprland));
        assert_eq!(open(Target::Task("6X'; id".into())), Ok("Opened it in rTasks".into()));
        assert_eq!(open(Target::Servers), Ok("Opened rServers".into()));
        let task = lua_string(r"rTasks --task '6X'\''; id'");
        assert_eq!(
            fake.requests(),
            [
                format!("dispatch hl.dsp.exec_cmd({task})"),
                format!("dispatch hl.dsp.exec_cmd({})", lua_string("rServers"))
            ]
        );
    }
}

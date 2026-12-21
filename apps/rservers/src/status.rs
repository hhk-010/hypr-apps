//! `rServers --status`: the line the dotfiles' `servers.py` printed, byte for
//! byte, so the bar's `status.luau` can run rServers in its place and
//! `server.luau` draws the same icons. Python's `json.dumps` puts a space after
//! each `,` and `:` and writes every character outside ASCII as `\uXXXX`;
//! serde_json does neither, so this formatter does.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::ser::{Formatter, Serializer};

use crate::servers::Servers;

/// The status line, without its newline.
pub fn line(servers: &Servers) -> String {
    python_json(servers)
}

pub fn python_json(value: &impl Serialize) -> String {
    let mut bytes = Vec::new();
    let mut serializer = Serializer::with_formatter(&mut bytes, PythonFormatter);
    // Writing into memory fails only on a map key that is not a string, which
    // these types never have.
    value.serialize(&mut serializer).expect("the servers serialize");
    String::from_utf8(bytes).expect("ASCII only")
}

struct PythonFormatter;

impl Formatter for PythonFormatter {
    fn begin_array_value<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_key<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }

    /// Python's `ensure_ascii`: anything past `~`, DEL included, as UTF-16
    /// escapes; the rest serde_json already escapes as Python does.
    fn write_string_fragment<W: ?Sized + Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
        for character in fragment.chars() {
            if character.is_ascii() && character != '\u{7f}' {
                writer.write_all(&[character as u8])?;
            } else {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use serde_json::{Value, json};

    use super::*;
    use crate::servers::*;

    fn off() -> Servers {
        Servers {
            tailscale: Tailscale { unit: Unit::default(), answer: None },
            jellyfin: Jellyfin { unit: Unit::default(), port: 8096, answer: None },
            sunshine: Sunshine { unit: Unit::default(), web_port: 47990, answer: None },
            qbittorrent: Downloads {
                wanted: false,
                running: false,
                responding: false,
                answer: None,
                detail: StackDetail::default(),
            },
        }
    }

    fn on() -> Servers {
        let running = Unit { wanted: true, running: true };
        Servers {
            tailscale: Tailscale {
                unit: running,
                answer: Some(TailscaleAnswer {
                    backend: json!("Running"),
                    name: "desktop.tail1234.ts.net".into(),
                    address: json!("100.64.0.1"),
                    peers: 4,
                    online: 2,
                }),
            },
            jellyfin: Jellyfin {
                unit: running,
                port: 8096,
                answer: Some(JellyfinAnswer {
                    responding: true,
                    info: Some(JellyfinInfo { version: json!("10.11.5"), server: json!("Café"), clients: 1 }),
                }),
            },
            sunshine: Sunshine {
                unit: running,
                web_port: 47990,
                answer: Some(SunshineAnswer { responding: true, streaming: false }),
            },
            qbittorrent: Downloads {
                wanted: true,
                running: true,
                responding: true,
                answer: Some(StackAnswer {
                    vpn: json!("running"),
                    address: json!("185.107.56.1"),
                    country: json!("Netherlands"),
                    port: json!(51820),
                    qbittorrent: true,
                    connection: json!("connected"),
                    downloading: 2,
                    apps: Apps { sonarr: true, radarr: true, prowlarr: false },
                }),
                detail: StackDetail::default(),
            },
        }
    }

    /// These lines are what servers.py printed for the same answers: its keys,
    /// in its order, with json.dumps' spacing.
    #[test]
    fn the_line_has_servers_pys_keys_in_its_order() {
        assert_eq!(
            line(&off()),
            r#"{"tailscale": {"wanted": false, "running": false}, "jellyfin": {"wanted": false, "running": false, "port": 8096}, "sunshine": {"wanted": false, "running": false, "webPort": 47990}, "qbittorrent": {"wanted": false, "running": false, "responding": false}}"#
        );
        assert_eq!(
            line(&on()),
            concat!(
                r#"{"tailscale": {"wanted": true, "running": true, "backend": "Running", "name": "desktop.tail1234.ts.net", "address": "100.64.0.1", "peers": 4, "online": 2}, "#,
                r#""jellyfin": {"wanted": true, "running": true, "port": 8096, "responding": true, "version": "10.11.5", "server": "Caf\u00e9", "clients": 1}, "#,
                r#""sunshine": {"wanted": true, "running": true, "webPort": 47990, "responding": true, "streaming": false}, "#,
                r#""qbittorrent": {"wanted": true, "running": true, "responding": true, "vpn": "running", "address": "185.107.56.1", "country": "Netherlands", "port": 51820, "qbittorrent": true, "connection": "connected", "downloading": 2, "apps": {"sonarr": true, "radarr": true, "prowlarr": false}}}"#,
            )
        );
    }

    #[test]
    fn a_server_that_runs_but_does_not_answer_says_only_that() {
        let mut servers = off();
        servers.jellyfin.unit = Unit { wanted: true, running: true };
        servers.jellyfin.answer = Some(JellyfinAnswer { responding: false, info: None });
        servers.sunshine.unit = Unit { wanted: true, running: false };
        let line = line(&servers);
        assert!(line.contains(r#""jellyfin": {"wanted": true, "running": true, "port": 8096, "responding": false}"#));
        assert!(line.contains(r#""sunshine": {"wanted": true, "running": false, "webPort": 47990}"#));
    }

    #[test]
    fn characters_past_ascii_are_escaped_as_python_does() {
        assert_eq!(
            python_json(&json!(["é", "😀", "a\"b\\c\n\u{1}", "\u{7f}"])),
            r#"["\u00e9", "\ud83d\ude00", "a\"b\\c\n\u0001", "\u007f"]"#
        );
    }

    /// The dotfiles' servers.py itself, beside this repository or in the home
    /// folder, with systemctl answering that nothing runs here: both lines must
    /// be the same.
    #[test]
    #[ignore = "runs the dotfiles' servers.py, which needs python3 and the linux-dotfiles repository"]
    fn the_line_is_the_one_servers_py_prints_when_nothing_runs() {
        let beside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../linux-dotfiles");
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("linux-dotfiles");
        let script = "home/.local/share/noctalia/plugins/bar-extras/servers.py";
        let script = [beside, home].into_iter().map(|repo| repo.join(script)).find(|path| path.exists());
        let script = script.expect("no linux-dotfiles repository beside this one or in the home folder");
        let folder = tempfile::tempdir().unwrap();
        crate::testing::script(folder.path(), "systemctl", "exit 0");
        let path = format!("{}:{}", folder.path().display(), std::env::var("PATH").unwrap_or_default());
        // Nothing may answer on Gluetun's port for the stack to be off.
        if std::net::TcpStream::connect("127.0.0.1:8000").is_ok() {
            panic!("something answers on port 8000 here, so the stack would not be off");
        }
        let printed = Command::new("python3").arg(script).env("PATH", path).output().unwrap();
        let printed = String::from_utf8(printed.stdout).unwrap();
        assert_eq!(printed, format!("{}\n", line(&off())));
        let _: Value = serde_json::from_str(&printed).unwrap();
    }
}

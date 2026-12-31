//! `rServers --status`: the line the dotfiles' `servers.py` printed, byte for
//! byte, so the bar's `status.luau` can run rServers in its place and
//! `server.luau` draws the same icons. Python's `json.dumps` puts a space after
//! each `,` and `:` and writes every character outside ASCII as `\uXXXX`;
//! serde_json does neither, so this formatter does.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::ser::{Formatter, Serializer};

use servers::Servers;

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
    use serde_json::json;

    use super::*;
    use servers::*;

    fn off() -> Servers {
        Servers {
            tailscale: Tailscale { unit: Unit::default(), answer: None },
            jellyfin: Jellyfin { unit: Unit::default(), port: 8096, answer: None },
            moonshine: Moonshine { unit: Unit::default(), web_port: 47990, answer: None },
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
            moonshine: Moonshine {
                unit: running,
                web_port: 47990,
                answer: Some(MoonshineAnswer { responding: true, streaming: false }),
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
            r#"{"tailscale": {"wanted": false, "running": false}, "jellyfin": {"wanted": false, "running": false, "port": 8096}, "moonshine": {"wanted": false, "running": false, "webPort": 47990}, "qbittorrent": {"wanted": false, "running": false, "responding": false}}"#
        );
        assert_eq!(
            line(&on()),
            concat!(
                r#"{"tailscale": {"wanted": true, "running": true, "backend": "Running", "name": "desktop.tail1234.ts.net", "address": "100.64.0.1", "peers": 4, "online": 2}, "#,
                r#""jellyfin": {"wanted": true, "running": true, "port": 8096, "responding": true, "version": "10.11.5", "server": "Caf\u00e9", "clients": 1}, "#,
                r#""moonshine": {"wanted": true, "running": true, "webPort": 47990, "responding": true, "streaming": false}, "#,
                r#""qbittorrent": {"wanted": true, "running": true, "responding": true, "vpn": "running", "address": "185.107.56.1", "country": "Netherlands", "port": 51820, "qbittorrent": true, "connection": "connected", "downloading": 2, "apps": {"sonarr": true, "radarr": true, "prowlarr": false}}}"#,
            )
        );
    }

    #[test]
    fn a_server_that_runs_but_does_not_answer_says_only_that() {
        let mut servers = off();
        servers.jellyfin.unit = Unit { wanted: true, running: true };
        servers.jellyfin.answer = Some(JellyfinAnswer { responding: false, info: None });
        servers.moonshine.unit = Unit { wanted: true, running: false };
        let line = line(&servers);
        assert!(line.contains(r#""jellyfin": {"wanted": true, "running": true, "port": 8096, "responding": false}"#));
        assert!(line.contains(r#""moonshine": {"wanted": true, "running": false, "webPort": 47990}"#));
    }

    #[test]
    fn characters_past_ascii_are_escaped_as_python_does() {
        assert_eq!(
            python_json(&json!(["é", "😀", "a\"b\\c\n\u{1}", "\u{7f}"])),
            r#"["\u00e9", "\ud83d\ude00", "a\"b\\c\n\u0001", "\u007f"]"#
        );
    }
}

//! Music and video, paused while someone talks: every player that is playing
//! (MPRIS, the interface behind the media keys), through systemd's `busctl`.
//! Only the ones paused here play on afterwards, and only if they are still
//! paused then.
//!
//! It happens on a thread of its own, so a slow player never delays a
//! recording, and in order, so a release always finds what its press paused.

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Not a player but playerctl's stand-in for the last one used, which would
/// then be asked twice.
const STAND_IN: &str = "org.mpris.MediaPlayer2.playerctld";

/// The players, apart for the tests.
pub trait Bus {
    fn names(&mut self) -> Vec<String>;
    /// `Playing`, `Paused` or `Stopped`.
    fn status(&mut self, player: &str) -> Option<String>;
    /// `Pause` or `Play`.
    fn tell(&mut self, player: &str, method: &str) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Pause,
    Resume,
}

/// Its thread ends with it, once every order given is carried out.
pub struct Players {
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Players {
    pub fn new(bus: impl Bus + Send + 'static) -> Self {
        let (orders, queue) = mpsc::channel();
        Players { orders: Some(orders), thread: Some(thread::spawn(move || obey(bus, &queue))) }
    }

    pub fn pause(&self) {
        self.order(Order::Pause);
    }

    pub fn resume(&self) {
        self.order(Order::Resume);
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }
}

impl Drop for Players {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn obey(mut bus: impl Bus, queue: &Receiver<Order>) {
    let mut paused: Vec<String> = Vec::new();
    for order in queue {
        match order {
            Order::Pause => {
                for player in bus.names() {
                    if bus.status(&player).as_deref() == Some("Playing") && bus.tell(&player, "Pause") {
                        paused.push(player);
                    }
                }
            }
            Order::Resume => {
                for player in paused.drain(..) {
                    if bus.status(&player).as_deref() == Some("Paused") {
                        bus.tell(&player, "Play");
                    }
                }
            }
        }
    }
}

/// The real players, on the session's bus.
pub struct Session;

impl Bus for Session {
    fn names(&mut self) -> Vec<String> {
        busctl(&["call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames"])
            .map(|answer| players(&answer))
            .unwrap_or_default()
    }

    fn status(&mut self, player: &str) -> Option<String> {
        let answer = busctl(&[
            "get-property",
            player,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
            "PlaybackStatus",
        ])?;
        strings(&answer).next().map(str::to_owned)
    }

    fn tell(&mut self, player: &str, method: &str) -> bool {
        busctl(&["call", player, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player", method]).is_some()
    }
}

fn busctl(arguments: &[&str]) -> Option<String> {
    let output = Command::new("busctl")
        .args(["--user", "--timeout=1"])
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The quoted strings in an answer such as `as 2 "one" "two"`.
fn strings(answer: &str) -> impl Iterator<Item = &str> {
    answer.split('"').skip(1).step_by(2)
}

fn players(answer: &str) -> Vec<String> {
    strings(answer).filter(|name| name.starts_with(PREFIX) && *name != STAND_IN).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Players by name, with their status, and what they were told.
    #[derive(Clone, Default)]
    struct Fake {
        players: Arc<Mutex<BTreeMap<String, String>>>,
        told: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn with(players: &[(&str, &str)]) -> Self {
            let fake = Fake::default();
            for (name, status) in players {
                fake.set(name, status);
            }
            fake
        }

        fn set(&self, name: &str, status: &str) {
            self.players.lock().unwrap().insert(name.to_owned(), status.to_owned());
        }

        fn told(&self) -> Vec<String> {
            self.told.lock().unwrap().clone()
        }
    }

    impl Bus for Fake {
        fn names(&mut self) -> Vec<String> {
            self.players.lock().unwrap().keys().cloned().collect()
        }

        fn status(&mut self, player: &str) -> Option<String> {
            self.players.lock().unwrap().get(player).cloned()
        }

        fn tell(&mut self, player: &str, method: &str) -> bool {
            self.told.lock().unwrap().push(format!("{player} {method}"));
            // One that refuses, as a live stream may
            if player == "stream" {
                return false;
            }
            self.set(player, if method == "Pause" { "Paused" } else { "Playing" });
            true
        }
    }

    #[test]
    fn only_what_was_playing_is_paused_and_plays_on() {
        let fake = Fake::with(&[("music", "Playing"), ("video", "Paused"), ("tab", "Stopped"), ("stream", "Playing")]);
        let players = Players::new(fake.clone());
        players.pause();
        players.resume();
        // A release with nothing paused, and the next press
        players.resume();
        drop(players);
        assert_eq!(fake.told(), ["music Pause", "stream Pause", "music Play"]);
    }

    #[test]
    fn a_player_stopped_or_closed_meanwhile_is_left_alone() {
        let fake = Fake::with(&[("closed", "Playing"), ("stopped", "Playing")]);
        let (orders, queue) = mpsc::channel();
        orders.send(Order::Pause).unwrap();
        let thread = {
            let fake = fake.clone();
            thread::spawn(move || obey(fake, &queue))
        };
        while fake.told().len() < 2 {
            thread::yield_now();
        }
        fake.players.lock().unwrap().remove("closed");
        fake.set("stopped", "Stopped");
        orders.send(Order::Resume).unwrap();
        drop(orders);
        thread.join().unwrap();
        assert_eq!(fake.told(), ["closed Pause", "stopped Pause"]);
    }

    #[test]
    fn players_are_found_among_the_names_on_the_bus() {
        let answer =
            r#"as 4 "org.freedesktop.DBus" "org.mpris.MediaPlayer2.playerctld" "org.mpris.MediaPlayer2.cliamp" ":1.5""#;
        assert_eq!(players(answer), ["org.mpris.MediaPlayer2.cliamp"]);
        assert_eq!(strings("s \"Playing\"\n").next(), Some("Playing"));
        assert_eq!(players(""), Vec::<String>::new());
    }
}

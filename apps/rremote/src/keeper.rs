//! What the phone writes in the vault: expenses, savings and habits. None of it
//! is written here. The vault's own scripts (`.claude/scripts`) hold the rules
//! for these notes and every sum in them, and Claude Code logs through the same
//! ones, so rRemote only runs them. The page names a change from `Change` and
//! its values; each value is checked to be what it says and becomes one
//! argument of a script, never part of a command.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::NaiveDate;
use projects::git::within;
use serde::Deserialize;
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(10);
const MONEY: &str = "expenses.py";
const HABITS: &str = "habits.py";
/// Letters of a note or a name.
const LONGEST: usize = 200;
/// Changes remembered, to know one that is sent again.
const REMEMBERED: usize = 100;

/// A change and the page's own number for it. A phone whose answer got lost
/// sends the same again, and money must not be counted twice for that.
#[derive(Debug, Deserialize)]
pub struct Asked {
    id: String,
    #[serde(flatten)]
    change: Change,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    Expense {
        day: NaiveDate,
        amount: String,
        currency: Currency,
        category: String,
        note: String,
    },
    /// `line` as the month's note has it.
    RemoveExpense {
        day: NaiveDate,
        line: String,
    },
    Savings {
        day: NaiveDate,
        who: Who,
        kind: Kind,
        amount: String,
        currency: Currency,
        note: String,
    },
    /// `times` a week; none is daily.
    NewHabit {
        name: String,
        quit: bool,
        times: Option<u8>,
    },
    Mark {
        name: String,
        day: NaiveDate,
        on: bool,
    },
    HabitStatus {
        name: String,
        status: Status,
    },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    Iqd,
    Usd,
}

/// Whose savings, by the names the vault's table has.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum Who {
    #[serde(rename = "HHK")]
    Hhk,
    Ayat,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Counted,
    Added,
    Taken,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Paused,
    Dropped,
}

pub struct Keeper {
    python: PathBuf,
    scripts: PathBuf,
    /// The changes made, newest last. Held through each, so that two never
    /// write one note at once.
    made: Mutex<VecDeque<String>>,
}

impl Keeper {
    pub fn new(python: PathBuf, vault: &Path) -> Self {
        Self { python, scripts: vault.join(".claude/scripts"), made: Mutex::default() }
    }

    /// A month of expenses, this one when none is named, and the savings.
    pub fn money(&self, month: &str) -> Result<Value, String> {
        match month {
            "" => self.read(MONEY, &["json"]),
            month => self.read(MONEY, &["json", word(month)?]),
        }
    }

    pub fn habits(&self) -> Result<Value, String> {
        self.read(HABITS, &["json"])
    }

    /// What is wrong with the values themselves is a 400, and what the script
    /// refuses a 422: its own words say what to do about it.
    pub fn make(&self, Asked { id, change }: Asked) -> Result<(), (u16, String)> {
        let (script, arguments) = change.arguments().map_err(|problem| (400, problem))?;
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if made.contains(&id) {
            return Ok(());
        }
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        self.run(script, &arguments).map_err(|problem| (422, problem))?;
        if made.len() == REMEMBERED {
            made.pop_front();
        }
        made.push_back(id);
        Ok(())
    }

    fn read(&self, script: &str, arguments: &[&str]) -> Result<Value, String> {
        // Not while a note is half written.
        let _made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let printed = self.run(script, arguments)?;
        serde_json::from_str(&printed).map_err(|error| format!("{script} did not answer as it should: {error}"))
    }

    fn run(&self, script: &str, arguments: &[&str]) -> Result<String, String> {
        let path = self.scripts.join(script);
        if !path.is_file() {
            return Err(format!("The vault has no {script} in .claude/scripts."));
        }
        let mut command = Command::new(&self.python);
        command.arg(path).args(arguments).env("PYTHONIOENCODING", "utf-8");
        let finished = within(command, TIMEOUT)?.ok_or_else(|| format!("{script} did not answer."))?;
        if finished.status.success() {
            return Ok(finished.printed);
        }
        // A script that broke ends with what broke; one that refuses says only that.
        let said = finished.said.trim();
        let broke = said.starts_with("Traceback").then(|| said.lines().last()).flatten();
        Err(broke.map_or(said.to_owned(), |line| format!("{script}: {line}")))
    }
}

impl Change {
    /// The script, and what it is given.
    fn arguments(self) -> Result<(&'static str, Vec<String>), String> {
        let text = |text: &str| text.to_owned();
        Ok(match self {
            Change::Expense { day, amount, currency, category, note } => {
                let (amount, usd) = match currency {
                    Currency::Usd => (number(&amount)?, "USD "),
                    Currency::Iqd => (dinars(number(&amount)?, SHORT_EXPENSE), ""),
                };
                let line = format!("{amount} {usd}{} {}", word(&category)?, plain(&note)?);
                (MONEY, vec![text("add"), day.to_string(), text(line.trim_end())])
            }
            Change::RemoveExpense { day, line } => (MONEY, vec![text("remove"), day.to_string(), plain(&line)?]),
            Change::Savings { day, who, kind, amount, currency, note } => {
                let sign = match kind {
                    Kind::Counted => "",
                    Kind::Added => "+",
                    Kind::Taken => "-",
                };
                // Counted, it may well be nothing.
                let amount = match (kind, amount.trim()) {
                    (Kind::Counted, "0") => "0".to_owned(),
                    (_, amount) => number(amount)?,
                };
                let amount = match currency {
                    Currency::Usd => format!("{sign}{amount} USD"),
                    Currency::Iqd => format!("{sign}{} IQD", dinars(amount, SHORT_SAVINGS)),
                };
                let mut all = vec![text("savings"), day.to_string(), amount, plain(&note)?];
                if who == Who::Ayat {
                    all.push(text("--wife"));
                }
                (MONEY, all)
            }
            Change::NewHabit { name, quit, times } => {
                let mut all = vec![text("new"), named(&name)?];
                if quit {
                    all.push(text("--quit"));
                } else if let Some(times) = times {
                    all.extend([text("--times"), times.to_string()]);
                }
                (HABITS, all)
            }
            Change::Mark { name, day, on } => {
                (HABITS, vec![text(if on { "mark" } else { "unmark" }), named(&name)?, day.to_string()])
            }
            Change::HabitStatus { name, status } => {
                (HABITS, vec![text("status"), named(&name)?, format!("{status:?}").to_lowercase()])
            }
        })
    }
}

/// Dinars are said in thousands: 50 is 50,000. Below these an amount is taken
/// so. Savings are larger, and 20,000 of them is 20 million. `day.js` has the
/// same two, to show what will be saved while it is typed.
const SHORT_EXPENSE: u64 = 1_000;
const SHORT_SAVINGS: u64 = 100_000;

/// `digits` of `number`, as thousands when they are `under` that. The point is
/// moved in the text, as a float would not keep every amount.
fn dinars(digits: String, under: u64) -> String {
    let (whole, part) = digits.split_once('.').unwrap_or((&digits, ""));
    if whole.parse::<u64>().is_ok_and(|whole| whole >= under) {
        return digits;
    }
    let part = format!("{part:0<3}");
    let (thousands, rest) = part.split_at(3);
    let whole = format!("{whole}{thousands}");
    let whole = match whole.trim_start_matches('0') {
        "" => "0",
        whole => whole,
    };
    if rest.is_empty() { whole.to_owned() } else { format!("{whole}.{rest}") }
}

/// An amount over nothing, in digits. A comma or a space only parts thousands,
/// as the comma does in `expenses.py`: dropping any other would log 12,5 as 125.
fn number(text: &str) -> Result<String, String> {
    let text = text.trim().replace(char::is_whitespace, ",");
    let text = text.as_str();
    let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let parted = whole
        .split_once(',')
        .is_none_or(|(first, rest)| first.len() <= 3 && rest.split(',').all(|group| group.len() == 3));
    let (whole, digits) = (whole.replace(',', ""), text.replace(',', ""));
    let over_nothing = digits.contains(|digit: char| ('1'..='9').contains(&digit));
    if text.starts_with(',') || !parted || !all(&whole) || !all(part) || digits.len() > 15 || !over_nothing {
        return Err(format!("“{text}” is not an amount."));
    }
    Ok(digits)
}

/// One word of letters, digits and dashes.
fn word(text: &str) -> Result<&str, String> {
    let fits = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    if text.is_empty() || text.starts_with('-') || text.len() > 20 || !text.bytes().all(fits) {
        return Err("That is not one of the choices.".to_owned());
    }
    Ok(text)
}

/// One line of words, which no script can take for an option.
fn plain(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.chars().count() > LONGEST {
        return Err("That is too long.".to_owned());
    }
    if text.starts_with('-') || text.chars().any(char::is_control) {
        return Err("A note is one line and does not start with a dash.".to_owned());
    }
    Ok(text.to_owned())
}

fn named(name: &str) -> Result<String, String> {
    plain(name).and_then(|name| if name.is_empty() { Err("It needs a name.".to_owned()) } else { Ok(name) })
}

#[cfg(test)]
pub mod tests {
    use std::fs;

    use fake_server::script;
    use serde_json::json;

    use super::*;

    /// One whose scripts only note what they are given, in `asked`.
    pub fn keeper(folder: &Path) -> Keeper {
        let vault = folder.join("vault");
        let keeper = Keeper::new(PathBuf::new(), &vault);
        fs::create_dir_all(&keeper.scripts).unwrap();
        for name in [MONEY, HABITS] {
            fs::write(keeper.scripts.join(name), "").unwrap();
        }
        let log = folder.join("asked");
        let body = format!(
            "name=$(basename \"$1\"); shift\ncase \"$1\" in json) echo '{{\"from\": \"'$name'\"}}'; exit;; esac\n\
             [ \"$1\" = remove ] && {{ echo 'Not removed: it is gone' >&2; exit 1; }}\n\
             printf '%s' \"$name\" >> '{0}'; printf '|%s' \"$@\" >> '{0}'; echo >> '{0}'",
            log.display()
        );
        Keeper { python: script(folder, "python3", &body), ..keeper }
    }

    pub fn asked(folder: &Path) -> Vec<String> {
        fs::read_to_string(folder.join("asked")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn make(keeper: &Keeper, id: &str, mut change: Value) -> Result<(), (u16, String)> {
        change["id"] = id.into();
        keeper.make(serde_json::from_value(change).map_err(|error| (400, error.to_string()))?)
    }

    fn expense(amount: &str, category: &str, note: &str) -> Value {
        json!({"change": "expense", "day": "2027-01-01", "amount": amount, "currency": "IQD", "category": category, "note": note})
    }

    #[test]
    fn a_change_is_given_to_the_vaults_script() {
        let folder = tempfile::tempdir().unwrap();
        let keeper = keeper(folder.path());
        for (at, change) in [
            expense("12,000", "food", " lunch; $(rm) \"x\" "),
            expense("1,234,567.5", "food", ""),
            expense("12 000", "food", ""),
            json!({"change": "expense", "day": "2027-01-01", "amount": "25.5", "currency": "USD", "category": "tech", "note": ""}),
            json!({"change": "savings", "day": "2027-01-01", "who": "Ayat", "kind": "taken", "amount": "500", "currency": "USD", "note": "gold"}),
            json!({"change": "savings", "day": "2027-01-01", "who": "HHK", "kind": "counted", "amount": "500", "currency": "IQD", "note": ""}),
            json!({"change": "new_habit", "name": "Exercise", "quit": false, "times": 3}),
            json!({"change": "new_habit", "name": "Smoking", "quit": true, "times": null}),
            json!({"change": "mark", "name": "Exercise", "day": "2027-01-01", "on": true}),
            json!({"change": "habit_status", "name": "Exercise", "status": "paused"}),
        ]
        .into_iter()
        .enumerate()
        {
            make(&keeper, &at.to_string(), change).unwrap();
        }
        assert_eq!(
            asked(folder.path()),
            [
                "expenses.py|add|2027-01-01|12000 food lunch; $(rm) \"x\"",
                "expenses.py|add|2027-01-01|1234567.5 food",
                "expenses.py|add|2027-01-01|12000 food",
                "expenses.py|add|2027-01-01|25.5 USD tech",
                "expenses.py|savings|2027-01-01|-500 USD|gold|--wife",
                "expenses.py|savings|2027-01-01|500000 IQD|",
                "habits.py|new|Exercise|--times|3",
                "habits.py|new|Smoking|--quit",
                "habits.py|mark|Exercise|2027-01-01",
                "habits.py|status|Exercise|paused",
            ]
        );
    }

    #[test]
    fn a_short_amount_of_dinars_is_in_thousands() {
        let expense = |text: &str| dinars(number(text).unwrap(), SHORT_EXPENSE);
        for (typed, meant) in [
            ("50", "50000"),
            ("50,000", "50000"),
            ("50 000", "50000"),
            ("999", "999000"),
            ("1,000", "1000"),
            ("12.5", "12500"),
            ("0.25", "250"),
            ("1.2345", "1234.5"),
        ] {
            assert_eq!(expense(typed), meant, "{typed}");
        }
        let savings = |text: &str| dinars(number(text).unwrap(), SHORT_SAVINGS);
        for (typed, meant) in [
            ("20 000", "20000000"),
            ("20,000", "20000000"),
            ("20\u{a0}000\u{a0}000", "20000000"),
            ("99,999", "99999000"),
            ("100,000", "100000"),
        ] {
            assert_eq!(savings(typed), meant, "{typed}");
        }
        assert_eq!(dinars("0".to_owned(), SHORT_SAVINGS), "0", "a balance counted as nothing");
    }

    #[test]
    fn a_change_sent_twice_is_made_once() {
        let folder = tempfile::tempdir().unwrap();
        let keeper = keeper(folder.path());
        for id in ["a", "a", "b"] {
            make(&keeper, id, expense("5", "food", "")).unwrap();
        }
        assert_eq!(asked(folder.path()).len(), 2);
    }

    #[test]
    fn values_that_are_not_what_they_say_reach_no_script() {
        let folder = tempfile::tempdir().unwrap();
        let keeper = keeper(folder.path());
        for change in [
            expense("-5", "food", ""),
            expense("0", "food", ""),
            expense("", "food", ""),
            expense("1e9", "food", ""),
            expense("5 USD", "food", ""),
            expense("12,5", "food", ""),
            expense("1234,567", "food", ""),
            expense(",500", "food", ""),
            expense("1,,000", "food", ""),
            expense("1.5,000", "food", ""),
            expense("12 5", "food", ""),
            expense("1  000", "food", ""),
            expense("5", "food\n- 9 food", ""),
            expense("5", "", ""),
            expense("5", "food", "--wife"),
            expense("5", "food", "a\n- 9 food b"),
            expense("5", "food", &"a".repeat(LONGEST + 1)),
            json!({"change": "expense", "day": "soon", "amount": "5", "currency": "IQD", "category": "food", "note": ""}),
            json!({"change": "new_habit", "name": " ", "quit": false, "times": null}),
            json!({"change": "mark", "name": "--quit", "day": "2027-01-01", "on": true}),
            json!({"change": "delete_everything"}),
        ] {
            assert_eq!(make(&keeper, "a", change.clone()).unwrap_err().0, 400, "{change}");
        }
        assert!(keeper.money("--help").is_err());
        assert_eq!(asked(folder.path()), Vec::<String>::new());
    }

    #[test]
    fn what_a_script_refuses_is_said_and_may_be_tried_again() {
        let folder = tempfile::tempdir().unwrap();
        let keeper = keeper(folder.path());
        let gone = json!({"change": "remove_expense", "day": "2027-01-01", "line": "5 food"});
        for _ in 0..2 {
            assert_eq!(make(&keeper, "a", gone.clone()), Err((422, "Not removed: it is gone".to_owned())));
        }
        assert_eq!(keeper.habits(), Ok(json!({"from": "habits.py"})));
        let none = Keeper::new("python3".into(), folder.path());
        assert!(none.habits().unwrap_err().contains("habits.py"));
    }
}

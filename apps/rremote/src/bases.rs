//! Obsidian's Bases: the tables and cards a `.base` file, or a `base` block in
//! a note, makes of the notes' properties. The vault's dashboards are made of
//! them, and reading the files themselves keeps one definition for Obsidian and
//! the phone. Only what such files commonly use is understood; a formula with
//! something else says so where its value would stand, and a filter with it
//! shows that in place of the view, never a wrong list. Pure: who asks brings
//! the notes and the day.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use library::frontmatter::Read;
use serde::Deserialize;

use crate::markdown::{self, Element, Find, Node};

/// A note as a Base sees it.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub properties: &'a [(String, Read)],
}

/// What the notes are looked at from.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub files: &'a [File<'a>],
    /// The note the Base stands in, `this` in its formulas.
    pub this: Option<File<'a>>,
    pub today: NaiveDate,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Base {
    filters: Option<Filter>,
    formulas: BTreeMap<String, String>,
    properties: BTreeMap<String, Shown>,
    views: Vec<View>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Shown {
    display_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct View {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    filters: Option<Filter>,
    group_by: Option<Sort>,
    group_order: Vec<String>,
    order: Vec<String>,
    sort: Vec<Sort>,
    limit: Option<usize>,
    image: Option<String>,
    summaries: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Filter {
    One(String),
    Of(Several),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Several {
    and: Option<Vec<Filter>>,
    or: Option<Vec<Filter>>,
    not: Option<Vec<Filter>>,
}

#[derive(Debug, Deserialize)]
struct Sort {
    property: String,
    #[serde(default)]
    direction: String,
}

impl Base {
    pub fn read(text: &str) -> Result<Self, String> {
        serde_saphyr::from_str(text).map_err(|error| error.to_string())
    }

    pub fn views(&self) -> Vec<String> {
        self.views.iter().map(|view| view.name.clone()).collect()
    }

    /// The view called `name`, or the first, as the pieces of a note.
    pub fn show(&self, name: Option<&str>, around: Around, find: Find) -> Vec<Node> {
        let view = match name {
            Some(name) => self.views.iter().find(|view| view.name.eq_ignore_ascii_case(name.trim())),
            None => self.views.first(),
        };
        let Some(view) = view else { return says("This Base has no such view.") };
        match self.rows(view, around) {
            Ok(rows) if rows.is_empty() => says("Nothing yet."),
            Ok(rows) => self.draw(view, &rows, around, find),
            Err(problem) => says(format!("This can only be seen in Obsidian: {problem}.")),
        }
    }

    fn rows<'a>(&'a self, view: &View, around: Around<'a>) -> Result<Vec<File<'a>>, String> {
        let mut rows = Vec::new();
        for file in around.files {
            let scope = Scope { base: self, file: *file, around, depth: 0 };
            let fits = |filter: &Option<Filter>| filter.as_ref().map_or(Ok(true), |filter| filter.fits(&scope));
            if fits(&self.filters)? && fits(&view.filters)? {
                rows.push(*file);
            }
        }
        // The last sort first, as each keeps the order before it among equals.
        for sort in view.sort.iter().rev() {
            let mut keyed = rows
                .into_iter()
                .map(|file| Ok((self.value(&sort.property, file, around)?, file)))
                .collect::<Result<Vec<_>, String>>()?;
            keyed.sort_by(|(a, _), (b, _)| in_order(a, b, sort.is_down()));
            rows = keyed.into_iter().map(|(_, file)| file).collect();
        }
        rows.truncate(view.limit.unwrap_or(usize::MAX));
        Ok(rows)
    }

    /// A column's value: `file.name`, `formula.total`, `note.score` or `score`.
    fn value<'a>(&'a self, column: &str, file: File<'a>, around: Around<'a>) -> Result<Value<'a>, String> {
        let scope = Scope { base: self, file, around, depth: 0 };
        match column.split_once('.') {
            Some(("file", member)) => scope.of_file(file, member),
            Some(("formula", name)) => scope.formula(name),
            Some(("note", name)) => Ok(property(file, name)),
            _ => Ok(property(file, column)),
        }
    }

    fn title(&self, column: &str) -> String {
        let bare = column.strip_prefix("note.").unwrap_or(column);
        let named = [column.to_owned(), format!("note.{bare}"), bare.to_owned()];
        if let Some(name) = named.iter().find_map(|name| self.properties.get(name)?.display_name.clone()) {
            return name;
        }
        let words = column.rsplit('.').next().unwrap_or(column).replace('_', " ");
        let mut letters = words.chars();
        letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
    }

    fn draw(&self, view: &View, rows: &[File], around: Around, find: Find) -> Vec<Node> {
        let groups = match &view.group_by {
            Some(by) => self.groups(view, by, rows, around),
            None => vec![(None, rows.to_vec())],
        };
        let mut drawn: Vec<Node> = Vec::new();
        for (name, rows) in groups {
            let count = format!("{} {}", rows.len(), if rows.len() == 1 { "note" } else { "notes" });
            drawn.extend(name.map(|name| Element::of("h4", name).into()));
            drawn.push(Element::of("count", count).into());
            let body = match view.kind.as_str() {
                "cards" => self.cards(view, &rows, around),
                "list" => {
                    let item = |file: &File| Element::with("li", vec![link(file)]).into();
                    Element::with("ul", rows.iter().map(item).collect())
                }
                _ => self.table(view, &rows, around, find),
            };
            drawn.push(body.into());
        }
        drawn
    }

    fn groups<'a>(
        &'a self,
        view: &View,
        by: &Sort,
        rows: &[File<'a>],
        around: Around<'a>,
    ) -> Vec<(Option<String>, Vec<File<'a>>)> {
        let mut groups: Vec<(Value, Vec<File>)> = Vec::new();
        for file in rows {
            let value = self.value(&by.property, *file, around).unwrap_or(Value::Nothing);
            match groups.iter_mut().find(|(seen, _)| seen.same(&value)) {
                Some((_, files)) => files.push(*file),
                None => groups.push((value, vec![*file])),
            }
        }
        let place = |value: &Value| view.group_order.iter().position(|name| *name == value.text());
        groups.sort_by(|(a, _), (b, _)| match (place(a), place(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            (a, b) if a.is_some() != b.is_some() => b.is_some().cmp(&a.is_some()),
            _ => in_order(a, b, by.is_down()),
        });
        let name = |value: &Value| Some(value.shown()).filter(|name| !name.is_empty()).unwrap_or("None".to_owned());
        groups.into_iter().map(|(value, files)| (Some(name(&value)), files)).collect()
    }

    fn table(&self, view: &View, rows: &[File], around: Around, find: Find) -> Element {
        let mut columns: Vec<Vec<Result<Value, String>>> = view
            .order
            .iter()
            .map(|column| rows.iter().map(|file| self.value(column, *file, around)).collect())
            .collect();
        // A column with nothing in any row only makes a phone scroll further.
        let filled: Vec<usize> = (0..columns.len())
            .filter(|at| {
                is_name(&view.order[*at])
                    || columns[*at].iter().any(|value| !matches!(value, Ok(value) if value.is_empty()))
            })
            .collect();
        let side = |at: usize| {
            let numbers = |value: &Result<Value, String>| matches!(value, Ok(value) if value.is_empty() || matches!(value, Value::Number(_)));
            (!is_name(&view.order[at]) && columns[at].iter().all(numbers)).then_some("right")
        };
        let sides: Vec<Option<&str>> = (0..columns.len()).map(side).collect();
        let cell = |tag, at: usize, children| {
            let cell = Element::with(tag, children);
            Node::from(match sides[at] {
                Some(side) => cell.kind(side),
                None => cell,
            })
        };
        let head = filled.iter().map(|at| cell("th", *at, vec![Node::Text(self.title(&view.order[*at]))])).collect();
        let mut table = vec![Element::with("tr", head).into()];
        for (row, file) in rows.iter().enumerate() {
            let cells = filled.iter().map(|at| {
                let inside = match &columns[*at][row] {
                    _ if is_name(&view.order[*at]) => vec![link(file)],
                    Ok(value) if value.is_empty() => Vec::new(),
                    Ok(value) => markdown::read_line(&value.shown(), find),
                    Err(problem) => vec![Node::Text(format!("? {problem}"))],
                };
                cell("td", *at, inside)
            });
            table.push(Element::with("tr", cells.collect()).into());
        }
        let sums: Vec<Option<String>> = (view.order.iter().zip(&mut columns))
            .map(|(column, values)| {
                let bare = column.strip_prefix("note.").unwrap_or(column);
                let how = view.summaries.get(column).or_else(|| view.summaries.get(bare))?;
                summary(how, values.drain(..).filter_map(Result::ok).filter(|value| !value.is_empty()).collect())
            })
            .collect();
        if sums.iter().any(Option::is_some) {
            let sum = |at: &usize| cell("th", *at, sums[*at].clone().map(Node::Text).into_iter().collect());
            table.push(Element::with("tr", filled.iter().map(sum).collect()).into());
        }
        Element::with("table", table)
    }

    fn cards(&self, view: &View, rows: &[File], around: Around) -> Element {
        let card = |file: &File| {
            let about: Vec<String> = (view.order.iter().filter(|column| !is_name(column)))
                .filter_map(|column| match self.value(column, *file, around) {
                    Ok(value) if value.is_empty() => None,
                    Ok(value @ Value::Number(_)) => Some(format!("{} {}", self.title(column), value.shown())),
                    Ok(value) => Some(value.shown()),
                    Err(problem) => Some(format!("? {problem}")),
                })
                .collect();
            let image = view.image.as_deref().and_then(|image| self.value(image, *file, around).ok());
            let card = Element::with("card", vec![Node::Text(file.name.to_owned()), Node::Text(about.join(" · "))]);
            let card = card.to(file.path);
            Node::from(if image.is_some_and(|image| !image.is_empty()) { card.kind("cover") } else { card })
        };
        Element::with("cards", rows.iter().map(card).collect())
    }
}

fn is_name(column: &str) -> bool {
    matches!(column, "file.name" | "file.basename")
}

fn link(file: &File) -> Node {
    Element::of("a", file.name).to(file.path).into()
}

pub fn says(what: impl Into<String>) -> Vec<Node> {
    vec![Element::of("count", what).into()]
}

fn summary(how: &str, values: Vec<Value>) -> Option<String> {
    let numbers: Vec<f64> = values.iter().filter_map(Value::number).collect();
    let sum: f64 = numbers.iter().sum();
    let most = |order: Ordering| {
        let best = values.iter().reduce(|a, b| if in_order(a, b, false) == order { a } else { b })?;
        Some(best.shown())
    };
    match how {
        "Sum" => Some(Value::Number(sum).shown()),
        "Average" if !numbers.is_empty() => {
            Some(Value::Number((sum / numbers.len() as f64 * 100.0).round() / 100.0).shown())
        }
        "Min" | "Earliest" => most(Ordering::Less),
        "Max" | "Latest" => most(Ordering::Greater),
        "Filled" => Some(values.len().to_string()),
        "Unique" => {
            let mut texts: Vec<String> = values.iter().map(Value::text).collect();
            texts.sort();
            texts.dedup();
            Some(texts.len().to_string())
        }
        _ => None,
    }
}

impl Sort {
    fn is_down(&self) -> bool {
        self.direction.eq_ignore_ascii_case("desc")
    }
}

impl Filter {
    fn fits(&self, scope: &Scope) -> Result<bool, String> {
        match self {
            Filter::One(text) => Ok(scope.value(&parse(text)?)?.is_true()),
            Filter::Of(Several { and, or, not }) => {
                let count = |some: &Option<Vec<Filter>>| -> Result<(usize, usize), String> {
                    let some = some.as_deref().unwrap_or_default();
                    let fit = some.iter().map(|one| one.fits(scope)).collect::<Result<Vec<_>, _>>()?;
                    Ok((fit.iter().filter(|fits| **fits).count(), some.len()))
                };
                let ((all, of), (any, among), (none, _)) = (count(and)?, count(or)?, count(not)?);
                Ok(all == of && (any > 0 || among == 0) && none == 0)
            }
        }
    }
}

// The values, and what formulas do with them.

#[derive(Debug, Clone)]
enum Value<'a> {
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
    Date(NaiveDate),
    List(Vec<Value<'a>>),
    File(File<'a>),
    /// `note`, whose members are properties, and `formula`, whose are formulas.
    Note,
    Formulas,
    Regex(String, bool),
}

impl Value<'_> {
    fn is_empty(&self) -> bool {
        match self {
            Value::Nothing => true,
            Value::Text(text) => text.is_empty(),
            Value::List(items) => items.is_empty(),
            _ => false,
        }
    }

    fn is_true(&self) -> bool {
        match self {
            Value::Bool(is) => *is,
            Value::Number(number) => *number != 0.0,
            _ => !self.is_empty(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Value::Number(number) => Some(*number),
            Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    fn date(&self) -> Option<NaiveDate> {
        match self {
            Value::Date(date) => Some(*date),
            Value::Text(text) => NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok(),
            _ => None,
        }
    }

    /// As a formula's `toString` has it.
    fn text(&self) -> String {
        match self {
            Value::Nothing | Value::Note | Value::Formulas | Value::Regex(..) => String::new(),
            Value::Bool(is) => is.to_string(),
            Value::Number(number) => number.to_string(),
            Value::Text(text) => text.clone(),
            Value::Date(date) => date.to_string(),
            Value::List(items) => items.iter().map(Value::text).collect::<Vec<_>>().join(", "),
            Value::File(file) => file.name.to_owned(),
        }
    }

    /// As it stands in a table: long numbers in threes, years as they are.
    fn shown(&self) -> String {
        let text = self.text();
        match self {
            Value::Number(number) if number.abs() >= 10_000.0 => {
                let (whole, rest) =
                    text.split_once('.').map_or((text.as_str(), None), |(whole, rest)| (whole, Some(rest)));
                let mut grouped = String::new();
                for (at, digit) in whole.char_indices() {
                    if at > 0 && (whole.len() - at) % 3 == 0 && !grouped.ends_with('-') {
                        grouped.push(',');
                    }
                    grouped.push(digit);
                }
                rest.map_or(grouped.clone(), |rest| format!("{grouped}.{rest}"))
            }
            _ => text,
        }
    }

    fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)),
            (Value::Nothing, other) | (other, Value::Nothing) => matches!(other, Value::Nothing),
            _ => self.text() == other.text(),
        }
    }

    fn compared(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
            _ => self.text().to_lowercase().cmp(&other.text().to_lowercase()),
        }
    }
}

/// Values in a sort's order; those with nothing come last either way.
fn in_order(a: &Value, b: &Value, down: bool) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (false, false) if down => b.compared(a),
        (false, false) => a.compared(b),
        (a, b) => a.cmp(&b),
    }
}

fn property<'a>(file: File<'a>, name: &str) -> Value<'a> {
    let one = |text: &String| match text.as_str() {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        text => text
            .parse()
            .ok()
            .filter(|number: &f64| number.is_finite())
            .map_or(Value::Text(text.to_owned()), Value::Number),
    };
    match file.properties.iter().find(|(key, _)| key == name) {
        Some((_, Read::One(text))) => one(text),
        Some((_, Read::Many(items))) => Value::List(items.iter().map(one).collect()),
        None => Value::Nothing,
    }
}

struct Scope<'a> {
    base: &'a Base,
    file: File<'a>,
    around: Around<'a>,
    /// How many formulas deep this is: one may not go round in circles.
    depth: usize,
}

impl<'a> Scope<'a> {
    fn formula(&self, name: &str) -> Result<Value<'a>, String> {
        let text = self.base.formulas.get(name).ok_or_else(|| format!("there is no formula {name}"))?;
        if self.depth > 8 {
            return Err(format!("the formula {name} uses itself"));
        }
        Scope { depth: self.depth + 1, ..*self }.value(&parse(text)?)
    }

    fn of_file(&self, file: File<'a>, member: &str) -> Result<Value<'a>, String> {
        let text = |text: &str| Ok(Value::Text(text.to_owned()));
        let (folder, last) = file.path.rsplit_once('/').unwrap_or(("", file.path));
        match member {
            "name" | "basename" => text(file.name),
            "path" => text(file.path),
            "folder" => text(folder),
            "ext" => text(last.rsplit_once('.').map_or("", |(_, ext)| ext)),
            "file" => Ok(Value::File(file)),
            _ => Err(format!("file.{member}")),
        }
    }

    fn value(&self, expression: &Expression) -> Result<Value<'a>, String> {
        Ok(match expression {
            Expression::Number(number) => Value::Number(*number),
            Expression::Text(text) => Value::Text(text.clone()),
            Expression::Regex(pattern, all) => Value::Regex(pattern.clone(), *all),
            Expression::List(items) => {
                Value::List(items.iter().map(|item| self.value(item)).collect::<Result<_, _>>()?)
            }
            Expression::Name(name) => match name.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "null" => Value::Nothing,
                "file" => Value::File(self.file),
                "note" => Value::Note,
                "formula" => Value::Formulas,
                "this" => self.around.this.map_or(Value::Nothing, Value::File),
                name => property(self.file, name),
            },
            Expression::Member(of, member) => {
                let is_this = matches!(&**of, Expression::Name(name) if name == "this");
                match self.value(of)? {
                    Value::Note => property(self.file, member),
                    Value::Formulas => self.formula(member)?,
                    Value::File(file) if is_this => self.of_file(file, member).unwrap_or(property(file, member)),
                    Value::File(file) => self.of_file(file, member)?,
                    Value::Nothing => Value::Nothing,
                    value => match (member.as_str(), value.date()) {
                        ("length", _) => Value::Number(match &value {
                            Value::List(items) => items.len(),
                            value => value.text().chars().count(),
                        } as f64),
                        ("year", Some(date)) => Value::Number(date.year().into()),
                        ("month", Some(date)) => Value::Number(date.month().into()),
                        ("day", Some(date)) => Value::Number(date.day().into()),
                        _ => return Err(format!(".{member}")),
                    },
                }
            }
            Expression::Call(what, arguments) => match &**what {
                // Only the side that is taken is worked out.
                Expression::Name(name) if name == "if" => {
                    let [test, then, rest @ ..] = arguments.as_slice() else { return Err("if()".to_owned()) };
                    match (self.value(test)?.is_true(), rest.first()) {
                        (true, _) => self.value(then)?,
                        (false, Some(other)) => self.value(other)?,
                        (false, None) => Value::Nothing,
                    }
                }
                Expression::Name(name) => self.function(name, &self.values(arguments)?)?,
                Expression::Member(of, method) => self.method(self.value(of)?, method, &self.values(arguments)?)?,
                _ => return Err("a call of a value".to_owned()),
            },
            Expression::Not(of) => Value::Bool(!self.value(of)?.is_true()),
            Expression::Two(operator, left, right) => {
                let left = self.value(left)?;
                match (*operator, left.is_true()) {
                    ("&&", false) | ("||", true) => return Ok(left),
                    ("&&" | "||", _) => return self.value(right),
                    _ => {}
                }
                let right = self.value(right)?;
                let order = || (!left.is_empty() && !right.is_empty()).then(|| left.compared(&right));
                let numbers = || match (left.number(), right.number()) {
                    (Some(a), Some(b)) => Ok((a, b)),
                    _ => Err(format!("{operator} of what is no number")),
                };
                match *operator {
                    "==" => Value::Bool(left.same(&right)),
                    "!=" => Value::Bool(!left.same(&right)),
                    "<" => Value::Bool(order().is_some_and(Ordering::is_lt)),
                    "<=" => Value::Bool(order().is_some_and(Ordering::is_le)),
                    ">" => Value::Bool(order().is_some_and(Ordering::is_gt)),
                    ">=" => Value::Bool(order().is_some_and(Ordering::is_ge)),
                    "+" => match (&left, &right) {
                        (Value::Number(a), Value::Number(b)) => Value::Number(a + b),
                        _ => Value::Text(left.text() + &right.text()),
                    },
                    "-" => numbers().map(|(a, b)| Value::Number(a - b))?,
                    "*" => numbers().map(|(a, b)| Value::Number(a * b))?,
                    "%" => numbers().map(|(a, b)| Value::Number(a % b))?,
                    _ => match numbers()? {
                        (_, 0.0) => Value::Nothing,
                        (a, b) => Value::Number(a / b),
                    },
                }
            }
        })
    }

    fn values(&self, some: &[Expression]) -> Result<Vec<Value<'a>>, String> {
        some.iter().map(|one| self.value(one)).collect()
    }

    fn function(&self, name: &str, given: &[Value<'a>]) -> Result<Value<'a>, String> {
        let first = given.first().cloned().unwrap_or(Value::Nothing);
        Ok(match name {
            "today" | "now" => Value::Date(self.around.today),
            "date" => first.date().map_or(Value::Nothing, Value::Date),
            "number" => first.number().map_or(Value::Nothing, Value::Number),
            "list" => match first {
                Value::List(items) => Value::List(items),
                Value::Nothing => Value::List(Vec::new()),
                one => Value::List(vec![one]),
            },
            "min" | "max" => {
                let numbers = given.iter().filter_map(Value::number);
                let found = if name == "min" { numbers.reduce(f64::min) } else { numbers.reduce(f64::max) };
                found.map_or(Value::Nothing, Value::Number)
            }
            _ => return Err(format!("{name}()")),
        })
    }

    fn method(&self, of: Value<'a>, name: &str, given: &[Value<'a>]) -> Result<Value<'a>, String> {
        let first = given.first().cloned().unwrap_or(Value::Nothing);
        if let Value::File(file) = &of {
            return Ok(Value::Bool(match name {
                "inFolder" => {
                    let folder = first.text();
                    let inside = file.path.strip_prefix(folder.trim_end_matches('/'));
                    inside.is_some_and(|rest| rest.starts_with('/'))
                }
                "hasProperty" => file.properties.iter().any(|(key, _)| *key == first.text()),
                "hasTag" => {
                    let tags = match property(*file, "tags") {
                        Value::List(items) => items.iter().map(Value::text).collect(),
                        one => vec![one.text()],
                    };
                    let is = |tag: &str, asked: &str| tag == asked || tag.starts_with(&format!("{asked}/"));
                    given.iter().any(|asked| tags.iter().any(|tag| is(tag, asked.text().trim_start_matches('#'))))
                }
                _ => return Err(format!("file.{name}()")),
            }));
        }
        let text = |text: String| Ok(Value::Text(text));
        let place = |at: usize| given.get(at).and_then(Value::number);
        let has = |one: &Value| match &of {
            Value::List(items) => items.iter().any(|item| item.same(one)),
            of => !one.is_empty() && of.text().contains(&one.text()),
        };
        match name {
            "toString" => text(of.text()),
            "isEmpty" => Ok(Value::Bool(of.is_empty())),
            "isTruthy" => Ok(Value::Bool(of.is_true())),
            "contains" => Ok(Value::Bool(has(&first))),
            "containsAny" => Ok(Value::Bool(given.iter().any(has))),
            "containsAll" => Ok(Value::Bool(given.iter().all(has))),
            "startsWith" => Ok(Value::Bool(of.text().starts_with(&first.text()))),
            "endsWith" => Ok(Value::Bool(of.text().ends_with(&first.text()))),
            "lower" => text(of.text().to_lowercase()),
            "upper" => text(of.text().to_uppercase()),
            "trim" => text(of.text().trim().to_owned()),
            "join" => match &of {
                Value::List(items) => text(items.iter().map(Value::text).collect::<Vec<_>>().join(&first.text())),
                _ => Err(".join()".to_owned()),
            },
            "slice" => {
                let cut = |length: usize| {
                    let at = |place: f64| {
                        (if place < 0.0 { length as f64 + place } else { place }).clamp(0.0, length as f64) as usize
                    };
                    let (from, to) = (at(place(0).unwrap_or(0.0)), at(place(1).unwrap_or(length as f64)));
                    (from, to.saturating_sub(from))
                };
                if let Value::List(items) = of {
                    let (from, many) = cut(items.len());
                    return Ok(Value::List(items.into_iter().skip(from).take(many).collect()));
                }
                let letters: Vec<char> = of.text().chars().collect();
                let (from, many) = cut(letters.len());
                text(letters.into_iter().skip(from).take(many).collect())
            }
            "replace" => {
                let (of, with) = (of.text(), given.get(1).map(Value::text).unwrap_or_default());
                match &first {
                    Value::Regex(pattern, all) => {
                        let regex = fancy_regex::Regex::new(pattern).map_err(|_| format!("/{pattern}/"))?;
                        let changed = regex.try_replacen(&of, usize::from(!all), with.as_str());
                        text(changed.map_err(|_| format!("/{pattern}/"))?.into_owned())
                    }
                    first => text(of.replace(&first.text(), &with)),
                }
            }
            "round" | "toFixed" | "abs" | "ceil" | "floor" => {
                let Some(number) = of.number() else { return Ok(Value::Nothing) };
                let places = place(0).unwrap_or(0.0).clamp(0.0, 12.0) as usize;
                let scale = 10f64.powi(places as i32);
                match name {
                    "round" => Ok(Value::Number((number * scale).round() / scale)),
                    "toFixed" => text(format!("{number:.places$}")),
                    "abs" => Ok(Value::Number(number.abs())),
                    "ceil" => Ok(Value::Number(number.ceil())),
                    _ => Ok(Value::Number(number.floor())),
                }
            }
            "format" => match of.date() {
                Some(date) => text(formatted(date, &first.text())),
                None => Ok(Value::Nothing),
            },
            "date" => Ok(of.date().map_or(Value::Nothing, Value::Date)),
            _ => Err(format!(".{name}()")),
        }
    }
}

/// A date in Moment's words: `YYYY-MM`, `D MMM`.
fn formatted(date: NaiveDate, pattern: &str) -> String {
    const WORDS: [(&str, &str); 10] = [
        ("YYYY", "%Y"),
        ("YY", "%y"),
        ("MMMM", "%B"),
        ("MMM", "%b"),
        ("MM", "%m"),
        ("M", "%-m"),
        ("DD", "%d"),
        ("D", "%-d"),
        ("dddd", "%A"),
        ("ddd", "%a"),
    ];
    let (mut out, mut rest) = (String::new(), pattern);
    while let Some(first) = rest.chars().next() {
        if let Some((word, chrono)) = WORDS.iter().find(|(word, _)| rest.starts_with(word)) {
            out += &date.format(chrono).to_string();
            rest = &rest[word.len()..];
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

// Reading a formula.

#[derive(Debug, Clone, PartialEq)]
enum Expression {
    Number(f64),
    Text(String),
    Regex(String, bool),
    List(Vec<Expression>),
    Name(String),
    Member(Box<Expression>, String),
    Call(Box<Expression>, Vec<Expression>),
    Not(Box<Expression>),
    Two(&'static str, Box<Expression>, Box<Expression>),
}

/// The operators, those that bind least first; of each row the longer before
/// the one it starts with.
const OPERATORS: [&[&str]; 6] =
    [&["||"], &["&&"], &["==", "!="], &["<=", ">=", "<", ">"], &["+", "-"], &["*", "/", "%"]];

/// Brackets within brackets: far more than a formula has, and few enough for the stack.
const DEEPEST: usize = 50;

fn parse(text: &str) -> Result<Expression, String> {
    let mut reader = Reader { rest: text, depth: 0 };
    let found = reader.operators(0)?;
    reader.skip();
    if reader.rest.is_empty() { Ok(found) } else { Err(format!("“{}”", reader.rest)) }
}

struct Reader<'a> {
    rest: &'a str,
    depth: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, token: &str) -> bool {
        self.skip();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn operators(&mut self, level: usize) -> Result<Expression, String> {
        let Some(operators) = OPERATORS.get(level) else { return self.single() };
        let mut left = self.operators(level + 1)?;
        while let Some(operator) = operators.iter().find(|operator| self.take(operator)) {
            left = Expression::Two(operator, Box::new(left), Box::new(self.operators(level + 1)?));
        }
        Ok(left)
    }

    fn single(&mut self) -> Result<Expression, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("too many brackets".to_owned());
        }
        let found = self.single_within();
        self.depth -= 1;
        found
    }

    fn single_within(&mut self) -> Result<Expression, String> {
        if self.take("!") {
            return Ok(Expression::Not(Box::new(self.single()?)));
        }
        if self.take("-") {
            return Ok(Expression::Two("-", Box::new(Expression::Number(0.0)), Box::new(self.single()?)));
        }
        let mut found = self.value()?;
        loop {
            if self.take(".") {
                found = Expression::Member(Box::new(found), self.name().ok_or("a dot with no name")?);
            } else if self.take("(") {
                found = Expression::Call(Box::new(found), self.list(")")?);
            } else if self.take("[") {
                let items = self.list("]")?;
                let [Expression::Text(name)] = items.as_slice() else { return Err("[…]".to_owned()) };
                found = Expression::Member(Box::new(found), name.clone());
            } else {
                return Ok(found);
            }
        }
    }

    fn value(&mut self) -> Result<Expression, String> {
        if self.take("(") {
            let found = self.operators(0)?;
            return if self.take(")") { Ok(found) } else { Err("an open bracket".to_owned()) };
        }
        if self.take("[") {
            return Ok(Expression::List(self.list("]")?));
        }
        self.skip();
        match self.rest.chars().next() {
            Some(quote @ ('"' | '\'')) => Ok(Expression::Text(self.until(quote)?)),
            Some('/') => {
                let pattern = self.until('/')?;
                let flags = self.name().unwrap_or_default();
                let pattern = if flags.contains('i') { format!("(?i){pattern}") } else { pattern };
                Ok(Expression::Regex(pattern, flags.contains('g')))
            }
            Some(digit) if digit.is_ascii_digit() => {
                let end = self.rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(self.rest.len());
                let (number, rest) = self.rest.split_at(end);
                self.rest = rest;
                number.parse().map(Expression::Number).map_err(|_| number.to_owned())
            }
            _ => self.name().map(Expression::Name).ok_or_else(|| format!("“{}”", self.rest)),
        }
    }

    fn list(&mut self, end: &str) -> Result<Vec<Expression>, String> {
        let mut items = Vec::new();
        while !self.take(end) {
            if !items.is_empty() && !self.take(",") {
                return Err("an open bracket".to_owned());
            }
            items.push(self.operators(0)?);
        }
        Ok(items)
    }

    fn name(&mut self) -> Option<String> {
        let end = self.rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        (!name.is_empty()).then(|| name.to_owned())
    }

    /// What stands between two `quote`s. A backslash keeps the next letter
    /// from ending it, and is itself kept in a pattern.
    fn until(&mut self, quote: char) -> Result<String, String> {
        let mut text = String::new();
        let mut letters = self.rest.char_indices().skip(1);
        while let Some((at, letter)) = letters.next() {
            if letter == quote {
                self.rest = &self.rest[at + letter.len_utf8()..];
                return Ok(text);
            }
            if letter != '\\' {
                text.push(letter);
                continue;
            }
            let Some((_, next)) = letters.next() else { break };
            match next {
                next if quote == '/' => text.extend(['\\', next]),
                'n' => text.push('\n'),
                next => text.push(next),
            }
        }
        Err("an open quote".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use library::frontmatter;
    use serde_json::json;

    use super::*;

    const DUNE: &str = "type: book\nscore: 9\nfinished: 2027-01-02\npages: 41200\ncover: \"https://example.com/a\"\nmeal:\n  - lunch\n  - dinner\n";
    const LION: &str = "type: anime\nscore: 9.5\nfinished: 2026-10-11\nstatus: done\nmonth: \"2027-01\"\n";

    fn with<T>(run: impl FnOnce(Around) -> T) -> T {
        let read = |text: &str| frontmatter::read(text);
        let notes = [
            ("02 Library/Books/Dune.md", "Dune", read(DUNE)),
            ("02 Library/Anime/Lion.md", "Lion", read(LION)),
            ("01 Personal/Plan.md", "Plan", read("year: 2027\n")),
        ];
        let files: Vec<File> = notes.iter().map(|(path, name, properties)| File { path, name, properties }).collect();
        run(Around { files: &files, this: Some(files[2]), today: NaiveDate::from_ymd_opt(2027, 1, 5).unwrap() })
    }

    /// What a formula gives for the note at `at`.
    fn of(at: usize, formula: &str) -> Result<String, String> {
        with(|around| {
            let base = Base {
                formulas: [("twice".into(), "score * 2".into()), ("round".into(), "formula.round".into())].into(),
                ..Base::default()
            };
            let scope = Scope { base: &base, file: around.files[at], around, depth: 0 };
            scope.value(&parse(formula)?).map(|value| value.text())
        })
    }

    fn show(text: &str, view: Option<&str>) -> String {
        with(|around| {
            let nodes = Base::read(text).unwrap().show(view, around, &|_: &str| None);
            serde_json::to_value(nodes).unwrap().to_string()
        })
    }

    /// Whether `part` is somewhere in `whole`. Compared as values: the order of the keys in the text depends on
    /// whether another app in the same build turns on serde_json's `preserve_order`.
    fn holds(whole: &serde_json::Value, part: &serde_json::Value) -> bool {
        whole == part
            || match whole {
                serde_json::Value::Array(items) => items.iter().any(|item| holds(item, part)),
                serde_json::Value::Object(fields) => fields.values().any(|field| holds(field, part)),
                _ => false,
            }
    }

    #[test]
    fn a_formula_reads_as_obsidian_reads_it() {
        for (formula, value) in [
            ("1 + 2 * 3", "7"),
            ("(1 + 2) * 3 - -1", "10"),
            ("score > 8 && type == \"book\"", "true"),
            ("!missing || nonsense()", "true"),
            ("if(finished, date(finished).year == this.year, false)", "true"),
            ("if(missing, nonsense(), 'no')", "no"),
            ("file.inFolder(\"02 Library\")", "true"),
            ("file.inFolder(\"03 Lib\")", "false"),
            ("file.ext + file.basename.slice(0, 2)", "mdDu"),
            ("list(meal).contains(\"lunch\")", "true"),
            ("list(type).contains(\"boo\")", "false"),
            ("list(missing).length", "0"),
            ("today().format(\"YYYY-MM\")", "2027-01"),
            ("formula.twice", "18"),
            ("note[\"score\"].toFixed(1)", "9.0"),
            ("(1234567).toString().replace(/\\B(?=(\\d{3})+(?!\\d))/g, \",\")", "1,234,567"),
            ("finished < today()", "true"),
            ("missing < 5", "false"),
        ] {
            assert_eq!(of(0, formula).as_deref(), Ok(value), "{formula}");
        }
        assert_eq!(of(1, "month == today().format(\"YYYY-MM\")").as_deref(), Ok("true"));
    }

    #[test]
    fn what_is_not_understood_is_an_error_and_never_a_value() {
        for formula in
            ["nonsense()", "file.size", "score.other()", "formula.none", "formula.round", "1 +", "(1", "'a", "a b", ""]
        {
            assert!(of(0, formula).is_err(), "{formula}");
        }
        assert!(parse(&"(".repeat(100_000)).is_err() && parse(&"!".repeat(100_000)).is_err());
        assert!(show("filters: nonsense()\nviews:\n  - type: table\n", None).contains("only be seen in Obsidian"));
    }

    #[test]
    fn a_table_is_filtered_sorted_and_summed() {
        let base = "filters:\n  and:\n    - file.inFolder(\"02 Library\")\n    - not:\n        - type == \"movie\"\nproperties:\n  note.pages:\n    displayName: Long\nviews:\n  - type: table\n    name: All\n    sort:\n      - property: score\n        direction: DESC\n    order: [file.name, score, pages, missing]\n    summaries:\n      score: Average\n";
        let table = show(base, Some("all"));
        let places =
            ["Lion", "9.5", "Dune", "41,200", "9.25"].map(|text| table.find(&format!("\"{text}\"")).expect(text));
        assert!(places.is_sorted(), "{table}");
        assert!(!table.contains("Missing"), "a column with nothing in it");
        let table: serde_json::Value = serde_json::from_str(&table).unwrap();
        assert!(holds(&table, &json!({"tag": "th", "kind": "right", "children": ["Long"]})), "{table}");
        assert!(show(base, Some("Other")).contains("no such view"));
    }

    #[test]
    fn groups_keep_the_order_they_are_given() {
        let base = "views:\n  - type: kanban\n    groupBy:\n      property: type\n    groupOrder: [book, anime]\n    filters: type\n    order: [file.name]\n";
        let board = show(base, None);
        assert!(board.find("\"book\"").unwrap() < board.find("\"anime\"").unwrap(), "{board}");
    }

    #[test]
    fn cards_name_the_note_and_say_which_have_a_cover() {
        let cards = show(
            "views:\n  - type: cards\n    filters: type == \"book\"\n    image: note.cover\n    order: [file.name, type, score]\n",
            None,
        );
        let cards: serde_json::Value = serde_json::from_str(&cards).unwrap();
        let dune = json!({"tag": "card", "kind": "cover", "note": "02 Library/Books/Dune.md", "children": ["Dune", "book · Score 9"]});
        assert!(holds(&cards, &dune), "{cards}");
        assert!(show("views:\n  - type: list\n    filters: type == \"movie\"\n", None).contains("Nothing yet."));
    }
}
